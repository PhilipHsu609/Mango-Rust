// Cache File Manager - persistent library cache serialization

use crate::error::{Error, Result};
use crate::Library;
use std::path::{Path, PathBuf};

/// Manager for library cache file operations
#[derive(Clone)]
pub struct CacheFileManager {
    cache_path: PathBuf,
}

/// Serializable library data (excludes database Storage)
#[derive(serde::Serialize, serde::Deserialize)]
pub struct CachedLibraryData {
    pub path: PathBuf,
    pub titles: std::collections::HashMap<String, crate::library::Title>,
    #[serde(default)]
    pub storage_issues: Vec<crate::library::storage::StorageIssue>,
}

#[derive(serde::Serialize)]
struct BorrowedLibraryData<'a> {
    path: &'a Path,
    titles: &'a std::collections::HashMap<String, std::sync::Arc<crate::library::Title>>,
    storage_issues: &'a [crate::library::storage::StorageIssue],
}

impl CacheFileManager {
    /// Create new cache file manager
    pub fn new(cache_path: PathBuf) -> Self {
        Self { cache_path }
    }

    /// Save library to cache file (MessagePack + gzip)
    pub async fn save(&self, library: &Library) -> Result<()> {
        use flate2::write::GzEncoder;
        use flate2::Compression;
        use std::io::Write;

        let report = library.storage_report();
        let cached_data = BorrowedLibraryData {
            path: library.path(),
            titles: library.titles(),
            storage_issues: report
                .as_ref()
                .map(|report| report.issues.as_slice())
                .unwrap_or_default(),
        };

        // Serialize to MessagePack
        let serialized = rmp_serde::to_vec(&cached_data)
            .map_err(|e| Error::CacheSerialization(e.to_string()))?;

        // Compress with gzip
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        encoder
            .write_all(&serialized)
            .map_err(|e| Error::CacheSerialization(e.to_string()))?;
        let compressed = encoder
            .finish()
            .map_err(|e| Error::CacheSerialization(e.to_string()))?;

        // Create parent directory if needed
        if let Some(parent) = self.cache_path.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }

        // Atomic write: write to temp file then rename
        let temp_path = self.cache_path.with_extension("tmp");
        tokio::fs::write(&temp_path, &compressed).await?;

