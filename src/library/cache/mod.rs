// Cache module - persistent disk cache for the entire library structure

mod file;

use crate::{error::Result, Config, Library};
use std::path::Path;

/// The library cache file and whether the configuration enables it
#[derive(Clone)]
pub struct Cache {
    file_manager: file::CacheFileManager,
    enabled: bool,
}

impl Cache {
    /// Create new cache from configuration
    pub fn new(config: &Config) -> Self {
        Self {
            file_manager: file::CacheFileManager::new(config.library_cache_path.clone()),
            enabled: config.cache_enabled,
        }
    }

    /// Save library to cache file
    pub async fn save_library(&self, library: &Library) -> Result<()> {
        if !self.enabled {
            return Ok(());
        }
        self.file_manager.save(library).await
    }

    /// Direct access to the cache file, also when caching is disabled
    pub fn file_manager(&self) -> &file::CacheFileManager {
        &self.file_manager
    }

    /// Load library from cache file
    pub async fn load_library(
        &self,
        expected_dir: &Path,
        db_title_count: usize,
    ) -> Result<Option<file::CachedLibraryData>> {
        if !self.enabled {
            return Ok(None);
        }

        // Load cached data
        let cached_data = match self.file_manager.load(expected_dir).await? {
            Some(data) => data,
            None => return Ok(None),
        };

        // Validate title count
        if cached_data.titles.len() != db_title_count {
            tracing::warn!(
                "Cache title count mismatch: cache has {}, database has {}. Invalidating cache.",
                cached_data.titles.len(),
                db_title_count
            );
            let _ = self.file_manager.delete().await;
            return Ok(None);
        }

        Ok(Some(cached_data))
    }
}
