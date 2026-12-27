use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use serde::{Deserialize, Serialize};

use super::{api_failure, media::join_base_url};
use crate::{
    error::Result,
    library::{
        ordering::{
            compare_title_keys, sort_entries, EntryOrdering, SortOptions, TitleNameOrder,
            TitleSortKey,
        },
        reading::{entry_progress_fraction, title_progress_fraction},
        Entry, SortMethod, Title, TitleInfo,
    },
    routes::cards::title_name,
    AppState, Storage,
};

/// API route: GET /api/library
/// Returns Mango's library object with title and entry JSON.
#[utoipa::path(get, path = "/api/library", tag = "library", summary = "Get the library", params(("depth" = Option<i32>, Query, description = "Maximum nested-title depth"), ("percentage" = Option<String>, Query, description = "Include reading percentages"), ("slim" = Option<String>, Query, description = "Use the slim response format")), responses((status = 200, description = "Library returned")))]
pub async fn get_library(
    State(state): State<AppState>,
    crate::auth::Username(username): crate::auth::Username,
    Query(params): Query<CatalogQuery>,
) -> axum::response::Response {
    let lib = state.library.load_full();
    let cache = lib.metadata();
    let library_info = cache
        .read(&state.config.library_path)
        .await
        .unwrap_or_default();
    let (library_sort, library_ascending) = library_info
        .get_sort_by(&username)
        .unwrap_or_else(|| ("auto".to_string(), true));
    let (sort_method, ascending) = SortMethod::from_params(
        Some(&library_sort),
        Some(if library_ascending { "1" } else { "0" }),
    );
    let depth = catalog_depth(params.depth.as_deref());
    let mut titles = Vec::new();
    let mut ordered_titles = Vec::with_capacity(lib.get_titles().len());
    for title in lib.get_titles() {
        let sort_title = match state.storage.get_title_sort_title(&title.id).await {
            Ok(sort_title) => sort_title.unwrap_or_else(|| title.title.clone()),
            Err(error) => {
                return api_failure(error.to_string()).into_response();
            }
        };
        let info = cache.cached(&title.path).unwrap_or_default();
        let percentage = title_progress_fraction(title, cache, &username);
        ordered_titles.push((title, sort_title, percentage, info));
    }
    ordered_titles.sort_by(
        |(left, left_sort, left_progress, _), (right, right_sort, right_progress, _)| {
            compare_title_keys(
                TitleSortKey {
                    name: left_sort,
                    mtime: left.mtime,
                    progress: *left_progress,
                },
                TitleSortKey {
                    name: right_sort,
                    mtime: right.mtime,
                    progress: *right_progress,
                },
                SortOptions {
                    method: sort_method,
                    ascending: true,
                },
                TitleNameOrder::Numeric,
            )
        },
    );
    if !ascending {
        ordered_titles.reverse();
    }
    let mut title_percentages = Vec::with_capacity(ordered_titles.len());

    for (title, _, percentage, info) in ordered_titles {
        title_percentages.push(percentage);
        match mango_title_response(
            &state,
            title,
            &info,
            cache,
            &username,
            Vec::new(),
            TitleResponseOptions {
                depth,
                include_percentages: params.percentage.is_some(),
                slim: params.slim.is_some(),
                sort_context: Some((sort_method, ascending)),
            },
        )
        .await
        {
            Ok(response) => titles.push(response),
            Err(error) => {
                return api_failure(error.to_string()).into_response();
            }
        }
    }

    Json(MangoLibraryResponse {
        dir: state.config.library_path.to_string_lossy().into_owned(),
        titles,
        title_percentages: params.percentage.map(|_| title_percentages),
    })
    .into_response()
}

/// API route: GET /api/book/:tid
/// Returns Mango's title JSON contract.
#[utoipa::path(get, path = "/api/book/{tid}", tag = "library", summary = "Get a title", params(("tid" = String, Path, description = "Title ID"), ("depth" = Option<i32>, Query, description = "Maximum nested-title depth"), ("percentage" = Option<String>, Query, description = "Include reading percentages"), ("slim" = Option<String>, Query, description = "Use the slim response format")), responses((status = 200, description = "Title returned")))]
pub async fn get_title(
    State(state): State<AppState>,
    Path(title_id): Path<String>,
    crate::auth::Username(username): crate::auth::Username,
    Query(params): Query<CatalogQuery>,
) -> Result<axum::response::Response> {
    let lib = state.library.load_full();
    let Some(title) = lib.get_title(&title_id) else {
        return Ok((
            StatusCode::NOT_FOUND,
            format!("Title ID `{title_id}` not found"),
        )
            .into_response());
    };
    let info = lib.metadata().cached(&title.path).unwrap_or_default();
    let response = match mango_title_response(
        &state,
        title,
        &info,
        lib.metadata(),
        &username,
        title_parent_summaries(&lib, title),
        TitleResponseOptions {
            depth: catalog_depth(params.depth.as_deref()),
            include_percentages: params.percentage.is_some(),
            slim: params.slim.is_some(),
            sort_context: None,
        },
    )
    .await
    {
        Ok(response) => response,
        Err(error) => {
            return Ok((StatusCode::NOT_FOUND, error.to_string()).into_response());
        }
    };

    Ok(Json(response).into_response())
}

