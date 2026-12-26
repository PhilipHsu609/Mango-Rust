use askama::Template;
use axum::{
    extract::{Path, Query, State},
    response::Html,
};
use serde::Deserialize;

use crate::{
    auth::User,
    error::{Error, Result},
    library::{
        ordering::{
            compare_title_keys, sort_entries, EntryOrdering, SortOptions, TitleNameOrder,
            TitleSortKey,
        },
        reading::title_progress_percent,
        Library, SortMethod, Title,
    },
    routes::{
        cards::{count, title_cover, title_name, EntryCard, TitleCard},
        presentation::{render_error, sort_choices, NavigationState, SortChoice},
    },
    AppState,
};

/// Query parameters for book page
#[derive(Deserialize)]
pub struct BookParams {
    pub sort: Option<String>,
    pub ascend: Option<String>,
}

const SORT_OPTIONS: [(&str, &str); 5] = [
    ("auto", "Automatic"),
    ("title", "Name"),
    ("time_modified", "Date modified"),
    ("time_added", "Date added"),
    ("progress", "Progress"),
];

/// A title's contents, in the user's sort order.
struct TitleView {
    id: String,
    name: String,
    /// Titles from the library root down to the direct parent, as (ID, name).
    parents: Vec<(String, String)>,
    titles: Vec<TitleCard>,
    entries: Vec<EntryCard>,
}

impl TitleView {
    fn summary(&self) -> String {
        let mut parts = Vec::new();
        if !self.titles.is_empty() {
            parts.push(count(self.titles.len(), "title", "titles"));
        }
        if !self.entries.is_empty() || self.titles.is_empty() {
            parts.push(count(self.entries.len(), "entry", "entries"));
        }
        let read = self.entries.iter().filter(|entry| entry.finished()).count();
        if read > 0 {
            parts.push(format!("{read} read"));
        }
        parts.join(" · ")
    }
}

/// Title page template
#[derive(Template)]
#[template(path = "book.html")]
struct BookTemplate {
    nav: NavigationState,
    title: TitleView,
    tags: Vec<TagLink>,
    sort_choices: Vec<SortChoice>,
}

struct TagLink {
    name: String,
    encoded: String,
}

/// The title sheet over the library
#[derive(Template)]
#[template(path = "partials/title-sheet.html")]
struct TitleSheetTemplate {
    title: TitleView,
}

fn find_title<'a>(lib: &'a Library, title_id: &str) -> Result<&'a Title> {
    lib.get_title(title_id)
        .ok_or_else(|| Error::NotFound(format!("Title not found: {}", title_id)))
}

async fn title_view(
    state: &AppState,
    lib: &Library,
    title: &Title,
    username: &str,
    options: SortOptions,
) -> Result<TitleView> {
    let info = lib.metadata().read(&title.path).await?;

    let mut parents = Vec::new();
    let mut parent_id = title.parent_id.as_deref();
    while let Some(parent) = parent_id.and_then(|id| lib.get_title(id)) {
        let parent_info = lib.metadata().read(&parent.path).await?;
        parents.push((parent.id.clone(), title_name(parent, &parent_info)));
        parent_id = parent.parent_id.as_deref();
    }
    parents.reverse();

    let mut nested = Vec::with_capacity(title.nested_titles.len());
    for child in &title.nested_titles {
        let sort_title = state
            .storage
            .get_title_sort_title(&child.id)
            .await?
            .unwrap_or_else(|| child.title.clone());
        let progress = title_progress_percent(child, lib.metadata(), username).await?;
        nested.push((child, sort_title, f64::from(progress)));
    }
    nested.sort_by(|left, right| {
        let [left, right] = [left, right].map(|(title, sort_title, progress)| TitleSortKey {
            name: sort_title,
            mtime: title.mtime,
            progress: *progress,
        });
        let by_method = SortOptions {
            method: options.method,
            ascending: true,
        };
        compare_title_keys(left, right, by_method, TitleNameOrder::Natural)
    });
    if !options.ascending {
        nested.reverse();
    }
    let mut titles = Vec::with_capacity(nested.len());
    for (child, _, progress) in nested {
        let mut card = TitleCard::new(child, &*lib.metadata().read(&child.path).await?);
        card.finished = progress >= 100.0;
        titles.push(card);
    }

    let mut entries = Vec::with_capacity(title.entries.len());
    for entry in &title.entries {
        let sort_title = state
            .storage
            .get_entry_sort_title(&entry.id)
            .await?
            .unwrap_or_else(|| entry.title.clone());
        entries.push((entry, sort_title));
    }
    sort_entries(&mut entries, &info, username, options, EntryOrdering::Book);

    Ok(TitleView {
        id: title.id.clone(),
        name: title_name(title, &info),
        parents,
        titles,
        entries: entries
            .into_iter()
            .map(|(entry, _)| EntryCard::new(title, entry, &info, username))
            .collect(),
    })
}

