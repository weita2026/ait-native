use super::branch_merge::guard_no_active_branch_merge;
#[cfg(test)]
use super::branch_record_json;
use super::*;
use super::{
    archive_local_branch, branch_change_usage_index_with_change_store, branch_cleanup_decision,
    branch_usage_summary, collect_branch_usage_indexes, commit_distance_if_ancestor,
    count_local_branches, create_local_branch, list_local_branches, local_branch_head_commit_id,
    local_branch_row, normalize_branch_cleanup_kind, normalize_branch_idle_for,
    remote_branch_change_usage_index, set_or_create_local_branch_head, set_runtime_current_branch,
    TaskWorkflowBranchCloser, TaskWorkflowBranchLister,
};
use crate::json_support::encode_value_pretty_with_newline_error_string;
#[cfg(test)]
use ait_core::branch_store::{branch_by_name_with_branch_store, BranchStore};
use ait_core::remote_store::{list_remotes_with_remote_store, RemoteStore};
use ait_core::repo_status_store::{storage_counts_with_repo_status_store, RepoStatusStore};

fn public_branch_row(repo: &RepoRuntime, name: &str) -> Result<JsonValue, String> {
    local_branch_row(repo, name).map_err(|error| {
        if error == format!("Unknown line: {name}") {
            format!("Unknown branch: {name}")
        } else {
            error
        }
    })
}

pub fn branch_list(
    repo: &RepoRuntime,
    include_all: bool,
    archived_only: bool,
    remote_name: Option<&str>,
) -> Result<JsonValue, String> {
    if include_all && archived_only {
        return Err("--all and --archived cannot be used together".to_string());
    }
    let mut rows = if remote_name.is_some() {
        let (remote_row, repo_name) = remote_context(repo, remote_name, None)?;
        let mut task_remote = http_task_remote(repo, &remote_row)?;
        remote_branch_list_with_task_remote(&mut task_remote, &repo_name)?
    } else {
        JsonValue::Array(list_local_branches(repo)?)
    };
    if let Some(items) = rows.as_array_mut() {
        items.retain(|row| {
            let status = string_field(row, "status").unwrap_or_else(|| "active".to_string());
            if archived_only {
                status == "archived"
            } else if include_all {
                true
            } else {
                status != "archived"
            }
        });
    }
    Ok(rows)
}

pub fn branch_show(repo: &RepoRuntime, name: Option<&str>) -> Result<JsonValue, String> {
    let resolved_name = match normalized_text(name) {
        Some(name) => name,
        None => repo.current_line_name()?,
    };
    public_branch_row(repo, &resolved_name)
}

/// Read one Branch row from the named remote without touching local state.
pub fn branch_show_remote(
    repo: &RepoRuntime,
    name: Option<&str>,
    remote_name: Option<&str>,
) -> Result<JsonValue, String> {
    let resolved_name = match normalized_text(name) {
        Some(name) => name,
        None => repo.current_line_name()?,
    };
    let (remote_row, repo_name) = super::task::remote_context(repo, remote_name, None)?;
    let mut task_remote = super::task::http_task_remote(repo, &remote_row)?;
    let mut row = task_remote
        .get_line(&repo_name, &resolved_name)
        .map_err(|err| err.to_string())?;
    if let Some(object) = row.as_object_mut() {
        object.insert(
            "remote".to_string(),
            JsonValue::String(remote_row.name.clone()),
        );
        object.insert("remote_repo_name".to_string(), JsonValue::String(repo_name));
        object.insert("scope".to_string(), JsonValue::String("remote".to_string()));
    }
    Ok(row)
}

#[cfg(test)]
pub(super) fn branch_show_with_branch_store<S>(
    store: &S,
    branch_name: &str,
) -> Result<JsonValue, String>
where
    S: BranchStore + ?Sized,
{
    branch_by_name_with_branch_store(store, branch_name)?
        .map(|branch| branch_record_json(&branch))
        .ok_or_else(|| format!("Unknown branch: {branch_name}"))
}

fn branch_create_unlocked(
    repo: &RepoRuntime,
    name: &str,
    from_commit: Option<&str>,
    switch: bool,
) -> Result<JsonValue, String> {
    if switch {
        guard_no_active_branch_merge(repo, None, "switching branches")?;
    }
    let current_before = repo.current_line_name()?;
    let resolved_commit_id = match normalized_text(from_commit) {
        Some(commit_id) => Some(crate::commit_identity::native_commit_id(&commit_id)?),
        None => string_field(
            &public_branch_row(repo, &current_before)?,
            "head_snapshot_id",
        ),
    };
    let created = create_local_branch(repo, name, resolved_commit_id.as_deref())?;
    if !switch {
        return Ok(created);
    }
    set_runtime_current_branch(repo, name)?;
    let mut payload = created
        .as_object()
        .cloned()
        .ok_or_else(|| "branch create payload must decode to an object".to_string())?;
    payload.insert(
        "current_line_before".to_string(),
        JsonValue::String(current_before),
    );
    payload.insert(
        "current_line".to_string(),
        JsonValue::String(name.to_string()),
    );
    payload.insert("switched".to_string(), JsonValue::Bool(true));
    Ok(JsonValue::Object(payload))
}

pub fn branch_create(
    repo: &RepoRuntime,
    name: &str,
    from_commit: Option<&str>,
    switch: bool,
) -> Result<JsonValue, String> {
    run_locked_workspace_command(repo, "ait-cli branch create", || {
        branch_create_unlocked(repo, name, from_commit, switch)
    })
}

