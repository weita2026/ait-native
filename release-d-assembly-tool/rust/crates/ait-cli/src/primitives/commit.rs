use super::branch_merge::guard_no_active_branch_merge;
use super::*;
use super::{
    commit_ancestor_closure, commit_descendant_closure, commit_diff_from_readers,
    commit_first_parent_chain, commit_is_ancestor, commit_merge_bases,
    require_current_branch_head_commit, require_current_branch_target, CommitDagLimitMode,
    CommitDagLimits, CommitParentMode, LocalRepoCommitReader,
};
use crate::runtime::SNAPSHOT_BINARY_DB_WRITE_LAYOUT as COMMIT_BINARY_DB_WRITE_LAYOUT;
use ait_core::commit_store::{
    commit_exists_with_commit_store as core_commit_exists_with_commit_store, CommitStore,
};
use ait_core::local_commit::{LocalCommitBlobReadStore, LocalCommitReadStore};

pub const DEFAULT_PUBLIC_COMMIT_ANCESTRY_MAX_DEPTH: usize = 10_000;
pub const DEFAULT_PUBLIC_COMMIT_ANCESTRY_LIMIT: usize = 10_000;
const COMMIT_ANCESTRY_CONTRACT: &str = "snapshot-ancestry/v1";
const COMMIT_IS_ANCESTOR_CONTRACT: &str = "snapshot-is-ancestor/v1";
const COMMIT_MERGE_BASE_CONTRACT: &str = "snapshot-merge-base/v1";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CommitAncestryDirection {
    Ancestors,
    Descendants,
}

impl CommitAncestryDirection {
    fn as_str(self) -> &'static str {
        match self {
            Self::Ancestors => "ancestors",
            Self::Descendants => "descendants",
        }
    }
}

pub fn commit_list(repo: &RepoRuntime) -> Result<JsonValue, String> {
    let _range = perfetto_range!("ait.cli.commit_list.storage");
    let workspace_root = repo.workspace_root();
    let store = {
        let _range = perfetto_range!("ait.cli.commit_list.store_select");
        repo.local_snapshot_operation_store::<COMMIT_BINARY_DB_WRITE_LAYOUT>(&workspace_root)?
    };
    let _range = perfetto_range!("ait.cli.commit_list.binary_records_and_projection");
    store.list_snapshots()
}

pub fn commit_show(repo: &RepoRuntime, commit_id: &str) -> Result<JsonValue, String> {
    let workspace_root = repo.workspace_root();
    let store =
        repo.local_snapshot_operation_store::<COMMIT_BINARY_DB_WRITE_LAYOUT>(&workspace_root)?;
    store.get_snapshot(commit_id)
}

pub fn commit_chain(repo: &RepoRuntime, commit_id: &str) -> Result<JsonValue, String> {
    let store = commit_store(repo)?;
    commit_chain_with_commit_store(&store, commit_id)
}

pub(super) fn commit_chain_with_commit_store<S>(
    store: &S,
    commit_id: &str,
) -> Result<JsonValue, String>
where
    S: CommitStore + ?Sized,
{
    Ok(JsonValue::Array(
        commit_first_parent_chain(store, commit_id, None, CommitDagLimits::default())?
            .into_iter()
            .map(JsonValue::String)
            .collect(),
    ))
}

pub fn commit_exists(repo: &RepoRuntime, commit_id: &str) -> Result<bool, String> {
    let store = commit_store(repo)?;
    commit_exists_with_commit_store(&store, commit_id)
}

pub(super) fn commit_exists_with_commit_store<S>(store: &S, commit_id: &str) -> Result<bool, String>
where
    S: CommitStore + ?Sized,
{
    core_commit_exists_with_commit_store(store, commit_id)
}

pub fn commit_ancestry(
    repo: &RepoRuntime,
    commit_id: &str,
    direction: CommitAncestryDirection,
    first_parent: bool,
    max_depth: usize,
    limit: usize,
) -> Result<JsonValue, String> {
    let store = commit_store(repo)?;
    commit_ancestry_with_commit_store(&store, commit_id, direction, first_parent, max_depth, limit)
}

