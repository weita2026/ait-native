//! The active worktree binds a Local Task's target; its receipt owns retries.
use super::*;

#[cfg(test)]
mod tests;

pub(crate) fn resolve_task_admission_target_branch(
    repo: &RepoRuntime,
    requested: Option<&str>,
    local: bool,
) -> Result<String, String> {
    let target = requested.unwrap_or("main");
    if target.is_empty() || target.trim() != target {
        return Err("Task target must be an exact nonempty branch name".into());
    }
    if !local && target != "main" {
        return Err("Remote-created Tasks target main. For non-main work, start a Local Task with --target-branch, then use its governed package workflow with workflow ready --remote. No Task was created.".into());
    }
    if local {
        let line = local_branch_row(repo, target)?;
        if string_field(&line, "status").as_deref() != Some("active") {
            return Err(format!("Task target branch `{target}` is not active"));
        }
        if target != "main" && string_field(&line, "head_snapshot_id").is_none() {
            return Err(format!("Task target branch `{target}` has no starting commit; create it from an exact accepted fork first"));
        }
    }
    Ok(target.to_string())
}

pub(in crate::primitives) fn local_task_target_binding(
    repo: &RepoRuntime,
    task_id: &str,
) -> Result<JsonValue, String> {
    if let Some(receipt) = repo
        .task_store()?
        .local_task_receipt(task_id)
        .map_err(|e| e.to_string())?
    {
        return Ok(json!({
            "target_line": required_string_field(&receipt, "target_line")?,
            "target_line_id": required_string_field(&receipt, "target_line_id")?,
            "base_snapshot_id": receipt["pre_land_target_snapshot_id"],
            "result_snapshot_id": receipt["landed_snapshot_id"],
            "binding_source": "local_receipt",
        }));
    }
    active_local_task_target_binding(repo, task_id)
}

pub(in crate::primitives) fn current_worktree_status_binding(
    repo: &RepoRuntime,
    current_line: &str,
    head_snapshot_id: Option<&str>,
) -> Result<Option<JsonValue>, String> {
    if !repo.is_worktree() {
        return Ok(None);
    }
    let metadata = current_worktree_metadata(repo)?
        .ok_or("Current worktree has no registered binding metadata")?;
    if repo.config.get("worktree_name").and_then(JsonValue::as_str) != Some(metadata.name.as_str())
    {
        return Err("Current worktree metadata name differs from its runtime binding".into());
    }
    let registered = load_worktree_metadata(repo, &metadata.name)?;
    let same_path = metadata_string(&registered, "path")
        .and_then(|path| PathBuf::from(path).canonicalize().ok())
        .zip(repo.workspace_root().canonicalize().ok())
        .is_some_and(|(registered, current)| registered == current);
    if !same_path {
        return Err("Current worktree registration does not own this workspace path; recover the original binding before using it".into());
    }
    if metadata_string(&registered, "line_name").as_deref() != Some(current_line) {
        return Err("Current worktree registration does not match its authoring Branch; no Task binding is inferred from the Branch name".into());
    }
    let mut result = json!({"worktree_binding":{
        "worktree_name":metadata.name,
        "task_id":metadata.bound_task_id,
        "change_id":metadata.bound_change_id,
        "change_ref":metadata.bound_change_ref,
        "binding_source":"worktree",
    }});
    if let Some(remote) = metadata_string(&registered, "capture_remote_name") {
        result["worktree_binding"]["remote_name"] = json!(remote);
    }
    if let Some(index) = registered
        .get("capture_repository_index")
        .and_then(JsonValue::as_u64)
        .and_then(|value| u32::try_from(value).ok())
    {
        result["worktree_binding"]["repository_index"] = json!(index);
    }
    let Some(task_id) = metadata.bound_task_id.as_deref() else {
        if metadata.bound_change_id.is_some() || metadata.bound_change_ref.is_some() {
            return Err("Current worktree has a Change binding without its Task owner".into());
        }
        return Ok(Some(result));
    };
    if metadata
        .bound_change_ref
        .as_deref()
        .is_some_and(|reference| reference.split_once('/').map(|(owner, _)| owner) != Some(task_id))
    {
        return Err("Current worktree Change reference belongs to another Task".into());
    }
    if workflow::workflow_package_source_requested(repo, task_id)? {
        match local_task_target_binding(repo, task_id) {
            Ok(binding) => result["binding"] = binding,
            Err(error) => {
                result["binding"] = JsonValue::Null;
                result["target_binding_error"] = json!(error);
            }
        }
    } else {
        // The execution binding names the remote target but cannot supply the
        // original Server identity. A Local same-named Line is not authority.
        result["binding"] = json!({
            "target_line":metadata.target_base_line,
            "target_line_id":null,
            "base_snapshot_id":metadata.fork_snapshot_id,
            "fork_snapshot_id":metadata.fork_snapshot_id,
            "source_line":current_line,
            "source_snapshot_id":head_snapshot_id,
            "binding_source":"worktree",
        });
        result["target_binding_error"] = json!("Original remote target identity is unavailable from local worktree metadata; use the original Server seal or successful receipt. A Local Branch ID cannot replace it.");
    }
    Ok(Some(result))
}