fn branch_switch_unlocked(
    repo: &RepoRuntime,
    name: &str,
    restore: bool,
    force: bool,
) -> Result<JsonValue, String> {
    if force && !restore {
        return Err("--force only applies together with --restore".to_string());
    }
    guard_no_active_branch_merge(repo, None, "switching branches")?;
    if restore {
        return worktree_restore(repo, None, None, Some(name), &[], force, false);
    }
    let row = public_branch_row(repo, name)?;
    set_runtime_current_branch(repo, name)?;
    Ok(row)
}

pub fn branch_switch(
    repo: &RepoRuntime,
    name: &str,
    restore: bool,
    force: bool,
) -> Result<JsonValue, String> {
    run_locked_workspace_command(repo, "ait-cli branch switch", || {
        branch_switch_unlocked(repo, name, restore, force)
    })
}

fn branch_archive_unlocked(
    repo: &RepoRuntime,
    name: &str,
    remote_name: Option<&str>,
) -> Result<JsonValue, String> {
    if remote_name.is_some() {
        let (remote_row, repo_name) = remote_context(repo, remote_name, None)?;
        let mut task_remote = http_task_remote(repo, &remote_row)?;
        return remote_branch_archive_with_task_remote(&mut task_remote, &repo_name, name);
    }
    let default_branch = repo.default_line_name();
    if name == default_branch {
        return Err(format!("Default branch {name} cannot be archived"));
    }
    let current_branch = repo.current_line_name()?;
    if name == current_branch {
        return Err(format!(
            "Current branch {name} cannot be archived; switch to another branch first"
        ));
    }
    let archived = archive_local_branch(repo, name)?;
    Ok(archived)
}

pub fn branch_archive(
    repo: &RepoRuntime,
    name: &str,
    remote_name: Option<&str>,
) -> Result<JsonValue, String> {
    if remote_name.is_some() {
        return branch_archive_unlocked(repo, name, remote_name);
    }
    run_locked_workspace_command(repo, "ait-cli branch archive", || {
        branch_archive_unlocked(repo, name, None)
    })
}

const BRANCH_LIFECYCLE_CONTRACT: &str = "line-lifecycle/v1";
const BRANCH_LIFECYCLE_TRANSACTION_CONTRACT: &str = "line-lifecycle-transaction/v1";

fn branch_lifecycle_journal_path(repo: &RepoRuntime) -> PathBuf {
    repo.authoritative_repo_root()
        .join(".ait")
        .join("line-lifecycle-transaction.json")
}

fn write_json_atomic(path: &Path, payload: &JsonValue) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| format!("JSON path has no parent: {}", path.display()))?;
    fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    let temp_path = parent.join(format!(
        ".line-lifecycle-{}-{}.tmp",
        std::process::id(),
        system_event_timestamp().replace([':', '.', '+'], "-")
    ));
    let encoded = encode_value_pretty_with_newline_error_string(payload)?;
    fs::write(&temp_path, encoded).map_err(|err| err.to_string())?;
    fs::rename(&temp_path, path).map_err(|err| {
        let _ = fs::remove_file(&temp_path);
        err.to_string()
    })
}

fn replace_string_field(
    object: &mut JsonMap<String, JsonValue>,
    field: &str,
    old_branch_name: &str,
    new_branch_name: &str,
) -> bool {
    if object.get(field).and_then(JsonValue::as_str) != Some(old_branch_name) {
        return false;
    }
    object.insert(
        field.to_string(),
        JsonValue::String(new_branch_name.to_string()),
    );
    true
}

fn update_branch_reference_object(
    object: &mut JsonMap<String, JsonValue>,
    old_branch_name: &str,
    new_branch_name: &str,
    branch_id: &str,
) -> bool {
    let mut changed = false;
    for (name_field, id_field) in [
        ("line_name", "line_id"),
        ("current_line", "current_line_id"),
        ("default_line", "default_line_id"),
        ("registered_line_name", "registered_line_id"),
        ("target_base_line", "target_base_line_id"),
        ("forked_from_line", "forked_from_line_id"),
        ("merge_target_line", "merge_target_line_id"),
        ("merge_source_line", "merge_source_line_id"),
    ] {
        if replace_string_field(object, name_field, old_branch_name, new_branch_name) {
            object.insert(
                id_field.to_string(),
                JsonValue::String(branch_id.to_string()),
            );
            changed = true;
        }
    }
    if let Some(cache) = object
        .get_mut("workspace_status_cache")
        .and_then(JsonValue::as_object_mut)
    {
        changed |=
            update_branch_reference_object(cache, old_branch_name, new_branch_name, branch_id);
    }
    changed
}

fn registered_worktree_documents(repo: &RepoRuntime) -> Result<Vec<(PathBuf, JsonValue)>, String> {
    let registry_dir = repo
        .authoritative_repo_root()
        .join(".ait")
        .join("worktrees");
    let Ok(entries) = fs::read_dir(&registry_dir) else {
        return Ok(Vec::new());
    };
    let mut documents = Vec::new();
    for entry in entries {
        let path = entry.map_err(|err| err.to_string())?.path();
        if path.extension().and_then(|value| value.to_str()) != Some("json") {
            continue;
        }
        let payload = read_json_value(&path);
        if !payload.is_object() {
            return Err(format!(
                "Worktree registry payload is not an object: {}",
                path.display()
            ));
        }
        documents.push((path, payload));
    }
    documents.sort_by(|left, right| left.0.cmp(&right.0));
    Ok(documents)
}

