use super::*;
use crate::runtime::SNAPSHOT_BINARY_DB_WRITE_LAYOUT;
use ait_core::branch_store::{BranchRecord, BranchStore};
use ait_core::commit_store::CommitStore;
#[cfg(test)]
use ait_core::task_workflow_store::{
    list_changes_with_task_workflow_change_store, list_tasks_with_task_workflow_task_store,
};

mod bootstrap;
mod cleanup;
mod main_seed;
mod markdown;
mod rebase;
mod registry;
mod restore;
mod status;

pub(crate) use bootstrap::task_start_with_target_and_progress;
pub(in crate::primitives) use bootstrap::{
    emit_task_start_progress, ensure_remote_base_branch_commit_with_task_remote,
    ensure_task_start_local_base_commit, ensure_worktree_runtime_layout, generate_workflow_id,
    materialize_worktree_cargo_config, materialize_worktree_docs_symlink,
    materialize_worktree_runtime_layout, preflight_explicit_task_edit_root,
    record_explicit_task_edit_root_replay_identity, shell_escape,
    task_start_bootstrap_created_records_with_progress,
    task_start_remote_base_branch_preflight_with_task_remote, task_start_root_preflight,
    task_worktree_shell_command, worktree_remote_patchset_revision_candidate_with_remotes,
};
#[cfg(test)]
pub(in crate::primitives) use bootstrap::{
    ensure_repository_shared_cargo_build_dir, ensure_task_feature_branch, task_start_bootstrap,
    task_start_commit_restore, worktree_recover_task_with_task_remote,
    worktree_remote_change_read_with_task_remote,
    worktree_remote_patchset_read_with_closeout_remote, write_worktree_registration,
};
pub use bootstrap::{task_resolve_worktree_location, task_start, worktree_recover_task};
pub(super) use cleanup::{
    cleanup_candidate_sort_key, cleanup_registered_worktree_cargo_build_dir,
    coerce_worktree_datetime, finalize_promoted_worktree_registration,
    remove_one_worktree_after_authoritative_task_finish,
    remove_one_worktree_after_local_task_finish, remove_one_worktree_after_task_abandon,
    worktree_cleanup_decision,
};
pub use cleanup::{
    worktree_cleanup, worktree_cleanup_candidates, worktree_prune_stale, worktree_remove,
};
pub(in crate::primitives) use main_seed::{
    ensure_main_seed_mirror_for_commit, sync_main_seed_after_task_finish,
};
pub use main_seed::{task_ensure_main_seed_mirror, task_resolve_main_seed_mirror_location};
pub(in crate::primitives) use markdown::guard_uncollected_markdown;
pub(super) use rebase::{
    apply_prepared_worktree_rebase, prepare_worktree_rebase_to_commit, set_local_branch_head,
};
pub(in crate::primitives) use rebase::{
    read_worktree_commit_blob_bytes, write_workspace_commit_row,
};
pub use rebase::{
    worktree_abort_rebase, worktree_continue_rebase, worktree_preview_rebase, worktree_rebase,
    worktree_restore_owned_head,
};
pub use registry::worktree_bind_existing;
pub(in crate::primitives) use registry::{
    active_root_worktree_binding_name, commit_distance_if_ancestor,
    commit_distance_if_ancestor_with_commit_store_and_cache, discover_worktree_repo,
    effective_worktree_target_base_branch, json_path_list, json_string_list,
    load_worktree_metadata, metadata_string, normalize_branch_idle_for,
    normalize_worktree_cleanup_policy, normalize_worktree_name, normalize_worktree_older_than,
    required_path_field, resolve_runtime_worktree_name, save_worktree_metadata,
    set_runtime_current_branch, set_worktree_current_branch, status_cache_value,
    worktree_metadata_with_defaults,
};
#[cfg(test)]
pub(in crate::primitives) use registry::{
    commit_distance_if_ancestor_with_commit_store,
    worktree_local_change_for_worktree_with_change_store,
    worktree_local_task_for_worktree_with_task_store,
};
pub use restore::{
    worktree_recreate, worktree_restore, worktree_sync, worktree_sync_all, worktree_touch_usage,
};
pub(crate) use status::worktree_show;
pub(in crate::primitives) use status::{
    repo_status_worktree_hygiene, resolve_worktree_content_repo,
    worktree_retarget_summary_with_authority, worktree_summary_from_metadata,
};
pub use status::{worktree_doctor, worktree_get, worktree_list, worktree_status};
#[cfg(test)]
pub(in crate::primitives) use status::{
    worktree_doctor_from_rows, worktree_retarget_summary_with_change,
    worktree_summary_from_metadata_for_repo_status,
};

