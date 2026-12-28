use axum::{
    extract::{Multipart, Path, Query, State},
    http::{header, HeaderValue, StatusCode},
    response::IntoResponse,
    Json,
};
use serde::{Deserialize, Serialize};
use tower_http::services::ServeFile;

use super::{api_failure, success_response};
use crate::{auth::AdminOnly, error::Result, library::media, AppState};

fn page_index(page: i32) -> Option<usize> {
    usize::try_from(page.checked_sub(1)?).ok()
}

#[derive(Deserialize)]
pub struct PageQuery {
    /// Send a small JPEG instead of the original image.
    preview: Option<String>,
}

/// API route: GET /api/page/:tid/:eid/:page
/// Serves a specific page image from an entry
#[utoipa::path(get, path = "/api/page/{tid}/{eid}/{page}", tag = "reader", summary = "Get a page image", params(("tid" = String, Path, description = "Title ID"), ("eid" = String, Path, description = "Entry ID"), ("page" = i32, Path, description = "Page number"), ("preview" = Option<String>, Query, description = "Present to get a small JPEG instead of the original image")), responses((status = 200, description = "Page image returned")))]
pub async fn get_page(
    State(state): State<AppState>,
    Path((title_id, entry_id, page)): Path<(String, String, String)>,
    Query(query): Query<PageQuery>,
    headers: axum::http::HeaderMap,
) -> Result<axum::response::Response> {
    let page = match page.parse::<i32>() {
        Ok(page) => page,
        Err(_) => {
            return Ok((
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Invalid Int32: {page}"),
            )
                .into_response());
        }
    };
    let lib = state.library.load();
    let Some(title) = lib.get_title(&title_id) else {
        return Ok((
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Title ID `{title_id}` not found"),
        )
            .into_response());
    };
    let Some(entry) = title.entries.iter().find(|entry| entry.id == entry_id) else {
        return Ok((
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Entry ID `{entry_id}` of `{}` not found", title.title),
        )
            .into_response());
    };

    let Some(page_idx) = page_index(page) else {
        return Ok((
            StatusCode::INTERNAL_SERVER_ERROR,
            format!(
                "Failed to load page {page} of `{}/{}`",
                title.title, entry.title
            ),
        )
            .into_response());
    };

    let image_data = match media::get_page(entry, page_idx).await {
        Ok(image_data) if query.preview.is_some() => {
            match media::shrink(image_data, media::PREVIEW_WIDTH).await {
                Ok(preview) => preview,
                Err(error) => {
                    return Ok(
                        (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()).into_response()
                    )
                }
            }
        }
        Ok(image_data) => image_data,
        Err(error) => {
            return Ok((StatusCode::INTERNAL_SERVER_ERROR, error.to_string()).into_response())
        }
    };
    let mime_type = guess_mime_type(&image_data);
    let previous_etag = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|value| value.to_str().ok());

    let cache_control = if entry.path.is_dir() {
        "no-cache, max-age=86400"
    } else {
        "public, max-age=86400"
    };
    Ok(image_response(image_data, mime_type, previous_etag, cache_control).into_response())
}

/// GET /api/cover/:tid/:eid - Get manga entry cover/thumbnail
#[utoipa::path(get, path = "/api/cover/{tid}/{eid}", tag = "reader", summary = "Get an entry cover", params(("tid" = String, Path, description = "Title ID"), ("eid" = String, Path, description = "Entry ID")), responses((status = 200, description = "Cover returned")))]
pub async fn get_cover(
    State(state): State<AppState>,
    Path((title_id, entry_id)): Path<(String, String)>,
    headers: axum::http::HeaderMap,
) -> Result<axum::response::Response> {
    let lib = state.library.load();
    let Some(title) = lib.get_title(&title_id) else {
        return Ok((
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Title ID `{title_id}` not found"),
        )
            .into_response());
    };
    let Some(entry) = title.entries.iter().find(|entry| entry.id == entry_id) else {
        return Ok((
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Entry ID `{entry_id}` of `{}` not found", title.title),
        )
            .into_response());
    };
    let db = state.storage.pool();
    let thumbnail = match media::get_thumbnail(&entry_id, db).await {
        Ok(Some(image)) => Some(image),
        Ok(None) => match media::generate_thumbnail(entry, db).await {
            Ok(Some((data, mime, _))) => Some((data, mime, false)),
            Ok(None) => None,
            Err(error) => {
                tracing::warn!("Thumbnail generation failed for {}: {}", entry_id, error);
                None
            }
        },
        Err(error) => {
            tracing::warn!("Error getting thumbnail for {}: {}", entry_id, error);
            None
        }
    };
    let (data, mime, small) = match thumbnail {
        Some(image) => image,
        None => {
            let data = match media::get_page(entry, 0).await {
                Ok(data) => data,
                Err(error) => {
                    return Ok(
                        (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()).into_response()
                    );
                }
            };
            let mime = guess_mime_type(&data).to_string();
            (data, mime, false)
        }
    };
    let previous_etag = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|value| value.to_str().ok());
    // A stored thumbnail never changes, and a new entry gets a new ID. Only small
    // ones are replaced, so the browser asks each time whether that has happened.
    let cache_control = if small {
        "private, no-cache"
    } else {
        "private, max-age=2592000"
    };
    Ok(image_response(data, &mime, previous_etag, cache_control).into_response())
}

