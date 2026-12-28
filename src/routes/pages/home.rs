use std::cmp::Reverse;

use askama::Template;
use axum::{extract::State, response::Html};
use rand::seq::SliceRandom;

use crate::{
    auth::User,
    error::Result,
    library::reading::{
        can_start_reading, group_recent_entries, title_progress_percent, RecentEntry,
        StartReadingProfile,
    },
    routes::{
        cards::{EntryCard, TitleCard},
        presentation::{render_error, NavigationState},
    },
    AppState,
};

const CONTINUE_LIMIT: usize = 12;
/// Enough to reach the right edge of a wide screen.
const ROW_LIMIT: usize = 24;
const RECENT_SECONDS: i64 = 30 * 24 * 60 * 60;

/// A card in one of the home rows.
enum HomeCard {
    Entry(EntryCard),
    /// Several entries added to one title at about the same time.
    NewEntries(TitleCard, usize),
    /// A title without entries of its own.
    Title(TitleCard),
}

/// Home page template
#[derive(Template)]
#[template(path = "home.html")]
struct HomeTemplate {
    nav: NavigationState,
    empty_library: bool,
    library_path: String,
    config_path: String,
    scan_interval: u32,
    continue_reading: Vec<EntryCard>,
    recently_added: Vec<HomeCard>,
    start_reading: Vec<HomeCard>,
}

/// GET / - Home page with Continue reading, Recently added, and Not started yet
pub async fn home(State(state): State<AppState>, user: User) -> Result<Html<String>> {
    let lib = state.library.load_full();
    let titles = lib.all_titles();
    let recent_after = chrono::Utc::now().timestamp() - RECENT_SECONDS;

    let mut infos = Vec::with_capacity(titles.len());
    let mut started = Vec::new();
    let mut recent = Vec::new();
    for (title_index, title) in titles.iter().enumerate() {
        let info = lib.metadata().read(&title.path).await.unwrap_or_default();
        for (entry_index, entry) in title.entries.iter().enumerate() {
            let progress = info.get_progress(&user.username, &entry.title).unwrap_or(0);
            if progress > 0 && progress < entry.pages as i32 {
                let last_read = info.get_last_read(&user.username, &entry.title);
                started.push((Reverse(last_read), title_index, entry_index));
            }
            if let Some(date_added) = info
                .get_date_added(&entry.title)
                .filter(|added| *added > recent_after)
            {
                recent.push(RecentEntry {
                    title_id: title.id.clone(),
                    date_added,
                    percentage: 0.0,
                    item: (title_index, entry_index),
                });
            }
        }
        infos.push(info);
    }
    let entry_card = |title_index: usize, entry_index: usize| {
        let title = titles[title_index];
        EntryCard::new(
            title,
            &title.entries[entry_index],
            &infos[title_index],
            &user.username,
        )
    };

    // Entries the user is in the middle of, the most recently read first.
    started.sort();
    let continue_reading = started
        .into_iter()
        .take(CONTINUE_LIMIT)
        .map(|(_, title, entry)| entry_card(title, entry))
        .collect();

    let recently_added = group_recent_entries(recent, ROW_LIMIT)
        .into_iter()
        .map(|group| {
            let (title_index, entry_index) = group.item;
            if group.grouped_count > 1 {
                let card = TitleCard::new(titles[title_index], &infos[title_index]);
                HomeCard::NewEntries(card, group.grouped_count)
            } else {
                HomeCard::Entry(entry_card(title_index, entry_index))
            }
        })
        .collect();

    // A random selection of titles the user has not opened, as in Mango.
    let mut unread = Vec::new();
    for (title_index, title) in titles.iter().enumerate() {
        if title.parent_id.is_some() {
            continue;
        }
        let progress = title_progress_percent(title, lib.metadata(), &user.username)
            .await
            .unwrap_or(0.0);
        if can_start_reading(title, f64::from(progress), StartReadingProfile::Browser) {
            unread.push(title_index);
        }
    }
    let start_reading = unread
        .choose_multiple(&mut rand::thread_rng(), ROW_LIMIT)
        .map(|&title_index| {
            let title = titles[title_index];
            match title
                .entries
                .iter()
                .position(|entry| entry.err_msg.is_none())
            {
                Some(entry_index) => HomeCard::Entry(entry_card(title_index, entry_index)),
                None => HomeCard::Title(TitleCard::new(title, &infos[title_index])),
            }
        })
        .collect();

    let template = HomeTemplate {
        nav: NavigationState::home().with_admin(user.is_admin),
        empty_library: titles.is_empty(),
        library_path: state.config.library_path.display().to_string(),
        config_path: dirs::config_dir()
            .map(|path| path.join("mango/config.yml").display().to_string())
            .unwrap_or_else(|| "~/.config/mango/config.yml".to_string()),
        scan_interval: state.config.scan_interval_minutes,
        continue_reading,
        recently_added,
        start_reading,
    };
    Ok(Html(template.render().map_err(render_error)?))
}
