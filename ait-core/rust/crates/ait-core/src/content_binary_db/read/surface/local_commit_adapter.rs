use super::*;

// The retained raw Snapshot surface consumes this projection through its legacy name.
pub(super) use commit_tree_manifest_path_from_view as snapshot_tree_manifest_path_from_view;

const BLAME_REVERSE_ARCHIVE_RESET_INTERVAL: usize = 128;

impl<B, const WRITE_LAYOUT: u32> LocalCommitTreeReadStore for BinaryDbSnapshotStore<B, WRITE_LAYOUT>
where
    B: BinaryDb,
{
    fn snapshot_tree_root_locator(
        &self,
        snapshot_id: &str,
    ) -> Result<CommitTreeRootLocator, String> {
        let read = self.begin_read_txn();
        let view = self
            .get_snapshot_view(&read, snapshot_id)?
            .ok_or_else(|| format!("Unknown snapshot: {snapshot_id}"))?;
        commit_tree_root_locator_from_view(&view)
    }

    fn snapshot_tree_manifest_path(&self, snapshot_id: &str) -> Result<String, String> {
        let read = self.begin_read_txn();
        let view = self
            .get_snapshot_view(&read, snapshot_id)?
            .ok_or_else(|| format!("Unknown snapshot: {snapshot_id}"))?;
        commit_tree_manifest_path_from_view(&view)
    }

    fn snapshot_tree_path_delta(
        &self,
        old_snapshot_id: Option<&str>,
        new_snapshot_id: Option<&str>,
    ) -> Result<CommitPathDelta, String> {
        let old_rows = self
            .snapshot_tree_file_rows(old_snapshot_id)?
            .into_iter()
            .map(|row| (row.path.clone(), row))
            .collect::<BTreeMap<_, _>>();
        let new_rows = self
            .snapshot_tree_file_rows(new_snapshot_id)?
            .into_iter()
            .map(|row| (row.path.clone(), row))
            .collect::<BTreeMap<_, _>>();
        let mut status_by_path = BTreeMap::new();
        for path in old_rows.keys().chain(new_rows.keys()) {
            if status_by_path.contains_key(path) {
                continue;
            }
            match (old_rows.get(path), new_rows.get(path)) {
                (None, Some(_)) => {
                    status_by_path.insert(path.clone(), "added".to_string());
                }
                (Some(_), None) => {
                    status_by_path.insert(path.clone(), "deleted".to_string());
                }
                (Some(old), Some(new))
                    if old.blob_id != new.blob_id
                        || old.sha256 != new.sha256
                        || old.size_bytes != new.size_bytes =>
                {
                    status_by_path.insert(path.clone(), "modified".to_string());
                }
                (Some(old), Some(new)) if old.mode != new.mode => {
                    status_by_path.insert(path.clone(), "mode_changed".to_string());
                }
                _ => {}
            }
        }
        Ok(CommitPathDelta {
            affected_paths: status_by_path.keys().cloned().collect(),
            status_by_path,
        })
    }

    fn snapshot_tree_file_rows(
        &self,
        snapshot_id: Option<&str>,
    ) -> Result<Vec<CommitFileRow>, String> {
        let Some(snapshot_id) = snapshot_id.map(str::trim).filter(|value| !value.is_empty()) else {
            return Ok(Vec::new());
        };
        let read = self.begin_read_txn();
        self.snapshot_tree_file_rows_with_cache(
            &read,
            snapshot_id,
            &mut BinaryDbTreeReadCache::default(),
        )
    }

    fn snapshot_tree_path_file_rows(
        &self,
        snapshot_id: &str,
        paths: &[String],
    ) -> Result<BTreeMap<String, CommitFileRow>, String> {
        let read = self.begin_read_txn();
        let root_tree_id = self
            .get_snapshot_view(&read, snapshot_id)?
            .and_then(|view| view.root_tree_id)
            .ok_or_else(|| missing_root_tree_pack_locator_error(snapshot_id))?;
        let mut requested = BinaryCommitPathRequest::default();
        for path in paths {
            requested.insert(&require_literal_path(path)?);
        }
        let mut rows = BTreeMap::new();
        let mut visited = BTreeSet::new();
        let mut cache = BinaryDbTreeReadCache::default();
        collect_binary_commit_path_file_rows::<B, WRITE_LAYOUT>(
            &read,
            self.repo_root(),
            &root_tree_id,
            &requested,
            &mut rows,
            &mut visited,
            &mut cache,
        )?;
        Ok(rows)
    }

    fn snapshot_tree_path_rows(
        &self,
        snapshot_id: &str,
        paths: &[String],
    ) -> Result<BTreeMap<String, JsonValue>, String> {
        Ok(self
            .snapshot_tree_path_file_rows(snapshot_id, paths)?
            .into_iter()
            .map(|(path, row)| (path, commit_file_row_json(&row)))
            .collect())
    }

    fn snapshot_tree_path_rows_for_snapshots(
        &self,
        snapshot_ids: &[String],
        path: &str,
    ) -> Result<BTreeMap<String, JsonValue>, String> {
        let normalized_path = require_literal_path(path)?;
        let mut rows = BTreeMap::new();
        if snapshot_ids.is_empty() {
            return Ok(rows);
        }
        let read = self.begin_read_txn();
        let mut cache = BinaryDbTreeReadCache::default();
        for snapshot_id in snapshot_ids {
            let normalized_snapshot_id = require_non_empty(snapshot_id, "snapshot_id")?;
            let root_tree_id = self
                .get_snapshot_view(&read, &normalized_snapshot_id)?
                .and_then(|view| view.root_tree_id)
                .ok_or_else(|| missing_root_tree_pack_locator_error(&normalized_snapshot_id))?;
            if let Some(row) = binary_commit_path_file_row::<B, WRITE_LAYOUT>(
                &read,
                self.repo_root(),
                &root_tree_id,
                &normalized_path,
                &mut cache,
            )? {
                rows.insert(normalized_snapshot_id, commit_file_row_json(&row));
            }
        }
        Ok(rows)
    }

    fn snapshot_tree_path_blob_rows_for_snapshots(
        &self,
        snapshot_ids: &[String],
        path: &str,
    ) -> Result<Vec<CommitPathBlobRow>, String> {
        let _range = crate::perfetto_range!("ait.core.blame.path_history_bulk_read");
        let normalized_path = require_literal_path(path)?;
        let mut rows = Vec::new();
        if snapshot_ids.is_empty() {
            return Ok(rows);
        }
        let mut cache = BinaryDbTreeReadCache::default();
        let read = self.begin_read_txn();
        for (snapshot_index, snapshot_id) in snapshot_ids.iter().enumerate() {
            let _snapshot_range = crate::perfetto_range!("ait.core.blame.snapshot_path");
            let normalized_snapshot_id = require_non_empty(snapshot_id, "snapshot_id")?;
            let root_tree_id = {
                let _range = crate::perfetto_range!("ait.core.blame.snapshot_lookup");
                self.get_snapshot_view(&read, &normalized_snapshot_id)?
                    .and_then(|view| view.root_tree_id)
            };
            let Some(root_tree_id) = root_tree_id else {
                continue;
            };
            let entry = {
                let _range = crate::perfetto_range!("ait.core.blame.snapshot_path_entry");
                binary_commit_path_entry::<B, WRITE_LAYOUT>(
                    &read,
                    self.repo_root(),
                    &root_tree_id,
                    &normalized_path,
                    &mut cache,
                )?
            };
            if let Some(entry) = entry {
                rows.push(CommitPathBlobRow {
                    snapshot_index,
                    blob_id: entry.target_id,
                });
            }
        }
        Ok(rows)
    }

    fn visit_snapshot_tree_path_blobs_reverse(
        &self,
        snapshot_ids: &[String],
        path: &str,
        visitor: &mut dyn FnMut(usize, Option<String>) -> Result<bool, String>,
    ) -> Result<(), String> {
        let _range = crate::perfetto_range!("ait.core.blame.path_history_reverse_visit");
        let normalized_path = require_literal_path(path)?;
        if snapshot_ids.is_empty() {
            return Ok(());
        }
        let mut cache = BinaryDbTreeReadCache::default();
        let read = self.begin_read_txn();
        let mut visited_count = 0_usize;
        for (snapshot_index, snapshot_id) in snapshot_ids.iter().enumerate().rev() {
            let _snapshot_range = crate::perfetto_range!("ait.core.blame.reverse_snapshot_path");
            let normalized_snapshot_id = require_non_empty(snapshot_id, "snapshot_id")?;
            let root_tree_id = {
                let _range = crate::perfetto_range!("ait.core.blame.snapshot_lookup");
                self.get_snapshot_view(&read, &normalized_snapshot_id)?
                    .and_then(|view| view.root_tree_id)
            };
            let blob_id = match root_tree_id {
                Some(root_tree_id) => {
                    let _range = crate::perfetto_range!("ait.core.blame.snapshot_path_entry");
                    binary_commit_path_entry::<B, WRITE_LAYOUT>(
                        &read,
                        self.repo_root(),
                        &root_tree_id,
                        &normalized_path,
                        &mut cache,
                    )?
                    .map(|entry| entry.target_id)
                }
                None => None,
            };
            let keep_visiting = visitor(snapshot_index, blob_id)?;
            cache.clear_tree_entries();
            visited_count += 1;
            if visited_count.is_multiple_of(BLAME_REVERSE_ARCHIVE_RESET_INTERVAL) {
                cache.clear_archives();
            }
            if !keep_visiting {
                break;
            }
        }
        Ok(())
    }

    fn snapshot_tree_path_row(
        &self,
        snapshot_id: &str,
        path: &str,
    ) -> Result<Option<JsonValue>, String> {
        let normalized_path = require_literal_path(path)?;
        let read = self.begin_read_txn();
        let root_tree_id = self
            .get_snapshot_view(&read, snapshot_id)?
            .and_then(|view| view.root_tree_id)
            .ok_or_else(|| missing_root_tree_pack_locator_error(snapshot_id))?;
        let mut cache = BinaryDbTreeReadCache::default();
        Ok(binary_commit_path_file_row::<B, WRITE_LAYOUT>(
            &read,
            self.repo_root(),
            &root_tree_id,
            &normalized_path,
            &mut cache,
        )?
        .map(|row| commit_file_row_json(&row)))
    }
}

