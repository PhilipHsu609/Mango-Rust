mod discovery;
mod filesystem;
mod ids;

pub(crate) use filesystem::date_added_timestamp;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

use tokio::sync::Mutex;

use crate::error::Result;
use crate::library::storage::{self, StorageIssue};
use crate::library::{Entry, Library, SharedLibrary, Title};
use crate::Storage;
use ids::IdRegistry;

/// Serialize scan-and-swap cycles so an older scan cannot replace a newer one.
pub(crate) static SCAN_LOCK: Mutex<()> = Mutex::const_new(());

static SCAN_ACTIVE: AtomicBool = AtomicBool::new(false);
static SCAN_ROOTS_DONE: AtomicUsize = AtomicUsize::new(0);
static SCAN_ROOTS_TOTAL: AtomicUsize = AtomicUsize::new(0);

/// Root-directory progress of the scan that currently holds `SCAN_LOCK`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScanProgress {
    pub scanning: bool,
    pub completed: usize,
    pub total: usize,
}

pub fn scan_progress() -> ScanProgress {
    ScanProgress {
        scanning: SCAN_ACTIVE.load(Ordering::Relaxed),
        completed: SCAN_ROOTS_DONE.load(Ordering::Relaxed),
        total: SCAN_ROOTS_TOTAL.load(Ordering::Relaxed),
    }
}

/// Marks a scan as running until dropped, including when its future is cancelled.
struct ActiveScan;

impl ActiveScan {
    fn begin() -> Self {
        SCAN_ROOTS_DONE.store(0, Ordering::Relaxed);
        SCAN_ROOTS_TOTAL.store(0, Ordering::Relaxed);
        SCAN_ACTIVE.store(true, Ordering::Relaxed);
        Self
    }
}

impl Drop for ActiveScan {
    fn drop(&mut self) {
        SCAN_ACTIVE.store(false, Ordering::Relaxed);
    }
}

/// Scan a replacement snapshot, optionally publishing completed roots incrementally.
/// Callers serialize scan-and-swap cycles with `SCAN_LOCK`. A failed scan restores
/// the original published snapshot; dropping the future cancels its scan workers.
pub async fn scan(
    library: &mut Library,
    previous: Option<Arc<Library>>,
    publisher: Option<SharedLibrary>,
) -> Result<()> {
    let _active = ActiveScan::begin();
    let original = publisher.as_ref().map(|publisher| publisher.load_full());
    if let Some(previous) = previous.as_ref().or(original.as_ref()) {
        library.storage_report = previous.storage_report();
    }
    match scan_inner(library, previous, publisher.as_ref()).await {
        Ok(()) => Ok(()),
        Err(error) => {
            if let Some(report) = library.storage_report() {
                let mut report = report.as_ref().clone();
                report.stale = true;
                // Repeated failures replace the previous notice instead of piling up.
                report
                    .issues
                    .retain(|issue| !issue.message.starts_with("Refresh failed"));
                report.issues.push(StorageIssue::new(
                    &library.path,
                    &library.path,
                    format!("Refresh failed; retaining the previous observation: {error}"),
                ));
                library.storage_report = Some(Arc::new(report));
            }
            if let (Some(publisher), Some(original)) = (publisher, original) {
                let mut restored = original.as_ref().clone();
                restored.storage_report = library.storage_report();
                publisher.store(Arc::new(restored));
            }
            Err(error)
        }
    }
}

/// Problems found while scanning one root directory, as (path, message).
type RootIssues = Vec<(PathBuf, String)>;

/// The title of one root directory, or `None` if it has none or failed to scan.
type ScannedRoot = (Option<Arc<Title>>, RootIssues);