fn preflight_branch_rename_references(
    repo: &RepoRuntime,
    old_branch_name: &str,
) -> Result<(), String> {
    let change_store = repo.change_store()?;
    let changes = branch_change_usage_index_with_change_store(&change_store)?;
    if let Some(change_ids) = changes.get(old_branch_name).filter(|rows| !rows.is_empty()) {
        return Err(format!(
            "Branch {old_branch_name} is referenced by active Change(s): {}. Close, finish, or retarget them before rename.",
            change_ids.join(", ")
        ));
    }
    let remote_changes = remote_branch_change_usage_index(repo)?;
    if let Some(change_ids) = remote_changes
        .get(old_branch_name)
        .filter(|rows| !rows.is_empty())
    {
        return Err(format!(
            "Branch {old_branch_name} is referenced by active Change(s) on the configured remote: {}. Close, finish, or retarget them before rename.",
            change_ids.join(", ")
        ));
    }
    for (path, payload) in registered_worktree_documents(repo)? {
        let Some(object) = payload.as_object() else {
            continue;
        };
        let references_branch = [
            "line_name",
            "current_line",
            "registered_line_name",
            "target_base_line",
            "forked_from_line",
            "merge_target_line",
            "merge_source_line",
        ]
        .iter()
        .any(|field| object.get(*field).and_then(JsonValue::as_str) == Some(old_branch_name));
        if !references_branch {
            continue;
        }
        let merge_state = object
            .get("merge_state")
            .and_then(JsonValue::as_str)
            .unwrap_or("idle");
        let rebase_state = object
            .get("rebase_state")
            .and_then(JsonValue::as_str)
            .unwrap_or("idle");
        if merge_state != "idle" || rebase_state != "idle" {
            return Err(format!(
                "Branch {old_branch_name} has an active operation in {} (merge={merge_state}, rebase={rebase_state}); continue or abort it before rename.",
                path.display()
            ));
        }
    }
    Ok(())
}

fn apply_branch_reference_rename(
    repo: &RepoRuntime,
    old_branch_name: &str,
    new_branch_name: &str,
    branch_id: &str,
) -> Result<(), String> {
    let root_config_path = repo
        .authoritative_repo_root()
        .join(".ait")
        .join("config.json");
    let mut root_config = read_json_object_value(&root_config_path);
    let default_was_old = repo.default_line_name() == old_branch_name;
    let root_current_was_old = root_config
        .get("current_line")
        .and_then(JsonValue::as_str)
        .map_or(default_was_old, |value| value == old_branch_name);
    let mut root_changed = update_branch_reference_object(
        &mut root_config,
        old_branch_name,
        new_branch_name,
        branch_id,
    );
    if default_was_old {
        root_config.insert(
            "default_line".to_string(),
            JsonValue::String(new_branch_name.to_string()),
        );
        root_config.insert(
            "default_line_id".to_string(),
            JsonValue::String(branch_id.to_string()),
        );
        root_changed = true;
    }
    if root_current_was_old {
        root_config.insert(
            "current_line".to_string(),
            JsonValue::String(new_branch_name.to_string()),
        );
        root_config.insert(
            "current_line_id".to_string(),
            JsonValue::String(branch_id.to_string()),
        );
        root_changed = true;
    }
    if root_changed {
        write_json_atomic(&root_config_path, &JsonValue::Object(root_config))?;
    }

    for (registry_path, mut payload) in registered_worktree_documents(repo)? {
        let object = payload
            .as_object_mut()
            .ok_or_else(|| format!("Invalid worktree metadata: {}", registry_path.display()))?;
        let changed =
            update_branch_reference_object(object, old_branch_name, new_branch_name, branch_id);
        let marker_path = object
            .get("path")
            .and_then(JsonValue::as_str)
            .map(PathBuf::from)
            .map(|path| path.join(WORKTREE_CONFIG_NAME));
        if changed {
            write_json_atomic(&registry_path, &payload)?;
        }
        let Some(marker_path) = marker_path.filter(|path| path.is_file()) else {
            continue;
        };
        let mut marker = read_json_object_value(&marker_path);
        if update_branch_reference_object(&mut marker, old_branch_name, new_branch_name, branch_id)
        {
            write_json_atomic(&marker_path, &JsonValue::Object(marker))?;
        }
    }
    Ok(())
}

fn recover_branch_lifecycle_transaction(repo: &RepoRuntime) -> Result<(), String> {
    let journal_path = branch_lifecycle_journal_path(repo);
    if !journal_path.is_file() {
        return Ok(());
    }
    let journal = read_json_value(&journal_path);
    if string_field(&journal, "contract").as_deref() != Some(BRANCH_LIFECYCLE_TRANSACTION_CONTRACT)
        || string_field(&journal, "operation").as_deref() != Some("rename")
    {
        return Err(format!(
            "Unknown branch lifecycle recovery journal: {}",
            journal_path.display()
        ));
    }
    let branch_id = required_string_field(&journal, "line_id")?;
    let old_branch_name = required_string_field(&journal, "old_line_name")?;
    let new_branch_name = required_string_field(&journal, "new_line_name")?;
    let store = repo.line_store()?;
    let old = store.line_by_name(&old_branch_name)?;
    let new = store.line_by_name(&new_branch_name)?;
    if new
        .as_ref()
        .is_some_and(|branch| branch.line_id == branch_id)
    {
        apply_branch_reference_rename(repo, &old_branch_name, &new_branch_name, &branch_id)?;
    } else if old
        .as_ref()
        .is_some_and(|branch| branch.line_id == branch_id)
    {
        apply_branch_reference_rename(repo, &new_branch_name, &old_branch_name, &branch_id)?;
    } else {
        return Err(format!(
            "Cannot recover branch rename transaction for stable identity {branch_id}; neither {old_branch_name} nor {new_branch_name} owns it."
        ));
    }
    fs::remove_file(&journal_path).map_err(|err| err.to_string())
}

