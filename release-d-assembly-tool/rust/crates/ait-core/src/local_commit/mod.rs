use crate::commit_store::{CommitRecord, CommitStore};
use crate::json_support::{json, JsonMap, JsonValue};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CommitAuthoringOptions {
    pub allow_unchanged_tree: bool,
}

mod commit;
mod export;
mod tree_rows;
mod types;
mod util;

pub(crate) use commit::*;
pub use export::*;
pub use tree_rows::*;
use types::*;
pub(crate) use types::{CommitFileEntry, TreeEntryRow, TreeRow};
use util::*;

// Existing public Rust spellings remain aliases of the canonical API.
pub use self::{
    commit_tree_file_rows_with_local_commit_tree_read_store as snapshot_tree_file_rows_with_local_snapshot_tree_read_store,
    commit_tree_manifest_path_with_local_commit_tree_read_store as snapshot_tree_manifest_path_with_local_snapshot_tree_read_store,
    commit_tree_path_blob_rows_for_commits_with_local_commit_tree_read_store as snapshot_tree_path_blob_rows_for_snapshots_with_local_snapshot_tree_read_store,
    commit_tree_path_delta_with_local_commit_tree_read_store as snapshot_tree_path_delta_with_local_snapshot_tree_read_store,
    commit_tree_path_file_rows_with_local_commit_tree_read_store as snapshot_tree_path_file_rows_with_local_snapshot_tree_read_store,
    commit_tree_path_row_with_local_commit_tree_read_store as snapshot_tree_path_row_with_local_snapshot_tree_read_store,
    commit_tree_path_rows_for_commits_with_local_commit_tree_read_store as snapshot_tree_path_rows_for_snapshots_with_local_snapshot_tree_read_store,
    commit_tree_path_rows_with_local_commit_tree_read_store as snapshot_tree_path_rows_with_local_snapshot_tree_read_store,
    commit_tree_root_locator_with_local_commit_tree_read_store as snapshot_tree_root_locator_with_local_snapshot_tree_read_store,
    create_commit_with_local_commit_operation_store as create_snapshot_with_local_snapshot_operation_store,
    create_commit_with_local_commit_write_store as create_snapshot_with_local_snapshot_write_store,
    export_commit_source_manifest_with_store as export_snapshot_source_manifest_with_store,
    get_branch_with_local_commit_read_store as get_line_with_local_snapshot_read_store,
    get_commit_with_local_commit_read_store as get_snapshot_with_local_snapshot_read_store,
    list_commits_with_local_commit_read_store as list_snapshots_with_local_snapshot_read_store,
    read_blob_bytes_with_local_commit_blob_read_store as read_blob_bytes_with_local_snapshot_blob_read_store,
    CommitAuthoringOptions as SnapshotAuthoringOptions,
    CommitCapturePreflight as SnapshotCapturePreflight, CommitFileRow as SnapshotFileRow,
    CommitPathBlobRow as SnapshotPathBlobRow, CommitPathDelta as SnapshotPathDelta,
    CommitSyncWindow as SnapshotSyncWindow, CommitTreeManifestIndex as SnapshotTreeManifestIndex,
    CommitTreeManifestRow as SnapshotTreeManifestRow,
    CommitTreeRootLocator as SnapshotTreeRootLocator,
    LocalCommitBlobReadStore as LocalSnapshotBlobReadStore,
    LocalCommitOperationStore as LocalSnapshotOperationStore,
    LocalCommitReadStore as LocalSnapshotReadStore,
    LocalCommitTreeReadStore as LocalSnapshotTreeReadStore,
    LocalCommitWriteStore as LocalSnapshotWriteStore,
};

/// A read-only check of the exact staged files before Commit publication.
pub type CommitCapturePreflight<'a> = &'a dyn Fn(&[CommitFileRow]) -> Result<(), String>;

pub trait LocalCommitWriteStore {
    fn create_commit(
        &self,
        repo_name: &str,
        branch_name: &str,
        message: Option<&str>,
        is_worktree: bool,
    ) -> Result<JsonValue, String> {
        self.create_snapshot(repo_name, branch_name, message, is_worktree)
    }

