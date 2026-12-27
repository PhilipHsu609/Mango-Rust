use askama::Template;
use axum::{extract::State, response::Html, Json};

use crate::{auth::AdminOnly, error::Result, routes::presentation::render_error, AppState};

/// Cache debug template
#[derive(Template)]
#[template(path = "cache_debug.html")]
struct CacheDebugTemplate {
    nav: crate::routes::presentation::NavigationState,
    cache_file_path: String,
    cache_file_exists: bool,
    cache_file_size: u64,
    cache_file_modified: String,
}

/// GET /debug/cache - Cache debug page
/// Shows the library cache file and its save and load buttons
pub async fn cache_debug_page(
    State(state): State<AppState>,
    AdminOnly(_username): AdminOnly,
) -> Result<Html<String>> {
    // Get cache file metadata
    let cache_file_path = state
        .config
        .library_cache_path
        .to_string_lossy()
        .to_string();
    let cache_file_metadata = if let Ok(metadata) =
        tokio::fs::metadata(&state.config.library_cache_path).await
    {
        (
            true,
            metadata.len(),
            metadata
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| {
                    let datetime = chrono::DateTime::<chrono::Utc>::from(std::time::UNIX_EPOCH + d);
                    datetime.format("%Y-%m-%d %H:%M:%S UTC").to_string()
                })
                .unwrap_or_else(|| "Unknown".to_string()),
        )
    } else {
        (false, 0, "N/A".to_string())
    };

    let template = CacheDebugTemplate {
        nav: crate::routes::presentation::NavigationState::admin().with_admin(true),
        cache_file_path,
        cache_file_exists: cache_file_metadata.0,
        cache_file_size: cache_file_metadata.1,
        cache_file_modified: cache_file_metadata.2,
    };

    Ok(Html(template.render().map_err(render_error)?))
}

/// POST /api/cache/save-library - Save library to cache file
/// Saves current library state to persistent cache file
#[utoipa::path(post, path = "/api/cache/save-library", tag = "admin", summary = "Save library cache", responses((status = 200, description = "Library cache saved")))]
pub async fn cache_save_library_api(
    State(state): State<AppState>,
    AdminOnly(_username): AdminOnly,
) -> Result<Json<serde_json::Value>> {
    // Serialize with scans, which also write the cache file.
    let _scan_guard = crate::library::scan::SCAN_LOCK.lock().await;
    let lib = state.library.load_full();

    lib.cache().save_library(&lib).await?;

    tracing::info!("Library cache saved by admin");

    Ok(Json(serde_json::json!({
        "success": true,
        "message": "Library cache saved successfully"
    })))
}

/// POST /api/cache/load-library - Load library from cache file
/// Reloads library from persistent cache file
/// Uses double-buffer approach: creates new library, loads from cache, swaps
#[utoipa::path(post, path = "/api/cache/load-library", tag = "admin", summary = "Load library cache", responses((status = 200, description = "Library cache loaded")))]
pub async fn cache_load_library_api(
    State(state): State<AppState>,
    AdminOnly(_username): AdminOnly,
) -> Result<Json<serde_json::Value>> {
    // A scan publishing mid-load would otherwise be overwritten by an older cache.
    let _scan_guard = crate::library::scan::SCAN_LOCK.lock().await;
    // Build new library instance and try to load from cache
    let mut new_lib = crate::library::Library::new(
        state.config.library_path.clone(),
        state.storage.clone(),
        &state.config,
    );

    let loaded = new_lib.try_load_from_cache().await?;

    if loaded {
        let stats = new_lib.stats();

        // Atomically swap the new library in
        state.library.store(std::sync::Arc::new(new_lib));

        tracing::info!("Library cache loaded by admin");

        Ok(Json(serde_json::json!({
            "success": true,
            "message": "Library loaded from cache successfully",
            "titles": stats.titles,
            "entries": stats.entries
        })))
    } else {
        Ok(Json(serde_json::json!({
            "success": false,
            "message": "No valid cache file found"
        })))
    }
}
