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

/// Split an entry's file name into the work's own name and the labels after it,
/// for display only. Names like `(event) [creator] Work [language] [group]`
/// repeat the creator and push the work's name out of sight, so bracketed blocks
/// are cut from both ends. Keeps the full name when nothing else is left.
pub fn split_entry_name(full: &str) -> (&str, Vec<&str>) {
    const BRACKETS: [(char, char); 3] = [('[', ']'), ('(', ')'), ('【', '】')];

    let mut name = full.trim();
    while let Some(rest) = BRACKETS.iter().find_map(|&(open, close)| {
        let inner = name.strip_prefix(open)?;
        Some(&inner[inner.find(close)? + close.len_utf8()..])
    }) {
        name = rest.trim_start();
    }
    let mut labels = Vec::new();
    while let Some((rest, label)) = BRACKETS.iter().find_map(|&(open, close)| {
        let inner = name.strip_suffix(close)?;
        // Only the last block: start after any earlier closing bracket.
        let from = inner.rfind(close).map_or(0, |at| at + close.len_utf8());
        let start = from + inner[from..].find(open)?;
        Some((&inner[..start], &inner[start + open.len_utf8()..]))
    }) {
        labels.insert(0, label.trim());
        name = rest.trim_end();
    }
    if name.is_empty() {
        (full, Vec::new())
    } else {
        (name, labels)
    }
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
    use super::split_entry_name;

    #[test]
    fn entry_names_split_into_the_work_and_its_labels() {
        for (full, name, labels) in [
            (
                "[Creator] Work Name [English]",
                "Work Name",
                vec!["English"],
            ),
            (
                "(C99) [Circle (Artist)] 作品名 (Original) [中国翻訳] [DL版]",
                "作品名",
                vec!["Original", "中国翻訳", "DL版"],
            ),
            (
                "【Group】 Work (Part 2) Extra 【無修正】",
                "Work (Part 2) Extra",
                vec!["無修正"],
            ),
            ("Vol. 1", "Vol. 1", vec![]),
            ("Vol. 1 (Digital)", "Vol. 1", vec!["Digital"]),
            // Nothing left, or brackets that do not pair up.
            ("[Creator] [English]", "[Creator] [English]", vec![]),
            ("[Creator Work", "[Creator Work", vec![]),
            ("Work]", "Work]", vec![]),
            ("", "", vec![]),
        ] {
            assert_eq!(split_entry_name(full), (name, labels), "{full}");
        }
    }
}
