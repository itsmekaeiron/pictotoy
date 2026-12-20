//! Tauri commands: the typed IPC surface. Heavy work runs on blocking threads so the UI thread
//! never waits on a decoder.

use std::{
    collections::{BTreeSet, HashMap},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use tauri::{AppHandle, Emitter, State, ipc::Response};

use crate::{
    codecs,
    error::{self, Error, Result},
    jobs::{Batch, BatchId, Event, JobItem, Scheduler},
    pipeline::{self, ConvertSettings, Inspection, OutputSettings, Warning},
    preview,
    registry::{self, FormatEntry, FormatId},
    viewer::{DisplaySpace, ResultView, ViewInfo, Views},
};

/// Inspections by path, so planning doesn't decode the file again.
#[derive(Default)]
pub struct Inspections(Mutex<HashMap<PathBuf, Inspection>>);

/// Running batches by id. A batch removes itself when it finishes.
#[derive(Default, Clone)]
pub struct Batches(Arc<Mutex<HashMap<BatchId, Arc<Batch>>>>);

impl Batches {
    fn get(&self, id: BatchId) -> Option<Arc<Batch>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).get(&id).cloned()
    }
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tauri::async_runtime::spawn_blocking(move || error::catch(f)).await.map_err(|e| Error::Internal(e.to_string()))?
}

#[tauri::command]
pub fn list_formats() -> Vec<FormatEntry> {
    registry::all()
}

/// Expand dropped/opened paths: folders are walked recursively; only readable images are kept.
#[tauri::command]
pub async fn expand_paths(paths: Vec<PathBuf>) -> Result<Vec<PathBuf>> {
    blocking(move || {
        let mut out = BTreeSet::new();
        for path in paths {
            walk(&path, &mut out, 0);
        }
        Ok(out.into_iter().collect())
    })
    .await
}

/// Which of these queued paths (a document page as `file.pdf#page=3`) are still there, in order.
#[tauri::command]
pub async fn paths_exist(paths: Vec<PathBuf>) -> Result<Vec<bool>> {
    blocking(move || Ok(paths.iter().map(|p| codecs::split_page(p).0.is_file()).collect())).await
}

fn walk(path: &Path, out: &mut BTreeSet<PathBuf>, depth: usize) {
    // Symlink loops and absurdly deep trees stop here.
    if depth > 32 {
        return;
    }
    let Ok(meta) = std::fs::metadata(path) else { return };
    if meta.is_dir() {
        let Ok(entries) = std::fs::read_dir(path) else { return };
        for entry in entries.flatten() {
            let p = entry.path();
            let hidden = p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with('.'));
            if !hidden {
                walk(&p, out, depth + 1);
            }
        }
    } else if registry::is_supported_path(path) {
        // A multi-page document becomes one entry per page.
        let pages = (registry::from_extension(path) == Some(FormatId::Pdf))
            .then(|| std::fs::read(path).ok().and_then(|b| codecs::pdf::page_count(&b).ok()))
            .flatten()
            .unwrap_or(1);
        if pages > 1 {
            out.extend((1..=pages.min(10_000)).map(|p| codecs::page_path(path, p)));
        } else {
            out.insert(path.to_path_buf());
        }
    }
}

#[tauri::command]
pub async fn inspect(path: PathBuf, cache: State<'_, Inspections>) -> Result<Inspection> {
    let p = path.clone();
    let inspection = blocking(move || {
        let opened = codecs::open_shared(&p)?;
        Ok(pipeline::inspect_decoded(&opened.decoded, &opened.bytes))
    })
    .await?;
    cache.0.lock().unwrap().insert(path, inspection.clone());
    Ok(inspection)
}

/// Warnings per path for the given settings. Paths that haven't been inspected are omitted.
#[tauri::command]
pub fn plan(
    paths: Vec<PathBuf>,
    settings: ConvertSettings,
    edits: Option<HashMap<PathBuf, pipeline::PhotoEdits>>,
    cache: State<'_, Inspections>,
) -> HashMap<PathBuf, Vec<Warning>> {
    let cache = cache.0.lock().unwrap();
    let edits = edits.unwrap_or_default();
    paths
        .into_iter()
        .filter_map(|p| {
            let own = edits.get(&p).map(|e| e.apply(&settings));
            let warnings = pipeline::plan(cache.get(&p)?, own.as_ref().unwrap_or(&settings));
            Some((p, warnings))
        })
        .collect()
}