async fn scan_inner(
    library: &mut Library,
    previous: Option<Arc<Library>>,
    publisher: Option<&SharedLibrary>,
) -> Result<()> {
    if let Some(previous) = &previous {
        library.metadata = Arc::clone(&previous.metadata);
    }
    let previous = previous.as_deref();

    let scan_start = std::time::Instant::now();
    tracing::info!("Starting library scan: {}", library.path.display());

    let root_paths = root_directories(&library.path).await?;
    tracing::info!("Found {} directories to scan", root_paths.len());
    SCAN_ROOTS_TOTAL.store(root_paths.len(), Ordering::Relaxed);

    let ids = Arc::new(IdRegistry::new(
        library.storage.clone(),
        library.path.clone(),
    ));
    let tasks = spawn_root_scans(&root_paths, previous, &ids);
    let (titles, scan_issues) =
        collect_roots(library, previous, publisher, &root_paths, tasks, &ids).await?;
    library.titles = Arc::new(titles);

    // Refresh metadata snapshots for all titles.
    load_metadata(library, previous).await;

    // Mark items in database as unavailable if not found during scan
    ids::mark_unavailable(library).await?;
    library.storage_report = Some(Arc::new(completed_report(library, scan_issues)));
    if let Some(publisher) = publisher {
        library.cache.lock().await.clear();
        publisher.store(Arc::new(library.clone()));
    }

    let title_count: usize = library
        .titles
        .values()
        .map(|title| 1 + title.deep_titles().len())
        .sum();
    let entry_count: usize = library
        .titles
        .values()
        .map(|title| title.deep_entries().len())
        .sum();
    tracing::info!(
        "Library scan complete: {} titles, {} entries ({:.2}s)",
        title_count,
        entry_count,
        scan_start.elapsed().as_secs_f64()
    );

    // Save before the caller releases `SCAN_LOCK`, so saves cannot land out of order.
    save_to_cache(library).await;

    Ok(())
}

async fn root_directories(library_path: &Path) -> Result<Vec<PathBuf>> {
    let mut paths = Vec::new();
    let mut dir_entries = tokio::fs::read_dir(library_path).await?;
    while let Some(entry) = dir_entries.next_entry().await? {
        let entry_path = entry.path();
        if entry_path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| !name.starts_with('.'))
            && entry_path.is_dir()
        {
            paths.push(entry_path);
        }
    }
    Ok(paths)
}

/// Scan the root directories in parallel with controlled concurrency.
fn spawn_root_scans(
    root_paths: &[PathBuf],
    previous: Option<&Library>,
    ids: &Arc<IdRegistry>,
) -> tokio::task::JoinSet<ScannedRoot> {
    const ROOT_WORKERS: usize = 20;

    let semaphore = Arc::new(tokio::sync::Semaphore::new(ROOT_WORKERS));
    let previous_titles: HashMap<&Path, &Arc<Title>> = previous
        .map(|library| {
            library
                .titles
                .values()
                .map(|title| (title.path.as_path(), title))
                .collect()
        })
        .unwrap_or_default();
    let mut tasks = tokio::task::JoinSet::new();
    for path in root_paths {
        let semaphore = Arc::clone(&semaphore);
        let ids = Arc::clone(ids);
        let old_title = previous_titles.get(path.as_path()).copied().cloned();
        let path = path.clone();
        tasks.spawn(async move {
            let _permit = semaphore.acquire().await.unwrap();
            let mut issues = Vec::new();
            let title = scan_root(&path, old_title, &ids, &mut issues)
                .await
                .unwrap_or_else(|message| {
                    tracing::warn!("{}: {}", path.display(), message);
                    issues.push((path, message));
                    None
                });
            (title, issues)
        });
    }
    tasks
}

/// Scan one root directory, reusing `old_title` if nothing in it changed.
/// The error is the message of the storage issue to report.
async fn scan_root(
    path: &Path,
    old_title: Option<Arc<Title>>,
    ids: &IdRegistry,
    issues: &mut RootIssues,
) -> std::result::Result<Option<Arc<Title>>, String> {
    let fingerprint_path = path.to_path_buf();
    let fingerprint = tokio::task::spawn_blocking(move || {
        filesystem::calculate_contents_signature(&fingerprint_path)
    })
    .await
    .map_err(|error| format!("Fingerprint task failed: {error}"))?
    .map_err(|error| format!("Unable to scan region: {error}"))?;
    if let Some(old_title) = old_title {
        if old_title.contents_signature == fingerprint
            && old_title
                .deep_entries()
                .iter()
                .all(|entry| entry.size_known)
            && ids.reuse(&old_title).await
        {
            return Ok(Some(old_title));
        }
    }

    let mut title = discovery::title_from_directory(path.to_path_buf(), issues)
        .await
        .map_err(|error| format!("Unable to scan region: {error}"))?;
    // Do not silently erase skipped-entry errors on an unchanged rescan.
    title.contents_signature = if issues.is_empty() {
        fingerprint
    } else {
        String::new()
    };
    if title.entries.is_empty() && title.nested_titles.is_empty() {
        return Ok(None);
    }
    ids.assign(&mut title)
        .await
        .map_err(|error| format!("Failed to assign IDs: {error}"))?;
    Ok(Some(Arc::new(title)))
}

