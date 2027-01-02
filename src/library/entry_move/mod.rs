//! Move archive entries into the folder of another title.
//!
//! Crystal Mango never moves library files; this is an intended divergence.

mod suggest;

pub use suggest::{suggest, Destination, Suggestions};

use std::collections::HashSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde::Serialize;

use crate::error::{Error, Result};
use crate::library::scan::{rescan_and_publish, SCAN_LOCK};
use crate::library::{Entry, Library, SharedLibrary, Title};
use crate::{Config, Storage};

#[derive(Debug, Clone)]
pub enum Target {
    /// The ID of an existing title.
    Title(String),
    /// The name of a folder in the library.
    NewFolder(String),
}

#[derive(Debug, Clone)]
pub struct MoveRequest {
    pub admin: String,
    pub title_id: String,
    /// All entries directly in the title if `None`.
    pub entry_ids: Option<Vec<String>>,
    pub target: Target,
}

/// An entry that stayed where it was.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct KeptEntry {
    pub name: String,
    pub reason: String,
}

#[derive(Debug)]
pub struct MoveOutcome {
    pub moved: usize,
    pub kept: Vec<KeptEntry>,
    /// The destination, unless the library could not be scanned again.
    pub title_id: Option<String>,
    /// Whether the old title is gone because nothing is left in it.
    pub removes_title: bool,
    /// What went wrong after files were moved.
    pub warnings: Vec<String>,
}

#[derive(Debug)]
pub enum MoveError {
    /// The title, an entry or the destination is not in the library.
    NotFound,
    /// The destination cannot be used, with the reason.
    Refused(&'static str),
    /// A scan held the library past the allowed wait; nothing was moved.
    ScanRunning,
    Failed(Error),
}

impl From<Error> for MoveError {
    fn from(error: Error) -> Self {
        Self::Failed(error)
    }
}

impl From<std::io::Error> for MoveError {
    fn from(error: std::io::Error) -> Self {
        Self::Failed(error.into())
    }
}

/// The entries of a title with these IDs, or all directly in it.
pub fn chosen<'a>(title: &'a Title, ids: Option<&[String]>) -> Option<Vec<&'a Entry>> {
    let entries: Vec<&Entry> = match ids {
        None => title.entries.iter().collect(),
        Some(ids) => {
            let ids: HashSet<&String> = ids.iter().collect();
            let found: Vec<_> = title
                .entries
                .iter()
                .filter(|entry| ids.contains(&entry.id))
                .collect();
            (found.len() == ids.len()).then_some(found)?
        }
    };
    (!entries.is_empty()).then_some(entries)
}

/// Move the files, rescan, then bring over what was saved meanwhile and tidy up.
/// Callers run this in a spawned task so a dropped request cannot stop it halfway.
/// Like a delete, it gives up after `scan_wait` if a scan is running.
pub async fn move_entries(
    shared: SharedLibrary,
    storage: Storage,
    config: Arc<Config>,
    request: MoveRequest,
    scan_wait: Duration,
) -> std::result::Result<MoveOutcome, MoveError> {
    let result = match tokio::time::timeout(scan_wait, SCAN_LOCK.lock()).await {
        Ok(guard) => move_locked(&shared, &storage, &config, &request, &guard).await,
        Err(_) => Err(MoveError::ScanRunning),
    };
    tracing::info!(?request, ?result, "Archive entry move");
    result
}

async fn move_locked(
    shared: &SharedLibrary,
    storage: &Storage,
    config: &Config,
    request: &MoveRequest,
    guard: &tokio::sync::MutexGuard<'_, ()>,
) -> std::result::Result<MoveOutcome, MoveError> {
    let library = shared.load_full();
    let source = library
        .get_title(&request.title_id)
        .ok_or(MoveError::NotFound)?;
    let entries = chosen(source, request.entry_ids.as_deref()).ok_or(MoveError::NotFound)?;
    let (folder, created) = target_folder(&library, &request.target).await?;
    if folder == source.path {
        return Err(MoveError::Refused("The entries are already in this folder"));
    }

    let mut kept = Vec::new();
    let mut keep = |entry: &Entry, reason: String| {
        kept.push(KeptEntry {
            name: entry.title.clone(),
            reason,
        });
    };
    let mut names = entry_names(&folder).await?;
    let mut moving = Vec::new();
    for entry in entries {
        if entry.is_directory {
            keep(entry, "Only archive files can be moved".to_string());
        } else if !names.insert(OsString::from(&entry.title)) {
            // Progress and covers are stored under the name without its extension.
            keep(
                entry,
                "There is already an entry with this name".to_string(),
            );
        } else {
            moving.push(entry);
        }
    }

    let metadata = library.metadata();
    let mut moved: Vec<&Entry> = Vec::new();
    if !moving.is_empty() {
        // Without a cache file, a crash after a rename makes the next boot scan.
        library.cache().file_manager().delete().await?;
        // Before the files, so that the scan finds their dates and a crash loses nothing.
        let info = metadata.refresh(&source.path).await?;
        metadata
            .update(&folder, |target| {
                for entry in &moving {
                    target.remove_entry(&entry.title);
                    target.copy_entry(&info, &entry.title);
                }
            })
            .await?;
        let mut failed = Vec::new();
        for entry in moving {
            match move_file(&library, storage, entry, &folder).await {
                Ok(()) => moved.push(entry),
                Err(error) => {
                    keep(entry, error.to_string());
                    failed.push(&entry.title);
                }
            }
        }
        if !failed.is_empty() && !moved.is_empty() {
            metadata
                .update(&folder, |target| {
                    failed.iter().for_each(|name| target.remove_entry(name))
                })
                .await?;
        }
    }
    if moved.is_empty() {
        if created {
            remove_folder(&folder).await?;
        }
        return Ok(MoveOutcome {
            moved: 0,
            kept,
            title_id: None,
            removes_title: false,
            warnings: Vec::new(),
        });
    }

    let mut warnings = Vec::new();
    let mut title_id = None;
    let mut removes_title = false;
    match rescan_and_publish(shared, storage, config, guard).await {
        Err(error) => warnings.push(format!(
            "The files were moved, but the library could not be scanned again: {error}"
        )),
        Ok(_) => {
            let library = shared.load_full();
            title_id = library
                .all_titles()
                .into_iter()
                .find(|title| title.path == folder)
                .map(|title| title.id.clone());
            removes_title = library.get_title(&source.id).is_none();
            let emptied = title_id.as_deref().filter(|_| removes_title);
            if let Err(error) = tidy_up(&library, storage, source, &moved, &folder, emptied).await {
                warnings.push(format!("The old folder could not be tidied up: {error}"));
            }
        }
    }
    Ok(MoveOutcome {
        moved: moved.len(),
        kept,
        title_id,
        removes_title,
        warnings,
    })
}