fn branch_rename_local_unlocked(
    repo: &RepoRuntime,
    old_branch_name: &str,
    new_branch_name: &str,
) -> Result<JsonValue, String> {
    recover_branch_lifecycle_transaction(repo)?;
    if old_branch_name.trim() == new_branch_name.trim() {
        return Err("Old and new branch names must differ.".to_string());
    }
    let store = repo.line_store()?;
    let source = store
        .line_by_name(old_branch_name)?
        .ok_or_else(|| format!("Unknown branch: {old_branch_name}"))?;
    if store.line_by_name(new_branch_name)?.is_some() {
        return Err(format!("Branch already exists: {new_branch_name}"));
    }
    preflight_branch_rename_references(repo, old_branch_name)?;
    let updated_at = system_event_timestamp();
    let journal_path = branch_lifecycle_journal_path(repo);
    write_json_atomic(
        &journal_path,
        &json!({
            "contract": BRANCH_LIFECYCLE_TRANSACTION_CONTRACT,
            "operation": "rename",
            "line_id": &source.line_id,
            "old_line_name": old_branch_name,
            "new_line_name": new_branch_name,
            "prepared_at": &updated_at,
        }),
    )?;
    let renamed = match store.rename_line(old_branch_name, new_branch_name, &updated_at) {
        Ok(value) => value,
        Err(error) => {
            let _ = fs::remove_file(&journal_path);
            return Err(error);
        }
    };
    if let Err(error) =
        apply_branch_reference_rename(repo, old_branch_name, new_branch_name, &source.line_id)
    {
        let pointer_rollback =
            apply_branch_reference_rename(repo, new_branch_name, old_branch_name, &source.line_id);
        let store_rollback = store.rename_line(new_branch_name, old_branch_name, &updated_at);
        if pointer_rollback.is_ok() && store_rollback.is_ok() {
            let _ = fs::remove_file(&journal_path);
        }
        return Err(format!(
            "Branch rename pointer reconciliation failed: {error}. Recovery journal: {}",
            journal_path.display()
        ));
    }
    fs::remove_file(&journal_path).map_err(|err| err.to_string())?;
    Ok(json!({
        "contract": BRANCH_LIFECYCLE_CONTRACT,
        "operation": "rename",
        "line_id": renamed.line_id,
        "old_line_name": old_branch_name,
        "new_line_name": renamed.line_name,
        "status": renamed.status,
        "head_snapshot_id": renamed.head_snapshot_id,
        "updated_at": renamed.updated_at,
        "references_reconciled": true,
        "transaction_recovered": false,
    }))
}

fn branch_history_preservation(
    repo: &RepoRuntime,
    branch_name: &str,
    head_commit_id: Option<&str>,
) -> Result<Option<String>, String> {
    let Some(head_commit_id) = normalized_text(head_commit_id) else {
        return Ok(Some("empty-line".to_string()));
    };
    for row in list_local_branches(repo)? {
        let candidate_name = string_field(&row, "line_name").unwrap_or_default();
        if candidate_name == branch_name {
            continue;
        }
        let candidate_head = string_field(&row, "head_snapshot_id");
        if commit_distance_if_ancestor(
            repo,
            Some(head_commit_id.as_str()),
            candidate_head.as_deref(),
        )?
        .is_some()
        {
            return Ok(Some(format!("local-line:{candidate_name}")));
        }
    }
    let tag_store = crate::tag_surface::tag_store(repo)?;
    for tag in tag_store.list_tags()? {
        if commit_distance_if_ancestor(
            repo,
            Some(head_commit_id.as_str()),
            Some(tag.snapshot_id.as_str()),
        )?
        .is_some()
        {
            return Ok(Some(format!("tag:{}", tag.name)));
        }
    }
    for remote_name in list_remote_names(repo)? {
        let Ok((remote_row, repo_name)) = remote_context(repo, Some(&remote_name), None) else {
            continue;
        };
        let Ok(mut remote) = http_task_remote(repo, &remote_row) else {
            continue;
        };
        let Ok(row) = remote.get_line(&repo_name, branch_name) else {
            continue;
        };
        if string_field(&row, "head_snapshot_id").as_deref() == Some(head_commit_id.as_str()) {
            return Ok(Some(format!("remote:{remote_name}/{branch_name}")));
        }
    }
    Ok(None)
}

