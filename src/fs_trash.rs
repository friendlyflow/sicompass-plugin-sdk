//! Shared OS-trash snapshot/restore helpers, for the app's own providers.
//!
//! The snapshot itself is [`crate::fs_snapshot`], which a plugin uses too.
//! What is here is the half only the app process can do: pulling an item back
//! out of the OS trash with the `trash` crate, for a delete too large to
//! snapshot, and listing what is in it ([`list_trash`]). Moving and deleting what
//! is listed is a [`crate::file_job`]'s.

use crate::file_job::TrashItem;
use crate::timeline::FsSideEffect;
use std::path::Path;
#[cfg(any(target_os = "windows", all(unix, not(target_os = "macos"))))]
use std::path::PathBuf;

pub use crate::fs_snapshot::{
    TRASH_SNAPSHOT_LIMIT_BYTES, restore_trashed_tree, snapshot_dir_capped, snapshot_for_delete,
};

pub use crate::plugin_abi::NO_TRASH_ACCESS;

/// Best-effort restore of `original` from the OS trash. Used by undo of an
/// oversized (`RenameOnly`) delete, which has no in-app content snapshot to
/// write back. Picks the most recently trashed item whose original location
/// matches `original`. `Err` carries a human-readable reason for the caller
/// to surface alongside the manual-restore hint.
#[cfg(any(
    target_os = "windows",
    all(
        unix,
        not(target_os = "macos"),
        not(target_os = "ios"),
        not(target_os = "android")
    )
))]
pub fn restore_from_os_trash(original: &Path) -> Result<(), String> {
    if original.exists() {
        return Err("the original path is already occupied".to_owned());
    }
    let items = trash::os_limited::list().map_err(|e| e.to_string())?;
    // A path may have been deleted more than once; restore the newest.
    let item = items
        .into_iter()
        .filter(|it| it.original_path() == original)
        .max_by_key(|it| it.time_deleted)
        .ok_or_else(|| "no matching item found in the OS trash".to_owned())?;
    trash::os_limited::restore_all([item]).map_err(|e| e.to_string())
}

/// macOS says nothing of where an item was, so only what [`trash_and_record`]
/// deleted can come back.
#[cfg(target_os = "macos")]
pub fn restore_from_os_trash(original: &Path) -> Result<(), String> {
    if std::fs::symlink_metadata(original).is_ok() {
        return Err("the original path is already occupied".to_owned());
    }
    let path = original.to_string_lossy();
    let item = list_trash()?
        .into_iter()
        .filter(|it| it.original.as_deref() == Some(&*path))
        .max_by_key(|it| it.deleted)
        .ok_or_else(|| "no matching item found in the OS trash".to_owned())?;
    crate::file_job::rename_new(Path::new(&item.file), original).map_err(|e| e.to_string())?;
    forget_trashed(&item.id)
}

/// Elsewhere there is no trash to restore from.
#[cfg(not(any(
    target_os = "windows",
    target_os = "macos",
    all(unix, not(target_os = "ios"), not(target_os = "android"))
)))]
pub fn restore_from_os_trash(_original: &Path) -> Result<(), String> {
    Err("automatic OS-trash restore is unsupported on this platform".to_owned())
}

// ---------------------------------------------------------------------------
// Looking in the trash
// ---------------------------------------------------------------------------

/// Everything in the user's trash, on every disk. An item whose name is not text is
/// left out, and so is one whose file has gone.
#[cfg(any(
    target_os = "windows",
    all(
        unix,
        not(target_os = "macos"),
        not(target_os = "ios"),
        not(target_os = "android")
    )
))]
pub fn list_trash() -> Result<Vec<TrashItem>, String> {
    let items = trash::os_limited::list().map_err(|e| e.to_string())?;
    Ok(items
        .into_iter()
        .filter_map(|it| {
            let id = it.id.to_str()?.to_owned();
            described(
                &file_of(&id)?,
                id,
                it.name.to_str()?.to_owned(),
                Some(it.original_path().to_str()?.to_owned()),
                (it.time_deleted >= 0).then_some(it.time_deleted),
            )
        })
        .collect())
}