pub(super) fn commit_tree_root_locator_from_view(
    view: &BinarySnapshotView,
) -> Result<CommitTreeRootLocator, String> {
    let root_tree_id = view
        .root_tree_id
        .clone()
        .ok_or_else(|| missing_root_tree_pack_locator_error(&view.snapshot_id))?;
    let root_tree_pack_id = view
        .root_tree_pack_id
        .clone()
        .ok_or_else(|| missing_root_tree_pack_locator_error(&view.snapshot_id))?;
    Ok(CommitTreeRootLocator {
        root_tree_id,
        root_tree_pack_id,
        root_entry_ordinal: i64::from(view.root_entry_ordinal),
    })
}

pub(super) fn commit_tree_manifest_path_from_view(
    view: &BinarySnapshotView,
) -> Result<String, String> {
    let root_tree_id = view
        .root_tree_id
        .as_deref()
        .ok_or_else(|| missing_root_tree_pack_locator_error(&view.snapshot_id))?;
    let root_tree_pack_path = view
        .root_tree_pack_path
        .as_deref()
        .ok_or_else(|| missing_root_tree_pack_locator_error(&view.snapshot_id))?;
    Ok(crate::pack_substrate::tree_pack_manifest_path(
        root_tree_pack_path,
        &format!("trees/{root_tree_id}.json"),
    ))
}

