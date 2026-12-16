//! Tauri commands: the typed IPC surface. Heavy work runs on blocking threads so the UI thread
//! never waits on a decoder.

use std::{
    collections::{BTreeSet, HashMap},
    panic::AssertUnwindSafe,
    path::{Path, PathBuf},
    sync::Mutex,
};

use serde::Serialize;
use tauri::{AppHandle, Emitter, State, ipc::Response};

use crate::{
    codecs,
    error::{Error, Result, UiError},
    pipeline::{self, ConvertReport, ConvertSettings, Inspection, OutputSettings, Warning},
    preview,
    registry::{self, FormatEntry},
};

/// Inspections by path, so planning doesn't decode the file again.
#[derive(Default)]
pub struct Inspections(Mutex<HashMap<PathBuf, Inspection>>);

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tauri::async_runtime::spawn_blocking(move || {
        std::panic::catch_unwind(AssertUnwindSafe(f)).unwrap_or_else(|panic| {
            let msg = panic
                .downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| panic.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "a worker panicked".into());
            Err(Error::Internal(msg))
        })
    })
    .await
    .map_err(|e| Error::Internal(e.to_string()))?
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
        out.insert(path.to_path_buf());
    }
}

#[tauri::command]
pub async fn inspect(path: PathBuf, cache: State<'_, Inspections>) -> Result<Inspection> {
    let p = path.clone();
    let inspection = blocking(move || {
        let bytes = pipeline::read(&p)?;
        let decoded = codecs::decode(&bytes)?;
        Ok(pipeline::inspect_decoded(&decoded, &bytes))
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
    cache: State<'_, Inspections>,
) -> HashMap<PathBuf, Vec<Warning>> {
    let cache = cache.0.lock().unwrap();
    paths
        .into_iter()
        .filter_map(|p| {
            let warnings = pipeline::plan(cache.get(&p)?, &settings);
            Some((p, warnings))
        })
        .collect()
}

/// A preview image (JPEG or PNG bytes, ICC embedded) no larger than `max_edge` on its long side.
#[tauri::command]
pub async fn preview(path: PathBuf, max_edge: u32) -> Result<Response> {
    blocking(move || {
        let bytes = pipeline::read(&path)?;
        let decoded = codecs::decode(&bytes)?;
        let preview = preview::render(&decoded, max_edge.clamp(16, 8192))?;
        Ok(Response::new(preview.bytes))
    })
    .await
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase", tag = "status")]
pub enum ItemResult {
    Done { report: ConvertReport },
    Failed { path: PathBuf, error: UiError },
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ItemEvent<'a> {
    index: usize,
    total: usize,
    result: &'a ItemResult,
}

/// Convert files one after another, emitting `convert://item` after each. (Phase 3 replaces
/// this with the parallel job queue.)
#[tauri::command]
pub async fn convert(
    app: AppHandle,
    paths: Vec<PathBuf>,
    settings: ConvertSettings,
    output: OutputSettings,
) -> Result<Vec<ItemResult>> {
    blocking(move || {
        let total = paths.len();
        let mut results = Vec::with_capacity(total);
        for (index, path) in paths.into_iter().enumerate() {
            let outcome = std::panic::catch_unwind(AssertUnwindSafe(|| pipeline::convert(&path, &settings, &output)))
                .unwrap_or_else(|_| Err(Error::Internal("the converter crashed on this file".into())));
            let result = match outcome {
                Ok(report) => ItemResult::Done { report },
                Err(error) => ItemResult::Failed { path, error: UiError::from(&error) },
            };
            let _ = app.emit("convert://item", ItemEvent { index, total, result: &result });
            results.push(result);
        }
        Ok(results)
    })
    .await
}