pub(in crate::primitives) fn branch_delete_local_unlocked(
    repo: &RepoRuntime,
    branch_name: &str,
    confirm: bool,
) -> Result<JsonValue, String> {
    if !confirm {
        return Err("Pass --yes to delete a branch ref.".to_string());
    }
    recover_branch_lifecycle_transaction(repo)?;
    if branch_name == repo.default_line_name() {
        return Err(format!("Default branch {branch_name} cannot be deleted."));
    }
    if branch_name == repo.current_line_name()? {
        return Err(format!(
            "Current branch {branch_name} cannot be deleted; switch to another branch first."
        ));
    }
    if branch_name.starts_with("review/") || branch_name.starts_with("review-base/") {
        return Err(format!(
            "Protected review branch {branch_name} cannot be deleted through the general branch lifecycle."
        ));
    }
    let store = repo.line_store()?;
    let branch = store
        .line_by_name(branch_name)?
        .ok_or_else(|| format!("Unknown branch: {branch_name}"))?;
    let indexes = collect_branch_usage_indexes(repo)?;
    let usage = branch_usage_summary(branch_name, &indexes);
    let worktree_names = json_string_list(usage.get("worktree_names"));
    let change_ids = json_string_list(usage.get("active_change_ids"));
    if !worktree_names.is_empty() || !change_ids.is_empty() {
        return Err(format!(
            "Branch {branch_name} is still bound (worktrees: {}; active changes: {}). Remove or retarget every binding before delete.",
            if worktree_names.is_empty() { "none".to_string() } else { worktree_names.join(", ") },
            if change_ids.is_empty() { "none".to_string() } else { change_ids.join(", ") },
        ));
    }
    let preserved_by = branch_history_preservation(repo, branch_name, branch.head_snapshot_id.as_deref())?
        .ok_or_else(|| format!(
            "Branch {branch_name} has unique history that is not verified on another local branch or configured remote. Preserve or push head {} before delete.",
            branch.head_snapshot_id.as_deref().unwrap_or("none")
        ))?;
    let deleted_at = system_event_timestamp();
    let deleted = store.delete_line(branch_name, &deleted_at)?;
    Ok(json!({
        "contract": BRANCH_LIFECYCLE_CONTRACT,
        "operation": "delete",
        "line_id": deleted.line_id,
        "line_name": deleted.line_name,
        "status": deleted.status,
        "deleted_at": deleted.updated_at,
        "head_snapshot_id": deleted.head_snapshot_id,
        "history_preserved": true,
        "history_preserved_by": preserved_by,
        "tombstone": true,
        "snapshots_deleted": 0,
    }))
}

fn branch_lifecycle_idempotency_key(parts: &[&str]) -> String {
    let mut digest = Sha256::new();
    digest.update(BRANCH_LIFECYCLE_CONTRACT.as_bytes());
    for part in parts {
        digest.update([0]);
        digest.update(part.as_bytes());
    }
    format!("line-lifecycle-{:x}", digest.finalize())
}

fn require_remote_branch_identity(row: &JsonValue, branch_name: &str) -> Result<String, String> {
    string_field(row, "line_id")
        .and_then(|value| normalized_text(Some(&value)))
        .ok_or_else(|| {
            format!(
                "Remote branch {branch_name} does not expose native stable line_id; upgrade the server before remote rename/delete."
            )
        })
}

fn enrich_remote_branch_lifecycle_receipt(
    mut receipt: JsonValue,
    operation: &str,
    remote_name: &str,
    idempotency_key: &str,
    expected_branch_id: &str,
) -> Result<JsonValue, String> {
    let object = receipt
        .as_object_mut()
        .ok_or_else(|| "Remote branch lifecycle receipt must be an object.".to_string())?;
    if let Some(actual_branch_id) = object.get("line_id").and_then(JsonValue::as_str) {
        if actual_branch_id != expected_branch_id {
            return Err(format!(
                "Remote branch lifecycle receipt identity mismatch: expected {expected_branch_id}, got {actual_branch_id}."
            ));
        }
    } else {
        return Err("Remote branch lifecycle receipt is missing line_id.".to_string());
    }
    object
        .entry("contract".to_string())
        .or_insert_with(|| JsonValue::String(BRANCH_LIFECYCLE_CONTRACT.to_string()));
    object.insert(
        "operation".to_string(),
        JsonValue::String(operation.to_string()),
    );
    object.insert(
        "remote".to_string(),
        JsonValue::String(remote_name.to_string()),
    );
    object.insert(
        "idempotency_key".to_string(),
        JsonValue::String(idempotency_key.to_string()),
    );
    Ok(receipt)
}

fn branch_rename_remote(
    repo: &RepoRuntime,
    old_branch_name: &str,
    new_branch_name: &str,
    remote_name: Option<&str>,
) -> Result<JsonValue, String> {
    if old_branch_name.trim() == new_branch_name.trim() {
        return Err("Old and new branch names must differ.".to_string());
    }
    let resolved_remote_name = normalized_text(remote_name)
        .or_else(|| repo.default_remote_name())
        .ok_or_else(|| "Remote name is required.".to_string())?;
    let (remote_row, repo_name) = remote_context(repo, Some(&resolved_remote_name), None)?;
    let mut remote = http_task_remote(repo, &remote_row)?;
    let row = remote
        .get_line(&repo_name, old_branch_name)
        .map_err(|err| err.to_string())?;
    let branch_id = require_remote_branch_identity(&row, old_branch_name)?;
    let head_commit_id = string_field(&row, "head_snapshot_id");
    let idempotency_key = branch_lifecycle_idempotency_key(&[
        "rename",
        &repo_name,
        &branch_id,
        old_branch_name,
        new_branch_name,
        head_commit_id.as_deref().unwrap_or("none"),
    ]);
    let receipt = remote
        .rename_remote_line(
            &repo_name,
            old_branch_name,
            new_branch_name,
            &branch_id,
            head_commit_id.as_deref(),
            &idempotency_key,
        )
        .map_err(|err| err.to_string())?;
    enrich_remote_branch_lifecycle_receipt(
        receipt,
        "rename",
        &resolved_remote_name,
        &idempotency_key,
        &branch_id,
    )
}

