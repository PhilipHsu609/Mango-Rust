use askama::Template;
use axum::{
    extract::{Path, State},
    response::{Html, IntoResponse, Redirect, Response},
};

use crate::{
    auth::Username,
    error::{Error, Result},
    library::{
        ordering::{sort_entries, EntryOrdering, SortOptions},
        Entry, SortMethod, Title, TitleInfo,
    },
    routes::{
        cards::{title_name, EntryCard},
        presentation::render_error,
    },
    AppState,
};

/// How many other entries to offer at the end of an entry.
const MORE_ENTRIES: usize = 3;

/// Reader page template
#[derive(Template)]
#[template(path = "reader.html")]
struct ReaderTemplate {
    title_id: String,
    title_name: String,
    entry_id: String,
    entry: EntryCard,
    current_page: usize,
    entries: Vec<EntryCard>,
    more: Vec<EntryCard>,
    exit_url: String,
}

#[derive(Template)]
#[template(path = "reader-error.html")]
struct ReaderErrorTemplate {
    nav: crate::routes::presentation::NavigationState,
    entry_path: String,
    err_msg: String,
    next_entry_url: Option<String>,
    exit_url: String,
}

async fn ordered_entries<'a>(
    state: &AppState,
    title: &'a Title,
    info: &TitleInfo,
    username: &str,
) -> Result<Vec<(&'a Entry, String)>> {
    let (sort_method, ascending) = info
        .get_sort_by(username)
        .map(|(method, ascending)| (SortMethod::parse(&method), ascending))
        .unwrap_or((SortMethod::Auto, true));
    let mut ordered_entries = Vec::with_capacity(title.entries.len());
    for item in &title.entries {
        let sort_title = state
            .storage
            .get_entry_sort_title(&item.id)
            .await?
            .unwrap_or_else(|| item.title.clone());
        ordered_entries.push((item, sort_title));
    }
    sort_entries(
        &mut ordered_entries,
        info,
        username,
        SortOptions {
            method: sort_method,
            ascending,
        },
        EntryOrdering::Reader,
    );
    Ok(ordered_entries)
}

/// Entries to offer after the current one: the ones that follow it first, so a
/// series continues with its next volume, and unfinished ones before finished.
fn more_entries(entries: &[EntryCard], current: usize) -> Vec<EntryCard> {
    let following = || {
        entries[current + 1..]
            .iter()
            .chain(&entries[..current])
            .filter(|entry| entry.error.is_none())
    };
    following()
        .filter(|entry| !entry.finished())
        .chain(following().filter(|entry| entry.finished()))
        .take(MORE_ENTRIES)
        .cloned()
        .collect()
}

/// GET /reader/{title_id}/{entry_id}/{page} - Display reader for an entry page
/// Returns: HTML page with reader interface, entry content, and navigation
pub async fn reader(
    State(state): State<AppState>,
    Path((title_id, entry_id, page)): Path<(String, String, usize)>,
    Username(username): Username,
) -> Result<Html<String>> {
    // Get library read lock
    let lib = state.library.load();

    // Find the title
    let title = lib
        .get_title(&title_id)
        .ok_or_else(|| Error::NotFound(format!("Title not found: {}", title_id)))?;

    // Find the entry within the title
    let entry = lib
        .get_entry(&title_id, &entry_id)
        .ok_or_else(|| Error::NotFound(format!("Entry not found: {}", entry_id)))?;

    let total_pages = entry.pages;

    // Validate page number (1-indexed)
    if page < 1 || page > total_pages {
        return Err(Error::NotFound(format!(
            "Page {} not found (valid: 1-{})",
            page, total_pages
        )));
    }

    let info = lib.metadata().read(&title.path).await?;
    let ordered_entries = ordered_entries(&state, title, &info, &username).await?;

    let entries: Vec<EntryCard> = ordered_entries
        .iter()
        .map(|(item, _)| EntryCard::new(title, item, &info, &username))
        .collect();
    let current = entries
        .iter()
        .position(|item| item.id == entry_id)
        .ok_or_else(|| Error::NotFound(format!("Entry not found: {}", entry_id)))?;

    let template = ReaderTemplate {
        title_name: title_name(title, &info),
        entry: entries[current].clone(),
        current_page: page,
        more: more_entries(&entries, current),
        entries,
        exit_url: format!("/book/{}", title.id),
        title_id,
        entry_id,
    };

    Ok(Html(template.render().map_err(render_error)?))
}

