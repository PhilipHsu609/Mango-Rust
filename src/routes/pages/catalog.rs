use askama::Template;
use axum::{
    extract::{Path, Query, State},
    response::Html,
};

use crate::{
    auth::User,
    error::Result,
    library::{
        ordering::{compare_title_keys, SortOptions, TitleSortKey},
        reading::title_progress_percent,
        Library, SortMethod, Title,
    },
    routes::{
        cards::{EntryCard, TitleCard},
        presentation::{
            keywords, render_error, sort_choices, work_name, NavigationState, SortChoice,
        },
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

const SORT_OPTIONS: [(&str, &str); 4] = [
    ("auto", "Automatic"),
    ("title", "Name"),
    ("time_modified", "Date modified"),
    ("progress", "Progress"),
];

/// Cards for `titles`, sorted for `username`.
async fn title_cards(
    state: &AppState,
    lib: &Library,
    titles: Vec<&Title>,
    username: &str,
    options: SortOptions,
) -> Result<Vec<TitleCard>> {
    let sort_titles = state.storage.get_title_sort_titles().await?;
    let mut cards = Vec::new();
    for title in titles {
        let progress = title_progress_percent(title, lib.metadata(), username)
            .await
            .unwrap_or(0.0);
        let info = lib.metadata().read(&title.path).await?;
        let mut card = TitleCard::new(title, &info);
        card.finished = progress >= 100.0;
        cards.push((title, card, f64::from(progress)));
    }
    cards.sort_by(|left, right| {
        let [left, right] = [left, right].map(|(title, _, progress)| TitleSortKey {
            name: sort_titles.get(&title.id).unwrap_or(&title.title),
            mtime: title.mtime,
            progress: *progress,
        });
        compare_title_keys(left, right, options)
    });
    Ok(cards.into_iter().map(|(_, card, _)| card).collect())
}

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

    let options = SortOptions {
        method: SortMethod::parse(&sort_method),
        ascending,
    };
    let template = LibraryTemplate {
        nav: NavigationState::library().with_admin(user.is_admin),
        titles: title_cards(&state, &lib, lib.get_titles(), &user.username, options).await?,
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
                    .map_or_else(|| work_name(&entry.title), String::clone);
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
    /// Words in file names, so these count entries.
    keywords: Vec<TagWithCount>,
}

struct TagWithCount {
    tag: String,
    encoded_tag: String,
    count: usize,
}

impl TagWithCount {
    fn new(tag: String, count: usize) -> Self {
        Self {
            encoded_tag: percent_encoding::percent_encode(
                tag.as_bytes(),
                percent_encoding::NON_ALPHANUMERIC,
            )
            .to_string(),
            tag,
            count,
        }
    }
}

/// GET /tags - List all tags with their usage counts
pub async fn list_tags_page(State(state): State<AppState>, user: User) -> Result<Html<String>> {
    let storage = &state.storage;
    let tags = storage.list_tags().await?;

    // Count titles for each tag and prepare display data
    let mut tags_with_counts = Vec::new();
    for tag in tags {
        let count = storage.get_tag_titles(&tag).await?.len();
        tags_with_counts.push(TagWithCount::new(tag, count));
    }

    // Mango orders tags by descending count, then case-sensitive tag name.
    tags_with_counts.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.tag.cmp(&b.tag)));

    let lib = state.library.load_full();
    let mut entries_by_keyword = std::collections::BTreeMap::new();
    for entry in lib
        .all_titles()
        .into_iter()
        .flat_map(|title| &title.entries)
    {
        for keyword in keywords(&entry.title) {
            *entries_by_keyword.entry(keyword).or_default() += 1;
        }
    }
    let template = TagsTemplate {
        nav: NavigationState::tags().with_admin(user.is_admin),
        tags: tags_with_counts,
        keywords: entries_by_keyword
            .into_iter()
            .map(|(keyword, count)| TagWithCount::new(keyword.to_string(), count))
            .collect(),
    };
    Ok(Html(template.render().map_err(render_error)?))
}

#[derive(Template)]
#[template(path = "tag.html")]
struct TagTemplate {
    nav: NavigationState,
    tag: String,
    titles: Vec<TitleCard>,
    sort_choices: Vec<SortChoice>,
}

/// GET /tags/:tag - Titles with this tag
pub async fn view_tag_page(
    State(state): State<AppState>,
    Path(tag): Path<String>,
    Query(params): Query<SortParams>,
    user: User,
) -> Result<Html<String>> {
    let lib = state.library.load_full();
    let title_ids = state.storage.get_tag_titles(&tag).await?;
    if title_ids.is_empty() {
        return Err(crate::error::Error::NotFound(format!(
            "Tag '{}' not found",
            tag
        )));
    }

    let (method, ascending) =
        SortMethod::from_params(params.sort.as_deref(), params.ascend.as_deref());
    let titles = title_ids
        .iter()
        .filter_map(|id| lib.get_title(id))
        .collect();
    let options = SortOptions { method, ascending };
    let template = TagTemplate {
        nav: NavigationState::tags().with_admin(user.is_admin),
        tag,
        titles: title_cards(&state, &lib, titles, &user.username, options).await?,
        sort_choices: sort_choices(
            &SORT_OPTIONS,
            params.sort.as_deref().unwrap_or("auto"),
            ascending,
        ),
    };
    Ok(Html(template.render().map_err(render_error)?))
}

#[derive(Template)]
#[template(path = "keyword.html")]
struct KeywordTemplate {
    nav: NavigationState,
    name: String,
    entries: Vec<EntryCard>,
}

/// GET /keywords/:name - Entries with this keyword in their file name
pub async fn view_keyword_page(
    State(state): State<AppState>,
    Path(name): Path<String>,
    user: User,
) -> Result<Html<String>> {
    let lib = state.library.load_full();
    let mut entries = Vec::new();
    for title in lib.all_titles() {
        let info = lib.metadata().read(&title.path).await?;
        for entry in &title.entries {
            if keywords(&entry.title).any(|keyword| keyword == name) {
                entries.push(EntryCard::new(title, entry, &info, &user.username));
            }
        }
    }
    if entries.is_empty() {
        return Err(crate::error::Error::NotFound(format!(
            "No entries with '{name}'"
        )));
    }
    let template = KeywordTemplate {
        nav: NavigationState::tags().with_admin(user.is_admin),
        name,
        entries,
    };
    Ok(Html(template.render().map_err(render_error)?))
}
