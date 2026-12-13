use super::task_finish::{task_finish_task_id, task_finish_task_status};
use super::*;

fn task_finish_unknown_branch(error: &str) -> bool {
    error.contains("Unknown line") || error.contains("failed: 404")
}

fn task_finish_bound_branch_row(
    task_id: &str,
    row: JsonValue,
    binding_source: &str,
) -> Result<JsonValue, String> {
    let line_id = required_string_field(&row, "line_id")?;
    let line_name = required_string_field(&row, "line_name")?;
    Ok(json!({
        "task_id": task_id,
        "line_id": line_id,
        "line_name": line_name,
        "head_snapshot_id": string_field(&row, "head_snapshot_id"),
        "status": string_field(&row, "status").unwrap_or_else(|| "active".to_string()),
        "binding_source": binding_source,
    }))
}

pub(in crate::primitives) fn task_finish_capture_bound_branch(
    repo: &RepoRuntime,
    task_id: &str,
) -> Result<Option<JsonValue>, String> {
    let root_repo = workflow_root_repo(repo)?;
    let candidates = task_feature_branch_candidates(task_id)?;
    let allowed = candidates
        .iter()
        .map(String::as_str)
        .collect::<BTreeSet<_>>();

    if let Some(metadata) = workflow_find_bound_task_worktree_metadata(&root_repo, task_id)? {
        if let Some(line_name) = string_field(&metadata, "line_name")
            .or_else(|| string_field(&metadata, "registered_line_name"))
        {
            if !allowed.contains(line_name.as_str()) {
                return Err(format!(
                    "Task {task_id} worktree is bound to `{line_name}`, which is not an exact task-derived feature Branch candidate."
                ));
            }
            let row = local_branch_row(&root_repo, &line_name).map_err(|error| {
                format!(
                    "Task {task_id} worktree names bound Branch `{line_name}`, but that Branch cannot be read: {error}"
                )
            })?;
            return task_finish_bound_branch_row(task_id, row, "bound_worktree_registry").map(Some);
        }
    }

    let mut matched = Vec::new();
    for line_name in candidates {
        match local_branch_row(&root_repo, &line_name) {
            Ok(row) => matched.push(row),
            Err(error) if task_finish_unknown_branch(&error) => {}
            Err(error) => {
                return Err(format!(
                    "Failed to inspect task-derived feature Branch `{line_name}` for Task {task_id}: {error}"
                ));
            }
        }
    }
    if matched.len() > 1 {
        let mut active = matched
            .iter()
            .filter(|row| string_field(row, "status").as_deref().unwrap_or("active") == "active")
            .cloned()
            .collect::<Vec<_>>();
        if active.len() == 1 {
            return task_finish_bound_branch_row(
                task_id,
                active.pop().expect("one active Task feature Branch"),
                "task_identity_fallback",
            )
            .map(Some);
        }
        let names = matched
            .iter()
            .filter_map(|row| string_field(row, "line_name"))
            .collect::<Vec<_>>()
            .join(", ");
        return Err(format!(
            "Task {task_id} has multiple task-derived feature Branches ({names}); refusing ambiguous closeout."
        ));
    }
    matched
        .pop()
        .map(|row| task_finish_bound_branch_row(task_id, row, "task_identity_fallback"))
        .transpose()
}

fn task_finish_remote_revision_commit_id(output: &JsonValue) -> Option<String> {
    output
        .get("patchset")
        .and_then(|patchset| string_field(patchset, "revision_snapshot_id"))
        .or_else(|| string_field(output, "patchset_revision_snapshot_id"))
        .or_else(|| workflow_nested_text(output, "freshness", "patchset_revision_snapshot_id"))
        .or_else(|| {
            workflow_nested_text(output, "patchset_refresh", "patchset_revision_snapshot_id")
        })
}

fn task_finish_result_commit_id(output: &JsonValue) -> Option<String> {
    output
        .get("change")
        .and_then(|change| change.get("landing_summary"))
        .and_then(|summary| summary.get("result"))
        .and_then(|result| string_field(result, "landed_snapshot_id"))
        .or_else(|| {
            output
                .get("landing_summary")
                .and_then(|summary| summary.get("result"))
                .and_then(|result| string_field(result, "landed_snapshot_id"))
        })
        .or_else(|| {
            output
                .get("applied_actions")
                .and_then(JsonValue::as_array)?
                .iter()
                .rev()
                .find_map(|action| {
                    let result = action.get("result")?;
                    string_field(result, "landed_snapshot_id").or_else(|| {
                        result
                            .get("result")
                            .and_then(|nested| string_field(nested, "landed_snapshot_id"))
                    })
                })
        })
}

