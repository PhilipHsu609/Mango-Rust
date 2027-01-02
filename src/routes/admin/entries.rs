use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde::{Deserialize, Serialize};

use crate::{
    auth::AdminOnly,
    library::{
        entry_delete::{self, DeleteError, DeletePreview, DeleteRequest},
        entry_move::{self, KeptEntry, MoveError, MoveRequest, Target},
        scan::scan_progress,
    },
    routes::cards::title_name,
    AppState,
};

/// Long enough for a routine rescan, well below common reverse-proxy timeouts.
const SCAN_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// The confirmation values the admin saw in the preview.
#[derive(Deserialize)]
pub struct DeleteQuery {
    size: u64,
    /// Decimal nanoseconds since the Unix epoch, exactly as the preview returned it.
    mtime_ns: String,
}

/// GET /api/admin/entry-delete/:tid/:eid - Describe an archive entry before deleting it.
#[utoipa::path(get, path = "/api/admin/entry-delete/{tid}/{eid}", tag = "admin", summary = "Preview archive entry delete", params(("tid" = String, Path, description = "Title identifier"), ("eid" = String, Path, description = "Entry identifier")), responses((status = 200, description = "Delete preview", body = DeletePreview), (status = 404, description = "Entry not found"), (status = 422, description = "Not an archive file")))]
pub async fn delete_preview(
    State(state): State<AppState>,
    AdminOnly(_username): AdminOnly,
    Path((tid, eid)): Path<(String, String)>,
) -> Response {
    let library = state.library.load_full();
    match entry_delete::preview(&library, &tid, &eid).await {
        Ok(preview) => Json(preview).into_response(),
        Err(error) => error_response(error),
    }
}

/// DELETE /api/admin/entry-delete/:tid/:eid - Permanently delete an archive entry's file.
/// Runs in a spawned task, so closing the browser cannot stop it halfway.
#[utoipa::path(delete, path = "/api/admin/entry-delete/{tid}/{eid}", tag = "admin", summary = "Delete archive entry", params(("tid" = String, Path, description = "Title identifier"), ("eid" = String, Path, description = "Entry identifier"), ("size" = u64, Query, description = "File size shown in the preview"), ("mtime_ns" = String, Query, description = "Modification time shown in the preview")), responses((status = 200, description = "Entry deleted, possibly with cleanup warnings"), (status = 400, description = "Invalid confirmation values"), (status = 404, description = "Entry not found"), (status = 409, description = "File changed since the preview, or a library scan is running; nothing was deleted"), (status = 422, description = "Not an archive file")))]
pub async fn delete_entry(
    State(state): State<AppState>,
    AdminOnly(username): AdminOnly,
    Path((tid, eid)): Path<(String, String)>,
    Query(query): Query<DeleteQuery>,
) -> Response {
    let Ok(mtime_ns) = query.mtime_ns.parse::<u128>() else {
        return failure(StatusCode::BAD_REQUEST, "Invalid confirmation values");
    };
    let request = DeleteRequest {
        admin: username.clone(),
        title_id: tid.clone(),
        entry_id: eid.clone(),
        size: query.size,
        mtime_ns,
    };
    let task = tokio::spawn(entry_delete::delete(
        state.library.clone(),
        state.storage.clone(),
        state.config.clone(),
        request,
        SCAN_WAIT,
    ));
    match task.await {
        Ok(Ok(outcome)) => Json(serde_json::json!({
            "success": true,
            "removes_title": outcome.removes_title,
            "redirect": crate::routes::presentation::url(&outcome.redirect),
            "warnings": outcome.warnings,
        }))
        .into_response(),
        Ok(Err(error)) => error_response(error),
        Err(error) => {
            tracing::error!(
                admin = %username,
                title_id = %tid,
                entry_id = %eid,
                outcome = "failed",
                error = %error,
                "Archive entry delete task failed"
            );
            failure(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string())
        }
    }
}

fn error_response(error: DeleteError) -> Response {
    match error {
        DeleteError::NotFound => failure(
            StatusCode::NOT_FOUND,
            "Entry not found; it may already have been deleted",
        ),
        DeleteError::Changed => failure(
            StatusCode::CONFLICT,
            "This file changed since you opened this dialog",
        ),
        DeleteError::Refused => failure(
            StatusCode::UNPROCESSABLE_ENTITY,
            "Only archive files can be deleted",
        ),
        DeleteError::ScanRunning => scan_running("deleted"),
        DeleteError::Failed(error) => {
            failure(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string())
        }
    }
}

fn scan_running(done: &str) -> Response {
    let progress = scan_progress();
    let scanned = if progress.scanning && progress.total > 0 {
        format!(
            " ({} of {} folders done)",
            progress.completed, progress.total
        )
    } else {
        String::new()
    };
    failure(
        StatusCode::CONFLICT,
        &format!(
            "A library scan is running{scanned}. Nothing was {done}; try again when it finishes."
        ),
    )
}

fn failure(status: StatusCode, error: &str) -> Response {
    (
        status,
        Json(serde_json::json!({ "success": false, "error": error })),
    )
        .into_response()
}

