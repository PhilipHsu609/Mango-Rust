use std::sync::OnceLock;

use crate::{error::Error, routes::api::media::join_base_url};

static BASE_URL: OnceLock<String> = OnceLock::new();

/// Set the configured base URL, which ends with `/`, before serving requests.
pub fn set_base_url(base_url: &str) {
    BASE_URL.get_or_init(|| base_url.to_string());
}

/// The path browsers reach the app under. A reverse proxy strips it, so routes
/// and request paths never contain it, but every generated URL must.
pub fn base_url() -> &'static str {
    BASE_URL.get().map_or("/", String::as_str)
}

/// The URL browsers use for a path within the app.
pub fn url(path: &str) -> String {
    join_base_url(base_url(), path)
}

/// A page linked from the navigation menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivePage {
    Home,
    Library,
    Tags,
    Admin,
}

/// The highlighted menu entry, if any, and whether to show the admin entry.
#[derive(Debug, Clone)]
pub struct NavigationState {
    pub active: Option<ActivePage>,
    pub is_admin: bool,
}

impl NavigationState {
    fn on(page: ActivePage) -> Self {
        Self {
            active: Some(page),
            is_admin: false,
        }
    }

    pub fn home() -> Self {
        Self::on(ActivePage::Home)
    }

    pub fn library() -> Self {
        Self::on(ActivePage::Library)
    }

    pub fn tags() -> Self {
        Self::on(ActivePage::Tags)
    }

    pub fn admin() -> Self {
        Self::on(ActivePage::Admin)
    }

    /// Builder method to set admin permission status
    /// Use this to indicate whether the current user has admin privileges
    pub fn with_admin(mut self, is_admin: bool) -> Self {
        self.is_admin = is_admin;
        self
    }
}

/// Helper function to convert template render errors to Error::Internal
/// Use this instead of duplicating error handling across route handlers
pub fn render_error<E: std::fmt::Display>(e: E) -> Error {
    Error::Internal(format!("Template render error: {}", e))
}

/// Words in file names that work like tags of the entry. The app has the same ones.
const KEYWORDS: [&str; 3] = ["無修正", "カラー化", "DL版"];

pub fn keywords(file_name: &str) -> impl Iterator<Item = &'static str> + '_ {
    KEYWORDS
        .into_iter()
        .filter(move |word| file_name.contains(word))
}

/// The file name without blocks in square brackets and an event in front, for display
/// only: `(event) [circle (artist)] Work [language]` is shown as `Work`.
pub fn work_name(file_name: &str) -> String {
    let mut name = String::new();
    let mut rest = file_name;
    while let Some((before, (_, after))) = rest
        .split_once('[')
        .and_then(|(before, block)| Some((before, block.split_once(']')?)))
    {
        name += before;
        rest = after;
    }
    name += rest;
    let name = name.trim();
    let name = match name.strip_prefix('(').and_then(|name| name.split_once(')')) {
        Some((_, work)) if !work.is_empty() => work.trim(),
        _ => name,
    };
    if name.is_empty() { file_name } else { name }.to_string()
}

/// One way to sort a page's items, linked from its sort sheet.
pub struct SortChoice {
    pub label: &'static str,
    pub active: bool,
    pub ascending: bool,
    pub url: String,
}

/// Choosing the active method again reverses it.
pub fn sort_choices(
    options: &[(&'static str, &'static str)],
    method: &str,
    ascending: bool,
) -> Vec<SortChoice> {
    options
        .iter()
        .map(|&(id, label)| {
            let active = id == method;
            let next = !(active && ascending);
            SortChoice {
                label,
                active,
                ascending,
                url: format!("?sort={id}&ascend={}", u8::from(next)),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::work_name;

    #[test]
    fn file_names_are_shortened_to_the_work() {
        for (file_name, name) in [
            ("[Creator] Work Name [English]", "Work Name"),
            (
                "(C99) [Circle (Artist)] 作品名 (Series) [中国翻訳] [DL版]",
                "作品名 (Series)",
            ),
            ("[Creator] Work (2)[English]", "Work (2)"),
            ("Vol. 1", "Vol. 1"),
            ("(C99)", "(C99)"),
            ("[Creator] [English]", "[Creator] [English]"),
            ("[Creator Work", "[Creator Work"),
            ("Work]", "Work]"),
            ("", ""),
        ] {
            assert_eq!(work_name(file_name), name, "{file_name}");
        }
    }
}
