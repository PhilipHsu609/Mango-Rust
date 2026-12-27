use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use tokio::sync::Mutex;

use crate::error::{Error, Result};
use crate::library::{Library, Title};
use crate::Storage;

#[derive(Clone, Copy)]
enum IdTable {
    Titles,
    Entries,
}

impl IdTable {
    fn name(self) -> &'static str {
        match self {
            Self::Titles => "titles",
            Self::Entries => "ids",
        }
    }
}

/// The ID of a title or entry with the path and signature that identify it.
struct IdRecord {
    id: String,
    path: String,
    signature: String,
}

struct StoredId {
    id: String,
    path: String,
    signature: Option<String>,
    available: bool,
}

/// Table rows as they were when this scan first needed an ID.
struct IdIndex {
    rows: Vec<StoredId>,
    by_path: HashMap<String, usize>,
    by_signature: HashMap<String, Vec<usize>>,
}

impl IdIndex {
    async fn load(storage: &Storage, table: IdTable) -> Result<Self> {
        let query = format!(
            "SELECT id, path, signature, unavailable FROM {}",
            table.name()
        );
        let stored: Vec<(String, String, Option<String>, i64)> =
            sqlx::query_as(&query).fetch_all(storage.pool()).await?;
        let mut rows = Vec::with_capacity(stored.len());
        let mut by_path = HashMap::with_capacity(stored.len());
        let mut by_signature: HashMap<String, Vec<usize>> = HashMap::new();
        for (index, (id, path, signature, unavailable)) in stored.into_iter().enumerate() {
            by_path.insert(path.clone(), index);
            if let Some(signature) = &signature {
                by_signature
                    .entry(signature.clone())
                    .or_default()
                    .push(index);
            }
            rows.push(StoredId {
                id,
                path,
                signature,
                available: unavailable == 0,
            });
        }
        Ok(Self {
            rows,
            by_path,
            by_signature,
        })
    }

    /// The row for a scanned path, or else the row it was moved or renamed from.
    /// A row whose own path still exists was not moved: that path keeps the ID.
    fn find(
        &self,
        library_path: &Path,
        path: &str,
        signature: &str,
        used: &HashSet<String>,
    ) -> Option<&StoredId> {
        if let Some(&index) = self.by_path.get(path) {
            let row = &self.rows[index];
            return (!used.contains(&row.id)).then_some(row);
        }
        self.by_signature
            .get(signature)?
            .iter()
            .map(|&index| &self.rows[index])
            .filter(|row| !used.contains(&row.id) && !library_path.join(&row.path).exists())
            .max_by(|left, right| {
                left.available.cmp(&right.available).then_with(|| {
                    path_component_similarity(&left.path, path)
                        .total_cmp(&path_component_similarity(&right.path, path))
                })
            })
    }
}

/// ID assignment state of one table during one scan.
#[derive(Default)]
struct TableIds {
    index: Option<IdIndex>,
    /// Every ID given out by this scan.
    used: HashSet<String>,
    /// New and changed rows, in the order they must be written.
    pending: Vec<IdRecord>,
}

impl TableIds {
    async fn load(&mut self, storage: &Storage, table: IdTable) -> Result<()> {
        if self.index.is_none() {
            self.index = Some(IdIndex::load(storage, table).await?);
        }
        Ok(())
    }

    /// Replace the provisional `id` with the stored one, if there is any.
    fn assign(
        &mut self,
        library_path: &Path,
        path: &Path,
        signature: &str,
        id: &mut String,
    ) -> Result<()> {
        let path = relative_path(library_path, path)?;
        let stored = self
            .index
            .as_ref()
            .and_then(|index| index.find(library_path, &path, signature, &self.used));
        let unchanged = stored.is_some_and(|row| {
            row.path == path && row.signature.as_deref() == Some(signature) && row.available
        });
        if let Some(row) = stored {
            id.clone_from(&row.id);
        }
        self.used.insert(id.clone());
        if !unchanged {
            self.pending.push(IdRecord {
                id: id.clone(),
                path,
                signature: signature.to_string(),
            });
        }
        Ok(())
    }
}

#[derive(Default)]
struct ScanIds {
    titles: TableIds,
    entries: TableIds,
}

impl ScanIds {
    fn assign_tree(
        &mut self,
        library_path: &Path,
        title: &mut Title,
        parent_id: Option<String>,
    ) -> Result<()> {
        title.parent_id = parent_id;
        self.titles
            .assign(library_path, &title.path, &title.signature, &mut title.id)?;
        for entry in &mut title.entries {
            self.entries
                .assign(library_path, &entry.path, &entry.signature, &mut entry.id)?;
        }
        for nested in &mut title.nested_titles {
            self.assign_tree(library_path, nested, Some(title.id.clone()))?;
        }
        Ok(())
    }
}

/// Gives out the IDs of one scan, each at most once across all of its workers.
pub(super) struct IdRegistry {
    storage: Storage,
    library_path: PathBuf,
    state: Mutex<ScanIds>,
}

impl IdRegistry {
    pub(super) fn new(storage: Storage, library_path: PathBuf) -> Self {
        Self {
            storage,
            library_path,
            state: Mutex::default(),
        }
    }