/// Entry IDs separated by commas; all entries directly in the title without them.
#[derive(Deserialize)]
pub struct MoveQuery {
    entries: Option<String>,
}

impl MoveQuery {
    pub fn ids(&self) -> Option<Vec<String>> {
        let ids = self.entries.as_ref()?;
        Some(ids.split(',').map(str::to_string).collect())
    }
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct MoveSuggestions {
    success: bool,
    /// The best first.
    destinations: Vec<MoveDestination>,
    /// Name for a new folder, if none is named after the author or circle yet.
    new_folder: Option<String>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct MoveDestination {
    id: String,
    name: String,
    reason: String,
}

/// GET /api/admin/move/:tid - Recommend where entries belong.
#[utoipa::path(get, path = "/api/admin/move/{tid}", tag = "admin", summary = "Recommend where entries belong", params(("tid" = String, Path, description = "Title identifier"), ("entries" = Option<String>, Query, description = "Entry identifiers separated by commas; omit for all entries of the title")), responses((status = 200, description = "Recommended destinations", body = MoveSuggestions), (status = 404, description = "Title or entry not found")))]
pub async fn move_suggestions(
    State(state): State<AppState>,
    AdminOnly(_username): AdminOnly,
    Path(tid): Path<String>,
    Query(query): Query<MoveQuery>,
) -> Response {
    let library = state.library.load_full();
    let ids = query.ids();
    let Some((title, entries)) = library
        .get_title(&tid)
        .and_then(|title| Some((title, entry_move::chosen(title, ids.as_deref())?)))
    else {
        return move_error(MoveError::NotFound);
    };
    let suggestions = entry_move::suggest(&library, title, &entries, ids.is_none());
    Json(MoveSuggestions {
        success: true,
        destinations: suggestions
            .destinations
            .into_iter()
            .map(|destination| MoveDestination {
                id: destination.title.id.clone(),
                name: title_name(
                    destination.title,
                    &library
                        .metadata()
                        .cached(&destination.title.path)
                        .unwrap_or_default(),
                ),
                reason: destination.reason,
            })
            .collect(),
        new_folder: suggestions.new_folder,
    })
    .into_response()
}

/// Where to move entries: either `title` or `new_folder`.
#[derive(Deserialize, utoipa::ToSchema)]
pub struct MoveBody {
    /// Entry identifiers; omit for all entries directly in the title.
    entries: Option<Vec<String>>,
    /// Identifier of the title to move to.
    title: Option<String>,
    /// Name of a folder in the library, created if needed.
    new_folder: Option<String>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct MoveResult {
    success: bool,
    moved: usize,
    kept: Vec<KeptEntry>,
    /// The title the entries are in now.
    title_id: Option<String>,
    /// Whether the old title is gone because nothing is left in it.
    removes_title: bool,
    warnings: Vec<String>,
}

/// POST /api/admin/move/:tid - Move the files of entries into another title's folder.
/// Runs in a spawned task, so closing the browser cannot stop it halfway.
#[utoipa::path(post, path = "/api/admin/move/{tid}", tag = "admin", summary = "Move archive entries", params(("tid" = String, Path, description = "Title identifier")), request_body = MoveBody, responses((status = 200, description = "Entries moved; those that could not be are listed", body = MoveResult), (status = 400, description = "Not exactly one destination"), (status = 404, description = "Title, entry or destination not found"), (status = 409, description = "A library scan is running; nothing was moved"), (status = 422, description = "The destination cannot be used")))]
pub async fn move_entries(
    State(state): State<AppState>,
    AdminOnly(username): AdminOnly,
    Path(tid): Path<String>,
    Json(body): Json<MoveBody>,
) -> Response {
    let target = match (body.title, body.new_folder) {
        (Some(id), None) => Target::Title(id),
        (None, Some(name)) => Target::NewFolder(name),
        _ => return failure(StatusCode::BAD_REQUEST, "Choose one destination"),
    };
    let task = tokio::spawn(entry_move::move_entries(
        state.library.clone(),
        state.storage.clone(),
        state.config.clone(),
        MoveRequest {
            admin: username,
            title_id: tid,
            entry_ids: body.entries,
            target,
        },
        SCAN_WAIT,
    ));
    match task.await {
        Ok(Ok(outcome)) => Json(MoveResult {
            success: true,
            moved: outcome.moved,
            kept: outcome.kept,
            title_id: outcome.title_id,
            removes_title: outcome.removes_title,
            warnings: outcome.warnings,
        })
        .into_response(),
        Ok(Err(error)) => move_error(error),
        Err(error) => {
            tracing::error!(%error, "Archive entry move task failed");
            failure(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string())
        }
    }
}

fn move_error(error: MoveError) -> Response {
    match error {
        MoveError::NotFound => failure(
            StatusCode::NOT_FOUND,
            "Not found; the library may have changed meanwhile",
        ),
        MoveError::Refused(reason) => failure(StatusCode::UNPROCESSABLE_ENTITY, reason),
        MoveError::ScanRunning => scan_running("moved"),
        MoveError::Failed(error) => failure(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}