pub(super) fn collect_binary_commit_file_rows<B, const WRITE_LAYOUT: u32>(
    read: &BinaryDbReadTxn<'_, B>,
    repo_root: &StorePath,
    tree_id: &str,
    prefix: &str,
    rows: &mut Vec<CommitFileRow>,
    visited: &mut BTreeSet<String>,
    cache: &mut BinaryDbTreeReadCache,
) -> Result<(), String>
where
    B: BinaryDb,
{
    if !visited.insert(tree_id.to_string()) {
        return Err(format!(
            "cycle detected while reading Binary DB snapshot tree {tree_id}"
        ));
    }
    let result = (|| {
        let tree = get_tree_view_by_id_with_cache::<B, WRITE_LAYOUT>(read, tree_id, cache)?
            .ok_or_else(|| format!("Unknown Binary DB tree: {tree_id}"))?;
        for entry in
            list_tree_entry_views_at::<B, WRITE_LAYOUT>(read, repo_root, tree.tree_index, cache)?
        {
            #[cfg(test)]
            crate::binary_db::read_profile::note("algo_native_tree_edge_checks", 0);
            let path = join_path(prefix, &entry.entry_name);
            if entry.entry_type == "tree" {
                collect_binary_commit_file_rows::<B, WRITE_LAYOUT>(
                    read,
                    repo_root,
                    &entry.target_id,
                    &path,
                    rows,
                    visited,
                    cache,
                )?;
                continue;
            }
            let blob = get_blob_view_by_id::<B, WRITE_LAYOUT>(read, &entry.target_id)?
                .ok_or_else(|| format!("Unknown Binary DB blob: {}", entry.target_id))?;
            rows.push(CommitFileRow {
                path,
                blob_id: blob.blob_id,
                size_bytes: i64::try_from(blob.size_bytes)
                    .map_err(|_| format!("blob size overflows i64: {}", blob.size_bytes))?,
                mode: entry.mode.unwrap_or_default(),
                sha256: blob.sha256,
            });
        }
        Ok(())
    })();
    visited.remove(tree_id);
    result
}

