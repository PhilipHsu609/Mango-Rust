use askama::Template;
use axum::{
    extract::{Path, Query, State},
    response::Html,
};

use crate::{
    auth::User,
    error::Result,
    library::{
        ordering::{compare_title_keys, SortOptions, TitleNameOrder, TitleSortKey},
        reading::title_progress_percent,
        SortMethod,
    },
    routes::{
        cards::{EntryCard, TitleCard},
        presentation::{render_error, sort_choices, split_entry_name, NavigationState, SortChoice},
    },
    AppState,
};

/// Query parameters for sorting.
#[derive(serde::Deserialize)]
pub struct SortParams {
    /// Optional sort method (title, modified, auto, progress).
    pub sort: Option<String>,
    /// Optional ascend flag (1 for ascending, 0 for descending).
    pub ascend: Option<String>,
}

/// Title data for the tag template
#[derive(serde::Serialize)]
struct TitleData {
    id: String,
    name: String,
    display_name: String,
    cover_url: String,
    sort_title: Option<String>,
    mtime: i64,
    entry_count: usize,
    progress: f32,
    progress_display: String,
}

const SORT_OPTIONS: [(&str, &str); 4] = [
    ("auto", "Automatic"),
    ("title", "Name"),
    ("time_modified", "Date modified"),
    ("progress", "Progress"),
];

/// Library page template
#[derive(Template)]
#[template(path = "library.html")]
struct LibraryTemplate {
    nav: NavigationState,
    titles: Vec<TitleCard>,
    sort_choices: Vec<SortChoice>,
}

/// GET /library - All titles
pub async fn library(
    State(state): State<AppState>,
    Query(params): Query<SortParams>,
    user: User,
) -> Result<Html<String>> {
    let lib = state.library.load_full();
    let (sort_method, ascending) = lib
        .metadata()
        .get_and_save_sort(
            lib.path(),
            &user.username,
            params.sort.as_deref(),
            params.ascend.as_deref(),
        )
        .await?;

    let sort_titles = state.storage.get_title_sort_titles().await?;
    let mut titles = Vec::new();
    for title in lib.get_titles() {
        let progress = title_progress_percent(title, lib.metadata(), &user.username)
            .await
            .unwrap_or(0.0);
        let info = lib.metadata().read(&title.path).await?;
        let mut card = TitleCard::new(title, &info);
        card.finished = progress >= 100.0;
        titles.push((title, card, f64::from(progress)));
    }
    let options = SortOptions {
        method: SortMethod::parse(&sort_method),
        ascending,
    };
    titles.sort_by(|left, right| {
        let [left, right] = [left, right].map(|(title, _, progress)| TitleSortKey {
            name: sort_titles.get(&title.id).unwrap_or(&title.title),
            mtime: title.mtime,
            progress: *progress,
        });
        compare_title_keys(left, right, options, TitleNameOrder::Natural)
    });

    let template = LibraryTemplate {
        nav: NavigationState::library().with_admin(user.is_admin),
        titles: titles.into_iter().map(|(_, card, _)| card).collect(),
        sort_choices: sort_choices(&SORT_OPTIONS, &sort_method, ascending),
    };
    Ok(Html(template.render().map_err(render_error)?))
}

/// How many matching entries the library search shows.
const SEARCH_LIMIT: usize = 60;

#[derive(serde::Deserialize)]
pub struct SearchParams {
    q: String,
}

#[derive(Template)]
#[template(path = "partials/entry-results.html")]
struct EntryResultsTemplate {
    entries: Vec<EntryCard>,
    total: usize,
}

/// GET /library/entries - Entries whose name contains `q`, as an HTML fragment
pub async fn search_entries(
    State(state): State<AppState>,
    Query(params): Query<SearchParams>,
    user: User,
) -> Result<Html<String>> {
    let query = params.q.trim().to_lowercase();
    let lib = state.library.load_full();
    let mut entries = Vec::new();
    let mut total = 0;
    if !query.is_empty() {
        for title in lib.all_titles() {
            let info = lib.metadata().read(&title.path).await?;
            for entry in &title.entries {
                // Match what the card shows, not the creator repeated in the file name.
                let name = info
                    .entry_display_name
                    .get(&entry.title)
                    .filter(|name| !name.is_empty())
                    .map_or_else(|| split_entry_name(&entry.title).0, String::as_str);
                if name.to_lowercase().contains(&query) {
                    total += 1;
                    if entries.len() < SEARCH_LIMIT {
                        entries.push(EntryCard::new(title, entry, &info, &user.username));
                    }
                }
            }
        }
    }
    let template = EntryResultsTemplate { entries, total };
    Ok(Html(template.render().map_err(render_error)?))
}

// ========== Tags Page Handlers ==========

#[derive(Template)]
#[template(path = "tags.html")]
struct TagsTemplate {
    nav: NavigationState,
    tags: Vec<TagWithCount>,
}

#[derive(serde::Serialize)]
struct TagWithCount {
    tag: String,
    encoded_tag: String,
    count: usize,
}