pub(in crate::routes) fn join_base_url(base_url: &str, path: &str) -> String {
    if path.starts_with("http://") || path.starts_with("https://") {
        path.to_string()
    } else {
        format!("{}{}", base_url, path.trim_start_matches('/'))
    }
}

/// API route: GET /api/download/:tid/:eid
/// Download the original archive file for an entry (used by OPDS clients)
#[utoipa::path(get, path = "/api/download/{tid}/{eid}", tag = "reader", summary = "Download an entry", params(("tid" = String, Path, description = "Title ID"), ("eid" = String, Path, description = "Entry ID")), responses((status = 200, description = "Entry downloaded")))]
pub async fn download_entry(
    State(state): State<AppState>,
    Path((title_id, entry_id)): Path<(String, String)>,
    _username: crate::auth::Username,
    request: axum::extract::Request,
) -> axum::response::Response {
    let lib = state.library.load_full();
    let Some(entry) = lib.get_entry(&title_id, &entry_id) else {
        return (StatusCode::NOT_FOUND, "Nil assertion failed").into_response();
    };
    if !entry.path.is_file() {
        return (StatusCode::NOT_FOUND, "The entry is not a file").into_response();
    }

    // Archives can be larger than the memory, so they are sent piece by piece.
    let mut response = match ServeFile::new(&entry.path).try_call(request).await {
        Ok(response) => response.map(axum::body::Body::new),
        Err(error) => return (StatusCode::NOT_FOUND, error.to_string()).into_response(),
    };
    let filename = entry
        .path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("download");
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(archive_mime_type(&entry.path)),
    );
    if let Ok(disposition) = format!("attachment; filename=\"{filename}\"").parse() {
        headers.insert(header::CONTENT_DISPOSITION, disposition);
    }
    response
}

/// MIME type of an archive, from its extension
pub(in crate::routes) fn archive_mime_type(path: &std::path::Path) -> &'static str {
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase);
    match extension.as_deref() {
        Some("zip") => "application/zip",
        Some("rar") => "application/x-rar-compressed",
        Some("cbz") => "application/vnd.comicbook+zip",
        Some("cbr") => "application/vnd.comicbook-rar",
        _ => "application/octet-stream",
    }
}

const SVG_MIME_TYPE: &str = "image/svg+xml";

/// Guess MIME type from the start of the image data
fn guess_mime_type(data: &[u8]) -> &'static str {
    match data {
        [0xFF, 0xD8, 0xFF, _, ..] => "image/jpeg",
        [0x89, b'P', b'N', b'G', ..] => "image/png",
        [b'G', b'I', b'F', b'8', ..] => "image/gif",
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => "image/webp",
        // A bare JPEG XL codestream, or one inside a container
        [0xFF, 0x0A, ..] | [0, 0, 0, 0x0C, b'J', b'X', b'L', b' ', 0x0D, 0x0A, 0x87, 0x0A, ..] => {
            "image/jxl"
        }
        [b'B', b'M', _, _, ..] => "image/bmp",
        _ if is_avif(data) => "image/avif",
        _ if is_svg(data) => SVG_MIME_TYPE,
        _ => "application/octet-stream",
    }
}

fn is_avif(data: &[u8]) -> bool {
    let [a, b, c, d, b'f', b't', b'y', b'p', ..] = *data else {
        return false;
    };
    let end = data.len().min(u32::from_be_bytes([a, b, c, d]) as usize);
    // AVIF may be the main brand or only one of the compatible brands.
    data.get(8..end).is_some_and(|brands| {
        brands
            .as_chunks::<4>()
            .0
            .iter()
            .any(|brand| brand == b"avif" || brand == b"avis")
    })
}

