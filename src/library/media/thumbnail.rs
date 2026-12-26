use crate::error::Result;
use crate::library::Entry;

use super::get_page;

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

    // Decoding and resizing takes long enough to hold up other requests.
    let buffer = match tokio::task::spawn_blocking(move || shrink(&page_data))
        .await
        .map_err(|e| crate::error::Error::Internal(format!("Thumbnail task failed: {e}")))?
    {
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
    sqlx::query!(
        "INSERT OR REPLACE INTO thumbnails (id, data, filename, mime, size) VALUES (?, ?, ?, ?, ?)",
        entry.id,
        buffer,
        filename,
        mime,
        size
    )
    .execute(db)
    .await?;

    Ok(Some((buffer, mime, size as usize)))
}

/// Scale a page down to a JPEG 200 pixels wide, or 300 high if it is landscape.
fn shrink(page: &[u8]) -> image::ImageResult<Vec<u8>> {
    let img = image::load_from_memory(page)?;
    let (width, height) = if img.height() > img.width() {
        (200, u32::MAX)
    } else {
        (u32::MAX, 300)
    };
    let mut buffer = std::io::Cursor::new(Vec::new());
    img.resize(width, height, image::imageops::FilterType::Lanczos3)
        .write_to(&mut buffer, image::ImageFormat::Jpeg)?;
    Ok(buffer.into_inner())
}

/// Get thumbnail from database
pub async fn get_thumbnail(
    entry_id: &str,
    db: &sqlx::SqlitePool,
) -> Result<Option<(Vec<u8>, String)>> {
    let result = sqlx::query!("SELECT data, mime FROM thumbnails WHERE id = ?", entry_id)
        .fetch_optional(db)
        .await?;

    Ok(result.map(|row| (row.data, row.mime)))
}
