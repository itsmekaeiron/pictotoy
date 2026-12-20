pub mod clipboard;
pub mod codecs;
pub mod color;
pub mod commands;
pub mod error;
pub mod faces;
pub mod frame;
pub mod jobs;
pub mod looks;
pub mod lut;
pub mod metadata;
pub mod pipeline;
pub mod preview;
pub mod registry;
pub mod resize;
pub mod retouch;
pub mod saliency;
pub mod session;
pub mod update;
pub mod upscale;
pub mod viewer;
pub mod watch;

#[cfg(test)]
mod tests;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        // A second start (Explorer's "Convert with Pictotoy" on more files) hands its files to
        // the window already open.
        .plugin(tauri_plugin_single_instance::init(|app, args, cwd| {
            use tauri::{Emitter, Manager};
            let paths = commands::paths_in(args.into_iter().skip(1), std::path::Path::new(&cwd));
            if !paths.is_empty() {
                app.state::<commands::Opened>().0.lock().unwrap_or_else(|e| e.into_inner()).extend(paths);
                let _ = app.emit("open-paths", ());
            }
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
        }))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .manage(commands::Inspections::default())
        .manage(commands::Batches::default())
        .manage(std::sync::Arc::new(viewer::Views::default()))
        .manage(jobs::Scheduler::for_this_machine())
        .manage(watch::Watcher::default())
        .manage(commands::Opened(std::sync::Mutex::new(commands::paths_in(
            std::env::args().skip(1),
            &std::env::current_dir().unwrap_or_default(),
        ))))
        .setup(|_| {
            // Probe the GPU for the AI upscaler now, off the UI thread, so the first plan that
            // needs the answer doesn't wait for it.
            std::thread::spawn(|| {
                upscale::status();
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::list_formats,
            commands::expand_paths,
            commands::inspect,
            commands::plan,
            commands::preview,
            commands::look_previews,
            commands::open_look_view,
            commands::look_recipes,
            commands::look_lut,
            commands::lut_probe,
            commands::check_gpu_look,
            commands::load_session,
            commands::find_focus,
            commands::sample_photo,
            commands::drag_out,
            commands::watch_folder,
            commands::take_opened,
            commands::paths_exist,
            commands::save_session,
            commands::clear_session,
            commands::start_batch,
            commands::pause_batch,
            commands::resume_batch,
            commands::cancel_batch,
            commands::open_view,
            commands::open_result_view,
            commands::detect_faces,
            commands::open_retouch_view,
            commands::view_tile,
            commands::upscaler_status,
            commands::paste_clipboard,
            commands::check_for_update,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