/// A preview image (JPEG or PNG bytes, ICC embedded) no larger than `max_edge` on its long side.
#[tauri::command]
pub async fn preview(path: PathBuf, max_edge: u32) -> Result<Response> {
    blocking(move || {
        let opened = codecs::open_shared(&path)?;
        let preview = preview::render(&opened.decoded, max_edge.clamp(16, 8192))?;
        Ok(Response::new(preview.bytes))
    })
    .await
}

/// Previews of every look for the look picker: the original, then each look in order. Packed as
/// [count: u32] then [length: u32, JPEG bytes] for each, little-endian.
#[tauri::command]
pub async fn look_previews(path: PathBuf, edge: u32) -> Result<Response> {
    blocking(move || {
        let opened = codecs::open_shared(&path)?;
        let previews = crate::looks::previews(&opened.decoded, edge.clamp(32, 512))?;
        let mut out = Vec::with_capacity(4 + previews.iter().map(|p| p.len() + 4).sum::<usize>());
        out.extend_from_slice(&(previews.len() as u32).to_le_bytes());
        for p in &previews {
            out.extend_from_slice(&(p.len() as u32).to_le_bytes());
            out.extend_from_slice(p);
        }
        Ok(Response::new(out))
    })
    .await
}

/// Rough peak memory for converting one image, as a multiple of its decoded size. Measured on a
/// 24 MP RGB8 PNG (debug build, verify on): PNG/TIFF/JPEG ≈ 7×, WebP ≈ 10×, AVIF (aom) ≈ 13×.
/// Rounded up so the scheduler errs toward fewer parallel jobs, never toward swapping.
fn weight(inspection: Option<&Inspection>, s: &ConvertSettings) -> u64 {
    let format = s.format;
    let Some(i) = inspection else { return 512 << 20 };
    let info = &i.info;
    let bytes_per_sample = if info.float {
        4
    } else if info.bit_depth > 8 {
        2
    } else {
        1
    };
    let decoded = info.width as u64 * info.height as u64 * info.channels.max(3) as u64 * bytes_per_sample;
    let factor = match format {
        FormatId::Avif | FormatId::Heic | FormatId::Jxl => 14,
        FormatId::Webp | FormatId::Exr => 10,
        _ => 8,
    };
    // Animations hold every composited RGBA frame, plus a prepared copy for the encoder.
    let frames = if info.animated { info.frames as u64 * info.width as u64 * info.height as u64 * 4 * 2 } else { 0 };
    // Upscaling: the result is factor² larger, and the encoder works on that.
    let scale = s.upscale.as_ref().map_or(1, |u| u64::from(u.factor()).pow(2));
    // More versions: the retouched photo is kept while each is made from a copy.
    let kept = if s.variants.is_empty() { 0 } else { decoded * 4 };
    decoded * factor * scale + kept + frames + i.file_size
}

/// Queue `paths` for conversion and return at once. Progress arrives as `batch://item` events and
/// the end as `batch://finished`.
#[tauri::command]
#[allow(clippy::too_many_arguments)] // Tauri passes each argument and state separately.
pub fn start_batch(
    app: AppHandle,
    paths: Vec<PathBuf>,
    settings: ConvertSettings,
    output: OutputSettings,
    subjects: Option<HashMap<PathBuf, Vec<crate::faces::Subject>>>,
    edits: Option<HashMap<PathBuf, pipeline::PhotoEdits>>,
    scheduler: State<'_, Arc<Scheduler>>,
    batches: State<'_, Batches>,
    cache: State<'_, Inspections>,
) -> BatchId {
    let items = {
        let cache = cache.0.lock().unwrap_or_else(|e| e.into_inner());
        let mut subjects = subjects.unwrap_or_default();
        let mut edits = edits.unwrap_or_default();
        paths
            .into_iter()
            .map(|path| JobItem {
                weight: weight(cache.get(&path), &settings),
                subjects: subjects.remove(&path),
                edits: edits.remove(&path),
                path,
            })
            .collect()
    };
    let registry = batches.inner().clone();
    // The batch registers itself before its first event can arrive, under the same lock.
    let mut map = registry.0.lock().unwrap_or_else(|e| e.into_inner());
    let emit_registry = registry.clone();
    let batch = scheduler.start(
        items,
        settings,
        output,
        Arc::new(move |event| match event {
            Event::Item(item) => {
                let _ = app.emit("batch://item", item);
            }
            Event::Finished(summary) => {
                emit_registry.0.lock().unwrap_or_else(|e| e.into_inner()).remove(&summary.batch_id);
                let _ = app.emit("batch://finished", summary);
            }
        }),
    );
    let id = batch.id();
    map.insert(id, batch);
    id
}

