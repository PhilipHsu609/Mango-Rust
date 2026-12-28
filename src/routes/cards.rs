use crate::{
    library::{Entry, Title, TitleInfo},
    routes::presentation::{split_entry_name, url},
};

/// Shown for entries that cannot be read and titles without a readable entry.
const NO_COVER: &str = "/static/img/icons/icon_x192.png";

/// An entry as shown on cards, in lists, and in its options sheet.
#[derive(Clone)]
pub struct EntryCard {
    pub id: String,
    pub title_id: String,
    pub title_name: String,
    /// The name set by an admin, or the file name without its bracketed blocks.
    pub name: String,
    /// The bracketed blocks after the name, such as language and group.
    pub labels: Vec<String>,
    pub path: String,
    pub pages: usize,
    pub progress: i32,
    pub cover_url: String,
    pub error: Option<String>,
}

impl EntryCard {
    pub fn new(title: &Title, entry: &Entry, info: &TitleInfo, username: &str) -> Self {
        let (short_name, labels) = split_entry_name(&entry.title);
        let set = |values: &std::collections::HashMap<String, String>| {
            values
                .get(&entry.title)
                .filter(|value| !value.is_empty())
                .cloned()
        };
        Self {
            id: entry.id.clone(),
            title_id: title.id.clone(),
            title_name: title_name(title, info),
            // A display name equal to the file name is how a cleared name is stored.
            name: set(&info.entry_display_name)
                .filter(|name| *name != entry.title)
                .unwrap_or_else(|| short_name.to_string()),
            labels: labels.into_iter().map(str::to_string).collect(),
            path: entry.path.display().to_string(),
            pages: entry.pages,
            progress: info.get_progress(username, &entry.title).unwrap_or(0),
            cover_url: if entry.err_msg.is_some() {
                url(NO_COVER)
            } else {
                url(&set(&info.entry_cover_url).unwrap_or_else(|| stored_cover(title, entry)))
            },
            error: entry.err_msg.clone(),
        }
    }

    pub fn finished(&self) -> bool {
        self.pages > 0 && self.progress >= self.pages as i32
    }

    pub fn started(&self) -> bool {
        self.progress > 0 && !self.finished()
    }

    pub fn percent(&self) -> i32 {
        if self.pages == 0 {
            return 0;
        }
        (self.progress * 100 / self.pages as i32).clamp(0, 100)
    }

    pub fn page_count(&self) -> String {
        count(self.pages, "page", "pages")
    }

    pub fn status(&self) -> String {
        if self.error.is_some() {
            "Cannot be read".to_string()
        } else if self.finished() {
            "Read".to_string()
        } else if self.started() {
            format!("Page {} of {}", self.progress, self.pages)
        } else {
            self.page_count()
        }
    }

    /// The small line under the name when the title is already known.
    pub fn detail(&self) -> String {
        match self.labels.first() {
            Some(label) if self.error.is_none() => label.clone(),
            _ => self.status(),
        }
    }
}

/// A title as shown in the library and among its parent's contents.
#[derive(Clone)]
pub struct TitleCard {
    pub id: String,
    pub name: String,
    pub file_name: String,
    pub cover_url: String,
    /// Entries and nested titles directly inside.
    pub items: usize,
    pub url: String,
    /// Whether the title has more to choose from than one entry.
    pub opens_sheet: bool,
    pub finished: bool,
}

impl TitleCard {
    pub fn new(title: &Title, info: &TitleInfo) -> Self {
        let single = title.nested_titles.is_empty() && title.entries.len() == 1;
        Self {
            id: title.id.clone(),
            name: title_name(title, info),
            file_name: title.title.clone(),
            cover_url: title_cover(title, info),
            items: title.entries.len() + title.nested_titles.len(),
            url: url(&if single {
                format!("/reader/{}/{}", title.id, title.entries[0].id)
            } else {
                format!("/book/{}", title.id)
            }),
            opens_sheet: !single,
            finished: false,
        }
    }
}

pub fn title_name(title: &Title, info: &TitleInfo) -> String {
    if info.display_name.is_empty() {
        title.title.clone()
    } else {
        info.display_name.clone()
    }
}

/// Browsers keep covers for a month. The version makes them load the larger ones.
fn stored_cover(title: &Title, entry: &Entry) -> String {
    format!("/api/cover/{}/{}?v=2", title.id, entry.id)
}

pub fn title_cover(title: &Title, info: &TitleInfo) -> String {
    if !info.cover_url.is_empty() {
        return url(&info.cover_url);
    }
    let Some(entry) = title.entries.iter().find(|entry| entry.err_msg.is_none()) else {
        return url(NO_COVER);
    };
    match info.entry_cover_url.get(&entry.title) {
        Some(cover) if !cover.is_empty() => url(cover),
        _ => url(&stored_cover(title, entry)),
    }
}

pub fn count(number: usize, one: &str, many: &str) -> String {
    format!("{number} {}", if number == 1 { one } else { many })
}