fn branch_delete_remote(
    repo: &RepoRuntime,
    branch_name: &str,
    remote_name: Option<&str>,
    confirm: bool,
) -> Result<JsonValue, String> {
    if !confirm {
        return Err("Pass --yes to delete a remote branch ref.".to_string());
    }
    if branch_name.starts_with("review/") || branch_name.starts_with("review-base/") {
        return Err(format!(
            "Protected review branch {branch_name} cannot be deleted through the general branch lifecycle."
        ));
    }
    let resolved_remote_name = normalized_text(remote_name)
        .or_else(|| repo.default_remote_name())
        .ok_or_else(|| "Remote name is required.".to_string())?;
    let (remote_row, repo_name) = remote_context(repo, Some(&resolved_remote_name), None)?;
    let mut remote = http_task_remote(repo, &remote_row)?;
    let row = remote
        .get_line(&repo_name, branch_name)
        .map_err(|err| err.to_string())?;
    let branch_id = require_remote_branch_identity(&row, branch_name)?;
    let head_commit_id = string_field(&row, "head_snapshot_id");
    let idempotency_key = branch_lifecycle_idempotency_key(&[
        "delete",
        &repo_name,
        &branch_id,
        branch_name,
        head_commit_id.as_deref().unwrap_or("none"),
    ]);
    let receipt = remote
        .delete_remote_line(
            &repo_name,
            branch_name,
            &branch_id,
            head_commit_id.as_deref(),
            &idempotency_key,
        )
        .map_err(|err| err.to_string())?;
    enrich_remote_branch_lifecycle_receipt(
        receipt,
        "delete",
        &resolved_remote_name,
        &idempotency_key,
        &branch_id,
    )
}

pub fn branch_rename(
    repo: &RepoRuntime,
    old_branch_name: &str,
    new_branch_name: &str,
    remote_name: Option<&str>,
) -> Result<JsonValue, String> {
    if remote_name.is_some() {
        return branch_rename_remote(repo, old_branch_name, new_branch_name, remote_name);
    }
    run_locked_workspace_command(repo, "ait-cli branch rename", || {
        branch_rename_local_unlocked(repo, old_branch_name, new_branch_name)
    })
}

pub fn branch_delete(
    repo: &RepoRuntime,
    branch_name: &str,
    remote_name: Option<&str>,
    confirm: bool,
) -> Result<JsonValue, String> {
    if remote_name.is_some() {
        return branch_delete_remote(repo, branch_name, remote_name, confirm);
    }
    run_locked_workspace_command(repo, "ait-cli branch delete", || {
        branch_delete_local_unlocked(repo, branch_name, confirm)
    })
}

pub fn branch_set_head(
    repo: &RepoRuntime,
    name: &str,
    commit_id: Option<&str>,
) -> Result<JsonValue, String> {
    guard_current_worktree_task_bound_authoring(repo, "branch set-head")?;
    run_locked_workspace_command(repo, "ait-cli branch set-head", || {
        set_or_create_local_branch_head(repo, name, commit_id)
    })
}

pub(super) fn remote_branch_list_with_task_remote<R>(
    task_remote: &mut R,
    repo_name: &str,
) -> Result<JsonValue, String>
where
    R: TaskWorkflowBranchLister + ?Sized,
{
    task_remote
        .list_lines(repo_name)
        .map(JsonValue::Array)
        .map_err(|err| err.to_string())
}

pub(super) fn remote_branch_archive_with_task_remote<R>(
    task_remote: &mut R,
    repo_name: &str,
    name: &str,
) -> Result<JsonValue, String>
where
    R: TaskWorkflowBranchCloser + ?Sized,
{
    task_remote
        .close_line(repo_name, name, "archived")
        .map_err(|err| err.to_string())
}

pub(super) fn list_remote_names(repo: &RepoRuntime) -> Result<Vec<String>, String> {
    let store = repo.remote_store()?;
    configured_remote_names_with_store(&store)
}