#[tauri::command]
pub fn pause_batch(id: BatchId, batches: State<'_, Batches>) {
    if let Some(b) = batches.get(id) {
        b.pause();
    }
}

#[tauri::command]
pub fn resume_batch(id: BatchId, batches: State<'_, Batches>) {
    if let Some(b) = batches.get(id) {
        b.resume();
    }
}

/// Cancel a batch, or only some of its files. Running items stop before their next stage.
#[tauri::command]
pub fn cancel_batch(id: BatchId, paths: Option<Vec<PathBuf>>, batches: State<'_, Batches>) {
    if let Some(b) = batches.get(id) {
        b.cancel(paths.as_deref());
    }
}

/// Open a full-resolution, tiled view of a file (a source or a converted output).
#[tauri::command]
pub async fn open_view(path: PathBuf, space: DisplaySpace, views: State<'_, Arc<Views>>) -> Result<ViewInfo> {
    let views = views.inner().clone();
    blocking(move || views.open(&path, space)).await
}

/// Open a view of what converting `path` with `settings` produces, with its size and PSNR.
#[tauri::command]
pub async fn open_result_view(
    path: PathBuf,
    settings: ConvertSettings,
    subjects: Option<Vec<crate::faces::Subject>>,
    space: DisplaySpace,
    views: State<'_, Arc<Views>>,
) -> Result<ResultView> {
    let views = views.inner().clone();
    blocking(move || views.open_result(&path, &settings, subjects.as_deref(), space)).await
}

/// The faces in a file, largest first (cached per file version).
#[tauri::command]
pub async fn detect_faces(path: PathBuf) -> Result<Vec<crate::faces::Subject>> {
    blocking(move || crate::faces::detect_file(&path)).await
}

/// The centre of what stands out in a photo without faces (source pixels), for the crop to
/// follow; None when nothing does.
#[tauri::command]
pub async fn find_focus(path: PathBuf) -> Result<Option<(f64, f64)>> {
    blocking(move || crate::saliency::focus_file(&path)).await
}

/// A preview of skin retouching on an open view. `full` retouches at full resolution;
/// otherwise at a level where faces are small, which is quick, for while sliders move.
#[tauri::command]
pub async fn open_retouch_view(
    base: u64,
    retouch: crate::retouch::RetouchSettings,
    subjects: Vec<crate::faces::Subject>,
    color: bool,
    full: bool,
    space: DisplaySpace,
    ticket: Option<u64>,
    views: State<'_, Arc<Views>>,
) -> Result<ViewInfo> {
    let views = views.inner().clone();
    blocking(move || views.open_retouch(base, &retouch, &subjects, color, full, space, ticket)).await
}

/// One tile of a view: width and height (u32 LE each), then raw RGBA. Off the main thread:
/// look views grade their tiles here.
#[tauri::command]
pub async fn view_tile(id: u64, level: u32, x: u32, y: u32, views: State<'_, Arc<Views>>) -> Result<Response> {
    let views = views.inner().clone();
    blocking(move || Ok(Response::new(views.tile(id, level, x, y)?))).await
}

/// Every look broken down into its editable controls: `looks::ALL` in order, then Custom.
#[tauri::command]
pub fn look_recipes() -> Vec<crate::looks::Recipe> {
    crate::looks::recipes()
}