#[derive(Deserialize)]
pub struct CatalogQuery {
    depth: Option<String>,
    percentage: Option<String>,
    slim: Option<String>,
}

fn catalog_depth(depth: Option<&str>) -> i32 {
    depth.and_then(|value| value.parse().ok()).unwrap_or(-1)
}

#[derive(Serialize)]
pub(super) struct MangoEntry {
    path: String,
    title: String,
    size: String,
    id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    err_msg: Option<String>,
    zip_path: String,
    title_id: String,
    title_title: String,
    sort_title: String,
    pages: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    display_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cover_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    mtime: Option<i64>,
}

#[derive(Serialize)]
pub(super) struct MangoTitleSummary {
    dir: String,
    title: String,
    id: String,
    signature: u64,
    sort_title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    display_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cover_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    mtime: Option<i64>,
    parents: Vec<MangoTitleParent>,
}

#[derive(Serialize)]
pub(super) struct MangoTitleResponse {
    #[serde(flatten)]
    title: MangoTitleSummary,
    #[serde(skip_serializing_if = "Option::is_none")]
    titles: Option<Vec<MangoTitleResponse>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    entries: Option<Vec<MangoEntry>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    title_percentages: Option<Vec<f64>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    entry_percentages: Option<Vec<f64>>,
}

#[derive(Serialize)]
struct MangoLibraryResponse {
    dir: String,
    titles: Vec<MangoTitleResponse>,
    #[serde(skip_serializing_if = "Option::is_none")]
    title_percentages: Option<Vec<f64>>,
}

#[derive(Clone, Serialize)]
pub(super) struct MangoTitleParent {
    title: String,
    id: String,
}

/// A title's entries in display order, each with its sort title.
pub(in crate::routes) async fn sorted_entries<'a>(
    storage: &Storage,
    title: &'a Title,
    info: &TitleInfo,
    username: &str,
    options: SortOptions,
    ordering: EntryOrdering,
) -> Result<Vec<(&'a Entry, String)>> {
    let mut entries = Vec::with_capacity(title.entries.len());
    for entry in &title.entries {
        let sort_title = storage
            .get_entry_sort_title(&entry.id)
            .await?
            .unwrap_or_else(|| entry.title.clone());
        entries.push((entry, sort_title));
    }
    sort_entries(&mut entries, info, username, options, ordering);
    Ok(entries)
}

fn placeholder_cover_url(base_url: &str) -> String {
    format!("{base_url}static/img/icons/icon_x192.png")
}

pub(in crate::routes) fn entry_cover_url(
    base_url: &str,
    title: &Title,
    entry: &Entry,
    info: &TitleInfo,
) -> String {
    if entry.err_msg.is_some() {
        return placeholder_cover_url(base_url);
    }
    info.entry_cover_url
        .get(&entry.title)
        .filter(|url| !url.is_empty())
        .map(|url| join_base_url(base_url, url))
        .unwrap_or_else(|| format!("{base_url}api/cover/{}/{}", title.id, entry.id))
}

pub(super) async fn mango_entry_response(
    state: &AppState,
    title: &crate::library::Title,
    entry: &Entry,
    info: &crate::library::metadata::TitleInfo,
    sort_title_override: Option<&str>,
    slim: bool,
) -> Result<MangoEntry> {
    let path = entry.path.to_string_lossy().into_owned();
    let size = if entry.size_bytes == 0 {
        tokio::fs::metadata(&entry.path).await?.len()
    } else {
        entry.size_bytes
    };
    let sort_title = if let Some(sort_title) = sort_title_override {
        sort_title.to_string()
    } else {
        state
            .storage
            .get_entry_sort_title(&entry.id)
            .await?
            .unwrap_or_else(|| entry.title.clone())
    };
    let display_name = info
        .entry_display_name
        .get(&entry.title)
        .filter(|name| !name.is_empty())
        .cloned()
        .unwrap_or_else(|| entry.title.clone());
    let cover_url = entry_cover_url(&state.config.base_url, title, entry, info);

    Ok(MangoEntry {
        path: path.clone(),
        title: entry.title.clone(),
        size: humansize::format_size(size, humansize::BINARY),
        id: entry.id.clone(),
        err_msg: entry.err_msg.clone(),
        zip_path: path,
        title_id: title.id.clone(),
        title_title: title.title.clone(),
        sort_title,
        pages: entry.pages,
        display_name: (!slim).then_some(display_name),
        cover_url: (!slim).then_some(cover_url),
        mtime: (!slim).then_some(entry.mtime),
    })
}

