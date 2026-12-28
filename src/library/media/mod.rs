mod archive;
mod prepare;
mod thumbnail;

pub(super) use archive::image_list;
pub use prepare::{prepare_progress, spawn_periodic_preparation, start_preparation};
pub use thumbnail::{generate_thumbnail, get_thumbnail, shrink, PREVIEW_WIDTH};

use std::path::Path;

use crate::error::{Error, Result};
use crate::library::Entry;

/// Largest page that is read, unpacked. Real pages of 127 megapixels stay below
/// 60 MB, but a small archive can hold a page that fills the memory.
const MAX_PAGE_BYTES: u64 = 128 * 1024 * 1024;

fn page_too_large(name: &str) -> Error {
    Error::Internal(format!(
        "{name} is larger than {} MB unpacked",
        MAX_PAGE_BYTES >> 20
    ))
}

/// Get page image data from this archive or directory entry.
pub async fn get_page(entry: &Entry, page: usize) -> Result<Vec<u8>> {
    if page >= entry.pages {
        return Err(crate::error::Error::NotFound(format!(
            "Page {} out of range (0-{})",
            page,
            entry.pages.saturating_sub(1)
        )));
    }

    let image_name = &entry.image_files[page];
    if entry.path.is_dir() {
        use tokio::io::AsyncReadExt;

        let mut data = Vec::new();
        tokio::fs::File::open(entry.path.join(image_name))
            .await?
            .take(MAX_PAGE_BYTES + 1)
            .read_to_end(&mut data)
            .await?;
        if data.len() as u64 > MAX_PAGE_BYTES {
            return Err(page_too_large(image_name));
        }
        Ok(data)
    } else {
        archive::extract_image_from_archive(&entry.path, image_name).await
    }
}

/// Dimensions of the pages that can be measured without reading them fully,
/// in page order.
async fn quick_page_dimensions(entry: &Entry) -> Result<Vec<Option<(u32, u32)>>> {
    if entry.path.is_dir() {
        return Ok(vec![None; entry.image_files.len()]);
    }
    archive::zip_page_dimensions(&entry.path, &entry.image_files).await
}

/// Width and height of every page, or `None` for pages that cannot be measured.
pub async fn measure_pages(entry: &Entry) -> Vec<Option<(u32, u32)>> {
    // Reading every page in full is slow, so measure what we can from the image
    // headers. Failures are logged by the full read below.
    let quick = quick_page_dimensions(entry).await.unwrap_or_default();
    let mut dimensions = Vec::with_capacity(entry.pages);
    for page in 0..entry.pages {
        if let Some(size) = quick.get(page).copied().flatten() {
            dimensions.push(Some(size));
            continue;
        }
        dimensions.push(match get_page(entry, page).await {
            Ok(data) => {
                let size = image_dimensions(&data);
                if size.is_none() {
                    tracing::warn!("Unknown dimensions of page {} of {}", page, entry.id);
                }
                size
            }
            Err(error) => {
                tracing::error!("Failed to read page {} of {}: {}", page, entry.id, error);
                None
            }
        });
    }
    dimensions
}

/// Get image dimensions from the start of the image data, without decoding it.
fn image_dimensions(data: &[u8]) -> Option<(u32, u32)> {
    image::ImageReader::new(std::io::Cursor::new(data))
        .with_guessed_format()
        .ok()?
        .into_dimensions()
        .ok()
}

/// Archive formats supported by the archive decoder.
const EXTRACTABLE_ARCHIVE_EXTENSIONS: &[&str] = &["zip", "cbz", "rar", "cbr", "7z", "cb7"];

/// All recognized archives, including formats used only in filesystem signatures.
const ALL_ARCHIVE_EXTENSIONS: &[&str] = &["zip", "cbz", "rar", "cbr", "7z", "cb7", "tar", "cbt"];

/// Image formats available as reader pages.
const IMAGE_EXTENSIONS: &[&str] = &[
    "jpg", "jpeg", "png", "gif", "webp", "bmp", "apng", "avif", "jxl", "svg",
];

/// Check whether an archive can be decoded.
pub(super) fn is_archive(path: &Path) -> bool {
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        let ext_lower = ext.to_lowercase();
        EXTRACTABLE_ARCHIVE_EXTENSIONS.contains(&ext_lower.as_str())
    } else {
        false
    }
}

/// Check if filename has an image extension
/// Takes &str because it's used for filenames from inside ZIP archives
pub(super) fn is_image_file(filename: &str) -> bool {
    if let Some(ext) = filename.rsplit('.').next() {
        let ext_lower = ext.to_lowercase();
        IMAGE_EXTENSIONS.contains(&ext_lower.as_str())
    } else {
        false
    }
}

/// Check if file is a supported archive or image file
/// Used for directory signature calculation - recognizes all media types
pub(super) fn is_supported_file(path: &Path) -> bool {
    if let Some(ext) = path.extension().and_then(|s| s.to_str()) {
        let ext_lower = ext.to_lowercase();
        ALL_ARCHIVE_EXTENSIONS.contains(&ext_lower.as_str())
            || IMAGE_EXTENSIONS.contains(&ext_lower.as_str())
    } else {
        false
    }
}
