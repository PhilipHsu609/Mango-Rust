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

/// The part of an entry's file name that identifies the work, for display only.
/// Names like `(event) [creator] Work [language] [group]` repeat the creator and
/// push the work's own name out of sight, so bracketed blocks are cut from both
/// ends. Falls back to the full name when nothing else is left.
pub fn short_entry_name(full: &str) -> &str {
    const BRACKETS: [(char, char); 3] = [('[', ']'), ('(', ')'), ('【', '】')];

    let mut name = full.trim();
    while let Some(rest) = BRACKETS.iter().find_map(|&(open, close)| {
        let inner = name.strip_prefix(open)?;
        Some(&inner[inner.find(close)? + close.len_utf8()..])
    }) {
        name = rest.trim_start();
    }
    while let Some(rest) = BRACKETS.iter().find_map(|&(open, close)| {
        let inner = name.strip_suffix(close)?;
        // Only the last block: start after any earlier closing bracket.
        let from = inner.rfind(close).map_or(0, |at| at + close.len_utf8());
        Some(&inner[..from + inner[from..].find(open)?])
    }) {
        name = rest.trim_end();
    }
    if name.is_empty() {
        full
    } else {
        name
    }
}

#[cfg(test)]
mod tests {
    use super::short_entry_name;

    #[test]
    fn short_names_keep_only_the_work() {
        for (full, short) in [
            ("[Creator] Work Name [English]", "Work Name"),
            (
                "(C99) [Circle (Artist)] 作品名 (Original) [中国翻訳] [DL版]",
                "作品名",
            ),
            (
                "【Group】 Work (Part 2) Extra 【無修正】",
                "Work (Part 2) Extra",
            ),
            ("Vol. 1", "Vol. 1"),
            ("Vol. 1 (Digital)", "Vol. 1"),
            // Nothing left, or brackets that do not pair up.
            ("[Creator] [English]", "[Creator] [English]"),
            ("[Creator Work", "[Creator Work"),
            ("Work]", "Work]"),
            ("", ""),
        ] {
            assert_eq!(short_entry_name(full), short, "{full}");
        }
    }
}