fn is_svg(data: &[u8]) -> bool {
    let text = data
        .strip_prefix(b"\xEF\xBB\xBF")
        .unwrap_or(data)
        .trim_ascii_start();
    let prolog = [&b"<?xml"[..], b"<!--", b"<!DOCTYPE svg"];
    text.starts_with(b"<svg")
        || (prolog.iter().any(|start| text.starts_with(start))
            && text.windows(4).any(|tag| tag == b"<svg"))
}

/// An SVG opened directly is a document of this site and could run scripts as the user.
pub fn forbid_svg_scripts<B>(
    mut response: axum::response::Response<B>,
) -> axum::response::Response<B> {
    let headers = response.headers_mut();
    if headers
        .get(header::CONTENT_TYPE)
        .is_some_and(|mime| mime == SVG_MIME_TYPE)
    {
        headers.insert(
            header::CONTENT_SECURITY_POLICY,
            axum::http::HeaderValue::from_static(
                "sandbox; default-src 'none'; style-src 'unsafe-inline'; img-src data:; font-src data:",
            ),
        );
    }
    response
}

fn image_response(
    data: Vec<u8>,
    mime: &str,
    previous_etag: Option<&str>,
    cache_control: &str,
) -> axum::response::Response {
    use sha1::Digest;

    let etag = format!("{:x}", sha1::Sha1::digest(&data));
    if previous_etag == Some(etag.as_str()) {
        return StatusCode::NOT_MODIFIED.into_response();
    }

    let mut headers = axum::http::HeaderMap::new();
    headers.insert(
        header::ETAG,
        etag.parse()
            .expect("SHA-1 hex digest is a valid header value"),
    );
    headers.insert(
        header::CONTENT_TYPE,
        mime.parse()
            .unwrap_or_else(|_| axum::http::HeaderValue::from_static("application/octet-stream")),
    );
    headers.insert(
        header::CACHE_CONTROL,
        cache_control.parse().expect("static cache-control header"),
    );
    forbid_svg_scripts((StatusCode::OK, headers, data).into_response())
}

// ========== Dimensions API (for reader) ==========

#[derive(Serialize)]
struct PageDimension {
    width: u32,
    height: u32,
}

#[derive(Serialize)]
struct DimensionsResponse {
    dimensions: Vec<PageDimension>,
}

fn dimensions_response(
    dimensions: Vec<PageDimension>,
    etag: &str,
    cache_control: &str,
) -> axum::response::Response {
    let mut response = success_response(DimensionsResponse { dimensions }).into_response();
    response.headers_mut().insert(
        header::ETAG,
        etag.parse().expect("SHA-1 ETag is a valid header value"),
    );
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        cache_control.parse().expect("static cache-control header"),
    );
    response
}

