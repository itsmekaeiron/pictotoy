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

#[cfg(test)]
mod tests;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .manage(commands::Inspections::default())
        .manage(commands::Batches::default())
        .manage(std::sync::Arc::new(viewer::Views::default()))
        .manage(jobs::Scheduler::for_this_machine())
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