pub(super) fn commit_ancestry_with_commit_store<S>(
    store: &S,
    commit_id: &str,
    direction: CommitAncestryDirection,
    first_parent: bool,
    max_depth: usize,
    limit: usize,
) -> Result<JsonValue, String>
where
    S: CommitStore + ?Sized,
{
    let max_results = limit
        .checked_add(1)
        .ok_or_else(|| "Commit ancestry limit is too large.".to_string())?;
    if limit == 0 {
        return Err("Commit ancestry limit must be greater than zero.".to_string());
    }
    let parent_mode = if first_parent {
        CommitParentMode::FirstParent
    } else {
        CommitParentMode::AllParents
    };
    let limits = CommitDagLimits {
        max_depth,
        max_results,
        limit_mode: CommitDagLimitMode::Truncate,
        ..CommitDagLimits::default()
    };
    let traversal = match direction {
        CommitAncestryDirection::Ancestors => commit_ancestor_closure(
            store,
            &[commit_id.to_string()],
            &BTreeSet::new(),
            parent_mode,
            limits,
        )?,
        CommitAncestryDirection::Descendants => {
            commit_descendant_closure(store, &[commit_id.to_string()], parent_mode, limits)?
        }
    };
    let commits = traversal
        .topological_snapshot_ids
        .iter()
        .filter(|candidate| candidate.as_str() != commit_id)
        .map(|candidate| {
            json!({
                "snapshot_id": candidate,
                "depth": traversal.depth_by_snapshot_id.get(candidate).copied(),
                "parent_snapshot_ids": traversal.parent_snapshot_ids.get(candidate).cloned().unwrap_or_default(),
            })
        })
        .collect::<Vec<_>>();
    Ok(json!({
        "contract": COMMIT_ANCESTRY_CONTRACT,
        "query_snapshot_id": commit_id,
        "direction": direction.as_str(),
        "parent_mode": if first_parent { "first_parent" } else { "all_parents" },
        "order": "topological",
        "includes_query_snapshot": false,
        "max_depth": max_depth,
        "limit": limit,
        "truncated": traversal.truncated,
        "result_count": commits.len(),
        "snapshots": commits,
    }))
}

pub fn commit_is_ancestor_query(
    repo: &RepoRuntime,
    older_commit_id: &str,
    newer_commit_id: &str,
) -> Result<(JsonValue, bool), String> {
    let store = commit_store(repo)?;
    commit_is_ancestor_query_with_commit_store(&store, older_commit_id, newer_commit_id)
}

pub(super) fn commit_is_ancestor_query_with_commit_store<S>(
    store: &S,
    older_commit_id: &str,
    newer_commit_id: &str,
) -> Result<(JsonValue, bool), String>
where
    S: CommitStore + ?Sized,
{
    require_known_commit(store, older_commit_id)?;
    require_known_commit(store, newer_commit_id)?;
    let distance = commit_is_ancestor(
        store,
        older_commit_id,
        newer_commit_id,
        CommitDagLimits::default(),
    )?;
    let is_ancestor = distance.is_some();
    Ok((
        json!({
            "contract": COMMIT_IS_ANCESTOR_CONTRACT,
            "older_snapshot_id": older_commit_id,
            "newer_snapshot_id": newer_commit_id,
            "is_ancestor": is_ancestor,
            "distance": distance,
        }),
        is_ancestor,
    ))
}

pub fn commit_merge_base_query(
    repo: &RepoRuntime,
    left_commit_id: &str,
    right_commit_id: &str,
    all: bool,
) -> Result<(JsonValue, bool), String> {
    let store = commit_store(repo)?;
    commit_merge_base_query_with_commit_store(&store, left_commit_id, right_commit_id, all)
}

pub(super) fn commit_merge_base_query_with_commit_store<S>(
    store: &S,
    left_commit_id: &str,
    right_commit_id: &str,
    all: bool,
) -> Result<(JsonValue, bool), String>
where
    S: CommitStore + ?Sized,
{
    require_known_commit(store, left_commit_id)?;
    require_known_commit(store, right_commit_id)?;
    let all_merge_base_commit_ids = commit_merge_bases(
        store,
        left_commit_id,
        right_commit_id,
        CommitDagLimits::default(),
    )?;
    let found = !all_merge_base_commit_ids.is_empty();
    let merge_base_commit_ids = if all {
        all_merge_base_commit_ids.clone()
    } else {
        all_merge_base_commit_ids
            .first()
            .cloned()
            .into_iter()
            .collect()
    };
    Ok((
        json!({
            "contract": COMMIT_MERGE_BASE_CONTRACT,
            "left_snapshot_id": left_commit_id,
            "right_snapshot_id": right_commit_id,
            "all": all,
            "merge_base_snapshot_id": merge_base_commit_ids.first(),
            "merge_base_snapshot_ids": merge_base_commit_ids,
            "available_merge_base_count": all_merge_base_commit_ids.len(),
            "ambiguous": all_merge_base_commit_ids.len() > 1,
        }),
        found,
    ))
}