pub(super) fn create_local_branch(
    repo: &RepoRuntime,
    line_name: &str,
    head_snapshot_id: Option<&str>,
) -> Result<JsonValue, String> {
    let created_at = system_event_timestamp();
    let store = line_store(repo)?;
    create_local_branch_with_branch_store(&store, line_name, head_snapshot_id, &created_at)
}

pub(super) fn list_local_branches(repo: &RepoRuntime) -> Result<Vec<JsonValue>, String> {
    let store = line_store(repo)?;
    list_local_branches_with_branch_store(&store)
}

pub(super) fn count_local_branches(repo: &RepoRuntime) -> Result<usize, String> {
    line_store(repo)?.line_count()
}

pub(super) fn list_local_branches_with_branch_store<S>(store: &S) -> Result<Vec<JsonValue>, String>
where
    S: BranchStore + ?Sized,
{
    store
        .list_lines()?
        .into_iter()
        .map(|line| Ok(branch_record_json(&line)))
        .collect()
}

pub(super) fn create_local_branch_with_branch_store<S>(
    store: &S,
    line_name: &str,
    head_snapshot_id: Option<&str>,
    created_at: &str,
) -> Result<JsonValue, String>
where
    S: BranchStore + ?Sized,
{
    store
        .create_line(line_name, head_snapshot_id, created_at)
        .map(|line| branch_record_json(&line))
}

pub(super) fn branch_record_json(line: &BranchRecord) -> JsonValue {
    json!({
        "line_id": &line.line_id,
        "line_name": &line.line_name,
        "status": &line.status,
        "archived_at": &line.archived_at,
        "created_at": &line.created_at,
        "updated_at": &line.updated_at,
        "head_snapshot_id": &line.head_snapshot_id,
    })
}

pub(super) fn archive_local_branch(
    repo: &RepoRuntime,
    line_name: &str,
) -> Result<JsonValue, String> {
    let archived_at = system_event_timestamp();
    let store = line_store(repo)?;
    archive_local_branch_with_branch_store(&store, line_name, &archived_at)
}

pub(super) fn archive_local_branch_with_branch_store<S>(
    store: &S,
    line_name: &str,
    archived_at: &str,
) -> Result<JsonValue, String>
where
    S: BranchStore + ?Sized,
{
    store
        .archive_line(line_name, archived_at)
        .map(|line| branch_record_json(&line))
}

#[cfg(test)]
pub(super) fn set_local_branch_head_with_branch_store<S>(
    store: &S,
    line_name: &str,
    head_snapshot_id: Option<&str>,
    updated_at: &str,
) -> Result<JsonValue, String>
where
    S: BranchStore + ?Sized,
{
    store
        .set_line_head(line_name, head_snapshot_id, updated_at)
        .map(|line| branch_record_json(&line))
}

fn line_store(repo: &RepoRuntime) -> Result<impl BranchStore, String> {
    repo.line_store()
}

fn snapshot_store(repo: &RepoRuntime) -> Result<impl CommitStore, String> {
    let workspace_root = repo.workspace_root();
    repo.local_snapshot_operation_store::<SNAPSHOT_BINARY_DB_WRITE_LAYOUT>(&workspace_root)
}

pub(super) fn normalize_branch_cleanup_kind(value: Option<&str>) -> Result<Option<String>, String> {
    let Some(text) = normalized_text(value) else {
        return Ok(None);
    };
    let normalized = text.to_ascii_lowercase().replace('-', "_");
    match normalized.as_str() {
        "review_base" | "review" | "wip" => Ok(Some(normalized)),
        _ => Err("`--kind` must be one of `review_base`, `review`, or `wip`.".to_string()),
    }
}