pub(in crate::primitives) fn active_local_task_target_binding(
    repo: &RepoRuntime,
    task_id: &str,
) -> Result<JsonValue, String> {
    let rows = workflow::workflow_registered_worktree_metadata_rows(repo)?
        .into_iter()
        .filter(|(_, metadata)| {
            metadata_string(metadata, "bound_task_id").as_deref() == Some(task_id)
        })
        .collect::<Vec<_>>();
    if rows.len() != 1 {
        return Err(format!("Task {task_id} needs one exact registered target binding; found {}. Inspect its worktree ownership before continuing; no main fallback is permitted.", rows.len()));
    }
    let (name, metadata) = &rows[0];
    let target = metadata_string(metadata, "target_base_line")
        .ok_or_else(|| format!("Task {task_id} worktree `{name}` has no recorded target; recover its original binding before continuing"))?;
    let line = local_branch_row(repo, &target)?;
    if string_field(&line, "status").as_deref() != Some("active") {
        return Err(format!("Bound target Branch `{target}` is archived or deleted; preserve Task {task_id} before recovery"));
    }
    let id = required_string_field(&line, "line_id")?;
    match metadata_string(metadata, "target_base_line_id") {
        Some(expected) if expected != id => return Err(format!("Task {task_id} target Branch identity changed: `{target}` is {id}, expected {expected}; name reuse cannot retarget the Task")),
        // Old default-main worktrees already record the explicit target name.
        None if target != "main" => return Err(format!("Task {task_id} has no stable identity for target `{target}`; recover the original binding instead of resolving a reused name")),
        _ => {}
    }
    let source_line = metadata_string(metadata, "line_name")
        .ok_or_else(|| format!("Task {task_id} worktree `{name}` has no authoring Branch"))?;
    if let Some(path) = metadata_string(metadata, "path") {
        let marker = read_json_value(&PathBuf::from(path).join(WORKTREE_CONFIG_NAME));
        for (field, expected) in [
            ("target_base_line", target.as_str()),
            ("target_base_line_id", id.as_str()),
        ] {
            if string_field(&marker, field).is_some_and(|value| value != expected) {
                return Err(format!("Task {task_id} worktree marker and registration disagree on {field}; recover the original binding before continuing"));
            }
        }
    }
    if repo.is_worktree() {
        let current =
            current_worktree_metadata(repo)?.ok_or("Task worktree registration is missing")?;
        if current.bound_task_id.as_deref() != Some(task_id)
            || repo.current_line_name()? != source_line
        {
            return Err(format!(
                "Task {task_id} target binding does not own the current authoring worktree"
            ));
        }
    }
    Ok(json!({
        "target_line": target,
        "target_line_id": id,
        "base_snapshot_id": metadata_string(metadata, "fork_snapshot_id"),
        "fork_snapshot_id": metadata_string(metadata, "fork_snapshot_id"),
        "source_snapshot_id": string_field(&local_branch_row(repo, &source_line)?, "head_snapshot_id"),
        "source_line": source_line,
        "binding_source": "worktree",
    }))
}

pub(in crate::primitives) fn pin_local_task_target(
    repo: &RepoRuntime,
    worktree_repo: &RepoRuntime,
    name: &str,
    target: &str,
) -> Result<(), String> {
    let line = local_branch_row(repo, target)?;
    let id = required_string_field(&line, "line_id")?;
    let mut metadata = load_worktree_metadata(repo, name)?;
    metadata.insert("target_base_line_id".into(), json!(id));
    save_worktree_metadata(repo, name, &metadata)?;
    let path = worktree_repo
        .worktree_config_path
        .as_ref()
        .ok_or("Task worktree marker is missing")?;
    let mut marker = read_json_object_value(path);
    marker.insert("target_base_line".into(), json!(target));
    marker.insert("target_base_line_id".into(), json!(id));
    write_json_pretty(path, &JsonValue::Object(marker))
}