/// A look as a 3D table for the viewer's GPU preview (`looks::bake_lut`): little-endian f32
/// RGB, `lut::LUT_SIZE`³ nodes.
#[tauri::command]
pub async fn look_lut(look: crate::looks::LookSettings, color: bool, space: DisplaySpace, draft: Option<bool>) -> Result<Response> {
    let size = if draft == Some(true) { crate::lut::DRAFT_LUT_SIZE } else { crate::lut::LUT_SIZE };
    blocking(move || {
        let lut = crate::looks::bake_lut(&look, space == DisplaySpace::DisplayP3, color, size);
        Ok(Response::new(lut.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>()))
    })
    .await
}

/// The colors the GPU preview is checked with: RGBA, `lut::PROBE_SIDE`² pixels.
#[tauri::command]
pub fn lut_probe() -> Response {
    Response::new(crate::lut::probe())
}

/// How far the GPU's rendering of the probe (RGBA) is from the CPU's, in ΔE2000.
#[tauri::command]
pub async fn check_gpu_look(look: crate::looks::LookSettings, color: bool, space: DisplaySpace, gpu: Vec<u8>) -> Result<crate::lut::Agreement> {
    blocking(move || Ok(crate::lut::agreement(&look, space == DisplaySpace::DisplayP3, color, &crate::lut::probe(), &gpu))).await
}

/// A live preview of a look on an open view: tiles are graded as they're requested.
#[tauri::command]
pub fn open_look_view(
    base: u64,
    look: crate::looks::LookSettings,
    color: bool,
    space: DisplaySpace,
    views: State<'_, Arc<Views>>,
) -> Result<ViewInfo> {
    views.open_look(base, look, color, space)
}

/// What the clipboard holds, as paths to queue: copied files as they are, or a copied picture
/// (a screenshot, an image copied in a browser) saved as a lossless PNG in
/// Pictures/Pictotoy/Pasted, so the result can be saved next to it. Empty when there's neither.
#[tauri::command]
pub async fn paste_clipboard(app: AppHandle) -> Result<Vec<PathBuf>> {
    use tauri::Manager;
    let folder = app
        .path()
        .picture_dir()
        .or_else(|_| app.path().app_cache_dir())
        .map_err(|e| Error::Clipboard(format!("There's no folder to save the pasted image in ({e}).")))?
        .join("Pictotoy")
        .join("Pasted");
    blocking(move || crate::clipboard::paste(&folder)).await
}

/// The sample photo (Lake Khövsgöl by Bernard Gagnon, CC0), copied to Pictures/Pictotoy/Sample
/// so what's made from it is saved where it can be found. Returns the copy.
#[tauri::command]
pub async fn sample_photo(app: AppHandle) -> Result<PathBuf> {
    use tauri::{Manager, path::BaseDirectory};
    let src = app
        .path()
        .resolve("samples/lake-khovsgol.jpg", BaseDirectory::Resource)
        .map_err(|e| Error::Internal(format!("the sample photo is missing: {e}")))?;
    let folder = app
        .path()
        .picture_dir()
        .or_else(|_| app.path().app_cache_dir())
        .map_err(|e| Error::Internal(format!("no folder for the sample photo: {e}")))?
        .join("Pictotoy")
        .join("Sample");
    blocking(move || {
        let dest = folder.join("Lake Khovsgol.jpg");
        let same = |a: &Path, b: &Path| std::fs::read(a).ok().zip(std::fs::read(b).ok()).is_some_and(|(x, y)| x == y);
        if !same(&src, &dest) {
            std::fs::create_dir_all(&folder).map_err(|source| Error::Write { path: folder.clone(), source })?;
            let partial = dest.with_extension("jpg.partial");
            std::fs::copy(&src, &partial).map_err(|source| Error::Write { path: partial.clone(), source })?;
            std::fs::rename(&partial, &dest).map_err(|source| Error::Write { path: dest.clone(), source })?;
        }
        Ok(dest)
    })
    .await
}