/// API route: GET /api/dimensions/:tid/:eid
/// Returns the image dimensions of all pages in an entry (used by reader for layout)
#[utoipa::path(get, path = "/api/dimensions/{tid}/{eid}", tag = "reader", summary = "Get entry page dimensions", params(("tid" = String, Path, description = "Title ID"), ("eid" = String, Path, description = "Entry ID")), responses((status = 200, description = "Dimensions returned")))]
pub async fn get_dimensions(
    State(state): State<AppState>,
    Path((title_id, entry_id)): Path<(String, String)>,
    headers: axum::http::HeaderMap,
) -> Result<impl IntoResponse> {
    let lib = state.library.load();

    let Some(title) = lib.get_title(&title_id) else {
        return Ok(api_failure(format!("Title ID `{title_id}` not found")).into_response());
    };
    let Some(entry) = title.entries.iter().find(|entry| entry.id == entry_id) else {
        return Ok(api_failure(format!(
            "Entry ID `{entry_id}` of `{}` not found",
            title.title
        ))
        .into_response());
    };
    let entry_pages = entry.pages;
    let is_directory = entry.path.is_dir();
    let mut etag_source = format!("{}{}", entry.path.display(), entry.mtime);
    if is_directory {
        etag_source.push_str(&humansize::format_size(entry.size_bytes, humansize::BINARY));
    }
    let etag = format!("W/{:x}", {
        use sha1::Digest;
        sha1::Sha1::digest(etag_source.as_bytes())
    });
    let cache_control = if is_directory {
        "no-cache, max-age=86400"
    } else {
        "public, max-age=86400"
    };
    let previous_etag = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|value| value.to_str().ok());
    if previous_etag == Some(etag.as_str()) {
        return Ok(StatusCode::NOT_MODIFIED.into_response());
    }
    let entry_clone = entry.clone();
    drop(lib); // Release library lock early

    // Check database cache first
    match state.storage.get_dimensions(&entry_id).await {
        Ok(Some(cached)) if cached.len() == entry_pages => {
            // Cache hit with correct page count
            let dimensions = cached
                .into_iter()
                .map(|d| PageDimension {
                    width: d.width,
                    height: d.height,
                })
                .collect();
            return Ok(dimensions_response(dimensions, &etag, cache_control));
        }
        Ok(Some(cached)) => {
            tracing::debug!(
                "Dimensions cache stale for entry {} (cached: {}, actual: {})",
                entry_id,
                cached.len(),
                entry_pages
            );
        }
        Ok(None) => {
            // Cache miss - normal case
            tracing::debug!("Dimensions cache miss for entry {}", entry_id);
        }
        Err(e) => {
            // Database error - log and fall back to extraction
            tracing::error!(
                "Database error reading dimensions cache for entry {}: {}. Falling back to extraction.",
                entry_id,
                e
            );
        }
    }

    // Measure the pages (cache miss or stale)
    let measured = media::measure_pages(&entry_clone).await;

    // Only cache actual dimensions, not estimated ones
    if let Some(complete) = measured.iter().copied().collect::<Option<Vec<_>>>() {
        if let Err(e) = state.storage.save_dimensions(&entry_id, &complete).await {
            tracing::warn!("Failed to cache dimensions for entry {}: {}", entry_id, e);
        }
    }

    let dimensions = measured
        .into_iter()
        .map(|size| {
            let (width, height) = size.unwrap_or((1000, 1000));
            PageDimension { width, height }
        })
        .collect();
    Ok(dimensions_response(dimensions, &etag, cache_control))
}

#[derive(Deserialize)]
pub struct CoverUploadQuery {
    tid: String,
    eid: Option<String>,
}

/// Covers are held in memory while they are checked.
pub const MAX_COVER_BYTES: usize = 32 * 1024 * 1024;

/// POST /api/admin/upload/cover - Upload custom cover image
#[utoipa::path(post, path = "/api/admin/upload/cover", tag = "admin", summary = "Upload cover", params(("tid" = String, Query, description = "Title identifier"), ("eid" = Option<String>, Query, description = "Entry identifier; omit to set the title cover")), responses((status = 200, description = "Cover uploaded")))]
pub async fn upload_cover(
    State(state): State<AppState>,
    AdminOnly(_username): AdminOnly,
    Query(query): Query<CoverUploadQuery>,
    mut multipart: Multipart,
) -> axum::response::Response {
    let result: Result<()> = async {
        let field = loop {
            match multipart.next_field().await.map_err(|error| {
                crate::error::Error::BadRequest(format!("Failed to parse multipart: {error}"))
            })? {
                Some(field) if field.name() == Some("file") => break field,
                Some(_) => {}
                None => {
                    return Err(crate::error::Error::BadRequest(
                        "No part with name `file` found".to_string(),
                    ))
                }
            }
        };
        let file_name = field
            .file_name()
            .ok_or_else(|| crate::error::Error::BadRequest("No file uploaded".to_string()))?;
        let extension = std::path::Path::new(file_name)
            .extension()
            .and_then(|extension| extension.to_str())
            .map(str::to_ascii_lowercase)
            .filter(|extension| {
                [
                    "jpg", "jpeg", "jpe", "jfif", "png", "webp", "apng", "avif", "gif", "svg",
                    "jxl",
                ]
                .contains(&extension.as_str())
            })
            .ok_or_else(|| {
                crate::error::Error::BadRequest(
                    "The uploaded image must be either JPEG or PNG".to_string(),
                )
            })?;

        let image = field.bytes().await.map_err(|error| {
            crate::error::Error::BadRequest(format!(
                "Failed to read file: {}. Images can have up to {} MB",
                error.body_text(),
                MAX_COVER_BYTES >> 20
            ))
        })?;
        if !guess_mime_type(&image).starts_with("image/") {
            return Err(crate::error::Error::BadRequest(
                "The uploaded file is not an image".to_string(),
            ));
        }

        let (title_path, entry_title) = {
            let lib = state.library.load();
            let title = lib.get_title(&query.tid).ok_or_else(|| {
                crate::error::Error::NotFound(format!("Title not found: {}", query.tid))
            })?;
            let entry_title = query
                .eid
                .as_deref()
                .map(|entry_id| {
                    lib.get_entry(&query.tid, entry_id)
                        .map(|entry| entry.title.clone())
                        .ok_or_else(|| {
                            crate::error::Error::NotFound(format!("Entry not found: {entry_id}"))
                        })
                })
                .transpose()?;
            (title.path.clone(), entry_title)
        };

        let upload_dir = state.config.upload_path.join("img");
        tokio::fs::create_dir_all(&upload_dir).await?;
        let stored_name = format!("{}.{}", uuid::Uuid::new_v4().simple(), extension);
        tokio::fs::write(upload_dir.join(&stored_name), image).await?;

        let url = format!("/uploads/img/{stored_name}");
        state
            .library
            .load_full()
            .metadata()
            .update(&title_path, |info| {
                if let Some(entry_title) = entry_title {
                    info.entry_cover_url.insert(entry_title, url);
                } else {
                    info.cover_url = url;
                }
            })
            .await?;
        Ok(())
    }
    .await;

    match result {
        Ok(()) => Json(serde_json::json!({ "success": true })).into_response(),
        Err(error) => api_failure(error.to_string()).into_response(),
    }
}