#[derive(Default)]
struct BinaryCommitPathRequest {
    terminal_paths: BTreeSet<String>,
    children: BTreeMap<String, BinaryCommitPathRequest>,
}

impl BinaryCommitPathRequest {
    fn insert(&mut self, normalized_path: &str) {
        let parts = normalized_path
            .split('/')
            .filter(|value| !value.is_empty())
            .collect::<Vec<_>>();
        if parts.is_empty() {
            return;
        }
        let mut request = self;
        for part in parts {
            request = request.children.entry(part.to_string()).or_default();
        }
        request.terminal_paths.insert(normalized_path.to_string());
    }
}

fn collect_binary_commit_path_file_rows<B, const WRITE_LAYOUT: u32>(
    read: &BinaryDbReadTxn<'_, B>,
    repo_root: &StorePath,
    tree_id: &str,
    request: &BinaryCommitPathRequest,
    rows: &mut BTreeMap<String, CommitFileRow>,
    visited: &mut BTreeSet<String>,
    cache: &mut BinaryDbTreeReadCache,
) -> Result<(), String>
where
    B: BinaryDb,
{
    if request.children.is_empty() {
        return Ok(());
    }
    if !visited.insert(tree_id.to_string()) {
        return Err(format!(
            "cycle detected while reading Binary DB snapshot tree {tree_id}"
        ));
    }
    let result = (|| {
        let tree = get_tree_view_by_id_with_cache::<B, WRITE_LAYOUT>(read, tree_id, cache)?
            .ok_or_else(|| format!("Unknown Binary DB tree: {tree_id}"))?;
        let entries =
            list_tree_entry_views_at::<B, WRITE_LAYOUT>(read, repo_root, tree.tree_index, cache)?
                .into_iter()
                .map(|entry| (entry.entry_name.clone(), entry))
                .collect::<BTreeMap<_, _>>();
        for (component, child_request) in &request.children {
            let Some(entry) = entries.get(component) else {
                continue;
            };
            if entry.entry_type == "tree" {
                collect_binary_commit_path_file_rows::<B, WRITE_LAYOUT>(
                    read,
                    repo_root,
                    &entry.target_id,
                    child_request,
                    rows,
                    visited,
                    cache,
                )?;
                continue;
            }
            if entry.entry_type != "blob" || child_request.terminal_paths.is_empty() {
                continue;
            }
            let blob = get_blob_view_by_id::<B, WRITE_LAYOUT>(read, &entry.target_id)?
                .ok_or_else(|| format!("Unknown Binary DB blob: {}", entry.target_id))?;
            let size_bytes = i64::try_from(blob.size_bytes)
                .map_err(|_| format!("blob size overflows i64: {}", blob.size_bytes))?;
            for path in &child_request.terminal_paths {
                rows.insert(
                    path.clone(),
                    CommitFileRow {
                        path: path.clone(),
                        blob_id: blob.blob_id.clone(),
                        size_bytes,
                        mode: entry.mode.clone().unwrap_or_default(),
                        sha256: blob.sha256.clone(),
                    },
                );
            }
        }
        Ok(())
    })();
    visited.remove(tree_id);
    result
}

