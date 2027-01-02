use sqlx::{sqlite::SqlitePool, Row};
use std::path::Path;
use std::sync::Arc;
use uuid::Uuid;

use crate::error::{Error, Result};
use crate::passwords::Passwords;

/// A missing title or entry record returned by the admin API.
#[derive(Debug, Clone, serde::Serialize)]
pub struct MissingItem {
    pub id: String,
    pub path: String,
    pub signature: Option<String>,
}

/// Stored page dimension data (from database cache)
#[derive(Debug, Clone)]
pub struct StoredDimension {
    pub width: u32,
    pub height: u32,
}

/// Database storage layer - handles user authentication and data persistence
/// Matches original Mango's Storage class functionality
#[derive(Clone)]
pub struct Storage {
    pool: SqlitePool,
    passwords: Arc<Passwords>,
}

fn validate_username(username: &str) -> Result<()> {
    if username.len() < 3 {
        return Err(Error::BadRequest(
            "Username should contain at least 3 characters".to_string(),
        ));
    }

    let mut bytes = username.bytes();
    let valid_first = matches!(bytes.next(), Some(b'a'..=b'z' | b'A'..=b'Z' | b'_'));
    if !valid_first
        || !bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
    {
        return Err(Error::BadRequest(
            "Username can only contain alphanumeric characters, underscores, and hyphens"
                .to_string(),
        ));
    }

    Ok(())
}

fn validate_password(password: &str) -> Result<()> {
    if password.len() < 6 {
        return Err(Error::BadRequest(
            "Password should contain at least 6 characters".to_string(),
        ));
    }
    if !password.is_ascii() {
        return Err(Error::BadRequest(
            "password should contain ASCII characters only".to_string(),
        ));
    }

    Ok(())
}

impl Storage {
    /// Open or create the database file and run migrations
    pub async fn new(database_path: &Path) -> Result<Self> {
        if let Some(parent) = database_path.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }

        // Configure connection pool for better concurrency
        use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};

        let options = SqliteConnectOptions::new()
            .filename(database_path)
            .create_if_missing(true)
            .busy_timeout(std::time::Duration::from_secs(30)) // Wait up to 30s for locks
            .journal_mode(sqlx::sqlite::SqliteJournalMode::Wal) // Use WAL mode for better concurrency
            .synchronous(sqlx::sqlite::SqliteSynchronous::Normal); // Balance between safety and performance

        // Connect to database with optimized pool settings
        let pool = SqlitePoolOptions::new()
            .max_connections(20) // Support up to 20 concurrent connections for parallel scanning
            .min_connections(3) // Keep 3 connections warm
            .acquire_timeout(std::time::Duration::from_secs(30))
            .connect_with(options)
            .await?;

        // Our migrations skip tables that exist, so they cannot add the columns
        // that Mango's own migrations added; `sort_title` came with the last one.
        let id_columns: Vec<String> =
            sqlx::query_scalar("SELECT name FROM pragma_table_info('ids')")
                .fetch_all(&pool)
                .await?;
        if !id_columns.is_empty() && !id_columns.iter().any(|name| name == "sort_title") {
            return Err(Error::Config(format!(
                "The database {} was created by an old version of Mango. \
                 Start it once with Mango 0.27 to upgrade it, then start Mango-Rust again.",
                database_path.display()
            )));
        }

        // Run migrations
        sqlx::migrate!("./migrations")
            .run(&pool)
            .await
            .map_err(|e| Error::Internal(format!("Migration failed: {}", e)))?;

        // Enable foreign keys
        sqlx::query("PRAGMA foreign_keys = ON")
            .execute(&pool)
            .await?;

        Ok(Self {
            pool,
            passwords: Arc::default(),
        })
    }

    /// Create initial admin user with random password if no users exist
    /// Matches original Mango's init_admin macro
    /// The password is only logged, so call this only where logging is set up.
    pub async fn init_admin_if_needed(&self) -> Result<()> {
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users")
            .fetch_one(&self.pool)
            .await?;

        if count == 0 {
            let random_password = generate_random_password();
            let password_hash = self.passwords.hash(&random_password).await?;

            sqlx::query(
                "INSERT INTO users (username, password, token, admin) VALUES (?, ?, NULL, 1)",
            )
            .bind("admin")
            .bind(&password_hash)
            .execute(&self.pool)
            .await?;

            tracing::warn!("═══════════════════════════════════════════════════════════");
            tracing::warn!("Initial admin user created!");
            tracing::warn!("Username: admin");
            tracing::warn!("Password: {}", random_password);
            tracing::warn!("Please change this password immediately after first login!");
            tracing::warn!("═══════════════════════════════════════════════════════════");
        }

        Ok(())
    }

    /// Verify username and password, return session token on success
    /// Matches original Storage#verify_user
    pub async fn verify_user(&self, username: &str, password: &str) -> Result<Option<String>> {
        let row = sqlx::query("SELECT password, token FROM users WHERE username = ?")
            .bind(username)
            .fetch_optional(&self.pool)
            .await?;

        let (hash, token): (Option<String>, Option<String>) = match row {
            Some(row) => (Some(row.get("password")), row.get("token")),
            None => (None, None),
        };
        if !self.passwords.verify(username, password, hash).await? {
            return Ok(None);
        }
        if token.is_some() {
            return Ok(token);
        }
        // Another first login may have stored a token meanwhile; both must share it.
        let token = sqlx::query_scalar(
            "UPDATE users SET token = COALESCE(token, ?) WHERE username = ? RETURNING token",
        )
        .bind(Uuid::new_v4().to_string())
        .bind(username)
        .fetch_optional(&self.pool)
        .await?;
        Ok(token)
    }

    /// Give a user a new token, which ends every session that holds the old one.
    pub async fn renew_token(&self, username: &str) -> Result<String> {
        let token = Uuid::new_v4().to_string();
        sqlx::query("UPDATE users SET token = ? WHERE username = ?")
            .bind(&token)
            .bind(username)
            .execute(&self.pool)
            .await?;
        Ok(token)
    }

    /// Verify session token, return username on success
    /// Matches original Storage#verify_token
    pub async fn verify_token(&self, token: &str) -> Result<Option<String>> {
        let username: Option<String> =
            sqlx::query_scalar("SELECT username FROM users WHERE token = ?")
                .bind(token)
                .fetch_optional(&self.pool)
                .await?;

        Ok(username)
    }

    /// Check if user is admin
    /// Matches original Storage#verify_admin
    pub async fn verify_admin(&self, token: &str) -> Result<bool> {
        let admin: Option<i32> = sqlx::query_scalar("SELECT admin FROM users WHERE token = ?")
            .bind(token)
            .fetch_optional(&self.pool)
            .await?;

        Ok(admin.map(|a| a == 1).unwrap_or(false))
    }

    /// Check if username exists
    /// Matches original Storage#username_exists
    pub async fn username_exists(&self, username: &str) -> Result<bool> {
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users WHERE username = ?")
            .bind(username)
            .fetch_one(&self.pool)
            .await?;

        Ok(count > 0)
    }

    /// Check if user is admin by username
    /// Matches original Storage#username_is_admin
    pub async fn is_admin(&self, username: &str) -> Result<bool> {
        let admin: Option<i32> = sqlx::query_scalar("SELECT admin FROM users WHERE username = ?")
            .bind(username)
            .fetch_optional(&self.pool)
            .await?;

        Ok(admin.map(|a| a == 1).unwrap_or(false))
    }

    /// Create a new user
    /// Matches original Storage#new_user
    pub async fn create_user(&self, username: &str, password: &str, is_admin: bool) -> Result<()> {
        validate_username(username)?;
        validate_password(password)?;
        let password_hash = self.passwords.hash(password).await?;
        let admin_flag = if is_admin { 1 } else { 0 };

        sqlx::query("INSERT INTO users (username, password, token, admin) VALUES (?, ?, NULL, ?)")
            .bind(username)
            .bind(&password_hash)
            .bind(admin_flag)
            .execute(&self.pool)
            .await?;

        tracing::info!("Created user: {} (admin: {})", username, is_admin);
        Ok(())
    }

    /// Update user information
    /// Matches original Storage#update_user, but a new password ends the user's
    /// sessions. Returns the new token in that case.
    pub async fn update_user(
        &self,
        original_username: &str,
        new_username: &str,
        password: Option<&str>,
        is_admin: bool,
    ) -> Result<Option<String>> {
        validate_username(new_username)?;
        let password = password.filter(|password| !password.is_empty());
        let admin_flag = if is_admin { 1 } else { 0 };

        let token = if let Some(new_password) = password {
            validate_password(new_password)?;
            let password_hash = self.passwords.hash(new_password).await?;
            let token = Uuid::new_v4().to_string();
            sqlx::query(
                "UPDATE users SET username = ?, password = ?, token = ?, admin = ? WHERE username = ?",
            )
            .bind(new_username)
            .bind(&password_hash)
            .bind(&token)
            .bind(admin_flag)
            .bind(original_username)
            .execute(&self.pool)
            .await?;
            Some(token)
        } else {
            sqlx::query("UPDATE users SET username = ?, admin = ? WHERE username = ?")
                .bind(new_username)
                .bind(admin_flag)
                .bind(original_username)
                .execute(&self.pool)
                .await?;
            None
        };

        tracing::info!("Updated user: {} -> {}", original_username, new_username);
        Ok(token)
    }

    /// Change user's password
    /// Verifies current password before allowing the change, which ends the
    /// user's sessions. Returns the new token.
    pub async fn change_password(
        &self,
        username: &str,
        current_password: &str,
        new_password: &str,
    ) -> Result<String> {
        validate_password(new_password)?;
        // First, get the current password hash
        let row: Option<(String,)> =
            sqlx::query_as("SELECT password FROM users WHERE username = ?")
                .bind(username)
                .fetch_optional(&self.pool)
                .await?;

        let current_hash = row
            .ok_or_else(|| Error::BadRequest(format!("User not found: {}", username)))?
            .0;

        // Verify the current password
        if !self
            .passwords
            .verify(username, current_password, Some(current_hash))
            .await?
        {
            return Err(Error::BadRequest(
                "Current password is incorrect".to_string(),
            ));
        }

        // Hash the new password
        let new_hash = self.passwords.hash(new_password).await?;

        // Update the password
        let token = Uuid::new_v4().to_string();
        sqlx::query("UPDATE users SET password = ?, token = ? WHERE username = ?")
            .bind(&new_hash)
            .bind(&token)
            .bind(username)
            .execute(&self.pool)
            .await?;

        tracing::info!("Password changed for user: {}", username);
        Ok(token)
    }

    /// Delete a user
    /// Matches original Storage#delete_user
    pub async fn delete_user(&self, username: &str) -> Result<()> {
        sqlx::query("DELETE FROM users WHERE username = ?")
            .bind(username)
            .execute(&self.pool)
            .await?;

        tracing::info!("Deleted user: {}", username);
        Ok(())
    }

    /// List all users (returns username and admin status)
    /// Matches original Storage#list_users
    pub async fn list_users(&self) -> Result<Vec<(String, bool)>> {
        let rows = sqlx::query("SELECT username, admin FROM users")
            .fetch_all(&self.pool)
            .await?;

        let users = rows
            .into_iter()
            .map(|row| {
                let username: String = row.get("username");
                let admin: i32 = row.get("admin");
                (username, admin == 1)
            })
            .collect();

        Ok(users)
    }

    /// Logout user (clear session token)
    /// Matches original Storage#logout
    pub async fn logout(&self, token: &str) -> Result<()> {
        sqlx::query("UPDATE users SET token = NULL WHERE token = ?")
            .bind(token)
            .execute(&self.pool)
            .await?;

        Ok(())
    }

    /// Get titles marked unavailable because their paths no longer exist.
    pub async fn get_missing_titles(&self) -> Result<Vec<MissingItem>> {
        let rows = sqlx::query("SELECT id, path, signature FROM titles WHERE unavailable = 1")
            .fetch_all(&self.pool)
            .await?;

        Ok(rows
            .into_iter()
            .map(|row| MissingItem {
                id: row.get("id"),
                path: row.get("path"),
                signature: row.get("signature"),
            })
            .collect())
    }

    /// Get entries marked unavailable because their paths no longer exist.
    pub async fn get_missing_entries(&self) -> Result<Vec<MissingItem>> {
        let rows = sqlx::query("SELECT id, path, signature FROM ids WHERE unavailable = 1")
            .fetch_all(&self.pool)
            .await?;

        Ok(rows
            .into_iter()
            .map(|row| MissingItem {
                id: row.get("id"),
                path: row.get("path"),
                signature: row.get("signature"),
            })
            .collect())
    }

    /// Delete a specific unavailable entry record and its cached dimensions.
    /// Returns the number of entry records deleted (0 if the entry is not missing).
    pub async fn delete_missing_entry(&self, id: &str) -> Result<u64> {
        let mut tx = self.pool.begin().await?;
        // `dimensions` has no foreign key, so it does not cascade like thumbnails.
        sqlx::query(
            "DELETE FROM dimensions WHERE entry_id IN \
             (SELECT id FROM ids WHERE id = ? AND unavailable = 1)",
        )
        .bind(id)
        .execute(&mut *tx)
        .await?;
        let result = sqlx::query("DELETE FROM ids WHERE id = ? AND unavailable = 1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;

        if result.rows_affected() > 0 {
            tracing::info!("Deleted missing entry: {}", id);
        }

        Ok(result.rows_affected())
    }

    /// Record that an entry's file is now at `path`, relative to the library. A missing
    /// entry recorded there gives way, as its file would be another one.
    pub async fn move_entry(&self, id: &str, path: &str) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        for query in [
            "DELETE FROM dimensions WHERE entry_id IN \
             (SELECT id FROM ids WHERE path = ? AND unavailable = 1)",
            "DELETE FROM ids WHERE path = ? AND unavailable = 1",
        ] {
            sqlx::query(query).bind(path).execute(&mut *tx).await?;
        }
        sqlx::query("UPDATE ids SET path = ? WHERE id = ?")
            .bind(path)
            .bind(id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Delete a specific unavailable title record.
    pub async fn delete_missing_title(&self, id: &str) -> Result<()> {
        let result = sqlx::query("DELETE FROM titles WHERE id = ? AND unavailable = 1")
            .bind(id)
            .execute(&self.pool)
            .await?;

        if result.rows_affected() > 0 {
            tracing::info!("Deleted missing title: {}", id);
        }

        Ok(())
    }

    /// Delete all titles marked unavailable.
    pub async fn delete_all_missing_titles(&self) -> Result<u64> {
        let result = sqlx::query("DELETE FROM titles WHERE unavailable = 1")
            .execute(&self.pool)
            .await?;

        let rows_affected = result.rows_affected();
        tracing::info!("Deleted {} missing titles", rows_affected);
        Ok(rows_affected)
    }

    /// Delete all entries marked unavailable, with their cached dimensions.
    pub async fn delete_all_missing_entries(&self) -> Result<u64> {
        let mut tx = self.pool.begin().await?;
        sqlx::query(
            "DELETE FROM dimensions WHERE entry_id IN (SELECT id FROM ids WHERE unavailable = 1)",
        )
        .execute(&mut *tx)
        .await?;
        let result = sqlx::query("DELETE FROM ids WHERE unavailable = 1")
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;

        let rows_affected = result.rows_affected();
        tracing::info!("Deleted {} missing entries", rows_affected);
        Ok(rows_affected)
    }

    /// Get count of unavailable (missing) entries
    /// Used for admin dashboard
    pub async fn get_missing_count(&self) -> Result<usize> {
        let title_count: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM titles WHERE unavailable = 1")
                .fetch_one(&self.pool)
                .await?;

        let entry_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ids WHERE unavailable = 1")
            .fetch_one(&self.pool)
            .await?;

        Ok((title_count + entry_count) as usize)
    }

    // ========== Tags Methods ==========

    /// Get all tags for a specific title
    /// Matches original Storage#get_title_tags
    pub async fn get_title_tags(&self, title_id: &str) -> Result<Vec<String>> {
        let rows = sqlx::query("SELECT tag FROM tags WHERE id = ? ORDER BY tag")
            .bind(title_id)
            .fetch_all(&self.pool)
            .await?;

        let tags = rows.into_iter().map(|row| row.get("tag")).collect();

        Ok(tags)
    }

    /// Get all title IDs that have a specific tag
    /// Matches original Storage#get_tag_titles
    pub async fn get_tag_titles(&self, tag: &str) -> Result<Vec<String>> {
        let rows = sqlx::query("SELECT id FROM tags WHERE tag = ?")
            .bind(tag)
            .fetch_all(&self.pool)
            .await?;

        let title_ids = rows.into_iter().map(|row| row.get("id")).collect();

        Ok(title_ids)
    }

    /// List all unique tags
    /// Returns all distinct tag names sorted alphabetically
    pub async fn list_tags(&self) -> Result<Vec<String>> {
        let rows = sqlx::query(
            "SELECT DISTINCT tags.tag FROM tags \
             INNER JOIN titles ON tags.id = titles.id \
             WHERE titles.unavailable = 0 \
             ORDER BY tags.tag",
        )
        .fetch_all(&self.pool)
        .await?;

        let tags = rows.into_iter().map(|row| row.get("tag")).collect();

        Ok(tags)
    }

    /// Every tag with a title in the library, as (tag, title ID), sorted by tag
    pub async fn list_tagged_titles(&self) -> Result<Vec<(String, String)>> {
        let rows = sqlx::query(
            "SELECT tags.tag, tags.id FROM tags \
             INNER JOIN titles ON tags.id = titles.id \
             WHERE titles.unavailable = 0 \
             ORDER BY tags.tag",
        )
        .fetch_all(&self.pool)
        .await?;

        Ok(rows
            .into_iter()
            .map(|row| (row.get("tag"), row.get("id")))
            .collect())
    }

    /// Add a tag to a title
    /// Matches original Storage#add_tag
    pub async fn add_tag(&self, title_id: &str, tag: &str) -> Result<()> {
        sqlx::query("INSERT INTO tags (id, tag) VALUES (?, ?)")
            .bind(title_id)
            .bind(tag)
            .execute(&self.pool)
            .await?;

        Ok(())
    }

    /// Delete a tag from a title
    /// Matches original Storage#delete_tag
    pub async fn delete_tag(&self, title_id: &str, tag: &str) -> Result<()> {
        sqlx::query("DELETE FROM tags WHERE id = ? AND tag = ?")
            .bind(title_id)
            .bind(tag)
            .execute(&self.pool)
            .await?;

        Ok(())
    }

    /// Get database pool for advanced operations
    pub fn pool(&self) -> &SqlitePool {
        &self.pool
    }

    // ========== Sort Title Methods ==========

    /// Update sort title for a title (None clears it)
    pub async fn update_title_sort_title(
        &self,
        title_id: &str,
        sort_title: Option<&str>,
    ) -> Result<()> {
        sqlx::query("UPDATE titles SET sort_title = ? WHERE id = ?")
            .bind(sort_title)
            .bind(title_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Update sort title for an entry (None clears it)
    pub async fn update_entry_sort_title(
        &self,
        entry_id: &str,
        sort_title: Option<&str>,
    ) -> Result<()> {
        sqlx::query("UPDATE ids SET sort_title = ? WHERE id = ?")
            .bind(sort_title)
            .bind(entry_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Get an optional title sort override.
    pub async fn get_title_sort_title(&self, title_id: &str) -> Result<Option<String>> {
        Ok(
            sqlx::query_scalar::<_, Option<String>>("SELECT sort_title FROM titles WHERE id = ?")
                .bind(title_id)
                .fetch_optional(&self.pool)
                .await?
                .flatten(),
        )
    }

    /// All title sort overrides, by title ID.
    pub async fn get_title_sort_titles(&self) -> Result<std::collections::HashMap<String, String>> {
        let rows: Vec<(String, String)> =
            sqlx::query_as("SELECT id, sort_title FROM titles WHERE sort_title IS NOT NULL")
                .fetch_all(&self.pool)
                .await?;
        Ok(rows.into_iter().collect())
    }

    /// Get an optional entry sort override.
    pub async fn get_entry_sort_title(&self, entry_id: &str) -> Result<Option<String>> {
        Ok(
            sqlx::query_scalar::<_, Option<String>>("SELECT sort_title FROM ids WHERE id = ?")
                .bind(entry_id)
                .fetch_optional(&self.pool)
                .await?
                .flatten(),
        )
    }

    // ========== Dimensions Cache ==========

    /// Get cached dimensions for an entry
    /// Returns None if not cached (needs extraction)
    pub async fn get_dimensions(&self, entry_id: &str) -> Result<Option<Vec<StoredDimension>>> {
        let rows: Vec<(i64, i64)> = sqlx::query_as(
            "SELECT width, height FROM dimensions WHERE entry_id = ? ORDER BY page_num",
        )
        .bind(entry_id)
        .fetch_all(&self.pool)
        .await?;

        if rows.is_empty() {
            return Ok(None);
        }

        let dims = rows
            .into_iter()
            .map(|(width, height)| StoredDimension {
                width: width as u32,
                height: height as u32,
            })
            .collect();

        Ok(Some(dims))
    }

    /// Save dimensions for an entry (replaces existing)
    /// Stores nothing when the entry has been deleted: `dimensions` has no
    /// foreign key that would refuse the rows.
    pub async fn save_dimensions(&self, entry_id: &str, dimensions: &[(u32, u32)]) -> Result<()> {
        let mut tx = self.pool.begin().await?;

        // Delete existing dimensions for this entry
        sqlx::query("DELETE FROM dimensions WHERE entry_id = ?")
            .bind(entry_id)
            .execute(&mut *tx)
            .await?;

        // The delete above took the write lock, so the entry cannot disappear
        // between this check and the commit.
        let entry_exists: bool =
            sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM ids WHERE id = ?)")
                .bind(entry_id)
                .fetch_one(&mut *tx)
                .await?;
        let dimensions = if entry_exists { dimensions } else { &[] };

        // Insert new dimensions
        for (page_num, (width, height)) in dimensions.iter().enumerate() {
            sqlx::query(
                "INSERT INTO dimensions (entry_id, page_num, width, height) VALUES (?, ?, ?, ?)",
            )
            .bind(entry_id)
            .bind(page_num as i64)
            .bind(*width as i64)
            .bind(*height as i64)
            .execute(&mut *tx)
            .await?;
        }

        tx.commit().await?;
        Ok(())
    }

    /// Number of stored page dimensions per entry
    pub async fn dimension_counts(&self) -> Result<std::collections::HashMap<String, usize>> {
        let rows: Vec<(String, i64)> =
            sqlx::query_as("SELECT entry_id, COUNT(*) FROM dimensions GROUP BY entry_id")
                .fetch_all(&self.pool)
                .await?;
        Ok(rows
            .into_iter()
            .map(|(id, count)| (id, count as usize))
            .collect())
    }

    /// IDs of the entries that have a thumbnail of the full size
    pub async fn thumbnail_ids(&self) -> Result<std::collections::HashSet<String>> {
        let ids: Vec<String> = sqlx::query_scalar(
            "SELECT id FROM thumbnails WHERE id NOT IN (SELECT id FROM small_covers)",
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(ids.into_iter().collect())
    }
}

/// Generate a random password for initial admin (matches original random_str behavior)
fn generate_random_password() -> String {
    use rand::Rng;
    const CHARSET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ\
                             abcdefghijklmnopqrstuvwxyz\
                             0123456789";
    const PASSWORD_LEN: usize = 12;
    let mut rng = rand::thread_rng();

    (0..PASSWORD_LEN)
        .map(|_| {
            let idx = rng.gen_range(0..CHARSET.len());
            CHARSET[idx] as char
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use sqlx::sqlite::{SqliteConnectOptions, SqlitePool};

    use super::Storage;

    #[tokio::test]
    async fn missing_titles_and_entries_are_split_and_deleted_independently() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::new(&dir.path().join("test.db")).await.unwrap();

        sqlx::query("INSERT INTO titles (id, path, signature, unavailable) VALUES (?, ?, ?, 1)")
            .bind("title-id")
            .bind("Series")
            .bind("title-signature")
            .execute(&storage.pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO ids (id, path, signature, unavailable) VALUES (?, ?, ?, 1)")
            .bind("entry-id")
            .bind("Series/Volume.cbz")
            .bind("entry-signature")
            .execute(&storage.pool)
            .await
            .unwrap();

        let titles = storage.get_missing_titles().await.unwrap();
        let entries = storage.get_missing_entries().await.unwrap();
        assert_eq!(titles.len(), 1);
        assert_eq!(titles[0].id, "title-id");
        assert_eq!(titles[0].signature.as_deref(), Some("title-signature"));
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].id, "entry-id");
        assert_eq!(entries[0].signature.as_deref(), Some("entry-signature"));

        storage.delete_missing_title("title-id").await.unwrap();
        assert!(storage.get_missing_titles().await.unwrap().is_empty());
        assert_eq!(storage.get_missing_entries().await.unwrap().len(), 1);

        assert_eq!(storage.delete_all_missing_entries().await.unwrap(), 1);
        assert!(storage.get_missing_entries().await.unwrap().is_empty());
    }

    async fn insert_entry_with_cached_rows(storage: &Storage, id: &str, unavailable: bool) {
        sqlx::query("INSERT INTO ids (id, path, signature, unavailable) VALUES (?, ?, ?, ?)")
            .bind(id)
            .bind(format!("Series/{id}.cbz"))
            .bind(format!("{id}-signature"))
            .bind(unavailable)
            .execute(&storage.pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO thumbnails (id, data, filename, mime, size) VALUES (?, x'00', 't.jpg', 'image/jpeg', 1)",
        )
        .bind(id)
        .execute(&storage.pool)
        .await
        .unwrap();
        storage
            .save_dimensions(id, &[(100, 200), (100, 200)])
            .await
            .unwrap();
    }

    async fn cached_row_counts(storage: &Storage, id: &str) -> (i64, i64, i64) {
        let count = |table: &'static str, column: &'static str| {
            let sql = format!("SELECT COUNT(*) FROM {table} WHERE {column} = ?");
            async move {
                sqlx::query_scalar::<_, i64>(&sql)
                    .bind(id)
                    .fetch_one(&storage.pool)
                    .await
                    .unwrap()
            }
        };
        (
            count("ids", "id").await,
            count("thumbnails", "id").await,
            count("dimensions", "entry_id").await,
        )
    }

    #[tokio::test]
    async fn deleting_missing_entries_removes_their_cached_rows_only() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::new(&dir.path().join("test.db")).await.unwrap();
        insert_entry_with_cached_rows(&storage, "missing-one", true).await;
        insert_entry_with_cached_rows(&storage, "missing-two", true).await;
        insert_entry_with_cached_rows(&storage, "available", false).await;

        // An available entry is never deleted, and keeps its dimensions.
        assert_eq!(storage.delete_missing_entry("available").await.unwrap(), 0);
        assert_eq!(cached_row_counts(&storage, "available").await, (1, 1, 2));

        assert_eq!(
            storage.delete_missing_entry("missing-one").await.unwrap(),
            1
        );
        assert_eq!(cached_row_counts(&storage, "missing-one").await, (0, 0, 0));
        assert_eq!(cached_row_counts(&storage, "missing-two").await, (1, 1, 2));

        assert_eq!(storage.delete_all_missing_entries().await.unwrap(), 1);
        assert_eq!(cached_row_counts(&storage, "missing-two").await, (0, 0, 0));
        assert_eq!(cached_row_counts(&storage, "available").await, (1, 1, 2));
    }

    #[tokio::test]
    async fn dimensions_of_a_deleted_entry_are_not_stored() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::new(&dir.path().join("test.db")).await.unwrap();
        insert_entry_with_cached_rows(&storage, "entry", true).await;
        storage.delete_missing_entry("entry").await.unwrap();

        storage.save_dimensions("entry", &[(1, 2)]).await.unwrap();

        assert_eq!(cached_row_counts(&storage, "entry").await, (0, 0, 0));
    }

    #[tokio::test]
    async fn databases_older_than_the_last_mango_migration_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mango.db");
        let mango = SqlitePool::connect_with(
            SqliteConnectOptions::new()
                .filename(&path)
                .create_if_missing(true),
        )
        .await
        .unwrap();
        // Mango's schema after its migration 11.
        sqlx::raw_sql(
            "CREATE TABLE users (username TEXT NOT NULL, password TEXT NOT NULL, token TEXT, admin INTEGER NOT NULL);
             CREATE TABLE ids (path TEXT NOT NULL, id TEXT NOT NULL, signature TEXT, unavailable INTEGER NOT NULL DEFAULT 0);
             CREATE TABLE titles (id TEXT NOT NULL, path TEXT NOT NULL, signature TEXT, unavailable INTEGER NOT NULL DEFAULT 0);
             CREATE UNIQUE INDEX id_idx ON ids (id);
             CREATE UNIQUE INDEX titles_id_idx ON titles (id);
             INSERT INTO users VALUES ('reader', 'hash', NULL, 0);
             INSERT INTO titles VALUES ('title', 'Series', 'signature', 1);",
        )
        .execute(&mango)
        .await
        .unwrap();

        let error = Storage::new(&path).await.err().unwrap().to_string();
        assert!(error.contains("Mango 0.27"), "{error}");
        let tables: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM sqlite_master WHERE type = 'table'")
                .fetch_one(&mango)
                .await
                .unwrap();
        assert_eq!(tables, 3);

        // Mango's last migration.
        sqlx::raw_sql(
            "ALTER TABLE ids ADD COLUMN sort_title TEXT;
             ALTER TABLE titles ADD COLUMN sort_title TEXT;",
        )
        .execute(&mango)
        .await
        .unwrap();
        mango.close().await;

        let storage = Storage::new(&path).await.unwrap();
        assert_eq!(
            storage.list_users().await.unwrap(),
            [("reader".to_string(), false)]
        );
        assert_eq!(storage.get_missing_titles().await.unwrap()[0].id, "title");
    }
}