/// Collect the root scans as they complete, so that progress reflects actual
/// work, and publish the completed roots in batches. All IDs are saved on return.
async fn collect_roots(
    library: &mut Library,
    previous: Option<&Library>,
    publisher: Option<&SharedLibrary>,
    root_paths: &[PathBuf],
    mut tasks: tokio::task::JoinSet<ScannedRoot>,
    ids: &IdRegistry,
) -> Result<(HashMap<String, Arc<Title>>, Vec<StorageIssue>)> {
    let scan_start = std::time::Instant::now();
    let root_count = root_paths.len();
    let publish_batch = root_count.div_ceil(20).max(1);
    let previous_entries: HashMap<&str, &Entry> = previous
        .map(|library| {
            library
                .titles
                .values()
                .flat_map(|title| title.deep_entries())
                .map(|entry| (entry.id.as_str(), entry))
                .collect()
        })
        .unwrap_or_default();

    let mut new_titles = HashMap::new();
    let mut scan_issues = Vec::new();
    let mut changed_entries = Vec::new();
    let mut partial_titles: Option<HashMap<String, Arc<Title>>> = None;
    let mut completed_roots = 0;
    let mut published_roots = 0;
    let mut progress_interval = tokio::time::interval(std::time::Duration::from_secs(10));
    progress_interval.tick().await;
    while completed_roots < root_count {
        let mut publish_tick = false;
        tokio::select! {
            joined = tasks.join_next() => {
                let Some(joined) = joined else {
                    break;
                };
                completed_roots += 1;
                SCAN_ROOTS_DONE.store(completed_roots, Ordering::Relaxed);
                match joined {
                    Ok((title, issues)) => {
                        scan_issues.extend(issues.into_iter().map(|(path, message)| {
                            StorageIssue::new(&library.path, &path, message)
                        }));
                        if let Some(title) = title {
                            changed_entries.extend(
                                title
                                    .deep_entries()
                                    .into_iter()
                                    .filter(|entry| {
                                        previous_entries
                                            .get(entry.id.as_str())
                                            .is_some_and(|old| contents_changed(old, entry))
                                    })
                                    .map(|entry| entry.id.clone()),
                            );
                            new_titles.insert(title.id.clone(), title);
                        }
                    }
                    Err(error) => {
                        tracing::warn!("Library scan task failed: {}", error);
                        scan_issues.push(StorageIssue::new(&library.path, &library.path, format!("Library scan task failed: {error}")));
                    }
                }
            }
            _ = progress_interval.tick() => {
                tracing::info!(
                    "Library scan progress: {}/{} root directories completed ({:.1}s)",
                    completed_roots,
                    root_count,
                    scan_start.elapsed().as_secs_f64()
                );
                publish_tick = true;
            }
        }
        if let Some(publisher) = publisher {
            if completed_roots > published_roots
                && (publish_tick || completed_roots - published_roots >= publish_batch)
            {
                let partial = partial_titles.get_or_insert_with(|| {
                    let root_paths: HashSet<&PathBuf> = root_paths.iter().collect();
                    let mut titles = previous
                        .map(|library| library.titles.as_ref().clone())
                        .unwrap_or_default();
                    titles.retain(|_, title| root_paths.contains(&title.path));
                    titles
                });
                partial.extend(
                    new_titles
                        .iter()
                        .map(|(id, title)| (id.clone(), Arc::clone(title))),
                );
                ids.save(&changed_entries).await?;
                changed_entries.clear();

                library.cache.lock().await.clear();
                library.titles = Arc::new(partial.clone());
                publisher.store(Arc::new(library.clone()));
                published_roots = completed_roots;
            }
        }
    }
    ids.save(&changed_entries).await?;
    Ok((new_titles, scan_issues))
}

/// Whether stored page sizes of the entry may no longer match its pages.
fn contents_changed(old: &Entry, new: &Entry) -> bool {
    old.signature != new.signature
        || old.mtime != new.mtime
        || old.size_bytes != new.size_bytes
        || old.image_files != new.image_files
}

fn completed_report(library: &Library, mut issues: Vec<StorageIssue>) -> storage::StorageReport {
    issues.sort_by(|left, right| {
        left.path
            .cmp(&right.path)
            .then(left.message.cmp(&right.message))
    });
    issues.dedup_by(|left, right| left.path == right.path && left.message == right.message);
    let measured_at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    storage::aggregate(
        &library.path,
        &library.titles,
        Some(measured_at),
        false,
        issues,
    )
}

/// Save the scanned library to the persistent cache file; failures only log.
async fn save_to_cache(library: &Library) {
    let file_manager = {
        let cache = library.cache.lock().await;
        if cache.stats().size_limit == 0 {
            return;
        }
        cache.file_manager()
    };
    let report = library.storage_report();
    let issues = report
        .as_ref()
        .map(|report| report.issues.as_slice())
        .unwrap_or_default();
    match file_manager
        .save_shared(&library.path, &library.titles, issues)
        .await
    {
        Ok(_) => tracing::info!("Library cache saved successfully"),
        Err(e) => tracing::warn!("Failed to save library cache: {}", e),
    }
}