pub fn repo_status(repo: &RepoRuntime) -> Result<JsonValue, String> {
    let _status_range = perfetto_range!("ait.cli.status.read");
    let repo_name = repo.repo_name();
    let (current_branch, head_commit_id) = {
        let _range = perfetto_range!("ait.cli.status.branch_head");
        let current_branch = repo.current_line_name()?;
        let head_commit_id = local_branch_head_commit_id(repo, &current_branch)?;
        (current_branch, head_commit_id)
    };
    let commit_count = {
        let _range = perfetto_range!("ait.cli.status.storage_counts");
        repo_status_commit_count(repo)?
    };
    let remote_count = {
        let _range = perfetto_range!("ait.cli.status.remote_list");
        list_remote_names(repo)?.len() as i64
    };
    let workspace = {
        let _range = perfetto_range!("ait.cli.status.workspace_delta");
        workspace_delta_payload(repo, head_commit_id.as_deref(), None)?
    };
    let worktree_hygiene = {
        let _range = perfetto_range!("ait.cli.status.worktree_hygiene");
        repo_status_worktree_hygiene(repo)?
    };
    let branch_count = {
        let _range = perfetto_range!("ait.cli.status.branch_count");
        count_local_branches(repo)? as i64
    };
    let reconciliation = {
        let _range = perfetto_range!("ait.cli.status.reconciliation_cache");
        workflow_reconciliation_cached_summary(repo)
    };
    let workspace_clean = workspace
        .get("clean")
        .and_then(JsonValue::as_bool)
        .unwrap_or(false);
    let worktree_name = if repo.is_worktree() {
        repo.config
            .get("worktree_name")
            .and_then(JsonValue::as_str)
            .and_then(|value| normalized_text(Some(value)))
    } else {
        None
    };

    let worktree_binding = {
        let _range = perfetto_range!("ait.cli.status.current_worktree_binding");
        current_worktree_status_binding(repo, &current_branch, head_commit_id.as_deref())
    };
    let _range = perfetto_range!("ait.cli.status.assemble");
    let mut status = json!({
        "repo_name": repo_name,
        "workspace_root": repo.workspace_root().to_string_lossy().to_string(),
        "current_line": current_branch,
        "head_snapshot_id": head_commit_id,
        "snapshot_count": commit_count,
        "remote_count": remote_count,
        "default_remote": repo.default_remote_name(),
        "workspace_status": if workspace_clean { "clean" } else { "dirty" },
        "workspace_dirty": !workspace_clean,
        "workspace_changed_count": workspace.get("changed_count").cloned().unwrap_or(JsonValue::from(0)),
        "workspace_modified_count": workspace.get("modified_paths").and_then(JsonValue::as_array).map(|rows| rows.len()).unwrap_or(0),
        "workspace_missing_count": workspace.get("missing_paths").and_then(JsonValue::as_array).map(|rows| rows.len()).unwrap_or(0),
        "workspace_untracked_count": workspace.get("untracked_paths").and_then(JsonValue::as_array).map(|rows| rows.len()).unwrap_or(0),
        "workspace_changed_paths_sample": json_path_list(workspace.get("changed_paths")).into_iter().take(10).collect::<Vec<_>>(),
        "is_worktree": repo.is_worktree(),
        "worktree_name": worktree_name,
        "worktree_hygiene": {
            "total_count": worktree_hygiene.get("total_count").cloned().unwrap_or(JsonValue::from(0)),
            "stale_count": worktree_hygiene.get("stale_count").cloned().unwrap_or(JsonValue::from(0)),
            "cleanup_candidate_count": worktree_hygiene.get("safe_auto_remove_count").and_then(JsonValue::as_i64).unwrap_or(0)
                + worktree_hygiene.get("safe_cleanup_candidate_count").and_then(JsonValue::as_i64).unwrap_or(0),
            "manual_review_candidate_count": worktree_hygiene.get("manual_review_candidate_count").cloned().unwrap_or(JsonValue::from(0)),
            "protected_count": worktree_hygiene.get("protected_count").cloned().unwrap_or(JsonValue::from(0)),
        },
        "line_hygiene": {
            "mode": "metadata_only",
            "idle_for": JsonValue::Null,
            "candidate_count": JsonValue::Null,
            "protected_count": JsonValue::Null,
            "inspected_count": branch_count,
            "detail_command": "ait branch cleanup --include-protected",
        },
        "reconciliation": reconciliation,
    });
    match worktree_binding {
        Ok(Some(JsonValue::Object(binding))) => {
            status
                .as_object_mut()
                .expect("status object")
                .extend(binding);
        }
        Ok(_) => {}
        Err(error) => {
            status["worktree_binding"] = JsonValue::Null;
            status["worktree_binding_error"] = json!(error);
        }
    }
    Ok(status)
}

fn repo_status_commit_count(repo: &RepoRuntime) -> Result<i64, String> {
    let store = repo.repo_status_store()?;
    repo_status_commit_count_with_store(&store)
}

pub(super) fn configured_remote_names_with_store<S>(store: &S) -> Result<Vec<String>, String>
where
    S: RemoteStore + ?Sized,
{
    let mut names = list_remotes_with_remote_store(store)?
        .into_iter()
        .map(|remote| remote.name)
        .collect::<Vec<_>>();
    names.sort();
    Ok(names)
}

pub(super) fn repo_status_commit_count_with_store<S>(store: &S) -> Result<i64, String>
where
    S: RepoStatusStore + ?Sized,
{
    let counts = storage_counts_with_repo_status_store(store).map_err(|err| err.to_string())?;
    Ok(counts.snapshot_count)
}