/// Where the item whose note is at `id` (`info/<name>.trashinfo`) is itself.
#[cfg(all(
    unix,
    not(target_os = "macos"),
    not(target_os = "ios"),
    not(target_os = "android")
))]
fn file_of(id: &str) -> Option<PathBuf> {
    let info = Path::new(id);
    if info.extension()? != "trashinfo" {
        return None;
    }
    let trash = info
        .parent()
        .filter(|dir| dir.ends_with("info"))?
        .parent()?;
    Some(trash.join("files").join(info.file_stem()?))
}

/// On Windows the shell's name for an item is its path in `$Recycle.Bin`.
#[cfg(target_os = "windows")]
fn file_of(id: &str) -> Option<PathBuf> {
    let file = Path::new(id);
    let in_bin = file.components().any(|c| {
        c.as_os_str()
            .to_string_lossy()
            .eq_ignore_ascii_case("$recycle.bin")
    });
    let kept = file.file_name()?.to_str()?.starts_with("$R");
    (in_bin && kept).then(|| file.to_path_buf())
}

/// An item with what its file says of itself. `None` when there is no such file.
fn described(
    file: &Path,
    id: String,
    name: String,
    original: Option<String>,
    deleted: Option<i64>,
) -> Option<TrashItem> {
    let meta = std::fs::symlink_metadata(file).ok()?;
    Some(TrashItem {
        id,
        name,
        original,
        deleted,
        file: file.to_str()?.to_owned(),
        is_dir: meta.is_dir(),
        size: (!meta.is_dir()).then_some(meta.len()),
    })
}