    fn create_commit_with_parents(
        &self,
        repo_name: &str,
        branch_name: &str,
        parent_commit_ids: &[String],
        message: Option<&str>,
        is_worktree: bool,
    ) -> Result<JsonValue, String> {
        self.create_snapshot_with_parents(
            repo_name,
            branch_name,
            parent_commit_ids,
            message,
            is_worktree,
        )
    }

    // Required legacy methods preserve existing external implementations.
    fn create_snapshot(
        &self,
        repo_name: &str,
        branch_name: &str,
        message: Option<&str>,
        is_worktree: bool,
    ) -> Result<JsonValue, String>;

    fn create_snapshot_with_parents(
        &self,
        repo_name: &str,
        branch_name: &str,
        parent_commit_ids: &[String],
        message: Option<&str>,
        is_worktree: bool,
    ) -> Result<JsonValue, String> {
        if parent_commit_ids.len() > 1 {
            return Err(
                "Ordered multi-parent Snapshot authoring is unavailable for this store."
                    .to_string(),
            );
        }
        self.create_snapshot(repo_name, branch_name, message, is_worktree)
    }
}

pub trait LocalCommitReadStore {
    fn get_commit(&self, commit_id: &str) -> Result<JsonValue, String> {
        self.get_snapshot(commit_id)
    }

    fn list_commits(&self) -> Result<JsonValue, String> {
        self.list_snapshots()
    }

    fn get_branch(&self, branch_name: &str) -> Result<JsonValue, String> {
        self.get_line(branch_name)
    }

    fn get_snapshot(&self, commit_id: &str) -> Result<JsonValue, String>;
    fn list_snapshots(&self) -> Result<JsonValue, String>;
    fn get_line(&self, branch_name: &str) -> Result<JsonValue, String>;
}

pub trait LocalCommitBlobReadStore {
    fn read_blob_bytes(&self, blob_id: &str) -> Result<Vec<u8>, String>;

    fn read_blob_bytes_batch(
        &self,
        blob_ids: &[String],
    ) -> Result<BTreeMap<String, Vec<u8>>, String> {
        let mut bytes_by_blob_id = BTreeMap::new();
        for blob_id in blob_ids {
            if bytes_by_blob_id.contains_key(blob_id) {
                continue;
            }
            bytes_by_blob_id.insert(blob_id.clone(), self.read_blob_bytes(blob_id)?);
        }
        Ok(bytes_by_blob_id)
    }
}

pub trait LocalCommitTreeReadStore {
    fn commit_tree_root_locator(&self, commit_id: &str) -> Result<CommitTreeRootLocator, String> {
        self.snapshot_tree_root_locator(commit_id)
    }

    fn commit_tree_manifest_path(&self, commit_id: &str) -> Result<String, String> {
        self.snapshot_tree_manifest_path(commit_id)
    }

    fn commit_tree_path_delta(
        &self,
        old_commit_id: Option<&str>,
        new_commit_id: Option<&str>,
    ) -> Result<CommitPathDelta, String> {
        self.snapshot_tree_path_delta(old_commit_id, new_commit_id)
    }

    fn commit_tree_file_rows(&self, commit_id: Option<&str>) -> Result<Vec<CommitFileRow>, String> {
        self.snapshot_tree_file_rows(commit_id)
    }

    fn commit_tree_path_file_rows(
        &self,
        commit_id: &str,
        paths: &[String],
    ) -> Result<BTreeMap<String, CommitFileRow>, String> {
        self.snapshot_tree_path_file_rows(commit_id, paths)
    }

    fn commit_tree_path_rows(
        &self,
        commit_id: &str,
        paths: &[String],
    ) -> Result<BTreeMap<String, JsonValue>, String> {
        self.snapshot_tree_path_rows(commit_id, paths)
    }

    fn commit_tree_path_rows_for_commits(
        &self,
        commit_ids: &[String],
        path: &str,
    ) -> Result<BTreeMap<String, JsonValue>, String> {
        self.snapshot_tree_path_rows_for_snapshots(commit_ids, path)
    }

