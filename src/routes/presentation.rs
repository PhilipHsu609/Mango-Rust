use crate::error::Error;
/// Navigation state for templates
/// Tracks which page is currently active in the navigation menu
/// and user permission level for conditional UI rendering
#[derive(Debug, Clone, serde::Serialize)]
pub struct NavigationState {
    pub home_active: bool,
    pub library_active: bool,
    pub tags_active: bool,
    pub admin_active: bool,
    pub is_admin: bool,
}

impl NavigationState {
    /// Create navigation state with home page active
    pub fn home() -> Self {
        Self {
            home_active: true,
            library_active: false,
            tags_active: false,
            admin_active: false,
            is_admin: false,
        }
    }

    /// Create navigation state with library page active
    pub fn library() -> Self {
        Self {
            home_active: false,
            library_active: true,
            tags_active: false,
            admin_active: false,
            is_admin: false,
        }
    }

    /// Create navigation state with tags page active
    pub fn tags() -> Self {
        Self {
            home_active: false,
            library_active: false,
            tags_active: true,
            admin_active: false,
            is_admin: false,
        }
    }

    /// Create navigation state with admin page active
    pub fn admin() -> Self {
        Self {
            home_active: false,
            library_active: false,
            tags_active: false,
            admin_active: true,
            is_admin: false,
        }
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