fn require_known_commit<S>(store: &S, commit_id: &str) -> Result<(), String>
where
    S: CommitStore + ?Sized,
{
    if store.snapshot_parent_link(commit_id)?.is_some() {
        Ok(())
    } else {
        Err(format!("Unknown commit: {commit_id}"))
    }
}

fn commit_store(repo: &RepoRuntime) -> Result<impl CommitStore, String> {
    let workspace_root = repo.workspace_root();
    repo.local_snapshot_operation_store::<COMMIT_BINARY_DB_WRITE_LAYOUT>(&workspace_root)
}

pub fn blob_read_bytes(repo: &RepoRuntime, blob_id: &str) -> Result<Vec<u8>, String> {
    let workspace_root = repo.workspace_root();
    let store =
        repo.local_snapshot_operation_store::<COMMIT_BINARY_DB_WRITE_LAYOUT>(&workspace_root)?;
    store.read_blob_bytes(blob_id)
}

pub fn blob_ensure_bytes(
    repo: &RepoRuntime,
    data: &[u8],
    path_hint: Option<&str>,
) -> Result<String, String> {
    let workspace_root = repo.workspace_root();
    let store =
        repo.local_snapshot_operation_store::<COMMIT_BINARY_DB_WRITE_LAYOUT>(&workspace_root)?;
    store.ensure_blob_bytes(data, path_hint)
}

pub fn commit_diff(
    repo: &RepoRuntime,
    old_commit_id: &str,
    new_commit_id: &str,
    include_text: bool,
    max_bytes: usize,
) -> Result<JsonValue, String> {
    let workspace_root = repo.workspace_root();
    let store =
        repo.local_snapshot_operation_store::<COMMIT_BINARY_DB_WRITE_LAYOUT>(&workspace_root)?;
    let commit_reader = LocalRepoCommitReader {
        snapshot_store: &store,
        tree_read_store: &store,
        tree_pack_store: None,
    };
    let blob_reader = LocalRepoBlobReader { blob_store: &store };
    commit_diff_from_readers(
        &commit_reader,
        Some(&blob_reader),
        Some(old_commit_id),
        Some(new_commit_id),
        include_text,
        max_bytes,
    )
}

pub fn commit_revert(
    repo: &RepoRuntime,
    commit_id: &str,
    force: bool,
    dry_run: bool,
) -> Result<JsonValue, String> {
    guard_no_active_branch_merge(repo, None, "reverting commit content")?;
    let commit = commit_show(repo, commit_id)?;
    let commit_kind = string_field(&commit, "snapshot_kind").unwrap_or_else(|| "line".to_string());
    if commit_kind != "line" {
        return Err(format!(
            "Commit {commit_id} is `{commit_kind}`. Use the matching first-class surface instead of `commit revert`."
        ));
    }
    let parent_commit_id = string_field(&commit, "parent_snapshot_id");
    let (current_branch_name, current_head_commit_id) =
        require_current_branch_head_commit(repo, commit_id, "commit revert")?;
    let result = apply_workspace_revert_range(
        repo,
        parent_commit_id.as_deref(),
        &current_head_commit_id,
        force,
        dry_run,
    )?;
    let mut payload = result
        .as_object()
        .cloned()
        .ok_or_else(|| "commit revert payload must be an object".to_string())?;
    payload.insert("repo_name".to_string(), JsonValue::String(repo.repo_name()));
    payload.insert(
        "snapshot_id".to_string(),
        JsonValue::String(commit_id.to_string()),
    );
    payload.insert(
        "parent_snapshot_id".to_string(),
        parent_commit_id
            .clone()
            .map(JsonValue::String)
            .unwrap_or(JsonValue::Null),
    );
    payload.insert(
        "current_line".to_string(),
        JsonValue::String(current_branch_name.clone()),
    );
    payload.insert(
        "current_line_head_snapshot_id".to_string(),
        JsonValue::String(current_head_commit_id.clone()),
    );
    payload.insert(
        "mutation_scope".to_string(),
        JsonValue::String("workspace_only".to_string()),
    );
    payload.insert("moves_line_head".to_string(), JsonValue::Bool(false));
    payload.insert("creates_snapshot".to_string(), JsonValue::Bool(false));
    Ok(JsonValue::Object(payload))
}