fn branch_cleanup_inventory(
    repo: &RepoRuntime,
    idle_for: Option<&str>,
    cleanup_kind: Option<&str>,
    include_protected: bool,
) -> Result<JsonValue, String> {
    let normalized_kind = normalize_branch_cleanup_kind(cleanup_kind)?;
    let rows = list_local_branches(repo)?;
    let indexes = collect_branch_usage_indexes(repo)?;
    let current_branch_name = repo.current_line_name()?;
    let default_branch_name = repo.default_line_name();
    let (idle_for_delta, idle_for_label) = normalize_branch_idle_for(idle_for)?;
    let reference_now = Utc::now();
    let mut candidates = Vec::new();
    let mut protected = Vec::new();
    let mut inspected_count = 0_i64;
    let mut protected_count = 0_i64;

    for row in rows {
        let decision = branch_cleanup_decision(
            repo,
            &row,
            idle_for_delta,
            &idle_for_label,
            normalized_kind.as_deref(),
            &indexes,
            &current_branch_name,
            &default_branch_name,
            reference_now,
        );
        let mut enriched = row
            .as_object()
            .cloned()
            .ok_or_else(|| "branch cleanup row must decode to an object".to_string())?;
        for (key, value) in decision {
            enriched.insert(key, value);
        }
        let enriched_value = JsonValue::Object(enriched.clone());
        inspected_count += 1;
        if enriched_value
            .get("cleanup_candidate")
            .and_then(JsonValue::as_bool)
            .unwrap_or(false)
        {
            candidates.push(JsonValue::Object(enriched));
        } else {
            protected_count += 1;
            if include_protected {
                protected.push(JsonValue::Object(enriched));
            }
        }
    }

    candidates.sort_by(|left, right| {
        (
            string_field(left, "last_activity_at").unwrap_or_default(),
            string_field(left, "line_name").unwrap_or_default(),
        )
            .cmp(&(
                string_field(right, "last_activity_at").unwrap_or_default(),
                string_field(right, "line_name").unwrap_or_default(),
            ))
    });
    protected.sort_by(|left, right| {
        (
            string_field(left, "line_name").unwrap_or_default(),
            string_field(left, "protected_reason").unwrap_or_default(),
        )
            .cmp(&(
                string_field(right, "line_name").unwrap_or_default(),
                string_field(right, "protected_reason").unwrap_or_default(),
            ))
    });

    Ok(json!({
        "idle_for": idle_for_label,
        "cleanup_kind": normalized_kind,
        "include_protected": include_protected,
        "inspected_count": inspected_count,
        "candidate_count": candidates.len(),
        "protected_count": protected_count,
        "candidates": candidates,
        "protected": if include_protected { protected } else { Vec::new() },
    }))
}

fn branch_cleanup_unlocked(
    repo: &RepoRuntime,
    idle_for: Option<&str>,
    cleanup_kind: Option<&str>,
    limit: Option<usize>,
    include_protected: bool,
    apply: bool,
) -> Result<JsonValue, String> {
    if limit == Some(0) {
        return Err("`--limit` must be greater than zero.".to_string());
    }
    let payload = branch_cleanup_inventory(repo, idle_for, cleanup_kind, include_protected)?;
    let candidates = payload
        .get("candidates")
        .and_then(JsonValue::as_array)
        .cloned()
        .unwrap_or_default();
    let selected = match limit {
        Some(value) => candidates.into_iter().take(value).collect::<Vec<_>>(),
        None => candidates,
    };
    let planned_rows = selected
        .iter()
        .map(|row| {
            json!({
                "line_id": string_field(row, "line_id"),
                "line_name": string_field(row, "line_name"),
                "lifecycle_kind": string_field(row, "lifecycle_kind"),
                "cleanup_policy": string_field(row, "cleanup_policy"),
                "last_activity_at": string_field(row, "last_activity_at"),
                "cleanup_reason": string_field(row, "cleanup_reason"),
            })
        })
        .collect::<Vec<_>>();
    let mut archived_rows = Vec::new();
    if apply {
        for row in selected {
            let branch_name = required_string_field(&row, "line_name")?;
            archived_rows.push(branch_archive_unlocked(repo, &branch_name, None)?);
        }
    }
    let mut result = payload
        .as_object()
        .cloned()
        .ok_or_else(|| "branch cleanup inventory must decode to an object".to_string())?;
    result.insert(
        "mode".to_string(),
        JsonValue::String(if apply { "applied" } else { "preview" }.to_string()),
    );
    result.insert("applied".to_string(), JsonValue::Bool(apply));
    result.insert(
        "limit".to_string(),
        limit.map(JsonValue::from).unwrap_or(JsonValue::Null),
    );
    result.insert(
        "planned_count".to_string(),
        JsonValue::from(planned_rows.len()),
    );
    result.insert("planned_rows".to_string(), JsonValue::Array(planned_rows));
    result.insert(
        "archived_count".to_string(),
        JsonValue::from(archived_rows.len()),
    );
    result.insert("archived_rows".to_string(), JsonValue::Array(archived_rows));
    Ok(JsonValue::Object(result))
}

pub fn branch_cleanup(
    repo: &RepoRuntime,
    idle_for: Option<&str>,
    cleanup_kind: Option<&str>,
    limit: Option<usize>,
    include_protected: bool,
    apply: bool,
) -> Result<JsonValue, String> {
    if !apply {
        return branch_cleanup_unlocked(
            repo,
            idle_for,
            cleanup_kind,
            limit,
            include_protected,
            false,
        );
    }
    run_locked_workspace_command(repo, "ait-cli branch cleanup", || {
        branch_cleanup_unlocked(repo, idle_for, cleanup_kind, limit, include_protected, true)
    })
}

// Preserve public Rust compatibility without keeping legacy implementation names.
pub use branch_archive as line_archive;
pub use branch_cleanup as line_cleanup;
pub use branch_create as line_create;
pub use branch_delete as line_delete;
pub(in crate::primitives) use branch_delete_local_unlocked as line_delete_local_unlocked;
pub use branch_list as line_list;
pub use branch_rename as line_rename;
pub use branch_set_head as line_set_head;
pub use branch_show as line_show;
pub use branch_show_remote as line_show_remote;
pub use branch_switch as line_switch;