#[cfg(test)]
mod parity_contract_tests {
    use super::{archive_mime_type, guess_mime_type, page_index};

    #[test]
    fn archive_types_ignore_extension_case() {
        for (name, mime) in [
            ("a.zip", "application/zip"),
            ("a.RAR", "application/x-rar-compressed"),
            ("a.CBZ", "application/vnd.comicbook+zip"),
            ("a.Cbr", "application/vnd.comicbook-rar"),
            ("a.7z", "application/octet-stream"),
            ("zip", "application/octet-stream"),
        ] {
            assert_eq!(archive_mime_type(name.as_ref()), mime, "{name}");
        }
    }

    #[test]
    fn page_types_come_from_the_data() {
        let cases: [(&[u8], &str); 19] = [
            (b"\xFF\xD8\xFF\xE0", "image/jpeg"),
            (b"\x89PNG\r\n\x1A\n", "image/png"),
            (b"GIF89a", "image/gif"),
            (b"BM\0\0", "image/bmp"),
            (b"RIFF\x10\0\0\0WEBPVP8 ", "image/webp"),
            (b"RIFF\x10\0\0\0WAVEfmt ", "application/octet-stream"),
            (b"RIFF", "application/octet-stream"),
            (b"\xFF\x0A\0\0", "image/jxl"),
            (b"\0\0\0\x0CJXL \r\n\x87\n", "image/jxl"),
            (b"\0\0\0\x14ftypavif\0\0\0\0mif1", "image/avif"),
            (b"\0\0\0\x14ftypmif1\0\0\0\0avis", "image/avif"),
            // The brand is outside the box.
            (
                b"\0\0\0\x10ftypheic\0\0\0\0avif",
                "application/octet-stream",
            ),
            (b"\0\0\0\0ftyp", "application/octet-stream"),
            (
                b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>",
                "image/svg+xml",
            ),
            (
                b"\xEF\xBB\xBF\n<?xml version=\"1.0\"?>\n<!-- a --><svg/>",
                "image/svg+xml",
            ),
            (b"<!DOCTYPE svg><svg/>", "image/svg+xml"),
            (
                b"<?xml version=\"1.0\"?><html/>",
                "application/octet-stream",
            ),
            (b"<!DOCTYPE html><svg/>", "application/octet-stream"),
            (b"", "application/octet-stream"),
        ];
        for (data, mime) in cases {
            assert_eq!(
                guess_mime_type(data),
                mime,
                "{:?}",
                String::from_utf8_lossy(data)
            );
        }
    }

    #[test]
    fn reader_pages_are_one_based() {
        assert_eq!(page_index(i32::MIN), None);
        assert_eq!(page_index(-1), None);
        assert_eq!(page_index(0), None);
        assert_eq!(page_index(1), Some(0));
        assert_eq!(page_index(12), Some(11));
        assert_eq!(page_index(i32::MAX), Some(i32::MAX as usize - 1));
    }
}