/// Take away what the system noted about item `id`, whose file has left the trash. As
/// long as the file is there it is refused: nothing could find it any more.
#[cfg(any(
    target_os = "windows",
    all(
        unix,
        not(target_os = "macos"),
        not(target_os = "ios"),
        not(target_os = "android")
    )
))]
pub fn forget_trashed(id: &str) -> Result<(), String> {
    let file = file_of(id).ok_or("that is not in the trash")?;
    if std::fs::symlink_metadata(&file).is_ok() {
        return Err("it is still in the trash".to_owned());
    }
    #[cfg(not(target_os = "windows"))]
    let note = PathBuf::from(id);
    // `$Rabc.txt` is the file, `$Iabc.txt` the note about it.
    #[cfg(target_os = "windows")]
    let note = {
        let name = file
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        file.with_file_name(name.replacen("$R", "$I", 1))
    };
    match std::fs::remove_file(note) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

#[cfg(target_os = "macos")]
pub use mac::{forget_trashed, list_trash, trash_and_record};

/// The trash of macOS is a folder on every disk, and the system tells no program where
/// an item in it was. So sicompass keeps a record of what it deletes itself.
///
/// The record's own reading and writing is not macOS's, and is tested everywhere.
#[cfg(any(target_os = "macos", test))]
mod origins {
    use serde::{Deserialize, Serialize};
    use std::collections::BTreeMap;
    use std::path::Path;

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Origin {
        pub original: String,
        pub deleted: i64,
    }

    /// By the path in the trash.
    pub type Origins = BTreeMap<String, Origin>;

    pub fn read(record: &Path) -> Origins {
        std::fs::read(record)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    /// Change the record, and leave out what has left the trash another way.
    pub fn change(record: &Path, change: impl FnOnce(&mut Origins)) -> Result<(), String> {
        static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|p| p.into_inner());
        let mut origins = read(record);
        change(&mut origins);
        // A disk that is not there now can come back with its trash.
        origins.retain(|file, _| {
            let file = Path::new(file);
            std::fs::symlink_metadata(file).is_ok() || !file.parent().is_some_and(Path::exists)
        });
        if let Some(dir) = record.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let bytes = serde_json::to_vec(&origins).map_err(|e| e.to_string())?;
        let part = record.with_extension(format!("{}.part", std::process::id()));
        std::fs::write(&part, bytes)
            .and_then(|()| std::fs::rename(&part, record))
            .map_err(|e| e.to_string())
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use super::origins::{self, Origin};
    use super::{TrashItem, described};
    use objc2_foundation::{NSFileManager, NSString, NSURL};
    use std::os::unix::fs::MetadataExt;
    use std::path::{Path, PathBuf};

    fn record() -> Option<PathBuf> {
        crate::platform::app_state_dir().map(|dir| dir.join("trash-origins.json"))
    }

    /// Move `path` to the trash, and note where it was for [`list_trash`].
    pub fn trash_and_record(path: &Path) -> Result<(), String> {
        let text = path.to_str().ok_or("the name is not text")?;
        let is_dir = std::fs::symlink_metadata(path)
            .map_err(|e| e.to_string())?
            .is_dir();
        let url = NSURL::fileURLWithPath_isDirectory(&NSString::from_str(text), is_dir);
        let mut now = None;
        NSFileManager::defaultManager()
            .trashItemAtURL_resultingItemURL_error(&url, Some(&mut now))
            .map_err(|e| e.localizedDescription().to_string())?;
        let file = now.and_then(|url| url.path()).map(|p| p.to_string());
        let deleted = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        if let (Some(record), Some(file)) = (record(), file) {
            // It is in the trash all the same, only not to be reverted.
            let _ = origins::change(&record, |all| {
                all.insert(
                    file,
                    Origin {
                        original: text.to_owned(),
                        deleted,
                    },
                );
            });
        }
        Ok(())
    }

    /// `~/.Trash`, and the user's folder in the trash of every other disk.
    fn folders() -> Vec<PathBuf> {
        let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
            return Vec::new();
        };
        let mut all = vec![home.join(".Trash")];
        if let Ok(user) = std::fs::metadata(&home).map(|m| m.uid().to_string()) {
            for disk in std::fs::read_dir("/Volumes")
                .into_iter()
                .flatten()
                .flatten()
            {
                // The start disk is in there as a link.
                if disk.file_type().is_ok_and(|t| t.is_dir()) {
                    all.push(disk.path().join(".Trashes").join(&user));
                }
            }
        }
        all
    }

    /// See the other systems' `list_trash`. The system asks for a right first, Full Disk
    /// Access: without it the error is [`super::NO_TRASH_ACCESS`].
    pub fn list_trash() -> Result<Vec<TrashItem>, String> {
        let known = record().map(|r| origins::read(&r)).unwrap_or_default();
        let mut items = Vec::new();
        for (n, folder) in folders().into_iter().enumerate() {
            let entries = match std::fs::read_dir(&folder) {
                Ok(entries) => entries,
                Err(e) if n == 0 && e.kind() == std::io::ErrorKind::PermissionDenied => {
                    return Err(super::NO_TRASH_ACCESS.to_owned());
                }
                Err(_) => continue,
            };
            for entry in entries.flatten() {
                let Ok(name) = entry.file_name().into_string() else {
                    continue;
                };
                if name == ".DS_Store" {
                    continue;
                }
                let file = entry.path();
                let Some(id) = file.to_str().map(str::to_owned) else {
                    continue;
                };
                let origin = known.get(&id);
                // macOS renames an item when the trash has one of that name.
                let shown = origin
                    .and_then(|o| Path::new(&o.original).file_name()?.to_str())
                    .map_or(name, str::to_owned);
                items.extend(described(
                    &file,
                    id,
                    shown,
                    origin.map(|o| o.original.clone()),
                    origin.map(|o| o.deleted),
                ));
            }
        }
        Ok(items)
    }

    pub fn forget_trashed(id: &str) -> Result<(), String> {
        match record() {
            Some(record) => origins::change(&record, |all| {
                all.remove(id);
            }),
            None => Ok(()),
        }
    }
}

/// Reverse a delete by replaying its [`FsSideEffect`] snapshot. Writes a
/// human-readable reason into `error` if the restore fails.
pub fn restore_side_effect(side_effect: &FsSideEffect, error: &mut String) {
    if let Err(e) = crate::fs_snapshot::restore(side_effect, restore_from_os_trash) {
        *error = e;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restore_side_effect_writes_file() {
        let tmp = tempfile::TempDir::new().unwrap();
        let file = tmp.path().join("a.txt");
        let se = FsSideEffect::TrashedFile {
            original_path: file.clone(),
            content_snapshot: b"restored".to_vec(),
        };
        let mut err = String::new();
        restore_side_effect(&se, &mut err);
        assert!(err.is_empty(), "unexpected error: {err}");
        assert_eq!(std::fs::read(&file).unwrap(), b"restored");
    }

    /// A trash of the test's own making. `.cargo/config.toml` points `XDG_DATA_HOME` at
    /// a folder in `target/`, and without that the test must not go on.
    #[cfg(target_os = "linux")]
    fn put_in_trash(name: &str, original: &str, date: &str) -> (PathBuf, PathBuf) {
        let data = std::env::var("XDG_DATA_HOME").unwrap_or_default();
        assert!(data.contains("test-xdg"), "not the real trash: {data}");
        let trash = Path::new(&data).join("Trash");
        for dir in ["files", "info"] {
            std::fs::create_dir_all(trash.join(dir)).unwrap();
        }
        let file = trash.join("files").join(name);
        let info = trash.join("info").join(format!("{name}.trashinfo"));
        std::fs::write(&file, "abc").unwrap();
        let note = format!("[Trash Info]\nPath={original}\n{date}");
        std::fs::write(&info, note).unwrap();
        (file, info)
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_trash_is_listed_and_forgets_only_what_has_left_it() {
        let date = "DeletionDate=2026-12-30T14:02:00\n";
        let (file, info) = put_in_trash("sdk-list.2", "/home/me/a%20b.txt", date);
        let (undated, note) = put_in_trash("sdk-list-undated", "/home/me/u", "");
        let id = info.to_str().unwrap();
        let find = |id: &str| list_trash().unwrap().into_iter().find(|i| i.id == id);

        let item = find(id).unwrap();
        assert_eq!(item.name, "a b.txt");
        assert_eq!(item.original.as_deref(), Some("/home/me/a b.txt"));
        assert_eq!(item.file, file.to_str().unwrap());
        assert_eq!((item.is_dir, item.size), (false, Some(3)));
        assert!(item.deleted.is_some());
        assert_eq!(find(note.to_str().unwrap()).unwrap().deleted, None);

        assert!(forget_trashed(id).is_err(), "its file is still there");
        assert!(info.exists());
        std::fs::remove_file(&file).unwrap();
        assert!(find(id).is_none(), "a note without a file is no item");
        forget_trashed(id).unwrap();
        assert!(!info.exists());

        // Only a note in a trash can be taken away.
        let tmp = tempfile::TempDir::new().unwrap();
        let mine = tmp.path().join("mine.txt");
        std::fs::write(&mine, "mine").unwrap();
        assert!(forget_trashed(mine.to_str().unwrap()).is_err());
        let fake = tmp.path().join("x.trashinfo");
        std::fs::write(&fake, "mine").unwrap();
        assert!(forget_trashed(fake.to_str().unwrap()).is_err());
        assert!(mine.exists() && fake.exists());
        for f in [undated, note] {
            std::fs::remove_file(f).unwrap();
        }
    }

    /// The record macOS needs: what left the trash another way is left out of it, and a
    /// disk that is away keeps what it has.
    #[test]
    fn the_record_of_origins_follows_the_trash() {
        let tmp = tempfile::TempDir::new().unwrap();
        let record = tmp.path().join("state").join("trash-origins.json");
        let origin = |n: &str| origins::Origin {
            original: format!("/home/{n}"),
            deleted: 1,
        };
        let there = tmp.path().join("a");
        std::fs::write(&there, "a").unwrap();
        let key = |p: &Path| p.to_str().unwrap().to_owned();
        assert!(origins::read(&record).is_empty());
        origins::change(&record, |all| {
            all.insert(key(&there), origin("a"));
            all.insert(key(&tmp.path().join("gone")), origin("gone"));
            all.insert("/Volumes/away/.Trashes/501/b".into(), origin("b"));
        })
        .unwrap();
        let read = origins::read(&record);
        assert_eq!(read.len(), 2);
        assert_eq!(read[&key(&there)], origin("a"));
        origins::change(&record, |all| {
            all.remove(&key(&there));
        })
        .unwrap();
        assert_eq!(origins::read(&record).len(), 1);
    }
}