        // Set file permissions to 0600 (owner read/write only)
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let perms = std::fs::Permissions::from_mode(0o600);
            std::fs::set_permissions(&temp_path, perms)?;
        }

        // Atomic rename
        tokio::fs::rename(&temp_path, &self.cache_path).await?;

        tracing::info!(
            "Library cache saved: {} ({} bytes compressed)",
            self.cache_path.display(),
            compressed.len()
        );

        Ok(())
    }

    /// Load library from cache file
    pub async fn load(&self, expected_dir: &Path) -> Result<Option<CachedLibraryData>> {
        use flate2::read::GzDecoder;
        use std::io::Read;

        // Check if cache file exists
        if !self.cache_path.exists() {
            tracing::debug!("Cache file does not exist: {}", self.cache_path.display());
            return Ok(None);
        }

        // Read compressed file
        let compressed = match tokio::fs::read(&self.cache_path).await {
            Ok(data) => data,
            Err(e) => {
                tracing::warn!("Failed to read cache file: {}", e);
                return Ok(None);
            }
        };

        // Decompress
        let mut decoder = GzDecoder::new(&compressed[..]);
        let mut serialized = Vec::new();
        if let Err(e) = decoder.read_to_end(&mut serialized) {
            tracing::warn!("Failed to decompress cache file: {}", e);
            // Delete corrupt cache
            let _ = tokio::fs::remove_file(&self.cache_path).await;
            return Ok(None);
        }

        // Deserialize
        let cached_data: CachedLibraryData = match rmp_serde::from_slice(&serialized) {
            Ok(data) => data,
            Err(e) => {
                tracing::warn!("Failed to deserialize cache file: {}", e);
                // Delete corrupt cache
                let _ = tokio::fs::remove_file(&self.cache_path).await;
                return Ok(None);
            }
        };

        // Validate directory path matches
        if cached_data.path != expected_dir {
            tracing::warn!(
                "Cache directory mismatch: cached={}, expected={}",
                cached_data.path.display(),
                expected_dir.display()
            );
            // Delete invalid cache
            let _ = tokio::fs::remove_file(&self.cache_path).await;
            return Ok(None);
        }

        tracing::info!(
            "Library cache loaded: {} titles from {}",
            cached_data.titles.len(),
            self.cache_path.display()
        );

        Ok(Some(cached_data))
    }

    /// Delete cache file
    pub async fn delete(&self) -> Result<()> {
        if self.cache_path.exists() {
            tokio::fs::remove_file(&self.cache_path).await?;
            tracing::info!("Cache file deleted: {}", self.cache_path.display());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::test_support::scan_config;
    use tempfile::TempDir;

    async fn create_test_library() -> (TempDir, Library) {
        let (temp_dir, config, storage) = scan_config(false).await;
        let path = &config.library_path;

        // A populated tree proves cache serialization preserves actual library data.
        let chapter = path.join("Test Manga/Volume 1/Chapters/Chapter 1");
        tokio::fs::create_dir_all(&chapter).await.unwrap();
        tokio::fs::write(chapter.join("001.png"), b"page")
            .await
            .unwrap();
        tokio::fs::write(path.join("Test Manga/Broken.cbz"), b"not an archive")
            .await
            .unwrap();

        let mut library = Library::new(path.clone(), storage, &config);
        crate::library::scan::scan(&mut library, None, None)
            .await
            .unwrap();
        (temp_dir, library)
    }

    #[tokio::test]
    async fn test_save_load_roundtrip() {
        let (temp_dir, library) = create_test_library().await;
        let library_path = library.path();
        let cache_path = temp_dir.path().join("cache.bin");

        // Save to cache
        let manager = CacheFileManager::new(cache_path.clone());
        manager.save(&library).await.unwrap();

        // Verify cache file exists
        assert!(cache_path.exists(), "Cache file should be created");

        // Load from cache
        let loaded = manager.load(library_path).await.unwrap();
        assert!(loaded.is_some(), "Should load cached data");

        let loaded_data = loaded.unwrap();
        assert_eq!(loaded_data.path, library_path);
        assert_eq!(loaded_data.titles.len(), 1);
        let original_title = library.get_titles()[0];
        let cached_title = loaded_data.titles.get(&original_title.id).unwrap();
        assert_eq!(cached_title.title, "Test Manga");
        assert_eq!(cached_title.path, original_title.path);
        let original_error = &original_title.entries[0];
        let cached_error = &cached_title.entries[0];
        assert_eq!(cached_error.id, original_error.id);
        assert_eq!(cached_error.err_msg, original_error.err_msg);
        assert!(cached_error.err_msg.is_some());

        let cached_entry = cached_title
            .deep_titles()
            .into_iter()
            .flat_map(|nested| nested.entries.iter())
            .find(|entry| entry.title == "Chapter 1")
            .unwrap();
        assert_eq!(cached_entry.pages, 1);
        let original_entry = original_title
            .deep_entries()
            .into_iter()
            .find(|entry| entry.title == "Chapter 1")
            .unwrap();
        assert_eq!(cached_entry.id, original_entry.id);
        assert_eq!(cached_entry.path, original_entry.path);
        assert_eq!(
            crate::library::media::get_page(cached_entry, 0)
                .await
                .unwrap(),
            b"page"
        );
    }

    #[tokio::test]
    async fn test_load_nonexistent_cache() {
        let temp_dir = TempDir::new().unwrap();
        let cache_path = temp_dir.path().join("nonexistent.bin");
        let library_path = temp_dir.path().join("library");

        let manager = CacheFileManager::new(cache_path);
        let result = manager.load(&library_path).await.unwrap();

        assert!(result.is_none(), "Should return None for nonexistent cache");
    }

    #[tokio::test]
    async fn test_directory_mismatch_invalidates_cache() {
        let (temp_dir, library) = create_test_library().await;
        let library_path2 = temp_dir.path().join("library2");
        let cache_path = temp_dir.path().join("cache.bin");
        let manager = CacheFileManager::new(cache_path.clone());
        manager.save(&library).await.unwrap();

        // Try to load with path2 (different directory)
        let result = manager.load(&library_path2).await.unwrap();
        assert!(
            result.is_none(),
            "Should invalidate cache for directory mismatch"
        );

        // Cache file should be deleted
        assert!(!cache_path.exists(), "Invalid cache should be deleted");
    }

    #[tokio::test]
    async fn test_corrupt_file_handling() {
        let temp_dir = TempDir::new().unwrap();
        let cache_path = temp_dir.path().join("cache.bin");
        let library_path = temp_dir.path().join("library");

        // Write corrupt data
        tokio::fs::write(&cache_path, b"corrupt data")
            .await
            .unwrap();

        // Try to load corrupt cache
        let manager = CacheFileManager::new(cache_path.clone());
        let result = manager.load(&library_path).await.unwrap();

        assert!(result.is_none(), "Should return None for corrupt cache");
        assert!(!cache_path.exists(), "Corrupt cache should be deleted");
    }

    #[tokio::test]
    async fn test_delete_operation() {
        let (temp_dir, library) = create_test_library().await;
        let cache_path = temp_dir.path().join("cache.bin");
        let manager = CacheFileManager::new(cache_path.clone());
        manager.save(&library).await.unwrap();

        assert!(cache_path.exists(), "Cache file should exist");

        // Delete cache
        manager.delete().await.unwrap();
        assert!(!cache_path.exists(), "Cache file should be deleted");

        // Delete again should not error
        manager.delete().await.unwrap();
    }
}
