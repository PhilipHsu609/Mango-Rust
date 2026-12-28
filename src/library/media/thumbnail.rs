use crate::error::{Error, Result};
use crate::library::Entry;
use tokio::sync::Semaphore;

use super::{get_page, image_dimensions};

/// Width of covers: sharp on phones and large windows.
const COVER_WIDTH: u32 = 400;
/// Width of the pages in the page strip of the reader
pub const PREVIEW_WIDTH: u32 = 200;

/// Generate thumbnail from first page
/// Returns (thumbnail_data, mime_type, size)
pub async fn generate_thumbnail(
    entry: &Entry,
    db: &sqlx::SqlitePool,
) -> Result<Option<(Vec<u8>, String, usize)>> {
    if entry.err_msg.is_some() {
        return Ok(None);
    }

    // Get first page
    let page_data = match get_page(entry, 0).await {
        Ok(data) => data,
        Err(e) => {
            tracing::warn!(
                "Failed to get first page for thumbnail of {}: {}",
                entry.title,
                e
            );
            return Ok(None);
        }
    };

    let buffer = match shrink(page_data, COVER_WIDTH).await {
        Ok(buffer) => buffer,
        Err(e) => {
            tracing::warn!("Failed to make thumbnail of {}: {}", entry.title, e);
            return Ok(None);
        }
    };

    let size = buffer.len() as i64;
    let mime = "image/jpeg".to_string();

    // Get filename from first image
    let filename = entry
        .image_files
        .first()
        .map(|s| s.as_str())
        .unwrap_or("thumbnail.jpg")
        .to_string();

    // Save to database
    let mut transaction = db.begin().await?;
    sqlx::query(
        "INSERT OR REPLACE INTO thumbnails (id, data, filename, mime, size) VALUES (?, ?, ?, ?, ?)",
    )
    .bind(&entry.id)
    .bind(&buffer)
    .bind(filename)
    .bind(&mime)
    .bind(size)
    .execute(&mut *transaction)
    .await?;
    sqlx::query("DELETE FROM small_covers WHERE id = ?")
        .bind(&entry.id)
        .execute(&mut *transaction)
        .await?;
    transaction.commit().await?;

    Ok(Some((buffer, mime, size as usize)))
}

/// Memory for images decoded at the same time, in MiB. Pages can have over 100
/// megapixels, at 4 bytes each, and the page strip asks for several at once.
const DECODING_BUDGET: u32 = 512;
/// Decoding cost of a page with 16 megapixels
const HUGE_PAGE: u32 = 64;
static DECODING: Semaphore = Semaphore::const_new(DECODING_BUDGET as usize);

/// Budget that decoding an image takes, or `None` if it can never fit.
fn decoding_cost((width, height): (u32, u32)) -> Option<u32> {
    let bytes = (u64::from(width) * u64::from(height)).saturating_mul(4);
    u32::try_from(bytes.div_ceil(1024 * 1024))
        .ok()
        .filter(|cost| *cost <= DECODING_BUDGET)
}

/// Scale a page down to a JPEG of this width, or 1.5 times as high if it is landscape.
pub async fn shrink(page: Vec<u8>, width: u32) -> Result<Vec<u8>> {
    let size = image_dimensions(&page)
        .ok_or_else(|| Error::Internal("Failed to scale image: unknown size".to_string()))?;
    let cost = decoding_cost(size).ok_or_else(|| {
        Error::Internal(format!(
            "Failed to scale image: {} x {} pixels are too many",
            size.0, size.1
        ))
    })?;
    let budget = DECODING
        .acquire_many(cost)
        .await
        .map_err(|e| Error::Internal(e.to_string()))?;

    let scale = move || -> image::ImageResult<Vec<u8>> {
        // Held until the work ends, even if the client has left by then.
        let _budget = budget;
        let mut img = image::load_from_memory(&page)?;
        let (width, height) = if img.height() > img.width() {
            (width, u32::MAX)
        } else {
            (u32::MAX, width * 3 / 2)
        };
        let mut buffer = std::io::Cursor::new(Vec::new());
        // The precise filter takes seconds on huge pages, so a fast one goes first
        // and leaves it enough detail.
        if cost > HUGE_PAGE {
            img = img.thumbnail(width.saturating_mul(4), height.saturating_mul(4));
        }
        if img.width() > width || img.height() > height {
            img = img.resize(width, height, image::imageops::FilterType::Lanczos3);
        }
        img.write_to(&mut buffer, image::ImageFormat::Jpeg)?;
        Ok(buffer.into_inner())
    };
    // Decoding and resizing takes long enough to hold up other requests.
    tokio::task::spawn_blocking(scale)
        .await
        .map_err(|e| Error::Internal(format!("Task join error: {e}")))?
        .map_err(|e| Error::Internal(format!("Failed to scale image: {e}")))
}

/// A thumbnail from the database: the image, its type, and whether it is a small
/// one that will be replaced.
pub async fn get_thumbnail(
    entry_id: &str,
    db: &sqlx::SqlitePool,
) -> Result<Option<(Vec<u8>, String, bool)>> {
    Ok(sqlx::query_as(
        "SELECT data, mime, id IN (SELECT id FROM small_covers) FROM thumbnails WHERE id = ?",
    )
    .bind(entry_id)
    .fetch_optional(db)
    .await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_real_pages_fit_the_decoding_budget_and_image_bombs_do_not() {
        assert_eq!(decoding_cost((1700, 2460)), Some(16));
        // The largest page of a real library
        assert!(decoding_cost((8444, 15000)).is_some());
        assert_eq!(decoding_cost((30000, 30000)), None);
        assert_eq!(decoding_cost((u32::MAX, u32::MAX)), None);
    }
}
