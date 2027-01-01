//! Commands the window may call. Programs are named by source and id, leftovers by item id.

use crate::error::{AppError, AppResult};
use crate::leftovers::{self, Leftover};
use crate::registry::Hives;
use crate::safety::{KnownFolders, system_folder};
use crate::scanner::{self, AppInfo, AppKey, AppSource};
use crate::session::Session;
use crate::{icons, launch};
use serde::Serialize;
use std::path::Path;
use tauri::State;

#[derive(Serialize)]
pub struct LeftoverItem {
    id: u64,
    kind: &'static str,
    path: String,
    description: &'static str,
}

impl LeftoverItem {
    fn new(id: u64, leftover: &Leftover) -> Self {
        Self {
            id,
            kind: leftover.target.kind(),
            path: leftover.target.display_path(),
            description: leftover.description,
        }
    }
}

async fn in_background<T: Send + 'static>(
    work: impl FnOnce() -> AppResult<T> + Send + 'static,
) -> AppResult<T> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|e| AppError::other(e.to_string()))?
}

#[tauri::command]
pub async fn get_installed_apps(session: State<'_, Session>) -> AppResult<Vec<AppInfo>> {
    let apps = in_background(|| Ok(scanner::scan_installed_apps(&Hives::live()))).await?;
    session.remember(&apps);
    Ok(apps)
}

#[tauri::command]
pub fn get_icon_data(icon_path: String) -> Option<String> {
    icons::load_data_url(&icon_path)
}

/// Starts the uninstaller registered for a program. `use_quiet` prefers the quiet command.
#[tauri::command]
pub fn run_uninstall(
    session: State<'_, Session>,
    source: AppSource,
    id: String,
    use_quiet: bool,
) -> AppResult<()> {
    if id.contains('\\') {
        return Err(AppError::not_found("This program is not in the list"));
    }
    let app = scanner::read_entry(&Hives::live(), &AppKey { source, id })?;
    session.remember([&app]);
    let quiet = app.quiet_uninstall_string.filter(|_| use_quiet);
    let command = quiet.or(app.uninstall_string).unwrap_or_default();
    launch::start(&launch::resolve(
        &command,
        &system_folder()?,
        Path::is_file,
    )?)
}

/// Succeeds only when the Uninstall key of this program is gone.
#[tauri::command]
pub async fn check_removed(source: AppSource, id: String) -> AppResult<()> {
    in_background(move || leftovers::ensure_removed(&Hives::live(), &AppKey { source, id })).await
}

#[tauri::command]
pub async fn scan_leftovers(
    session: State<'_, Session>,
    source: AppSource,
    id: String,
) -> AppResult<Vec<LeftoverItem>> {
    let (scan, app) = session.begin_scan(&AppKey { source, id })?;
    let (app, found) = in_background(move || {
        let found = leftovers::scan(&Hives::live(), &KnownFolders::live()?, &app)?;
        Ok((app, found))
    })
    .await?;
    let ids = session.finish_scan(scan, app, &found)?;
    let items = ids.into_iter().zip(&found);
    Ok(items
        .map(|(id, item)| LeftoverItem::new(id, item))
        .collect())
}

/// Deletes one item of the latest scan. An item that is already gone counts as deleted.
#[tauri::command]
pub async fn delete_leftover(session: State<'_, Session>, item_id: u64) -> AppResult<()> {
    let (app, target) = session.item(item_id)?;
    in_background(move || leftovers::delete(&Hives::live(), &KnownFolders::live()?, &app, &target))
        .await
}

#[tauri::command]
pub fn is_elevated() -> bool {
    launch::is_elevated()
}

#[tauri::command]
pub fn restart_as_admin(app: tauri::AppHandle) -> AppResult<()> {
    launch::restart_elevated()?;
    app.exit(0);
    Ok(())
}
