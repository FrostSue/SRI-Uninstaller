mod commands;
mod error;
mod icons;
mod launch;
mod leftovers;
mod matching;
mod registry;
mod safety;
mod scanner;
mod session;
#[cfg(test)]
mod testing;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(session::Session::default())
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
        .invoke_handler(tauri::generate_handler![
            commands::get_installed_apps,
            commands::get_icon_data,
            commands::run_uninstall,
            commands::check_removed,
            commands::scan_leftovers,
            commands::delete_leftover,
            commands::is_elevated,
            commands::restart_as_admin,
        ])
        .run(tauri::generate_context!())
        .expect("error while building tauri application");
}