pub(super) fn binary_commit_path_entry<B, const WRITE_LAYOUT: u32>(
    read: &BinaryDbReadTxn<'_, B>,
    repo_root: &StorePath,
    root_tree_id: &str,
    normalized_path: &str,
    cache: &mut BinaryDbTreeReadCache,
) -> Result<Option<BinaryTreeEntryView>, String>
where
    B: BinaryDb,
{
    let _range = crate::perfetto_range!("ait.core.snapshot.path_entry");
    let parts = normalized_path
        .split('/')
        .filter(|value| !value.is_empty())
        .collect::<Vec<_>>();
    if parts.is_empty() {
        return Ok(None);
    }
    let mut current_tree_id = root_tree_id.to_string();
    for (index, part) in parts.iter().enumerate() {
        let tree = {
            let _range = crate::perfetto_range!("ait.core.snapshot.path_entry.tree_lookup");
            get_tree_view_by_id_with_cache::<B, WRITE_LAYOUT>(read, &current_tree_id, cache)?
                .ok_or_else(|| format!("Unknown Binary DB tree: {current_tree_id}"))?
        };
        let entries = {
            let _range = crate::perfetto_range!("ait.core.snapshot.path_entry.entries");
            list_tree_entry_views_at::<B, WRITE_LAYOUT>(read, repo_root, tree.tree_index, cache)?
        };
        let Some(entry) = entries.into_iter().find(|entry| entry.entry_name == *part) else {
            return Ok(None);
        };
        if index == parts.len() - 1 {
            if entry.entry_type != "blob" {
                return Ok(None);
            }
            return Ok(Some(entry));
        }
        if entry.entry_type != "tree" {
            return Ok(None);
        }
        current_tree_id = entry.target_id;
    }
    Ok(None)
}

pub(super) fn binary_commit_path_file_row<B, const WRITE_LAYOUT: u32>(
    read: &BinaryDbReadTxn<'_, B>,
    repo_root: &StorePath,
    root_tree_id: &str,
    normalized_path: &str,
    cache: &mut BinaryDbTreeReadCache,
) -> Result<Option<CommitFileRow>, String>
where
    B: BinaryDb,
{
    let Some(entry) = binary_commit_path_entry::<B, WRITE_LAYOUT>(
        read,
        repo_root,
        root_tree_id,
        normalized_path,
        cache,
    )?
    else {
        return Ok(None);
    };
    let blob = get_blob_view_by_id::<B, WRITE_LAYOUT>(read, &entry.target_id)?
        .ok_or_else(|| format!("Unknown Binary DB blob: {}", entry.target_id))?;
    Ok(Some(CommitFileRow {
        path: normalized_path.to_string(),
        blob_id: blob.blob_id,
        size_bytes: i64::try_from(blob.size_bytes)
            .map_err(|_| format!("blob size overflows i64: {}", blob.size_bytes))?,
        mode: entry.mode.unwrap_or_default(),
        sha256: blob.sha256,
    }))
}

pub(super) fn commit_file_row_json(row: &CommitFileRow) -> JsonValue {
    CommitJson::stateless().commit_file_row_payload(row)
}

pub(super) fn require_non_empty(value: &str, label: &str) -> Result<String, String> {
    let normalized = value.trim();
    if normalized.is_empty() {
        return Err(format!("{label} must not be empty."));
    }
    Ok(normalized.to_string())
}

fn require_literal_path(value: &str) -> Result<String, String> {
    if value.is_empty() {
        return Err("path must not be empty.".to_string());
    }
    Ok(value.to_string())
}

pub(super) fn missing_root_tree_pack_locator_error(snapshot_id: &str) -> String {
    format!(
        "Snapshot {snapshot_id} is missing root tree pack locator metadata; rerun `ait init --repair-existing` before reading history."
    )
}

pub(super) fn path_to_str(path: &std::path::Path) -> StoreResult<&str> {
    Ok(path
        .to_str()
        .ok_or_else(|| format!("path is not valid UTF-8: {}", path.display()))?)
}

impl<B: BinaryDb, const WRITE_LAYOUT: u32> BinaryDbSnapshotStore<B, WRITE_LAYOUT> {
    /// Caller owns the immutable transaction and the bounded metadata cache.
    pub(crate) fn snapshot_tree_file_rows_with_cache(
        &self,
        read: &BinaryDbReadTxn<'_, B>,
        snapshot_id: &str,
        cache: &mut BinaryDbTreeReadCache,
    ) -> Result<Vec<CommitFileRow>, String> {
        let root_tree_id = self
            .get_snapshot_view(read, snapshot_id)?
            .and_then(|view| view.root_tree_id)
            .ok_or_else(|| missing_root_tree_pack_locator_error(snapshot_id))?;
        let mut rows = Vec::new();
        let mut visited = BTreeSet::new();
        collect_binary_commit_file_rows::<B, WRITE_LAYOUT>(
            read,
            self.repo_root(),
            &root_tree_id,
            "",
            &mut rows,
            &mut visited,
            cache,
        )?;
        rows.sort_by(|left, right| left.path.cmp(&right.path));
        Ok(rows)
    }
}
