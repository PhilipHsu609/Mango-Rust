use askama::Template;
use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::{Html, IntoResponse},
    Json,
};
use serde::Serialize;
use std::time::Instant;

use crate::{
    auth::AdminOnly,
    error::Result,
    library::media,
    routes::presentation::{render_error, url},
    AppState,
};

/// Response for library scan endpoint
#[derive(Serialize)]
pub struct ScanResponse {
    pub titles: usize,
    pub milliseconds: f64,
}

/// POST /api/admin/scan - Trigger library rescan
/// Returns number of titles found and time taken in milliseconds
/// Builds a replacement library during the request, then atomically swaps it in
#[utoipa::path(post, path = "/api/admin/scan", tag = "admin", summary = "Scan library", responses((status = 200, description = "Library scan completed")))]
pub async fn scan_library(
    State(state): State<AppState>,
    AdminOnly(_username): AdminOnly,
) -> Result<Json<ScanResponse>> {
    let start = Instant::now();
    let scan_guard = crate::library::scan::SCAN_LOCK.lock().await;
    crate::library::scan::rescan_and_publish(
        &state.library,
        &state.storage,
        &state.config,
        &scan_guard,
    )
    .await?;
    // Mango reports root titles only; `LibraryStats::titles` also counts nested ones.
    let titles = state.library.load().get_titles().len();

    let elapsed = start.elapsed().as_secs_f64() * 1000.0;

    tracing::info!("Library scan completed: {} titles in {}ms", titles, elapsed);

    Ok(Json(ScanResponse {
        titles,
        milliseconds: elapsed,
    }))
}

#[derive(Serialize)]
pub struct MissingTitlesResponse {
    success: bool,
    error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    titles: Option<Vec<crate::storage::MissingItem>>,
}

#[derive(Serialize)]
pub struct MissingEntriesResponse {
    success: bool,
    error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    entries: Option<Vec<crate::storage::MissingItem>>,
}

#[derive(Serialize)]
pub struct MissingItemsMutationResponse {
    success: bool,
    error: Option<String>,
}

/// GET /api/admin/titles/missing - Get unavailable titles.
#[utoipa::path(get, path = "/api/admin/titles/missing", tag = "admin", summary = "Get missing titles", responses((status = 200, description = "Missing titles returned")))]
pub async fn get_missing_titles(
    State(state): State<AppState>,
    AdminOnly(_username): AdminOnly,
) -> Json<MissingTitlesResponse> {
    match state.storage.get_missing_titles().await {
        Ok(titles) => Json(MissingTitlesResponse {
            success: true,
            error: None,
            titles: Some(titles),
        }),
        Err(error) => Json(MissingTitlesResponse {
            success: false,
            error: Some(error.to_string()),
            titles: None,
        }),
    }
}

/// GET /api/admin/entries/missing - Get unavailable entries.
#[utoipa::path(get, path = "/api/admin/entries/missing", tag = "admin", summary = "Get missing entries", responses((status = 200, description = "Missing entries returned")))]
pub async fn get_missing_entries(
    State(state): State<AppState>,
    AdminOnly(_username): AdminOnly,
) -> Json<MissingEntriesResponse> {
    match state.storage.get_missing_entries().await {
        Ok(entries) => Json(MissingEntriesResponse {
            success: true,
            error: None,
            entries: Some(entries),
        }),
        Err(error) => Json(MissingEntriesResponse {
            success: false,
            error: Some(error.to_string()),
            entries: None,
        }),
    }
}

/// DELETE /api/admin/titles/missing/:id - Delete an unavailable title.
#[utoipa::path(delete, path = "/api/admin/titles/missing/{id}", tag = "admin", summary = "Delete missing title", params(("id" = String, Path, description = "Missing title identifier")), responses((status = 200, description = "Missing title deleted")))]
pub async fn delete_missing_title(
    State(state): State<AppState>,
    AdminOnly(_username): AdminOnly,
    Path(id): Path<String>,
) -> Json<MissingItemsMutationResponse> {
    match state.storage.delete_missing_title(&id).await {
        Ok(()) => Json(MissingItemsMutationResponse {
            success: true,
            error: None,
        }),
        Err(error) => Json(MissingItemsMutationResponse {
            success: false,
            error: Some(error.to_string()),
        }),
    }
}

/// DELETE /api/admin/entries/missing/:id - Delete an unavailable entry.
#[utoipa::path(delete, path = "/api/admin/entries/missing/{id}", tag = "admin", summary = "Delete missing entry", params(("id" = String, Path, description = "Missing entry identifier")), responses((status = 200, description = "Missing entry deleted")))]
pub async fn delete_missing_entry(
    State(state): State<AppState>,
    AdminOnly(_username): AdminOnly,
    Path(id): Path<String>,
) -> Json<MissingItemsMutationResponse> {
    match state.storage.delete_missing_entry(&id).await {
        Ok(_) => Json(MissingItemsMutationResponse {
            success: true,
            error: None,
        }),
        Err(error) => Json(MissingItemsMutationResponse {
            success: false,
            error: Some(error.to_string()),
        }),
    }
}