fn task_finish_expected_revision_commit_id(
    output: &JsonValue,
    use_local_scope: bool,
) -> Option<String> {
    if use_local_scope {
        string_field(output, "landed_snapshot_id")
            .or_else(|| task_finish_remote_revision_commit_id(output))
            .or_else(|| task_finish_result_commit_id(output))
    } else {
        task_finish_remote_revision_commit_id(output)
            .or_else(|| task_finish_result_commit_id(output))
    }
}

fn task_finish_selected_patchset_id(output: &JsonValue) -> Result<String, String> {
    let id = output
        .get("patchset")
        .and_then(|row| string_field(row, "patchset_id"))
        .or_else(|| string_field(output, "patchset_id"))
        .ok_or("Task finish has no accepted Patchset identity")?;
    if output
        .get("land")
        .and_then(|row| string_field(row, "patchset_id"))
        .is_some_and(|accepted| accepted != id)
    {
        return Err("Task receipt accepted a different Patchset".into());
    }
    Ok(id)
}

pub(in crate::primitives) fn task_finish_selected_patchset_revision_with_closeout_remote<R>(
    closeout_remote: &mut R,
    repo_name: &str,
    output: &JsonValue,
) -> Result<String, String>
where
    R: TaskWorkflowPatchsetReader + ?Sized,
{
    if output
        .get("patchset_is_authoritative")
        .and_then(JsonValue::as_bool)
        != Some(true)
    {
        return Err(
            "Task finish did not confirm the selected Patchset as its final revision.".to_string(),
        );
    }
    let patchset_id = task_finish_selected_patchset_id(output)?;
    let task_id = string_field(output, "task_id")
        .or_else(|| string_field(&output["task"], "task_id"))
        .ok_or("Task finish has no Task identity")?;
    let change_ref = string_field(output, "change_ref")
        .or_else(|| string_field(&output["change"], "change_ref"));
    let patchset = workflow_task_finish_patchset_read_with_closeout_remote(
        closeout_remote,
        repo_name,
        &patchset_id,
        change_ref.as_deref(),
    )?;
    let returned_patchset_id = required_string_field(&patchset, "patchset_id")?;
    if returned_patchset_id != patchset_id {
        return Err(format!(
            "Selected Patchset lookup for `{patchset_id}` returned `{returned_patchset_id}`."
        ));
    }
    ait_core::workflow_expected_identity::validate_patchset_reference_owner(
        &patchset_id,
        &task_id,
        change_ref.as_deref(),
    )?;
    if string_field(&patchset, "task_id").as_deref() != Some(&task_id)
        || string_field(&patchset, "change_ref") != change_ref
    {
        return Err("Accepted Patchset does not belong to the exact Task/optional Change".into());
    }
    string_field(&patchset, "revision_snapshot_id").ok_or_else(|| {
        format!("Selected Patchset `{patchset_id}` does not expose its accepted revision Commit.")
    })
}

fn task_finish_expected_revision_commit_id_for_closeout(
    repo: &RepoRuntime,
    output: &JsonValue,
    use_local_scope: bool,
    remote_name: Option<&str>,
) -> Result<String, String> {
    if let Some(snapshot_id) = task_finish_expected_revision_commit_id(output, use_local_scope) {
        return Ok(snapshot_id);
    }
    if use_local_scope {
        return Err(
            "Task finish completed, but the accepted revision Commit is unavailable for feature-Branch closeout."
                .to_string(),
        );
    }
    let (remote_row, repo_name) = remote_context(repo, remote_name, None)?;
    let mut closeout_remote = http_closeout_remote(repo, &remote_row)?;
    task_finish_selected_patchset_revision_with_closeout_remote(
        &mut closeout_remote,
        &repo_name,
        output,
    )
}

fn task_finish_target_branch(output: &JsonValue) -> Option<String> {
    string_field(output, "target_line")
        .or_else(|| workflow_nested_text(output, "landing_summary", "target_line"))
        .or_else(|| {
            output
                .get("landing_summary")
                .and_then(|summary| summary.get("result"))
                .and_then(|result| string_field(result, "target_line"))
        })
        .or_else(|| {
            output
                .get("change")
                .and_then(|change| string_field(change, "target_line"))
        })
        .or_else(|| {
            output
                .get("change")
                .and_then(|change| string_field(change, "base_line"))
        })
}