    fn commit_tree_path_blob_rows_for_commits(
        &self,
        commit_ids: &[String],
        path: &str,
    ) -> Result<Vec<CommitPathBlobRow>, String> {
        self.snapshot_tree_path_blob_rows_for_snapshots(commit_ids, path)
    }

    fn visit_commit_tree_path_blobs_reverse(
        &self,
        commit_ids: &[String],
        path: &str,
        visitor: &mut dyn FnMut(usize, Option<String>) -> Result<bool, String>,
    ) -> Result<(), String> {
        self.visit_snapshot_tree_path_blobs_reverse(commit_ids, path, visitor)
    }

    fn commit_tree_path_row(
        &self,
        commit_id: &str,
        path: &str,
    ) -> Result<Option<JsonValue>, String> {
        self.snapshot_tree_path_row(commit_id, path)
    }

    // Required legacy methods and their defaults preserve existing implementations.
    fn snapshot_tree_root_locator(&self, commit_id: &str) -> Result<CommitTreeRootLocator, String>;
    fn snapshot_tree_manifest_path(&self, commit_id: &str) -> Result<String, String>;
    fn snapshot_tree_path_delta(
        &self,
        old_commit_id: Option<&str>,
        new_commit_id: Option<&str>,
    ) -> Result<CommitPathDelta, String>;
    fn snapshot_tree_file_rows(
        &self,
        commit_id: Option<&str>,
    ) -> Result<Vec<CommitFileRow>, String>;
    fn snapshot_tree_path_file_rows(
        &self,
        commit_id: &str,
        paths: &[String],
    ) -> Result<BTreeMap<String, CommitFileRow>, String>;
    fn snapshot_tree_path_rows(
        &self,
        commit_id: &str,
        paths: &[String],
    ) -> Result<BTreeMap<String, JsonValue>, String>;
    fn snapshot_tree_path_rows_for_snapshots(
        &self,
        commit_ids: &[String],
        path: &str,
    ) -> Result<BTreeMap<String, JsonValue>, String>;
    fn snapshot_tree_path_blob_rows_for_snapshots(
        &self,
        commit_ids: &[String],
        path: &str,
    ) -> Result<Vec<CommitPathBlobRow>, String>;
    fn visit_snapshot_tree_path_blobs_reverse(
        &self,
        commit_ids: &[String],
        path: &str,
        visitor: &mut dyn FnMut(usize, Option<String>) -> Result<bool, String>,
    ) -> Result<(), String> {
        let rows = self.snapshot_tree_path_blob_rows_for_snapshots(commit_ids, path)?;
        let mut blob_by_commit_index = rows
            .into_iter()
            .map(|row| (row.snapshot_index, row.blob_id))
            .collect::<BTreeMap<_, _>>();
        for commit_index in (0..commit_ids.len()).rev() {
            if !visitor(commit_index, blob_by_commit_index.remove(&commit_index))? {
                break;
            }
        }
        Ok(())
    }
    fn snapshot_tree_path_row(
        &self,
        commit_id: &str,
        path: &str,
    ) -> Result<Option<JsonValue>, String>;
}

pub trait LocalCommitOperationStore:
    LocalCommitWriteStore + LocalCommitReadStore + LocalCommitBlobReadStore + LocalCommitTreeReadStore
{
}

impl<T> LocalCommitOperationStore for T where
    T: LocalCommitWriteStore
        + LocalCommitReadStore
        + LocalCommitBlobReadStore
        + LocalCommitTreeReadStore
        + ?Sized
{
}

pub fn create_commit_with_local_commit_operation_store<S>(
    store: &S,
    repo_name: &str,
    branch_name: &str,
    message: Option<&str>,
    is_worktree: bool,
) -> Result<JsonValue, String>
where
    S: LocalCommitOperationStore + ?Sized,
{
    create_commit_with_local_commit_write_store(store, repo_name, branch_name, message, is_worktree)
}

pub fn create_commit_with_local_commit_write_store<S>(
    store: &S,
    repo_name: &str,
    branch_name: &str,
    message: Option<&str>,
    is_worktree: bool,
) -> Result<JsonValue, String>
where
    S: LocalCommitWriteStore + ?Sized,
{
    store.create_commit(repo_name, branch_name, message, is_worktree)
}