/// GET /book/:id - Title page
pub async fn get_book(
    State(state): State<AppState>,
    Path(title_id): Path<String>,
    Query(params): Query<BookParams>,
    user: User,
) -> Result<Html<String>> {
    let lib = state.library.load_full();
    let title = find_title(&lib, &title_id)?;
    let (method, ascending) = lib
        .metadata()
        .get_and_save_sort(
            &title.path,
            &user.username,
            params.sort.as_deref(),
            params.ascend.as_deref(),
        )
        .await?;
    let options = SortOptions {
        method: SortMethod::parse(&method),
        ascending,
    };
    let template = BookTemplate {
        nav: NavigationState::library().with_admin(user.is_admin),
        title: title_view(&state, &lib, title, &user.username, options).await?,
        tags: state
            .storage
            .get_title_tags(&title_id)
            .await?
            .into_iter()
            .map(|name| TagLink {
                encoded: percent_encoding::percent_encode(
                    name.as_bytes(),
                    percent_encoding::NON_ALPHANUMERIC,
                )
                .to_string(),
                name,
            })
            .collect(),
        sort_choices: sort_choices(&SORT_OPTIONS, &method, ascending),
    };
    Ok(Html(template.render().map_err(render_error)?))
}

/// GET /book/:id/sheet - The title's contents as an HTML fragment
pub async fn title_sheet(
    State(state): State<AppState>,
    Path(title_id): Path<String>,
    user: User,
) -> Result<Html<String>> {
    let lib = state.library.load_full();
    let title = find_title(&lib, &title_id)?;
    let info = lib.metadata().read(&title.path).await?;
    let (method, ascending) = info
        .get_sort_by(&user.username)
        .unwrap_or_else(|| ("auto".to_string(), true));
    let options = SortOptions {
        method: SortMethod::parse(&method),
        ascending,
    };
    let template = TitleSheetTemplate {
        title: title_view(&state, &lib, title, &user.username, options).await?,
    };
    Ok(Html(template.render().map_err(render_error)?))
}

/// What the edit form shows for a title or entry.
struct EditForm {
    title_id: String,
    entry_id: Option<String>,
    display_name: String,
    file_name: String,
    sort_title: String,
    cover_url: String,
}

/// A name set by an admin. Clearing a name stores the file name, so that counts as none.
fn set_name(name: Option<&String>, file_name: &str) -> String {
    name.filter(|name| *name != file_name)
        .cloned()
        .unwrap_or_default()
}

#[derive(Template)]
#[template(path = "partials/title-options.html")]
struct TitleOptionsTemplate {
    is_admin: bool,
    name: String,
    edit: EditForm,
    tags: Vec<String>,
    all_tags: Vec<String>,
}

/// GET /book/:id/options - The title's options sheet as an HTML fragment
pub async fn title_options(
    State(state): State<AppState>,
    Path(title_id): Path<String>,
    user: User,
) -> Result<Html<String>> {
    let lib = state.library.load_full();
    let title = find_title(&lib, &title_id)?;
    let info = lib.metadata().read(&title.path).await?;
    let template = TitleOptionsTemplate {
        is_admin: user.is_admin,
        name: title_name(title, &info),
        edit: EditForm {
            entry_id: None,
            display_name: set_name(Some(&info.display_name), &title.title),
            file_name: title.title.clone(),
            sort_title: state
                .storage
                .get_title_sort_title(&title_id)
                .await?
                .unwrap_or_default(),
            cover_url: title_cover(title, &info),
            title_id: title_id.clone(),
        },
        tags: state.storage.get_title_tags(&title_id).await?,
        all_tags: state.storage.list_tags().await?,
    };
    Ok(Html(template.render().map_err(render_error)?))
}

#[derive(Template)]
#[template(path = "partials/entry-options.html")]
struct EntryOptionsTemplate {
    is_admin: bool,
    entry: EntryCard,
    edit: EditForm,
}

/// GET /book/:id/:eid/options - An entry's options sheet as an HTML fragment
pub async fn entry_options(
    State(state): State<AppState>,
    Path((title_id, entry_id)): Path<(String, String)>,
    user: User,
) -> Result<Html<String>> {
    let lib = state.library.load_full();
    let title = find_title(&lib, &title_id)?;
    let entry = title
        .entries
        .iter()
        .find(|entry| entry.id == entry_id)
        .ok_or_else(|| Error::NotFound(format!("Entry not found: {}", entry_id)))?;
    let info = lib.metadata().read(&title.path).await?;
    let card = EntryCard::new(title, entry, &info, &user.username);
    let template = EntryOptionsTemplate {
        is_admin: user.is_admin,
        edit: EditForm {
            display_name: set_name(info.entry_display_name.get(&entry.title), &entry.title),
            file_name: entry.title.clone(),
            sort_title: state
                .storage
                .get_entry_sort_title(&entry_id)
                .await?
                .unwrap_or_default(),
            cover_url: card.cover_url.clone(),
            title_id,
            entry_id: Some(entry_id),
        },
        entry: card,
    };
    Ok(Html(template.render().map_err(render_error)?))
}