/// GET /reader/{title_id}/{entry_id} - Continue reading from saved progress
/// Displays an archive error instead of redirecting when the entry cannot be read.
pub async fn reader_continue(
    State(state): State<AppState>,
    Path((title_id, entry_id)): Path<(String, String)>,
    Username(username): Username,
) -> Result<Response> {
    // Get library read lock
    let lib = state.library.load();

    // Find the title
    let title = lib
        .get_title(&title_id)
        .ok_or_else(|| Error::NotFound(format!("Title not found: {}", title_id)))?;

    // Find the entry within the title
    let entry = lib
        .get_entry(&title_id, &entry_id)
        .ok_or_else(|| Error::NotFound(format!("Entry not found: {}", entry_id)))?;

    if let Some(err_msg) = &entry.err_msg {
        let info = lib.metadata().read(&title.path).await?;
        let ordered = ordered_entries(&state, title, &info, &username).await?;
        let next_entry_url = ordered
            .iter()
            .position(|(item, _)| item.id == entry_id)
            .and_then(|index| ordered.get(index + 1))
            .map(|(item, _)| format!("/reader/{}/{}", title_id, item.id));
        let template = ReaderErrorTemplate {
            nav: crate::routes::presentation::NavigationState {
                home_active: false,
                library_active: false,
                tags_active: false,
                admin_active: false,
                is_admin: state.storage.is_admin(&username).await?,
            },
            entry_path: entry.path.display().to_string(),
            err_msg: err_msg.clone(),
            next_entry_url,
            exit_url: format!("/book/{}", title.id),
        };
        return Ok(Html(template.render().map_err(render_error)?).into_response());
    }

    let total_pages = entry.pages;

    // Load the user's progress
    let progress_page = match lib.metadata().read(&title.path).await {
        Ok(info) => info.get_progress(&username, &entry.title).unwrap_or(0),
        Err(e) => {
            tracing::error!(
                "Failed to load progress for user '{}' entry '{}': {}. Starting from beginning.",
                username,
                entry_id,
                e
            );
            0
        }
    };

    // If not started (0) or finished (>= total_pages), start from page 1
    // Otherwise, continue from saved progress (clamped to at least 1)
    let page = if progress_page == 0 || progress_page >= total_pages as i32 {
        1
    } else {
        progress_page.max(1)
    };

    Ok(Redirect::to(&format!("/reader/{}/{}/{}", title_id, entry_id, page)).into_response())
}

#[cfg(test)]
mod tests {
    use super::{more_entries, EntryCard};

    fn entries(finished: &[bool]) -> Vec<EntryCard> {
        finished
            .iter()
            .enumerate()
            .map(|(index, &finished)| EntryCard {
                id: index.to_string(),
                title_id: String::new(),
                title_name: String::new(),
                name: index.to_string(),
                labels: Vec::new(),
                path: String::new(),
                pages: 10,
                progress: if finished { 10 } else { 0 },
                cover_url: String::new(),
                error: None,
            })
            .collect()
    }

    fn names(finished: &[bool], current: usize) -> Vec<String> {
        more_entries(&entries(finished), current)
            .into_iter()
            .map(|entry| entry.name)
            .collect()
    }

    #[test]
    fn suggestions_start_with_the_next_unfinished_entry_and_skip_the_current_one() {
        assert_eq!(names(&[false; 5], 1), ["2", "3", "4"]);
        assert_eq!(names(&[false; 5], 4), ["0", "1", "2"]);
        assert_eq!(
            names(&[false, true, false, true, false], 2),
            ["4", "0", "3"]
        );
        assert!(names(&[true], 0).is_empty());

        let mut with_broken = entries(&[false; 3]);
        with_broken[1].error = Some("broken".to_string());
        assert_eq!(more_entries(&with_broken, 0)[0].name, "2");
    }
}