pub(super) fn branch_cleanup_profile(
    line_name: &str,
) -> (&'static str, &'static str, &'static str) {
    if line_name.starts_with("review-base/") {
        return (
            "review_base",
            "after_idle",
            "review-base branch idle past threshold",
        );
    }
    if line_name.starts_with("review/") {
        return ("review", "after_idle", "review branch idle past threshold");
    }
    if line_name.starts_with("wip/") {
        return ("wip", "after_idle", "wip branch idle past threshold");
    }
    ("manual", "manual_only", "manual branch")
}

#[derive(Default)]
pub(super) struct BranchUsageIndexes {
    pub(super) worktrees: BTreeMap<String, Vec<String>>,
    pub(super) changes: BTreeMap<String, Vec<String>>,
}

pub(super) fn collect_branch_usage_indexes(
    repo: &RepoRuntime,
) -> Result<BranchUsageIndexes, String> {
    let mut worktree_index: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for row in worktree_list(repo, false)?
        .as_array()
        .cloned()
        .unwrap_or_default()
    {
        let worktree_name = string_field(&row, "name").unwrap_or_default();
        if worktree_name.is_empty() {
            continue;
        }
        for candidate_line in [
            string_field(&row, "current_line"),
            string_field(&row, "registered_line_name"),
        ] {
            if let Some(line_name) = candidate_line.filter(|value| !value.is_empty()) {
                worktree_index
                    .entry(line_name)
                    .or_default()
                    .insert(worktree_name.clone());
            }
        }
    }

    let change_store = repo.change_store()?;
    let changes = branch_change_usage_index_with_change_store(&change_store)?;
    Ok(BranchUsageIndexes {
        worktrees: worktree_index
            .into_iter()
            .map(|(key, value)| (key, value.into_iter().collect()))
            .collect(),
        changes,
    })
}

pub(super) fn remote_branch_change_usage_index(
    repo: &RepoRuntime,
) -> Result<BTreeMap<String, Vec<String>>, String> {
    let mut rows = Vec::new();
    for remote_name in list_remote_names(repo)? {
        let (remote_row, repo_name) = remote_context(repo, Some(&remote_name), None)?;
        let mut remote = http_task_remote(repo, &remote_row)?;
        rows.extend(remote.list_changes(&repo_name).map_err(|error| {
            format!("Cannot verify active Change references on remote {remote_name}: {error}")
        })?);
    }
    branch_change_usage_index_from_rows(rows)
}

pub(super) fn branch_change_usage_index_with_change_store<S>(
    change_store: &S,
) -> Result<BTreeMap<String, Vec<String>>, String>
where
    S: ChangeStore + ?Sized,
{
    branch_change_usage_index_from_rows(
        list_changes_with_change_store(change_store).map_err(|err| err.to_string())?,
    )
}

fn branch_change_usage_index_from_rows(
    rows: impl IntoIterator<Item = JsonValue>,
) -> Result<BTreeMap<String, Vec<String>>, String> {
    let mut change_index: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for row in rows {
        if matches!(
            string_field(&row, "status").as_deref(),
            Some("archived" | "landed" | "closed")
        ) {
            continue;
        }
        let Some(change_id) = string_field(&row, "change_ref")
            .or_else(|| string_field(&row, "change_id"))
            .and_then(|value| normalized_text(Some(&value)))
        else {
            continue;
        };
        for line_name in [
            string_field(&row, "base_line"),
            string_field(&row, "target_line"),
        ]
        .into_iter()
        .flatten()
        .filter_map(|value| normalized_text(Some(&value)))
        {
            change_index
                .entry(line_name)
                .or_default()
                .insert(change_id.clone());
        }
    }
    Ok(change_index
        .into_iter()
        .map(|(key, value)| (key, value.into_iter().collect()))
        .collect())
}

pub(super) fn branch_usage_summary(line_name: &str, indexes: &BranchUsageIndexes) -> JsonValue {
    let worktree_names = indexes
        .worktrees
        .get(line_name)
        .cloned()
        .unwrap_or_default();
    let active_change_ids = indexes.changes.get(line_name).cloned().unwrap_or_default();
    json!({
        "worktree_count": worktree_names.len(),
        "worktree_names": worktree_names,
        "active_change_count": active_change_ids.len(),
        "active_change_ids": active_change_ids,
    })
}