/// DELETE /api/admin/titles/missing - Delete all unavailable titles.
#[utoipa::path(delete, path = "/api/admin/titles/missing", tag = "admin", summary = "Delete all missing titles", responses((status = 200, description = "Missing titles deleted")))]
pub async fn delete_all_missing_titles(
    State(state): State<AppState>,
    AdminOnly(_username): AdminOnly,
) -> Json<MissingItemsMutationResponse> {
    match state.storage.delete_all_missing_titles().await {
        Ok(_) => Json(MissingItemsMutationResponse {
            success: true,
            error: None,
        }),
        Err(error) => Json(MissingItemsMutationResponse {
            success: false,
            error: Some(error.to_string()),
        }),
    }
}

/// DELETE /api/admin/entries/missing - Delete all unavailable entries.
#[utoipa::path(delete, path = "/api/admin/entries/missing", tag = "admin", summary = "Delete all missing entries", responses((status = 200, description = "Missing entries deleted")))]
pub async fn delete_all_missing_entries(
    State(state): State<AppState>,
    AdminOnly(_username): AdminOnly,
) -> Json<MissingItemsMutationResponse> {
    match state.storage.delete_all_missing_entries().await {
        Ok(_) => Json(MissingItemsMutationResponse {
            success: true,
            error: None,
        }),
        Err(error) => Json(MissingItemsMutationResponse {
            success: false,
            error: Some(error.to_string()),
        }),
    }
}

/// Missing Items template
#[derive(Template)]
#[template(path = "missing-items.html")]
struct MissingItemsTemplate {
    nav: crate::routes::presentation::NavigationState,
    items: Vec<MissingItemRow>,
}

struct MissingItemRow {
    kind: &'static str,
    path: String,
    /// The API address that removes the record.
    url: String,
}

/// GET /admin/missing - Missing items management page.
pub async fn missing_items_page(
    State(state): State<AppState>,
    AdminOnly(_username): AdminOnly,
) -> Result<Html<String>> {
    let titles = state.storage.get_missing_titles().await?;
    let entries = state.storage.get_missing_entries().await?;
    let row = |kind, api: &str, item: crate::storage::MissingItem| MissingItemRow {
        kind,
        url: url(&format!("/api/admin/{api}/missing/{}", item.id)),
        path: item.path,
    };
    let titles = titles.into_iter().map(|item| row("Title", "titles", item));
    let entries = entries
        .into_iter()
        .map(|item| row("Entry", "entries", item));
    let template = MissingItemsTemplate {
        items: titles.chain(entries).collect(),
        nav: crate::routes::presentation::NavigationState::admin().with_admin(true),
    };

    Ok(Html(template.render().map_err(render_error)?))
}

/// GET /api/admin/thumbnail_progress - Get thumbnail generation progress
#[utoipa::path(get, path = "/api/admin/thumbnail_progress", tag = "admin", summary = "Get thumbnail progress", responses((status = 200, description = "Thumbnail progress returned")))]
pub async fn thumbnail_progress(
    AdminOnly(_username): AdminOnly,
) -> Result<Json<serde_json::Value>> {
    Ok(Json(serde_json::json!({
        "progress": media::prepare_progress()
    })))
}

/// GET /api/admin/scan_progress - Root directories completed by the running library scan
#[utoipa::path(get, path = "/api/admin/scan_progress", tag = "admin", summary = "Get scan progress", responses((status = 200, description = "Scan progress returned")))]
pub async fn scan_progress(AdminOnly(_username): AdminOnly) -> Json<serde_json::Value> {
    let progress = crate::library::scan::scan_progress();
    Json(serde_json::json!({
        "scanning": progress.scanning,
        "completed": progress.completed,
        "total": progress.total,
    }))
}

/// POST /api/admin/generate_thumbnails - Start thumbnail generation
#[utoipa::path(post, path = "/api/admin/generate_thumbnails", tag = "admin", summary = "Generate thumbnails", responses((status = 200, description = "Thumbnail generation started")))]
pub async fn generate_thumbnails(
    State(state): State<AppState>,
    AdminOnly(_username): AdminOnly,
) -> axum::response::Response {
    tokio::spawn(async move {
        if let Err(error) = media::prepare_entries(&state.library, &state.storage).await {
            tracing::error!("Preparing covers and page sizes failed: {}", error);
        }
    });

    StatusCode::OK.into_response()
}
