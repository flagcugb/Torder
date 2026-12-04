//! 用户数据目录解析与迁移。
//!
//! 自定义路径不能写进 SQLite（打开库之前就要知道目录），因此指针文件
//! `{default_app_data_dir}/data-location.json` 留在默认 AppData，真正的
//! `torder.sqlite` / 附件 / 备份落在指针指向的目录。

use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::{Manager, Runtime};

use crate::error::{RepositoryError, RepositoryResult};

pub const POINTER_FILE_NAME: &str = "data-location.json";
pub const DB_FILE_NAME: &str = "torder.sqlite";

const POINTER_VERSION: u32 = 1;
const MIGRATE_DIR_NAMES: &[&str] = &["attachments", "backups", "exports"];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DataLocationPointer {
    pub version: u32,
    pub path: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MigrateKind {
    /// 目标没有库：VACUUM INTO + 拷贝附件/备份。
    Copy,
    /// 目标已有 `torder.sqlite`：只改指针，不覆盖。
    SwitchExisting,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageLocation {
    pub current_path: String,
    pub default_path: String,
    pub is_custom: bool,
}

pub fn default_data_dir<R: Runtime>(app: &impl Manager<R>) -> RepositoryResult<PathBuf> {
    Ok(app.path().app_data_dir()?)
}

pub fn resolve_data_dir_for_app<R: Runtime>(app: &impl Manager<R>) -> RepositoryResult<PathBuf> {
    resolve_data_dir(&default_data_dir(app)?)
}

pub fn pointer_path(default_dir: &Path) -> PathBuf {
    default_dir.join(POINTER_FILE_NAME)
}

pub fn storage_location(default_dir: &Path, current_dir: &Path) -> StorageLocation {
    let current = normalize_path(current_dir);
    let default = normalize_path(default_dir);
    StorageLocation {
        is_custom: !paths_equal(&current, &default),
        current_path: current.to_string_lossy().into_owned(),
        default_path: default.to_string_lossy().into_owned(),
    }
}

/// 读指针并解析实际数据目录。
///
/// 指针存在但目标缺少 `torder.sqlite` 时返回错误，**不**在空目录新建空库。
pub fn resolve_data_dir(default_dir: &Path) -> RepositoryResult<PathBuf> {
    let Some(pointer) = read_pointer(default_dir)? else {
        return Ok(default_dir.to_path_buf());
    };
    if pointer.path.trim().is_empty() {
        return Err(RepositoryError::Validation(
            "storage location pointer is missing a path",
        ));
    }
    let custom = PathBuf::from(pointer.path.trim());
    if paths_equal(&custom, default_dir) {
        return Ok(default_dir.to_path_buf());
    }
    let db_path = custom.join(DB_FILE_NAME);
    if !db_path.is_file() {
        return Err(RepositoryError::Tauri(format!(
            "custom storage directory is unavailable ({}); restore the folder or delete {} to use the default location",
            custom.display(),
            pointer_path(default_dir).display()
        )));
    }
    Ok(custom)
}

pub fn read_pointer(default_dir: &Path) -> RepositoryResult<Option<DataLocationPointer>> {
    let path = pointer_path(default_dir);
    if !path.is_file() {
        return Ok(None);
    }
    let raw = fs::read_to_string(&path)?;
    let pointer: DataLocationPointer = serde_json::from_str(&raw)?;
    Ok(Some(pointer))
}

pub fn write_pointer(default_dir: &Path, target: &Path) -> RepositoryResult<()> {
    fs::create_dir_all(default_dir)?;
    let pointer = DataLocationPointer {
        version: POINTER_VERSION,
        path: normalize_path(target).to_string_lossy().into_owned(),
    };
    let contents = serde_json::to_string_pretty(&pointer)?;
    fs::write(pointer_path(default_dir), contents)?;
    Ok(())
}

pub fn clear_pointer(default_dir: &Path) -> RepositoryResult<()> {
    let path = pointer_path(default_dir);
    if path.is_file() {
        fs::remove_file(path)?;
    }
    Ok(())
}

pub fn classify_migrate_target(current: &Path, target: &Path) -> RepositoryResult<MigrateKind> {
    if paths_equal(current, target) {
        return Err(RepositoryError::Validation(
            "storage directory is already in use",
        ));
    }
    if is_subpath(target, current) {
        return Err(RepositoryError::Validation(
            "cannot move storage into the current data directory",
        ));
    }
    if target.exists() && !target.is_dir() {
        return Err(RepositoryError::Validation(
            "storage destination is not a directory",
        ));
    }
    if target.join(DB_FILE_NAME).is_file() {
        Ok(MigrateKind::SwitchExisting)
    } else {
        Ok(MigrateKind::Copy)
    }
}

/// 把当前库迁到 `target`，最后才写/清指针。
pub fn migrate_data_dir(
    current: &Path,
    target: &Path,
    default_dir: &Path,
) -> RepositoryResult<MigrateKind> {
    let kind = classify_migrate_target(current, target)?;
    fs::create_dir_all(target)?;
    probe_writable(target)?;

    match kind {
        MigrateKind::Copy => {
            if let Err(error) = copy_library(current, target) {
                remove_sqlite_files(&target.join(DB_FILE_NAME));
                return Err(error);
            }
        }
        MigrateKind::SwitchExisting => {
            verify_library(&target.join(DB_FILE_NAME))?;
        }
    }

    if paths_equal(target, default_dir) {
        clear_pointer(default_dir)?;
    } else {
        write_pointer(default_dir, target)?;
    }
    Ok(kind)
}

/// 把自定义目录拷回默认 AppData 并删除指针。默认目录里的旧库会被覆盖。
pub fn restore_default_data_dir(current: &Path, default_dir: &Path) -> RepositoryResult<()> {
    if paths_equal(current, default_dir) {
        clear_pointer(default_dir)?;
        return Ok(());
    }
    fs::create_dir_all(default_dir)?;
    probe_writable(default_dir)?;
    copy_library(current, default_dir)?;
    clear_pointer(default_dir)?;
    Ok(())
}

fn copy_library(source_dir: &Path, target_dir: &Path) -> RepositoryResult<()> {
    let source_db = source_dir.join(DB_FILE_NAME);
    if !source_db.is_file() {
        return Err(RepositoryError::Validation("database file is unavailable"));
    }
    let target_db = target_dir.join(DB_FILE_NAME);
    vacuum_sqlite(&source_db, &target_db)?;
    let source_count = verify_library(&source_db)?;
    let target_count = verify_library(&target_db)?;
    if source_count != target_count {
        return Err(RepositoryError::Validation(
            "copied database does not match the source library",
        ));
    }
    for name in MIGRATE_DIR_NAMES {
        let source = source_dir.join(name);
        let target = target_dir.join(name);
        replace_dir(&source, &target)?;
    }
    Ok(())
}

fn vacuum_sqlite(source_db: &Path, target_db: &Path) -> RepositoryResult<()> {
    remove_sqlite_files(target_db);
    let connection = rusqlite::Connection::open(source_db)?;
    connection.busy_timeout(Duration::from_secs(30))?;
    let quoted = target_db.to_string_lossy().replace('\'', "''");
    connection.execute_batch(&format!("VACUUM INTO '{quoted}'"))?;
    Ok(())
}

fn verify_library(db_path: &Path) -> RepositoryResult<i64> {
    let connection = rusqlite::Connection::open(db_path)?;
    connection
        .query_row(
            "SELECT COUNT(*) FROM tasks WHERE deleted_at IS NULL",
            [],
            |row| row.get(0),
        )
        .map_err(|_| RepositoryError::Validation("destination is not a Torder library"))
}

fn replace_dir(source: &Path, target: &Path) -> RepositoryResult<()> {
    if target.exists() {
        fs::remove_dir_all(target)?;
    }
    if !source.exists() {
        return Ok(());
    }
    copy_dir_contents(source, target)
}

fn copy_dir_contents(source: &Path, target: &Path) -> RepositoryResult<()> {
    fs::create_dir_all(target)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let from = entry.path();
        let to = target.join(entry.file_name());
        if from.is_dir() {
            copy_dir_contents(&from, &to)?;
        } else {
            fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

fn probe_writable(dir: &Path) -> RepositoryResult<()> {
    let probe = dir.join(".torder-write-probe");
    fs::write(&probe, b"")?;
    fs::remove_file(&probe)?;
    Ok(())
}

fn remove_sqlite_files(db_path: &Path) {
    let _ = fs::remove_file(db_path);
    let mut wal = db_path.as_os_str().to_os_string();
    wal.push("-wal");
    let _ = fs::remove_file(&wal);
    let mut shm = db_path.as_os_str().to_os_string();
    shm.push("-shm");
    let _ = fs::remove_file(&shm);
}

pub fn normalize_path(path: &Path) -> PathBuf {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(path)
    };
    let mut out = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

pub fn paths_equal(left: &Path, right: &Path) -> bool {
    let left = normalize_path(left);
    let right = normalize_path(right);
    if left == right {
        return true;
    }
    #[cfg(windows)]
    {
        left.to_string_lossy()
            .eq_ignore_ascii_case(&right.to_string_lossy())
    }
    #[cfg(not(windows))]
    {
        false
    }
}

fn is_subpath(child: &Path, parent: &Path) -> bool {
    let child = normalize_path(child);
    let parent = normalize_path(parent);
    if paths_equal(&child, &parent) {
        return false;
    }
    #[cfg(windows)]
    {
        let child = child.to_string_lossy().to_ascii_lowercase();
        let parent = parent
            .to_string_lossy()
            .to_ascii_lowercase()
            .trim_end_matches(['\\', '/'])
            .to_string();
        child.starts_with(&format!("{parent}\\")) || child.starts_with(&format!("{parent}/"))
    }
    #[cfg(not(windows))]
    {
        child.starts_with(parent)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Database;
    use uuid::Uuid;

    fn temp_dir(label: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("torder-storage-{label}-{}", Uuid::new_v4()));
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn seed_library(dir: &Path, marker_file: bool) -> Database {
        fs::create_dir_all(dir).unwrap();
        let database = Database::initialize(dir.join(DB_FILE_NAME)).unwrap();
        if marker_file {
            let blob = dir.join("attachments").join("blobs").join("ab");
            fs::create_dir_all(&blob).unwrap();
            fs::write(blob.join("marker.bin"), b"attachment-bytes").unwrap();
            fs::create_dir_all(dir.join("backups")).unwrap();
            fs::write(dir.join("backups").join("keep.txt"), b"backup").unwrap();
        }
        database
    }

    #[test]
    fn resolve_without_pointer_uses_default() {
        let default_dir = temp_dir("default");
        let resolved = resolve_data_dir(&default_dir).unwrap();
        assert!(paths_equal(&resolved, &default_dir));
        fs::remove_dir_all(&default_dir).unwrap();
    }

    #[test]
    fn resolve_pointer_to_existing_library() {
        let default_dir = temp_dir("default");
        let custom_dir = temp_dir("custom");
        seed_library(&custom_dir, false);
        write_pointer(&default_dir, &custom_dir).unwrap();

        let resolved = resolve_data_dir(&default_dir).unwrap();
        assert!(paths_equal(&resolved, &custom_dir));

        fs::remove_dir_all(&default_dir).unwrap();
        fs::remove_dir_all(&custom_dir).unwrap();
    }

    #[test]
    fn missing_custom_library_does_not_create_empty_db() {
        let default_dir = temp_dir("default");
        let custom_dir = temp_dir("missing");
        fs::remove_dir_all(&custom_dir).unwrap();
        write_pointer(&default_dir, &custom_dir).unwrap();

        let error = resolve_data_dir(&default_dir).unwrap_err();
        assert!(error.to_string().contains("unavailable"));
        assert!(!custom_dir.join(DB_FILE_NAME).exists());

        fs::remove_dir_all(&default_dir).unwrap();
    }

    #[test]
    fn migrate_copies_sqlite_and_attachments_then_writes_pointer() {
        let default_dir = temp_dir("default");
        let current = default_dir.clone();
        let database = seed_library(&current, true);
        drop(database);
        let target = temp_dir("target");

        let kind = migrate_data_dir(&current, &target, &default_dir).unwrap();
        assert_eq!(kind, MigrateKind::Copy);
        assert!(target.join(DB_FILE_NAME).is_file());
        assert_eq!(
            fs::read(
                target
                    .join("attachments")
                    .join("blobs")
                    .join("ab")
                    .join("marker.bin")
            )
            .unwrap(),
            b"attachment-bytes"
        );
        assert!(pointer_path(&default_dir).is_file());
        assert!(paths_equal(
            &resolve_data_dir(&default_dir).unwrap(),
            &target
        ));
        // 原目录保留
        assert!(current.join(DB_FILE_NAME).is_file());

        fs::remove_dir_all(&default_dir).unwrap();
        fs::remove_dir_all(&target).unwrap();
    }

    #[test]
    fn migrate_to_existing_library_switches_without_overwrite() {
        let default_dir = temp_dir("default");
        let current = default_dir.clone();
        seed_library(&current, true);
        let target = temp_dir("existing");
        seed_library(&target, false);
        fs::create_dir_all(target.join("attachments")).unwrap();
        fs::write(target.join("attachments/keep-me.txt"), b"existing").unwrap();

        let kind = migrate_data_dir(&current, &target, &default_dir).unwrap();
        assert_eq!(kind, MigrateKind::SwitchExisting);
        assert_eq!(
            fs::read(target.join("attachments").join("keep-me.txt")).unwrap(),
            b"existing"
        );
        assert!(
            !target
                .join("attachments")
                .join("blobs")
                .join("ab")
                .join("marker.bin")
                .exists()
        );
        assert!(paths_equal(
            &resolve_data_dir(&default_dir).unwrap(),
            &target
        ));

        fs::remove_dir_all(&default_dir).unwrap();
        fs::remove_dir_all(&target).unwrap();
    }

    #[test]
    fn migrate_rejects_same_path() {
        let current = temp_dir("same");
        seed_library(&current, false);
        let error = classify_migrate_target(&current, &current).unwrap_err();
        assert!(error.to_string().contains("already in use"));
        fs::remove_dir_all(&current).unwrap();
    }

    #[test]
    fn migrate_rejects_subdirectory_of_current() {
        let current = temp_dir("current");
        seed_library(&current, false);
        let nested = current.join("nested");
        let error = classify_migrate_target(&current, &nested).unwrap_err();
        assert!(error.to_string().contains("current data directory"));
        fs::remove_dir_all(&current).unwrap();
    }

    #[test]
    fn restore_default_copies_back_and_clears_pointer() {
        let default_dir = temp_dir("default");
        let current = default_dir.clone();
        seed_library(&current, true);
        let custom = temp_dir("custom");
        migrate_data_dir(&current, &custom, &default_dir).unwrap();

        restore_default_data_dir(&custom, &default_dir).unwrap();
        assert!(!pointer_path(&default_dir).is_file());
        assert!(default_dir.join(DB_FILE_NAME).is_file());
        assert_eq!(
            fs::read(
                default_dir
                    .join("attachments")
                    .join("blobs")
                    .join("ab")
                    .join("marker.bin")
            )
            .unwrap(),
            b"attachment-bytes"
        );
        assert!(paths_equal(
            &resolve_data_dir(&default_dir).unwrap(),
            &default_dir
        ));
        // 自定义目录仍保留
        assert!(custom.join(DB_FILE_NAME).is_file());

        fs::remove_dir_all(&default_dir).unwrap();
        fs::remove_dir_all(&custom).unwrap();
    }
}
