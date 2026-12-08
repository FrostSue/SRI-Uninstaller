mod scanner;

use scanner::{scan_installed_apps, AppInfo};

#[tauri::command]
fn get_installed_apps() -> Result<Vec<AppInfo>, String> {
    scan_installed_apps().map_err(|e| e.to_string())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            if cfg!(debug_assertions) {
                app.handle().plugin(
                    tauri_plugin_log::Builder::default()
                        .level(log::LevelFilter::Info)
                        .build(),
                )?;
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![get_installed_apps])
        .run(tauri::generate_context!())
        .expect("error while building tauri application");
}