pub(super) async fn mango_title_summary(
    state: &AppState,
    title: &crate::library::Title,
    info: &crate::library::metadata::TitleInfo,
    parents: Vec<MangoTitleParent>,
    slim: bool,
) -> Result<MangoTitleSummary> {
    let sort_title = state
        .storage
        .get_title_sort_title(&title.id)
        .await?
        .unwrap_or_else(|| title.title.clone());
    let display_name = title_name(title, info);
    let cover_url = if !info.cover_url.is_empty() {
        join_base_url(&state.config.base_url, &info.cover_url)
    } else if let Some(entry) = title.entries.iter().find(|entry| entry.err_msg.is_none()) {
        entry_cover_url(&state.config.base_url, title, entry, info)
    } else {
        placeholder_cover_url(&state.config.base_url)
    };

    Ok(MangoTitleSummary {
        dir: title.path.to_string_lossy().into_owned(),
        title: title.title.clone(),
        id: title.id.clone(),
        signature: title.signature.parse().unwrap_or_default(),
        sort_title,
        display_name: (!slim).then_some(display_name),
        cover_url: (!slim).then_some(cover_url),
        mtime: (!slim).then_some(title.mtime),
        parents,
    })
}

pub(super) fn title_parent_summaries(
    library: &crate::library::Library,
    title: &crate::library::Title,
) -> Vec<MangoTitleParent> {
    library
        .parent_titles(title)
        .into_iter()
        .map(|parent| MangoTitleParent {
            title: parent.title.clone(),
            id: parent.id.clone(),
        })
        .collect()
}

#[derive(Clone, Copy)]
pub(super) struct TitleResponseOptions {
    pub(super) depth: i32,
    pub(super) include_percentages: bool,
    pub(super) slim: bool,
    pub(super) sort_context: Option<(SortMethod, bool)>,
}

pub(super) async fn mango_title_response(
    state: &AppState,
    title: &crate::library::Title,
    info: &crate::library::metadata::TitleInfo,
    cache: &crate::library::metadata::MetadataStore,
    username: &str,
    parents: Vec<MangoTitleParent>,
    options: TitleResponseOptions,
) -> Result<MangoTitleResponse> {
    let TitleResponseOptions {
        depth,
        include_percentages,
        slim,
        sort_context,
    } = options;
    let summary = mango_title_summary(state, title, info, parents.clone(), slim).await?;
    if depth == 0 {
        return Ok(MangoTitleResponse {
            title: summary,
            titles: None,
            entries: None,
            title_percentages: None,
            entry_percentages: None,
        });
    }

    let (sort_method, ascending) = sort_context.unwrap_or_else(|| {
        info.get_sort_by(username)
            .map(|(method, ascending)| (SortMethod::parse(&method), ascending))
            .unwrap_or((SortMethod::Auto, true))
    });
    let mut nested_titles = Vec::with_capacity(title.nested_titles.len());
    let mut nested_order = Vec::with_capacity(title.nested_titles.len());
    for nested in &title.nested_titles {
        let sort_title = state
            .storage
            .get_title_sort_title(&nested.id)
            .await?
            .unwrap_or_else(|| nested.title.clone());
        let percentage = title_progress_fraction(nested, cache, username);
        nested_order.push((nested, sort_title, percentage));
    }
    nested_order.sort_by(
        |(left, left_sort, left_progress), (right, right_sort, right_progress)| {
            compare_title_keys(
                TitleSortKey {
                    name: left_sort,
                    mtime: left.mtime,
                    progress: *left_progress,
                },
                TitleSortKey {
                    name: right_sort,
                    mtime: right.mtime,
                    progress: *right_progress,
                },
                SortOptions {
                    method: sort_method,
                    ascending: true,
                },
                TitleNameOrder::Numeric,
            )
        },
    );
    if !ascending {
        nested_order.reverse();
    }
    let mut title_percentages = Vec::with_capacity(title.nested_titles.len());
    let mut child_parents = parents;
    child_parents.push(MangoTitleParent {
        title: title.title.clone(),
        id: title.id.clone(),
    });
    for (nested, _, percentage) in nested_order {
        let nested_info = cache.cached(&nested.path).unwrap_or_default();
        title_percentages.push(percentage);
        nested_titles.push(
            Box::pin(mango_title_response(
                state,
                nested,
                &nested_info,
                cache,
                username,
                child_parents.clone(),
                TitleResponseOptions {
                    depth: if depth > 0 { depth - 1 } else { depth },
                    sort_context: Some((sort_method, ascending)),
                    ..options
                },
            ))
            .await?,
        );
    }

    let entries_with_sort_title = sorted_entries(
        &state.storage,
        title,
        info,
        username,
        SortOptions {
            method: sort_method,
            ascending,
        },
        EntryOrdering::Catalog,
    )
    .await?;
    let mut entries = Vec::with_capacity(title.entries.len());
    let mut entry_percentages = Vec::with_capacity(title.entries.len());
    for (entry, sort_title) in entries_with_sort_title {
        let progress = info.get_progress(username, &entry.title).unwrap_or(0);
        entry_percentages.push(entry_progress_fraction(progress, entry.pages));
        entries.push(
            mango_entry_response(state, title, entry, info, Some(sort_title.as_str()), slim)
                .await?,
        );
    }

    Ok(MangoTitleResponse {
        title: summary,
        titles: Some(nested_titles),
        entries: Some(entries),
        title_percentages: include_percentages.then_some(title_percentages),
        entry_percentages: include_percentages.then_some(entry_percentages),
    })
}