    /// Keep the IDs of an unchanged title tree. Returns false, keeping none, if
    /// a file that moved during the scan already took one of them.
    pub(super) async fn reuse(&self, title: &Title) -> bool {
        let titles = || std::iter::once(title).chain(title.deep_titles());
        let entries = title.deep_entries();
        let mut state = self.state.lock().await;
        if titles().any(|title| state.titles.used.contains(&title.id))
            || entries
                .iter()
                .any(|entry| state.entries.used.contains(&entry.id))
        {
            return false;
        }
        state
            .titles
            .used
            .extend(titles().map(|title| title.id.clone()));
        state
            .entries
            .used
            .extend(entries.iter().map(|entry| entry.id.clone()));
        true
    }

    /// Assign stored or new IDs to a scanned title tree.
    pub(super) async fn assign(&self, title: &mut Title) -> Result<()> {
        let mut state = self.state.lock().await;
        // Most rescans need no ID lookups; load the tables only if a title changed.
        state.titles.load(&self.storage, IdTable::Titles).await?;
        state.entries.load(&self.storage, IdTable::Entries).await?;
        state.assign_tree(&self.library_path, title, None)
    }

    /// Write the IDs assigned since the last call, and drop the stored page
    /// sizes of `changed_entries`, in one transaction.
    pub(super) async fn save(&self, changed_entries: &[String]) -> Result<()> {
        let (titles, entries) = {
            let mut state = self.state.lock().await;
            (
                std::mem::take(&mut state.titles.pending),
                std::mem::take(&mut state.entries.pending),
            )
        };
        if titles.is_empty() && entries.is_empty() && changed_entries.is_empty() {
            return Ok(());
        }

        let mut tx = self.storage.pool().begin().await?;
        for (table, records) in [(IdTable::Titles, &titles), (IdTable::Entries, &entries)] {
            let query = format!(
                "INSERT INTO {} (id, path, signature, unavailable) VALUES (?, ?, ?, 0)
                 ON CONFLICT(id) DO UPDATE
                 SET path = excluded.path, signature = excluded.signature, unavailable = 0
                 ON CONFLICT(path) DO UPDATE
                 SET id = excluded.id, signature = excluded.signature, unavailable = 0",
                table.name()
            );
            for record in records {
                sqlx::query(&query)
                    .bind(&record.id)
                    .bind(&record.path)
                    .bind(&record.signature)
                    .execute(&mut *tx)
                    .await?;
            }
        }
        for id in changed_entries {
            sqlx::query("DELETE FROM dimensions WHERE entry_id = ?")
                .bind(id)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        tracing::info!(
            "Saved {} new or changed titles and {} new or changed entries to database",
            titles.len(),
            entries.len()
        );
        Ok(())
    }
}

fn relative_path(library_path: &Path, path: &Path) -> Result<String> {
    let relative = path.strip_prefix(library_path).map_err(|_| {
        Error::Internal(format!(
            "Path {} is not within library root {}",
            path.display(),
            library_path.display()
        ))
    })?;
    Ok(relative.to_string_lossy().into_owned())
}

/// Mark database entries as unavailable if their files no longer exist
/// This is called after scan completes to detect missing files
pub(super) async fn mark_unavailable(library: &Library) -> Result<()> {
    let all_titles = library.all_titles();
    let title_ids: HashSet<&str> = all_titles.iter().map(|title| title.id.as_str()).collect();
    // Entries beneath removed titles are absent here, so they are marked too.
    let entry_ids: HashSet<&str> = all_titles
        .iter()
        .flat_map(|title| title.entries.iter().map(|entry| entry.id.as_str()))
        .collect();

    let mut tx = library.storage.pool().begin().await?;
    for (table, label, found) in [
        (IdTable::Titles, "titles", &title_ids),
        (IdTable::Entries, "entries", &entry_ids),
    ] {
        let query = format!("SELECT id, unavailable FROM {}", table.name());
        let rows: Vec<(String, i64)> = sqlx::query_as(&query).fetch_all(&mut *tx).await?;
        let mut missing = Vec::new();
        let mut restored = Vec::new();
        for (id, unavailable) in &rows {
            match (found.contains(id.as_str()), *unavailable != 0) {
                (false, false) => missing.push(id.as_str()),
                (true, true) => restored.push(id.as_str()),
                _ => {}
            }
        }
        update_unavailable(&mut tx, table, &missing, 1).await?;
        update_unavailable(&mut tx, table, &restored, 0).await?;
        if !missing.is_empty() {
            tracing::info!("Marked {} {} as unavailable", missing.len(), label);
        }
        if !restored.is_empty() {
            tracing::info!("Restored {} {} as available", restored.len(), label);
        }
    }
    tx.commit().await?;
    Ok(())
}

async fn update_unavailable(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    table: IdTable,
    ids: &[&str],
    unavailable: i32,
) -> Result<()> {
    const CHUNK_SIZE: usize = 500; // Well under SQLite's 999 limit

    for chunk in ids.chunks(CHUNK_SIZE) {
        let placeholders = vec!["?"; chunk.len()].join(",");
        let query_str = format!(
            "UPDATE {} SET unavailable = {} WHERE id IN ({})",
            table.name(),
            unavailable,
            placeholders
        );
        let mut query = sqlx::query(&query_str);
        for id in chunk {
            query = query.bind(*id);
        }
        query.execute(&mut **tx).await?;
    }
    Ok(())
}

fn path_component_similarity(left: &str, right: &str) -> f64 {
    let left = Path::new(left);
    let right = Path::new(right);
    let component_count = left.components().count().min(right.components().count());
    if component_count == 0 {
        return 0.0;
    }

    let matching_components = left
        .components()
        .rev()
        .zip(right.components().rev())
        .filter(|(left, right)| left == right)
        .count();
    matching_components as f64 / component_count as f64
}
