pub mod codecs;
pub mod color;
pub mod commands;
pub mod error;
pub mod metadata;
pub mod pipeline;
pub mod preview;
pub mod registry;

#[cfg(test)]
mod tests;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .manage(commands::Inspections::default())
        .invoke_handler(tauri::generate_handler![
            commands::list_formats,
            commands::expand_paths,
            commands::inspect,
            commands::plan,
            commands::preview,
            commands::convert,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