/// GET /tags - List all tags with their usage counts
pub async fn list_tags_page(State(state): State<AppState>, user: User) -> Result<Html<String>> {
    let storage = &state.storage;
    let tags = storage.list_tags().await?;

    // Count titles for each tag and prepare display data
    let mut tags_with_counts = Vec::new();
    for tag in tags {
        let title_ids = storage.get_tag_titles(&tag).await?;
        let count = title_ids.len();

        // URL-encode the tag for links
        let encoded_tag =
            percent_encoding::percent_encode(tag.as_bytes(), percent_encoding::NON_ALPHANUMERIC)
                .to_string();

        tags_with_counts.push(TagWithCount {
            tag,
            encoded_tag,
            count,
        });
    }

    // Mango orders tags by descending count, then case-sensitive tag name.
    tags_with_counts.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.tag.cmp(&b.tag)));

    let template = TagsTemplate {
        nav: NavigationState::tags().with_admin(user.is_admin),
        tags: tags_with_counts,
    };
    Ok(Html(template.render().map_err(render_error)?))
}

#[derive(Template)]
#[template(path = "tag.html")]
struct TagTemplate {
    nav: NavigationState,
    tag: String,
    title_count: usize,
    titles: Vec<TitleData>,
    sort_name_asc: bool,
    sort_name_desc: bool,
    sort_time_asc: bool,
    sort_time_desc: bool,
    sort_progress_asc: bool,
    sort_progress_desc: bool,
}

/// GET /tags/:tag - Show filtered library view for a specific tag
pub async fn view_tag_page(
    State(state): State<AppState>,
    Path(tag): Path<String>,
    Query(params): Query<SortParams>,
    user: User,
) -> Result<Html<String>> {
    let storage = &state.storage;
    let lib = state.library.load();

    // Get all title IDs with this tag
    let title_ids = storage.get_tag_titles(&tag).await?;

    if title_ids.is_empty() {
        return Err(crate::error::Error::NotFound(format!(
            "Tag '{}' not found",
            tag
        )));
    }

    // Get title objects for these IDs
    let mut titles: Vec<TitleData> = title_ids
        .iter()
        .filter_map(|id| {
            lib.get_title(id).map(|title| TitleData {
                id: title.id.clone(),
                name: title.title.clone(),
                display_name: title.title.clone(),
                cover_url: title
                    .entries
                    .first()
                    .map(|entry| format!("/api/cover/{}/{}", title.id, entry.id))
                    .unwrap_or_else(|| "/static/img/placeholder.png".to_string()),
                sort_title: None,
                mtime: title.mtime,
                entry_count: title.entries.len(),
                progress: 0.0,
                progress_display: String::from("0.0"),
            })
        })
        .collect();

    // Load progress for each title
    for title_data in &mut titles {
        let title = lib.get_title(&title_data.id).unwrap();
        let info = lib.metadata().read(&title.path).await?;
        title_data.display_name = if info.display_name.is_empty() {
            title.title.clone()
        } else {
            info.display_name.clone()
        };
        if !info.cover_url.is_empty() {
            title_data.cover_url = info.cover_url.clone();
        }
        title_data.sort_title = state.storage.get_title_sort_title(&title.id).await?;
        let progress_pct = title_progress_percent(title, lib.metadata(), &user.username).await?;
        title_data.progress = progress_pct;
        title_data.progress_display = format!("{:.1}", progress_pct);
    }

    // Determine sort method
    let (sort_method, ascending) =
        crate::library::SortMethod::from_params(params.sort.as_deref(), params.ascend.as_deref());

    titles.sort_by(|left, right| {
        compare_title_keys(
            TitleSortKey {
                name: left.sort_title.as_deref().unwrap_or(&left.name),
                mtime: left.mtime,
                progress: f64::from(left.progress),
            },
            TitleSortKey {
                name: right.sort_title.as_deref().unwrap_or(&right.name),
                mtime: right.mtime,
                progress: f64::from(right.progress),
            },
            SortOptions {
                method: sort_method,
                ascending,
            },
            TitleNameOrder::Natural,
        )
    });

    // Determine which sort option is active
    let (
        sort_name_asc,
        sort_name_desc,
        sort_time_asc,
        sort_time_desc,
        sort_progress_asc,
        sort_progress_desc,
    ) = match (sort_method, ascending) {
        (crate::library::SortMethod::Name, true)
        | (crate::library::SortMethod::TimeAdded, true) => {
            (true, false, false, false, false, false)
        }
        (crate::library::SortMethod::Name, false)
        | (crate::library::SortMethod::TimeAdded, false) => {
            (false, true, false, false, false, false)
        }
        (crate::library::SortMethod::TimeModified, true) => {
            (false, false, true, false, false, false)
        }
        (crate::library::SortMethod::TimeModified, false) => {
            (false, false, false, true, false, false)
        }
        (crate::library::SortMethod::Progress, true) => (false, false, false, false, true, false),
        (crate::library::SortMethod::Progress, false) => (false, false, false, false, false, true),
        (crate::library::SortMethod::Auto, true) => (true, false, false, false, false, false),
        (crate::library::SortMethod::Auto, false) => (false, true, false, false, false, false),
    };

    let template = TagTemplate {
        nav: NavigationState::tags().with_admin(user.is_admin),
        tag,
        title_count: titles.len(),
        titles,
        sort_name_asc,
        sort_name_desc,
        sort_time_asc,
        sort_time_desc,
        sort_progress_asc,
        sort_progress_desc,
    };

    Ok(Html(template.render().map_err(render_error)?))
}