/// Starts dragging these files out of the window (to a folder, a chat, another app), with
/// `image` (PNG or JPEG bytes) under the pointer. Returns once the drag has begun.
#[tauri::command]
pub fn drag_out(window: tauri::Window, paths: Vec<PathBuf>, image: Option<Vec<u8>>) -> Result<()> {
    let paths: Vec<PathBuf> = paths.into_iter().filter(|p| p.is_file()).collect();
    if paths.is_empty() {
        return Err(Error::Internal("the converted files aren't there any more".into()));
    }
    let w = window.clone();
    window
        .run_on_main_thread(move || {
            let image = drag::Image::Raw(image.unwrap_or_default());
            // The window ignores drops until this says the drag is over (dropping on itself
            // would add the file to the queue).
            let ended = w.clone();
            let done = move |_, _| {
                let _ = ended.emit("drag-out-ended", ());
            };
            if let Err(e) = drag::start_drag(&w, drag::DragItem::Files(paths), image, done, drag::Options::default()) {
                eprintln!("drag out: {e}");
                let _ = w.emit("drag-out-ended", ());
            }
        })
        .map_err(|e| Error::Internal(e.to_string()))
}

/// Watch `folder` for new photos (`None` stops). They arrive as `watch://found` events with
/// their paths. Returns the folder now watched.
#[tauri::command]
pub fn watch_folder(app: AppHandle, folder: Option<PathBuf>, watcher: State<'_, crate::watch::Watcher>) -> Result<Option<PathBuf>> {
    match folder {
        Some(folder) => {
            if !folder.is_dir() {
                return Err(Error::Read { path: folder, source: std::io::ErrorKind::NotFound.into() });
            }
            watcher.start(folder, move |paths| {
                let _ = app.emit("watch://found", paths);
            });
        }
        None => watcher.stop(),
    }
    Ok(watcher.folder())
}

/// Files the app was asked to open (Explorer's "Convert with Pictotoy", or a drop on its icon)
/// that the window hasn't taken yet.
#[derive(Default)]
pub struct Opened(pub Mutex<Vec<PathBuf>>);

/// The paths in a command line: existing files and folders, flags left out.
pub fn paths_in(args: impl IntoIterator<Item = String>, cwd: &Path) -> Vec<PathBuf> {
    args.into_iter()
        .filter(|a| !a.starts_with("--"))
        .map(|a| {
            let p = PathBuf::from(a);
            if p.is_absolute() { p } else { cwd.join(p) }
        })
        .filter(|p| p.exists())
        .collect()
}

/// Takes the files waiting to be opened.
#[tauri::command]
pub fn take_opened(opened: State<'_, Opened>) -> Vec<PathBuf> {
    std::mem::take(&mut *opened.0.lock().unwrap_or_else(|e| e.into_inner()))
}

fn session_dir(app: &AppHandle) -> Result<PathBuf> {
    use tauri::Manager;
    app.path().app_data_dir().map_err(|e| Error::Internal(format!("no app data folder: {e}")))
}

/// The last session as the frontend saved it, or None.
#[tauri::command]
pub async fn load_session(app: AppHandle) -> Result<Option<String>> {
    let dir = session_dir(&app)?;
    blocking(move || Ok(crate::session::load(&dir))).await
}

#[tauri::command]
pub async fn save_session(app: AppHandle, json: String) -> Result<()> {
    let dir = session_dir(&app)?;
    blocking(move || crate::session::save(&dir, &json)).await
}

#[tauri::command]
pub async fn clear_session(app: AppHandle) -> Result<()> {
    let dir = session_dir(&app)?;
    blocking(move || crate::session::clear(&dir)).await
}

/// Ask GitHub for the latest release. Only called when the user allows update checks.
#[tauri::command]
pub async fn check_for_update(app: AppHandle) -> Result<crate::update::UpdateInfo> {
    let current = app.package_info().version.to_string();
    blocking(move || crate::update::check(&current)).await
}

/// Whether AI upscaling can run here, and on which GPU. Waits for the start-up probe.
#[tauri::command]
pub async fn upscaler_status() -> Result<crate::upscale::UpscalerStatus> {
    tauri::async_runtime::spawn_blocking(|| crate::upscale::status().clone())
        .await
        .map_err(|e| Error::Internal(e.to_string()))
}
