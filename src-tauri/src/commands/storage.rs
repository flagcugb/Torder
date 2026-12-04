use std::time::Duration;

use tauri::{AppHandle, State};
use tauri_plugin_opener::OpenerExt;

use crate::db::Database;
use crate::storage::{self, StorageLocation};

fn restart_soon(app: &AppHandle) {
    let handle = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(400));
        handle.restart();
    });
}

#[tauri::command]
pub fn get_storage_location(
    app: AppHandle,
    database: State<'_, Database>,
) -> Result<StorageLocation, String> {
    let default_dir = storage::default_data_dir(&app).map_err(|error| error.to_string())?;
    let current_dir = database.data_dir().map_err(|error| error.to_string())?;
    Ok(storage::storage_location(&default_dir, &current_dir))
}

#[tauri::command]
pub fn migrate_storage_directory(
    app: AppHandle,
    database: State<'_, Database>,
    destination: String,
) -> Result<(), String> {
    let current = database.data_dir().map_err(|error| error.to_string())?;
    let default_dir = storage::default_data_dir(&app).map_err(|error| error.to_string())?;
    let target = std::path::PathBuf::from(destination);
    if storage::paths_equal(&target, &default_dir) {
        storage::restore_default_data_dir(&current, &default_dir)
            .map_err(|error| error.to_string())?;
    } else {
        storage::migrate_data_dir(&current, &target, &default_dir)
            .map_err(|error| error.to_string())?;
    }
    restart_soon(&app);
    Ok(())
}

#[tauri::command]
pub fn restore_default_storage_directory(
    app: AppHandle,
    database: State<'_, Database>,
) -> Result<(), String> {
    let current = database.data_dir().map_err(|error| error.to_string())?;
    let default_dir = storage::default_data_dir(&app).map_err(|error| error.to_string())?;
    storage::restore_default_data_dir(&current, &default_dir).map_err(|error| error.to_string())?;
    restart_soon(&app);
    Ok(())
}

#[tauri::command]
pub fn reveal_storage_directory(
    app: AppHandle,
    database: State<'_, Database>,
) -> Result<(), String> {
    let path = database.data_dir().map_err(|error| error.to_string())?;
    app.opener()
        .open_path(path.display().to_string(), None::<String>)
        .map_err(|error| error.to_string())
}