/// Scan a replacement for the published library, publishing completed roots as
/// they finish, then publish the result. `_held` documents, by convention, that
/// the caller holds `SCAN_LOCK`; the lock is not reentrant.
pub async fn rescan_and_publish(
    shared: &SharedLibrary,
    storage: &Storage,
    config: &crate::Config,
    _held: &tokio::sync::MutexGuard<'_, ()>,
) -> Result<crate::library::LibraryStats> {
    let mut library = Library::new(config.library_path.clone(), storage.clone(), config);
    scan(
        &mut library,
        Some(shared.load_full()),
        Some(Arc::clone(shared)),
    )
    .await?;
    let stats = library.stats();
    shared.store(Arc::new(library));
    Ok(stats)
}

/// Refresh metadata while aligning changed title trees with Mango keys.
pub(super) async fn load_metadata(library: &Library, previous: Option<&Library>) {
    let start = std::time::Instant::now();
    let mut loaded = 0;
    let mut errors = 0;
    if let Err(error) = library.metadata.refresh(&library.path).await {
        tracing::warn!("Failed to refresh library metadata: {}", error);
        errors += 1;
    }

    for (title_id, title) in library.titles.iter() {
        let unchanged = previous
            .and_then(|library| library.titles.get(title_id))
            .is_some_and(|old| {
                old.path == title.path && old.contents_signature == title.contents_signature
            });
        if !unchanged {
            if let Err(error) = library.metadata.populate_date_added(title).await {
                tracing::warn!(
                    "Failed to align info.json for title {}: {}",
                    title_id,
                    error
                );
                errors += 1;
            }
        }
    }

    // Refresh every directory, including nested and unchanged titles, with
    // the existing worker concurrency. The store locks only individual paths.
    const METADATA_WORKERS: usize = 20;
    let mut workers: Vec<Vec<(String, PathBuf)>> =
        (0..METADATA_WORKERS).map(|_| Vec::new()).collect();
    for (index, title) in library.all_titles().into_iter().enumerate() {
        workers[index % METADATA_WORKERS].push((title.id.clone(), title.path.clone()));
    }
    let mut tasks = tokio::task::JoinSet::new();
    for titles in workers.into_iter().filter(|titles| !titles.is_empty()) {
        let metadata = Arc::clone(&library.metadata);
        tasks.spawn(async move {
            let mut loaded = 0;
            let mut errors = 0;
            for (title_id, path) in titles {
                match metadata.refresh(&path).await {
                    Ok(_) => loaded += 1,
                    Err(error) => {
                        tracing::warn!(
                            "Failed to refresh metadata for title {}: {}",
                            title_id,
                            error
                        );
                        errors += 1;
                    }
                }
            }
            (loaded, errors)
        });
    }
    while let Some(result) = tasks.join_next().await {
        match result {
            Ok((worker_loaded, worker_errors)) => {
                loaded += worker_loaded;
                errors += worker_errors;
            }
            Err(error) => {
                tracing::warn!("Metadata worker failed: {}", error);
                errors += 1;
            }
        }
    }
    tracing::info!(
        "Metadata refreshed: {} titles in {:.2}ms ({} errors)",
        loaded,
        start.elapsed().as_secs_f64() * 1000.0,
        errors
    );
}

/// Spawn a background task that periodically scans and publishes completed roots.
pub fn spawn_periodic_scanner(
    library: SharedLibrary,
    storage: Storage,
    config: Arc<crate::Config>,
    interval_minutes: u64,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut interval =
            tokio::time::interval(std::time::Duration::from_secs(interval_minutes * 60));

        loop {
            interval.tick().await;
            let scan_guard = SCAN_LOCK.lock().await;

            tracing::info!("Starting periodic library scan");
            let periodic_start = std::time::Instant::now();

            match rescan_and_publish(&library, &storage, &config, &scan_guard).await {
                Ok(stats) => {
                    let periodic_duration = periodic_start.elapsed();
                    tracing::info!(
                        "Periodic library scan completed ({:.2}s) - {} titles, {} entries",
                        periodic_duration.as_secs_f64(),
                        stats.titles,
                        stats.entries
                    );
                }
                Err(e) => {
                    tracing::error!("Periodic scan failed: {}", e);
                    // Keep the old library on failure
                }
            }
        }
    })
}

#[cfg(test)]
mod tests;