pub fn read_blob_bytes_with_local_commit_blob_read_store<S>(
    store: &S,
    blob_id: &str,
) -> Result<Vec<u8>, String>
where
    S: LocalCommitBlobReadStore + ?Sized,
{
    store.read_blob_bytes(blob_id)
}

pub fn get_commit_with_local_commit_read_store<S>(
    store: &S,
    commit_id: &str,
) -> Result<JsonValue, String>
where
    S: LocalCommitReadStore + ?Sized,
{
    store.get_commit(commit_id)
}

pub fn list_commits_with_local_commit_read_store<S>(store: &S) -> Result<JsonValue, String>
where
    S: LocalCommitReadStore + ?Sized,
{
    store.list_commits()
}

pub fn get_branch_with_local_commit_read_store<S>(
    store: &S,
    branch_name: &str,
) -> Result<JsonValue, String>
where
    S: LocalCommitReadStore + ?Sized,
{
    store.get_branch(branch_name)
}

pub fn commit_tree_path_delta_with_local_commit_tree_read_store<S>(
    store: &S,
    old_commit_id: Option<&str>,
    new_commit_id: Option<&str>,
) -> Result<CommitPathDelta, String>
where
    S: LocalCommitTreeReadStore + ?Sized,
{
    store.commit_tree_path_delta(old_commit_id, new_commit_id)
}

pub fn commit_tree_root_locator_with_local_commit_tree_read_store<S>(
    store: &S,
    commit_id: &str,
) -> Result<CommitTreeRootLocator, String>
where
    S: LocalCommitTreeReadStore + ?Sized,
{
    store.commit_tree_root_locator(commit_id)
}

pub fn commit_tree_manifest_path_with_local_commit_tree_read_store<S>(
    store: &S,
    commit_id: &str,
) -> Result<String, String>
where
    S: LocalCommitTreeReadStore + ?Sized,
{
    store.commit_tree_manifest_path(commit_id)
}

pub fn commit_tree_file_rows_with_local_commit_tree_read_store<S>(
    store: &S,
    commit_id: Option<&str>,
) -> Result<Vec<CommitFileRow>, String>
where
    S: LocalCommitTreeReadStore + ?Sized,
{
    store.commit_tree_file_rows(commit_id)
}

pub fn commit_tree_path_file_rows_with_local_commit_tree_read_store<S>(
    store: &S,
    commit_id: &str,
    paths: &[String],
) -> Result<BTreeMap<String, CommitFileRow>, String>
where
    S: LocalCommitTreeReadStore + ?Sized,
{
    store.commit_tree_path_file_rows(commit_id, paths)
}

pub fn commit_tree_path_rows_with_local_commit_tree_read_store<S>(
    store: &S,
    commit_id: &str,
    paths: &[String],
) -> Result<BTreeMap<String, JsonValue>, String>
where
    S: LocalCommitTreeReadStore + ?Sized,
{
    store.commit_tree_path_rows(commit_id, paths)
}

pub fn commit_tree_path_rows_for_commits_with_local_commit_tree_read_store<S>(
    store: &S,
    commit_ids: &[String],
    path: &str,
) -> Result<BTreeMap<String, JsonValue>, String>
where
    S: LocalCommitTreeReadStore + ?Sized,
{
    store.commit_tree_path_rows_for_commits(commit_ids, path)
}

pub fn commit_tree_path_blob_rows_for_commits_with_local_commit_tree_read_store<S>(
    store: &S,
    commit_ids: &[String],
    path: &str,
) -> Result<Vec<CommitPathBlobRow>, String>
where
    S: LocalCommitTreeReadStore + ?Sized,
{
    store.commit_tree_path_blob_rows_for_commits(commit_ids, path)
}

pub fn commit_tree_path_row_with_local_commit_tree_read_store<S>(
    store: &S,
    commit_id: &str,
    path: &str,
) -> Result<Option<JsonValue>, String>
where
    S: LocalCommitTreeReadStore + ?Sized,
{
    store.commit_tree_path_row(commit_id, path)
}