pub fn commit_replay(
    repo: &RepoRuntime,
    commit_id: &str,
    onto_branch: &str,
    force: bool,
    dry_run: bool,
) -> Result<JsonValue, String> {
    guard_no_active_branch_merge(repo, None, "replaying commit content")?;
    let commit = commit_show(repo, commit_id)?;
    let public_id = crate::commit_identity::public_commit_id(commit_id);
    let commit_kind = string_field(&commit, "snapshot_kind").unwrap_or_else(|| "line".to_string());
    if commit_kind != "line" {
        return Err(format!(
            "Commit {public_id} is `{commit_kind}`. Use the command for that resource."
        ));
    }
    let parent_commit_id = string_field(&commit, "parent_snapshot_id");
    let parent_commit_id = parent_commit_id.ok_or_else(|| {
        format!(
            "Commit {public_id} has no parent commit, so `commit replay` cannot compute a replay delta."
        )
    })?;
    let (current_branch_name, current_head_commit_id) =
        require_current_branch_target(repo, onto_branch, "commit replay")?;
    let result = apply_workspace_replay_range(
        repo,
        &parent_commit_id,
        commit_id,
        current_head_commit_id.as_deref(),
        force,
        dry_run,
    )?;
    let mut payload = result
        .as_object()
        .cloned()
        .ok_or_else(|| "commit replay payload must be an object".to_string())?;
    payload.insert("repo_name".to_string(), JsonValue::String(repo.repo_name()));
    payload.insert(
        "snapshot_id".to_string(),
        JsonValue::String(commit_id.to_string()),
    );
    payload.insert(
        "parent_snapshot_id".to_string(),
        JsonValue::String(parent_commit_id.clone()),
    );
    payload.insert(
        "source_line".to_string(),
        string_field(&commit, "line_name")
            .map(JsonValue::String)
            .unwrap_or(JsonValue::Null),
    );
    payload.insert(
        "onto_line".to_string(),
        JsonValue::String(current_branch_name.clone()),
    );
    payload.insert(
        "onto_line_head_snapshot_id".to_string(),
        current_head_commit_id
            .clone()
            .map(JsonValue::String)
            .unwrap_or(JsonValue::Null),
    );
    payload.insert(
        "mutation_scope".to_string(),
        JsonValue::String("workspace_only".to_string()),
    );
    payload.insert("moves_line_head".to_string(), JsonValue::Bool(false));
    payload.insert("creates_snapshot".to_string(), JsonValue::Bool(false));
    Ok(JsonValue::Object(payload))
}

// Keep established Rust entry points while canonical callers use Commit names.
pub use self::CommitAncestryDirection as SnapshotAncestryDirection;
pub use commit_ancestry as snapshot_ancestry;
pub use commit_chain as snapshot_chain;
pub use commit_diff as snapshot_diff;
pub use commit_exists as snapshot_exists;
pub use commit_is_ancestor_query as snapshot_is_ancestor_query;
pub use commit_list as snapshot_list;
pub use commit_merge_base_query as snapshot_merge_base_query;
pub use commit_replay as snapshot_replay;
pub use commit_revert as snapshot_revert;
pub use commit_show as snapshot_show;
pub use DEFAULT_PUBLIC_COMMIT_ANCESTRY_LIMIT as DEFAULT_PUBLIC_SNAPSHOT_ANCESTRY_LIMIT;
pub use DEFAULT_PUBLIC_COMMIT_ANCESTRY_MAX_DEPTH as DEFAULT_PUBLIC_SNAPSHOT_ANCESTRY_MAX_DEPTH;