fn task_finish_worktree_cleanup_allows_branch_closeout(output: &JsonValue) -> Result<(), String> {
    let Some(cleanup) = output
        .get("bound_worktree_cleanup")
        .and_then(JsonValue::as_object)
    else {
        return Ok(());
    };
    let status = cleanup
        .get("status")
        .and_then(JsonValue::as_str)
        .unwrap_or_default();
    let reason = cleanup
        .get("reason")
        .and_then(JsonValue::as_str)
        .unwrap_or_default();
    if status == "failed" {
        return Err(format!(
            "Bound worktree cleanup failed before Branch closeout{}.",
            if reason.is_empty() {
                String::new()
            } else {
                format!(": {reason}")
            }
        ));
    }
    if status == "skipped" && reason == "current_worktree" {
        return Err(
            "The current bound worktree remains registered, so its feature Branch cannot be archived."
                .to_string(),
        );
    }
    Ok(())
}

pub(in crate::primitives) fn task_finish_registered_branch_users(
    repo: &RepoRuntime,
    branch_name: &str,
) -> Result<Vec<String>, String> {
    Ok(workflow_registered_worktree_metadata_rows(repo)?
        .into_iter()
        .filter_map(|(worktree_name, metadata)| {
            let uses_branch = ["line_name", "registered_line_name", "current_line"]
                .into_iter()
                .filter_map(|key| metadata_string(&metadata, key))
                .any(|candidate| candidate == branch_name);
            uses_branch.then_some(worktree_name)
        })
        .collect())
}

fn task_finish_local_bound_head_state(
    repo: &RepoRuntime,
    line_name: &str,
    current_head: Option<&str>,
    expected_revision_snapshot_id: &str,
    allow_empty_head: bool,
    allow_ancestor_head: bool,
) -> Result<&'static str, String> {
    if current_head == Some(expected_revision_snapshot_id) {
        return Ok("accepted_revision");
    }
    if allow_empty_head && current_head.is_none() {
        return Ok("empty_remote_placeholder");
    }
    if allow_ancestor_head
        && current_head.is_some()
        && commit_distance_if_ancestor(repo, current_head, Some(expected_revision_snapshot_id))?
            .is_some()
    {
        return Ok("accepted_revision_descends_from_feature_head");
    }
    Err(format!(
        "Task feature Branch `{line_name}` head drifted from accepted revision `{expected_revision_snapshot_id}` to `{}`; refusing to hide unlanded content.",
        current_head.unwrap_or("<none>")
    ))
}

fn task_finish_validate_local_bound_branch(
    repo: &RepoRuntime,
    candidate: &JsonValue,
    expected_revision_snapshot_id: &str,
    target_line: Option<&str>,
    allow_empty_head: bool,
    allow_ancestor_head: bool,
) -> Result<JsonValue, String> {
    let line_id = required_string_field(candidate, "line_id")?;
    let line_name = required_string_field(candidate, "line_name")?;
    let default_line = repo.default_line_name();
    if line_name == default_line {
        return Err(format!(
            "Task feature Branch `{line_name}` is the default Branch and cannot be archived."
        ));
    }
    if target_line == Some(line_name.as_str()) {
        return Err(format!(
            "Task feature Branch `{line_name}` is also the finish target and cannot be archived."
        ));
    }
    let current_line = repo.current_line_name()?;
    if current_line == line_name {
        return Err(format!(
            "Task feature Branch `{line_name}` is still the current root Branch and cannot be archived."
        ));
    }
    let users = task_finish_registered_branch_users(repo, &line_name)?;
    if !users.is_empty() {
        return Err(format!(
            "Task feature Branch `{line_name}` is still registered to worktree(s): {}.",
            users.join(", ")
        ));
    }

    let current = local_branch_row(repo, &line_name)?;
    let current_line_id = required_string_field(&current, "line_id")?;
    if current_line_id != line_id {
        return Err(format!(
            "Task feature Branch `{line_name}` changed stable identity from `{line_id}` to `{current_line_id}`; refusing closeout."
        ));
    }
    let current_head = string_field(&current, "head_snapshot_id");
    task_finish_local_bound_head_state(
        repo,
        &line_name,
        current_head.as_deref(),
        expected_revision_snapshot_id,
        allow_empty_head,
        allow_ancestor_head,
    )?;
    Ok(current)
}