#[expect(
    clippy::too_many_arguments,
    reason = "cleanup decision keeps each retention signal explicit"
)]
pub(super) fn branch_cleanup_decision(
    _repo: &RepoRuntime,
    row: &JsonValue,
    idle_for_delta: ChronoDuration,
    idle_for_label: &str,
    cleanup_kind: Option<&str>,
    indexes: &BranchUsageIndexes,
    current_line_name: &str,
    default_line_name: &str,
    reference_now: DateTime<Utc>,
) -> JsonMap<String, JsonValue> {
    let line_name = string_field(row, "line_name").unwrap_or_default();
    let (lifecycle_kind, cleanup_policy, cleanup_reason) = branch_cleanup_profile(&line_name);
    let usage = branch_usage_summary(&line_name, indexes);
    let updated_at = string_field(row, "updated_at")
        .or_else(|| string_field(row, "created_at"))
        .unwrap_or_else(system_event_timestamp);
    let idle_long_enough =
        reference_now - coerce_worktree_datetime(Some(updated_at.as_str())) >= idle_for_delta;
    let usage_obj = usage.as_object().cloned().unwrap_or_default();

    let mut protected_reason = None::<String>;
    let mut cleanup_candidate = false;
    let mut cleanup_class = "protected".to_string();

    if let Some(requested_kind) = cleanup_kind {
        if lifecycle_kind != requested_kind {
            protected_reason = Some(format!(
                "branch kind {lifecycle_kind} does not match requested cleanup kind {requested_kind}"
            ));
        }
    }
    if protected_reason.is_none()
        && string_field(row, "status").unwrap_or_else(|| "active".to_string()) == "archived"
    {
        protected_reason = Some("branch is already archived".to_string());
    }
    if protected_reason.is_none() && line_name == default_line_name {
        protected_reason = Some("default branch".to_string());
    }
    if protected_reason.is_none() && line_name == current_line_name {
        protected_reason = Some("current branch".to_string());
    }
    if protected_reason.is_none()
        && usage_obj
            .get("worktree_count")
            .and_then(JsonValue::as_u64)
            .unwrap_or(0)
            > 0
    {
        protected_reason = Some("branch is still used by a worktree".to_string());
    }
    if protected_reason.is_none()
        && usage_obj
            .get("active_change_count")
            .and_then(JsonValue::as_u64)
            .unwrap_or(0)
            > 0
    {
        protected_reason = Some("branch is still used by an active local change".to_string());
    }
    if protected_reason.is_none() && cleanup_policy == "manual_only" {
        protected_reason = Some("branch lifecycle is manual_only".to_string());
    }
    if protected_reason.is_none() && !idle_long_enough {
        protected_reason = Some(format!("idle threshold {idle_for_label} not reached"));
    }
    if protected_reason.is_none() {
        cleanup_class = "safe_cleanup_candidate".to_string();
        cleanup_candidate = true;
    }

    JsonMap::from_iter([
        ("line_name".to_string(), JsonValue::String(line_name)),
        (
            "lifecycle_kind".to_string(),
            JsonValue::String(lifecycle_kind.to_string()),
        ),
        (
            "cleanup_policy".to_string(),
            JsonValue::String(cleanup_policy.to_string()),
        ),
        (
            "cleanup_class".to_string(),
            JsonValue::String(cleanup_class),
        ),
        (
            "cleanup_candidate".to_string(),
            JsonValue::Bool(cleanup_candidate),
        ),
        (
            "cleanup_reason".to_string(),
            if cleanup_candidate {
                JsonValue::String(cleanup_reason.to_string())
            } else {
                JsonValue::Null
            },
        ),
        (
            "protected_reason".to_string(),
            protected_reason
                .map(JsonValue::String)
                .unwrap_or(JsonValue::Null),
        ),
        (
            "last_activity_at".to_string(),
            JsonValue::String(updated_at),
        ),
        (
            "idle_for".to_string(),
            JsonValue::String(idle_for_label.to_string()),
        ),
        ("usage".to_string(), usage),
    ])
}