/// The folder to move to, and whether it was created for that.
async fn target_folder(
    library: &Library,
    target: &Target,
) -> std::result::Result<(PathBuf, bool), MoveError> {
    let name = match target {
        Target::Title(id) => {
            let title = library.get_title(id).ok_or(MoveError::NotFound)?;
            return Ok((title.path.clone(), false));
        }
        Target::NewFolder(name) => name.trim(),
    };
    // A leading dot would hide the folder from the library, or leave it with "..".
    if name.is_empty() || name.starts_with('.') || name.contains(['/', '\\', '\0']) {
        return Err(MoveError::Refused("This is not a valid folder name"));
    }
    let folder = library.path().join(name);
    match tokio::fs::create_dir(&folder).await {
        Ok(()) => Ok((folder, true)),
        // A folder without entries is not in the library, but can be used.
        Err(_) if folder.is_dir() => Ok((folder, false)),
        Err(error) => Err(error.into()),
    }
}

/// Names of everything in a folder, without extensions as in `Entry::title`.
async fn entry_names(folder: &Path) -> Result<HashSet<OsString>> {
    let mut names = HashSet::new();
    let mut files = tokio::fs::read_dir(folder).await?;
    while let Some(file) = files.next_entry().await? {
        names.extend(file.path().file_stem().map(OsString::from));
    }
    Ok(names)
}

async fn move_file(
    library: &Library,
    storage: &Storage,
    entry: &Entry,
    folder: &Path,
) -> Result<()> {
    let name = entry.path.file_name().unwrap_or_default();
    let target = folder.join(name);
    // A rename replaces files. Nothing else in Mango writes here while scans are held
    // off, and merged disks do not support renames that refuse to.
    if tokio::fs::symlink_metadata(&target).await.is_ok() {
        return Err(Error::Internal(
            "There is already a file with this name".to_string(),
        ));
    }
    tokio::fs::rename(&entry.path, &target).await?;
    // Otherwise the scan looks for the ID by the file's inode.
    let relative = target.strip_prefix(library.path()).unwrap_or(&target);
    if let Err(error) = storage
        .move_entry(&entry.id, &relative.to_string_lossy())
        .await
    {
        tracing::warn!(
            "Could not record the new path of {}: {error}",
            target.display()
        );
    }
    Ok(())
}

/// Bring over progress saved since the files moved, and remove what is left behind.
/// `emptied` is the destination's ID if the source title is gone.
async fn tidy_up(
    library: &Library,
    storage: &Storage,
    source: &Title,
    moved: &[&Entry],
    folder: &Path,
    emptied: Option<&str>,
) -> Result<()> {
    let metadata = library.metadata();
    let info = metadata.refresh(&source.path).await?;
    metadata
        .update(folder, |target| {
            moved
                .iter()
                .for_each(|entry| target.copy_entry(&info, &entry.title));
        })
        .await?;
    if let Some(title_id) = emptied {
        let tags = storage.get_title_tags(title_id).await?;
        for tag in storage.get_title_tags(&source.id).await? {
            if !tags.contains(&tag) {
                storage.add_tag(title_id, &tag).await?;
            }
        }
        storage.delete_missing_title(&source.id).await?;
        if remove_folder(&source.path).await? {
            return Ok(());
        }
    }
    metadata
        .update(&source.path, |info| {
            moved
                .iter()
                .for_each(|entry| info.remove_entry(&entry.title));
        })
        .await?;
    Ok(())
}

/// Remove a folder with nothing but `info.json` in it. Returns whether it was.
async fn remove_folder(folder: &Path) -> Result<bool> {
    let mut files = tokio::fs::read_dir(folder).await?;
    let mut info = None;
    while let Some(file) = files.next_entry().await? {
        if file.file_name() != "info.json" {
            return Ok(false);
        }
        info = Some(file.path());
    }
    if let Some(info) = info {
        tokio::fs::remove_file(info).await?;
    }
    tokio::fs::remove_dir(folder).await?;
    Ok(true)
}