pub(in crate::primitives) fn task_finish_archive_local_bound_branch(
    repo: &RepoRuntime,
    candidate: &JsonValue,
    expected_revision_snapshot_id: &str,
    target_line: Option<&str>,
    allow_empty_head: bool,
    allow_ancestor_head: bool,
) -> Result<JsonValue, String> {
    run_locked_workspace_command(repo, "ait task finish feature line closeout", || {
        let current = task_finish_validate_local_bound_branch(
            repo,
            candidate,
            expected_revision_snapshot_id,
            target_line,
            allow_empty_head,
            allow_ancestor_head,
        )?;
        let line_name = required_string_field(candidate, "line_name")?;
        let head_state = task_finish_local_bound_head_state(
            repo,
            &line_name,
            string_field(&current, "head_snapshot_id").as_deref(),
            expected_revision_snapshot_id,
            allow_empty_head,
            allow_ancestor_head,
        )?;
        let already_archived = string_field(&current, "status").as_deref() == Some("archived");
        let archived = if already_archived {
            current
        } else {
            archive_local_branch(repo, &line_name)?
        };
        let archived_line_id = required_string_field(&archived, "line_id")?;
        let expected_line_id = required_string_field(candidate, "line_id")?;
        let archived_head = string_field(&archived, "head_snapshot_id");
        task_finish_local_bound_head_state(
            repo,
            &line_name,
            archived_head.as_deref(),
            expected_revision_snapshot_id,
            allow_empty_head,
            allow_ancestor_head,
        )?;
        if archived_line_id != expected_line_id
            || string_field(&archived, "status").as_deref() != Some("archived")
        {
            return Err(format!(
                "Local feature Branch `{line_name}` archive result did not preserve its stable identity, accepted head, and archived status."
            ));
        }
        Ok(json!({
            "status": if already_archived { "already_archived" } else { "archived" },
            "scope": "local",
            "head_state": head_state,
            "line": archived,
        }))
    })
}

