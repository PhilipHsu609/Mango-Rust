use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use super::{generate_thumbnail, measure_pages};
use crate::error::Result;
use crate::library::SharedLibrary;
use crate::Storage;

/// Pause after each entry that needed work, so the job never keeps the disk busy.
const PAUSE: Duration = Duration::from_secs(1);

static RUNNING: AtomicBool = AtomicBool::new(false);
static DONE: AtomicUsize = AtomicUsize::new(0);
static TOTAL: AtomicUsize = AtomicUsize::new(0);

/// Share of entries handled by the running job; `None` when none is running.
pub fn prepare_progress() -> Option<f64> {
    if !RUNNING.load(Ordering::Acquire) {
        return None;
    }
    let total = TOTAL.load(Ordering::Relaxed);
    if total == 0 {
        return Some(0.0);
    }
    Some((DONE.load(Ordering::Relaxed) as f64 / total as f64).min(1.0))
}

/// Marks the job as running until dropped, including when it panics.
struct Job;

impl Job {
    fn begin() -> Option<Self> {
        RUNNING
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .ok()?;
        Some(Self)
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        TOTAL.store(0, Ordering::Relaxed);
        DONE.store(0, Ordering::Relaxed);
        RUNNING.store(false, Ordering::Release);
    }
}

/// Store the thumbnail and page dimensions of every entry that lacks them, and
/// replace small thumbnails.
/// Does nothing while another run is active.
async fn prepare_entries(library: &SharedLibrary, storage: &Storage) -> Result<()> {
    match Job::begin() {
        Some(job) => run(job, library, storage).await,
        None => Ok(()),
    }
}

/// Like [`prepare_entries`], but in the background. The job counts as running
/// from the moment this returns.
pub fn start_preparation(library: SharedLibrary, storage: Storage) {
    let Some(job) = Job::begin() else {
        return;
    };
    tokio::spawn(async move {
        if let Err(error) = run(job, &library, &storage).await {
            tracing::error!("Preparing covers and page sizes failed: {}", error);
        }
    });
}

async fn run(_job: Job, library: &SharedLibrary, storage: &Storage) -> Result<()> {
    let start = std::time::Instant::now();
    let thumbnails = storage.thumbnail_ids().await?;
    let dimensions = storage.dimension_counts().await?;
    let mut pending = Vec::new();
    for title in library.load().all_titles() {
        for entry in &title.entries {
            let no_thumbnail = !thumbnails.contains(&entry.id);
            let no_dimensions = dimensions.get(&entry.id) != Some(&entry.pages);
            if entry.err_msg.is_none() && (no_thumbnail || no_dimensions) {
                pending.push((
                    title.id.clone(),
                    entry.id.clone(),
                    no_thumbnail,
                    no_dimensions,
                ));
            }
        }
    }
    if pending.is_empty() {
        return Ok(());
    }
    tracing::info!(
        "Preparing covers and page sizes of {} entries",
        pending.len()
    );
    TOTAL.store(pending.len(), Ordering::Relaxed);

    for (title_id, entry_id, no_thumbnail, no_dimensions) in &pending {
        // The entry may have been deleted since the job started.
        let entry = library.load().get_entry(title_id, entry_id).cloned();
        if let Some(entry) = entry {
            if *no_thumbnail {
                if let Err(error) = generate_thumbnail(&entry, storage.pool()).await {
                    tracing::warn!("Failed to generate thumbnail for {}: {}", entry_id, error);
                }
            }
            if *no_dimensions {
                let measured: Option<Vec<_>> = measure_pages(&entry).await.into_iter().collect();
                if let Some(dimensions) = measured {
                    if let Err(error) = storage.save_dimensions(entry_id, &dimensions).await {
                        tracing::warn!("Failed to save dimensions of {}: {}", entry_id, error);
                    }
                }
            }
            tokio::time::sleep(PAUSE).await;
        }
        DONE.fetch_add(1, Ordering::Relaxed);
    }
    tracing::info!(
        "Covers and page sizes prepared in {:.0}s",
        start.elapsed().as_secs_f64()
    );
    Ok(())
}

/// Run the job shortly after startup and then at a fixed interval, like Mango.
pub fn spawn_periodic_preparation(library: SharedLibrary, storage: Storage, interval_hours: u32) {
    tokio::spawn(async move {
        // Wait for the first scan to complete, in most cases.
        tokio::time::sleep(Duration::from_secs(60)).await;
        loop {
            if let Err(error) = prepare_entries(&library, &storage).await {
                tracing::error!("Preparing covers and page sizes failed: {}", error);
            }
            tokio::time::sleep(Duration::from_secs(u64::from(interval_hours) * 3600)).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Write};
    use std::sync::Arc;

    use arc_swap::ArcSwap;

    use super::*;
    use crate::library::media::get_thumbnail;
    use crate::library::{test_support, Library};

    fn image(width: u32, height: u32) -> Vec<u8> {
        let mut data = Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(width, height)
            .write_to(&mut data, image::ImageFormat::Png)
            .unwrap();
        data.into_inner()
    }

    #[tokio::test]
    async fn fills_in_missing_covers_and_dimensions_once() {
        let (temp, config, storage) = test_support::scan_config(false).await;
        let title = config.library_path.join("Title");
        std::fs::create_dir_all(title.join("Folder")).unwrap();
        std::fs::write(title.join("Folder/1.png"), image(600, 900)).unwrap();
        std::fs::write(title.join("Folder/2.png"), image(500, 200)).unwrap();
        std::fs::File::create(title.join("Broken.zip"))
            .unwrap()
            .write_all(b"not an archive")
            .unwrap();
        let mut library = Library::new(config.library_path.clone(), storage.clone(), &config);
        crate::library::scan::scan(&mut library, None, None)
            .await
            .unwrap();
        let shared = Arc::new(ArcSwap::from_pointee(library));

        prepare_entries(&shared, &storage).await.unwrap();

        let library = shared.load();
        let titles = library.all_titles();
        let entry = titles[0]
            .entries
            .iter()
            .find(|entry| entry.err_msg.is_none())
            .unwrap();
        assert_eq!(
            storage.thumbnail_ids().await.unwrap(),
            [entry.id.clone()].into()
        );
        let sizes: Vec<_> = storage
            .get_dimensions(&entry.id)
            .await
            .unwrap()
            .unwrap()
            .iter()
            .map(|page| (page.width, page.height))
            .collect();
        assert_eq!(sizes, [(600, 900), (500, 200)]);
        assert_eq!(prepare_progress(), None);

        // Nothing left to do, so a second run does not pause for any entry.
        let start = std::time::Instant::now();
        prepare_entries(&shared, &storage).await.unwrap();
        assert!(start.elapsed() < PAUSE);

        // A cover from before covers became larger is used until it is replaced.
        for statement in [
            "UPDATE thumbnails SET data = x'00'",
            "INSERT INTO small_covers SELECT id FROM thumbnails",
        ] {
            sqlx::query(statement)
                .execute(storage.pool())
                .await
                .unwrap();
        }
        let cover = || get_thumbnail(&entry.id, storage.pool());
        let (data, _, small) = cover().await.unwrap().unwrap();
        assert_eq!((data, small), (vec![0], true));
        prepare_entries(&shared, &storage).await.unwrap();
        let (data, _, small) = cover().await.unwrap().unwrap();
        assert_eq!(
            (crate::library::media::image_dimensions(&data), small),
            (Some((400, 600)), false)
        );

        // Running at once, before the background task was scheduled.
        start_preparation(shared, storage);
        assert_eq!(prepare_progress(), Some(0.0));
        drop(temp);
    }
}