fn task_finish_remote_branch_optional<R>(
    task_remote: &mut R,
    repo_name: &str,
    line_name: &str,
) -> Result<Option<JsonValue>, String>
where
    R: TaskWorkflowBranchReader + ?Sized,
{
    match task_remote.get_line(repo_name, line_name) {
        Ok(line) => Ok(Some(line)),
        Err(error) if task_finish_unknown_branch(&error.to_string()) => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}

fn task_finish_validate_remote_branch(
    line: &JsonValue,
    line_name: &str,
    expected_revision_snapshot_id: &str,
) -> Result<(), String> {
    let returned_name = required_string_field(line, "line_name")?;
    if returned_name != line_name {
        return Err(format!(
            "Remote Branch lookup for `{line_name}` returned `{returned_name}`."
        ));
    }
    let head = string_field(line, "head_snapshot_id");
    if head.as_deref() != Some(expected_revision_snapshot_id) {
        return Err(format!(
            "Remote task feature Branch `{line_name}` head drifted from accepted revision `{expected_revision_snapshot_id}` to `{}`; refusing closeout.",
            head.as_deref().unwrap_or("<none>")
        ));
    }
    Ok(())
}

pub(in crate::primitives) fn task_finish_archive_remote_bound_branch_with_task_remote<R>(
    task_remote: &mut R,
    repo_name: &str,
    line_name: &str,
    expected_revision_snapshot_id: &str,
) -> Result<JsonValue, String>
where
    R: TaskWorkflowBranchReader + TaskWorkflowBranchCloser + ?Sized,
{
    let Some(current) = task_finish_remote_branch_optional(task_remote, repo_name, line_name)?
    else {
        return Ok(json!({
            "status": "absent",
            "scope": "remote",
            "reason": "remote_line_absent",
            "line_name": line_name,
        }));
    };
    task_finish_validate_remote_branch(&current, line_name, expected_revision_snapshot_id)?;
    let current_status = string_field(&current, "status").unwrap_or_else(|| "active".to_string());
    if current_status == "archived" {
        return Ok(json!({
            "status": "already_archived",
            "scope": "remote",
            "line": current,
        }));
    }
    if current_status != "active" {
        return Err(format!(
            "Remote task feature Branch `{line_name}` has unsupported closeout status `{current_status}`."
        ));
    }

    let expected_line_id = string_field(&current, "line_id");
    let archived = task_remote
        .close_line(repo_name, line_name, "archived")
        .map_err(|error| error.to_string())?;
    task_finish_validate_remote_branch(&archived, line_name, expected_revision_snapshot_id)?;
    if string_field(&archived, "status").as_deref() != Some("archived") {
        return Err(format!(
            "Remote feature Branch `{line_name}` close response is not archived."
        ));
    }
    if expected_line_id.is_some() && string_field(&archived, "line_id") != expected_line_id {
        return Err(format!(
            "Remote feature Branch `{line_name}` changed stable identity during closeout."
        ));
    }
    Ok(json!({
        "status": "archived",
        "scope": "remote",
        "line": archived,
    }))
}

fn task_finish_archive_remote_bound_branch(
    repo: &RepoRuntime,
    line_name: &str,
    expected_revision_snapshot_id: &str,
    remote_name: Option<&str>,
) -> Result<JsonValue, String> {
    let (remote_row, repo_name) = remote_context(repo, remote_name, None)?;
    let mut task_remote = http_task_remote(repo, &remote_row)?;
    task_finish_archive_remote_bound_branch_with_task_remote(
        &mut task_remote,
        &repo_name,
        line_name,
        expected_revision_snapshot_id,
    )
}

pub(in crate::primitives) fn task_finish_attach_bound_branch_closeout(
    repo: &RepoRuntime,
    output: &mut JsonValue,
    use_local_scope: bool,
    remote_name: Option<&str>,
    captured: Result<Option<JsonValue>, String>,
) {
    if output.get("apply_status").and_then(JsonValue::as_str) != Some("done") {
        return;
    }
    let task_id = task_finish_task_id(output);
    let task_status = task_finish_task_status(output).unwrap_or_else(|| "unknown".to_string());
    let result = if task_status != "completed" {
        json!({
            "status": "deferred",
            "reason": "task_still_active",
            "task_id": task_id,
            "task_status": task_status,
        })
    } else {
        (|| -> Result<JsonValue, String> {
            task_finish_worktree_cleanup_allows_branch_closeout(output)?;
            let Some(candidate) = captured? else {
                return Ok(json!({
                    "status": "skipped",
                    "reason": "no_task_feature_line",
                    "task_id": task_id,
                }));
            };
            let expected_revision_snapshot_id =
                task_finish_expected_revision_commit_id_for_closeout(
                    repo,
                    output,
                    use_local_scope,
                    remote_name,
                )?;
            let line_name = required_string_field(&candidate, "line_name")?;
            let target_line = task_finish_target_branch(output);
            task_finish_validate_local_bound_branch(
                repo,
                &candidate,
                &expected_revision_snapshot_id,
                target_line.as_deref(),
                !use_local_scope,
                !use_local_scope,
            )?;
            let remote = if use_local_scope {
                json!({
                    "status": "skipped",
                    "scope": "remote",
                    "reason": "local_task_land",
                })
            } else {
                task_finish_archive_remote_bound_branch(
                    repo,
                    &line_name,
                    &expected_revision_snapshot_id,
                    remote_name,
                )?
            };
            let local = task_finish_archive_local_bound_branch(
                repo,
                &candidate,
                &expected_revision_snapshot_id,
                target_line.as_deref(),
                !use_local_scope,
                !use_local_scope,
            )?;
            let already_archived = string_field(&local, "status").as_deref()
                == Some("already_archived")
                && matches!(
                    string_field(&remote, "status").as_deref(),
                    Some("already_archived" | "absent" | "skipped")
                );
            Ok(json!({
                "status": if already_archived { "already_archived" } else { "archived" },
                "reason": "final_task_completed",
                "task_id": task_id,
                "task_status": task_status,
                "line_id": candidate["line_id"].clone(),
                "line_name": line_name,
                "binding_source": candidate["binding_source"].clone(),
                "expected_revision_snapshot_id": expected_revision_snapshot_id,
                "target_line": target_line,
                "local": local,
                "remote": remote,
            }))
        })()
        .unwrap_or_else(|error| {
            json!({
                "status": "failed",
                "reason": "feature_line_closeout_failed",
                "task_id": task_id,
                "task_status": task_status,
                "error": error,
                "detail": "The internal delivery record and Task completion are already authoritative. Repair the reported Branch condition, then rerun the same `ait task finish` command to resume closeout without creating a second delivery record.",
            })
        })
    };
    if let Some(object) = output.as_object_mut() {
        object.insert("bound_line_closeout".to_string(), result);
    }
}
