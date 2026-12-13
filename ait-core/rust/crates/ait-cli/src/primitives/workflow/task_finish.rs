use super::*;
mod local_finish;
use crate::primitives::plan_checklist_closeout::close_task_plan_checklist_item;
use crate::primitives::plan_markdown_materialization::{
    materialize_plan_markdown_after_local_finish, PLAN_MARKDOWN_MATERIALIZATION_PAYLOAD_KEY,
};
use crate::task_finish_contract::attach_task_finish_contract;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::primitives) enum TaskFinishReferenceFamily {
    Task,
    Change,
}

pub(in crate::primitives) fn task_finish_reference_family(
    value: &str,
) -> Option<TaskFinishReferenceFamily> {
    let text = value.trim().to_ascii_uppercase();
    let (prefix, number) = text.rsplit_once('-')?;
    if number.is_empty() || !number.chars().all(|ch| ch.is_ascii_digit()) {
        return None;
    }
    match prefix.chars().last()? {
        'T' => Some(TaskFinishReferenceFamily::Task),
        'C' => Some(TaskFinishReferenceFamily::Change),
        _ => None,
    }
}

pub(in crate::primitives) fn task_finish_remote_change_id(
    repo: &RepoRuntime,
    requested_id: &str,
    remote_name: Option<&str>,
) -> Result<Option<String>, String> {
    let (remote_row, repo_name) = remote_context(repo, remote_name, None)?;
    let mut task_remote = http_task_remote(repo, &remote_row)?;
    task_finish_remote_change_id_with_task_remote(&mut task_remote, &repo_name, requested_id)
}

pub(in crate::primitives) fn task_finish_remote_change_id_with_task_remote<R>(
    task_remote: &mut R,
    repo_name: &str,
    requested_id: &str,
) -> Result<Option<String>, String>
where
    R: TaskWorkflowRemoteChangeReader
        + TaskWorkflowRemoteChangeLister
        + TaskWorkflowRemoteTaskReader
        + ?Sized,
{
    let family = task_finish_reference_family(requested_id);
    if family != Some(TaskFinishReferenceFamily::Task) {
        if let Ok(change) =
            task_finish_remote_change_read_with_task_remote(task_remote, repo_name, requested_id)
        {
            return Ok(Some(change_reference_from_payload(
                &change,
                Some(requested_id),
            )?));
        }
    }
    if family == Some(TaskFinishReferenceFamily::Change) {
        return Ok(None);
    }

    let task =
        match task_finish_remote_task_read_with_task_remote(task_remote, repo_name, requested_id) {
            Ok(task) => task,
            Err(_) => return Ok(None),
        };
    let task_id = required_string_field(&task, "task_id")?;
    select_task_change_reference(
        &task_finish_remote_change_rows_with_task_remote(task_remote, repo_name)?,
        &task_id,
        TaskChangeSelection::Finish,
    )
}

pub(in crate::primitives) fn task_finish_remote_change_read_with_task_remote<R>(
    task_remote: &mut R,
    repo_name: &str,
    change_id: &str,
) -> Result<JsonValue, String>
where
    R: TaskWorkflowRemoteChangeReader + ?Sized,
{
    task_remote
        .get_change(change_id, Some(repo_name))
        .map_err(|err| err.to_string())
}

pub(in crate::primitives) fn task_finish_remote_task_read_with_task_remote<R>(
    task_remote: &mut R,
    repo_name: &str,
    task_id: &str,
) -> Result<JsonValue, String>
where
    R: TaskWorkflowRemoteTaskReader + ?Sized,
{
    task_remote
        .get_task(task_id, Some(repo_name))
        .map_err(|err| err.to_string())
}

pub(in crate::primitives) fn task_finish_remote_change_rows_with_task_remote<R>(
    task_remote: &mut R,
    repo_name: &str,
) -> Result<Vec<JsonValue>, String>
where
    R: TaskWorkflowRemoteChangeLister + ?Sized,
{
    task_remote
        .list_changes(repo_name)
        .map_err(|err| err.to_string())
}

pub(in crate::primitives) fn task_finish_local_change_id(
    repo: &RepoRuntime,
    requested_id: &str,
) -> Result<Option<String>, String> {
    let change_store = repo.change_store()?;
    task_finish_local_change_id_with_change_store(&change_store, requested_id)
}

pub(in crate::primitives) fn task_finish_local_change_id_with_change_store<S>(
    change_store: &S,
    requested_id: &str,
) -> Result<Option<String>, String>
where
    S: TaskWorkflowChangeReader + TaskWorkflowChangeLister + ?Sized,
{
    let family = task_finish_reference_family(requested_id);
    if family != Some(TaskFinishReferenceFamily::Task) {
        if let Ok(change) = workflow_local_change_read_with_change_store(change_store, requested_id)
        {
            return change_reference_from_payload(&change, Some(requested_id)).map(Some);
        }
    }
    if family == Some(TaskFinishReferenceFamily::Change) {
        return Ok(None);
    }
    select_task_change_reference(
        &workflow_local_change_rows_with_change_store(change_store)?,
        requested_id,
        TaskChangeSelection::Finish,
    )
}

pub(super) fn resolve_task_finish_change_id(
    repo: &RepoRuntime,
    task_or_change_id: &str,
    remote_name: Option<&str>,
) -> Result<String, String> {
    let requested_id = normalized_text(Some(task_or_change_id))
        .ok_or_else(|| "Task ID is required".to_string())?;
    if let Some(change_id) = task_finish_remote_change_id(repo, &requested_id, remote_name)? {
        return Ok(change_id);
    }
    if let Some(local_change_id) = task_finish_local_change_id(repo, &requested_id)? {
        let change_store = repo.change_store()?;
        let local_change =
            workflow_local_change_read_with_change_store(&change_store, &local_change_id)?;
        if string_field(&local_change, "status").as_deref() == Some("landed")
            && string_field(&local_change, "publication_state").as_deref() != Some("published")
        {
            let remote_name = normalized_text(remote_name).unwrap_or_else(|| "origin".to_string());
            let task_id = required_string_field(&local_change, "task_id")?;
            return Err(format!(
                "Task {task_id} is completed locally but has no ready remote Patchset. Run `ait workflow ready {task_id} --apply --remote {remote_name}` to publish its consecutive local workflow history and CI-test the single aggregate Patchset, then give the Task ID and selected Patchset to a reviewer running `ait workflow finish {task_id} --apply --remote {remote_name}`."
            ));
        }
    }
    Err(format!(
        "Could not resolve Task `{requested_id}` for `ait task finish`."
    ))
}

pub(in crate::primitives) fn task_finish_local_payload(
    repo: &RepoRuntime,
    task_or_change_id: &str,
    remote_name: Option<&str>,
) -> Result<Option<JsonValue>, String> {
    local_finish::payload(repo, task_or_change_id, remote_name)
}

pub(in crate::primitives) fn task_finish_apply_local<F>(
    repo: &RepoRuntime,
    task_or_change_id: &str,
    snapshot_message: Option<&str>,
    target: Option<&str>,
    remote_name: Option<&str>,
    _progress: Option<F>,
) -> Result<Option<JsonValue>, String>
where
    F: FnMut(&JsonValue) -> Result<(), String>,
{
    local_finish::apply(
        repo,
        task_or_change_id,
        snapshot_message,
        target,
        remote_name,
    )
}

/// Write Plan-backed Markdown heads back into the canonical root after a
/// completed local apply. Never changes `closeout_status`; problems are
/// reported inside `plan_markdown_materialization`.
pub(in crate::primitives) fn task_finish_attach_plan_markdown_materialization(
    repo: &RepoRuntime,
    output: &mut JsonValue,
) {
    if output.get("apply_status").and_then(JsonValue::as_str) != Some("done") {
        return;
    }
    let result = run_locked_workspace_command(
        repo,
        "ait task finish plan markdown materialization",
        || Ok(materialize_plan_markdown_after_local_finish(repo)),
    )
    .unwrap_or_else(|error| {
        json!({
            "status": "failed",
            "error": error,
        })
    });
    if let Some(object) = output.as_object_mut() {
        object.insert(
            PLAN_MARKDOWN_MATERIALIZATION_PAYLOAD_KEY.to_string(),
            result,
        );
    }
}

pub(in crate::primitives) fn task_finish_attach_plan_checklist_closeout(
    repo: &RepoRuntime,
    output: &mut JsonValue,
    use_local_scope: bool,
    remote_name: Option<&str>,
) {
    if output.get("apply_status").and_then(JsonValue::as_str) != Some("done") {
        attach_task_finish_contract(output, use_local_scope);
        return;
    }
    if !use_local_scope {
        let mut result = if task_finish_task_status(output).as_deref() != Some("completed") {
            json!({
                "status": "deferred",
                "reason": "task_still_active",
                "scope": "remote",
                "task_id": task_finish_task_id(output),
                "task_status": task_finish_task_status(output),
                "updated": false,
                "detail": "This Change finished, but peer Changes keep the Task active. Leave the bound Plan item open until the final Change completes the Task.",
            })
        } else {
            task_finish_remote_plan_checklist_closeout(repo, output, remote_name)
        };
        result["remote"] = json!(normalized_text(remote_name)
            .or_else(|| repo.default_remote_name())
            .unwrap_or_else(|| "origin".to_string()));
        if let Some(object) = output.as_object_mut() {
            object.insert("plan_checklist_closeout".to_string(), result);
        }
        if crate::primitives::plan_checklist_closeout::team_finish_log_enabled(
            repo,
            output,
            use_local_scope,
        ) {
            let result = (|| {
                let root = workflow_root_repo(repo)?;
                let remote = normalized_text(remote_name)
                    .or_else(|| root.default_remote_name())
                    .ok_or("Missing remote for team finish log")?;
                run_locked_workspace_command(&root, "team remote finish log", || {
                    crate::primitives::plan_checklist_closeout::append_team_finish_log(
                        &root, output, &remote,
                    )
                })
            })().unwrap_or_else(|error: String| json!({
                "status":"pending", "error":error,
                "detail":"Remote Task completed; sprint log sync is pending. Repair the condition and retry the same remote Task finish."
            }));
            output["team_finish_log"] = result;
        }
        attach_task_finish_contract(output, false);
        return;
    }
    if output.get("task_status").and_then(JsonValue::as_str) != Some("completed") {
        let result = json!({
            "status": "deferred",
            "reason": "task_still_active",
            "scope": "local",
            "task_id": task_finish_task_id(output),
            "open_peer_change_count": output
                .get("open_peer_change_count")
                .and_then(JsonValue::as_u64)
                .unwrap_or(0),
            "updated": false,
        });
        if let Some(object) = output.as_object_mut() {
            object.insert("plan_checklist_closeout".to_string(), result);
        }
        attach_task_finish_contract(output, true);
        return;
    }
    let result = (|| {
        let task = output
            .get("task")
            .filter(|task| task.is_object())
            .cloned()
            .ok_or_else(|| {
                "Local task finish output did not preserve its pre-finish task binding.".to_string()
            })?;
        run_locked_workspace_command(repo, "ait task finish sprint checklist closeout", || {
            close_task_plan_checklist_item(repo, &task, None)
        })
    })()
    .unwrap_or_else(|error| {
        json!({
            "status": "failed",
            "error": error,
            "detail": "Local code finish and Task completion succeeded, but automatic sprint closeout failed. Repair the reported condition and rerun the same local Task finish to resume closeout.",
        })
    });
    if let Some(object) = output.as_object_mut() {
        object.insert("plan_checklist_closeout".to_string(), result);
    }
    attach_task_finish_contract(output, true);
}

fn task_finish_remote_plan_checklist_closeout(
    repo: &RepoRuntime,
    output: &JsonValue,
    remote_name: Option<&str>,
) -> JsonValue {
    if output
        .get("history_promotion")
        .filter(|value| value.is_object())
        .is_some()
    {
        return json!({
            "status": "already_synced",
            "reason": "history_promotion_plan_lineage_prepared",
            "scope": "remote",
            "task_id": task_finish_task_id(output),
            "updated": false,
            "detail": "Every unique Plan artifact bound to the promoted local history was synchronized before the atomic history prepare request.",
        });
    }
    let task = output.get("task").filter(|task| task.is_object());
    if task.is_some_and(|task| string_field(task, "plan_id").is_none()) {
        return json!({
            "status": "skipped",
            "reason": "no_plan_binding",
            "scope": "remote",
            "task_id": task_finish_task_id(output),
        });
    }
    if task.is_some_and(|task| string_field(task, "plan_item_ref").is_none()) {
        return json!({
            "status": "skipped",
            "reason": "no_plan_item_ref",
            "scope": "remote",
            "task_id": task_finish_task_id(output),
            "plan_id": task.and_then(|task| string_field(task, "plan_id")),
        });
    }

    let remote = normalized_text(remote_name)
        .or_else(|| repo.default_remote_name())
        .unwrap_or_else(|| "origin".to_string());
    let result = (|| {
        let task = task.ok_or_else(|| {
            "Remote task finish output did not preserve its task binding.".to_string()
        })?;
        let root_repo = workflow_root_repo(repo)?;
        run_locked_workspace_command(
            &root_repo,
            "ait task finish sprint checklist closeout",
            || close_task_plan_checklist_item(&root_repo, task, Some(&remote)),
        )
    })();
    let mut result = result.unwrap_or_else(|error| json!({
        "status": "failed",
        "error": error,
        "detail": "Remote code finish and Task completion succeeded, but automatic sprint closeout failed. Repair the reported condition and rerun the same remote Task finish to resume closeout.",
    }));
    result["scope"] = json!("remote");
    result["remote"] = json!(remote);
    result
}

pub(in crate::primitives) fn task_finish_existing_bound_worktree_cleanup(
    output: &JsonValue,
) -> Option<JsonValue> {
    output
        .get("bound_worktree_cleanup")
        .filter(|cleanup| cleanup.is_object())
        .cloned()
        .or_else(|| {
            output
                .get("applied_actions")
                .and_then(JsonValue::as_array)?
                .iter()
                .rev()
                .find_map(|action| {
                    action
                        .get("result")
                        .and_then(|result| result.get("bound_worktree_cleanup"))
                        .filter(|cleanup| cleanup.is_object())
                        .cloned()
                })
        })
}

pub(in crate::primitives) fn task_finish_task_id(output: &JsonValue) -> Option<String> {
    output
        .get("task_id")
        .and_then(JsonValue::as_str)
        .map(ToString::to_string)
        .or_else(|| {
            output
                .get("task")
                .and_then(|task| string_field(task, "task_id"))
        })
        .or_else(|| {
            output
                .get("applied_actions")
                .and_then(JsonValue::as_array)?
                .iter()
                .rev()
                .find_map(|action| {
                    action
                        .get("result")
                        .and_then(|result| string_field(result, "task_id"))
                })
        })
}

pub(in crate::primitives) fn task_finish_task_status(output: &JsonValue) -> Option<String> {
    output
        .get("task_status")
        .and_then(JsonValue::as_str)
        .map(ToString::to_string)
        .or_else(|| {
            output
                .get("task")
                .and_then(|task| string_field(task, "status"))
        })
        .or_else(|| {
            output
                .get("applied_actions")
                .and_then(JsonValue::as_array)?
                .iter()
                .rev()
                .find_map(|action| {
                    action
                        .get("result")
                        .and_then(|result| string_field(result, "status"))
                })
        })
}

fn task_finish_local_sync_target(output: &JsonValue) -> Option<(String, String)> {
    output
        .get("applied_actions")
        .and_then(JsonValue::as_array)?
        .iter()
        .rev()
        .find_map(|action| {
            let local_sync = action.get("result")?.get("local_sync")?;
            let line = string_field(local_sync, "line")?;
            let snapshot_id = string_field(local_sync, "landed_snapshot_id")?;
            Some((line, snapshot_id))
        })
}

pub(in crate::primitives) fn task_finish_attach_cli_main_seed_sync(
    repo: &RepoRuntime,
    output: &mut JsonValue,
    fallback_target_line: &str,
    fallback_snapshot_id: Option<&str>,
) {
    if task_finish_local_sync_failed(output) {
        output["main_seed_sync"] = json!({
            "status":"skipped",
            "reason":"local_reconciliation_required",
            "line_name":fallback_target_line,
            "snapshot_id":output["local_line_sync"]["line_head_snapshot_id"],
        });
        return;
    }
    if output["repo_root_restore"]["reason"].as_str()
        == Some("target_advanced_after_successful_apply")
    {
        output["main_seed_sync"] = json!({"status":"skipped","reason":"target_advanced_after_successful_apply",
            "line_name":fallback_target_line,"snapshot_id":output["repo_root_restore"]["target_snapshot_id"]});
        return;
    }
    if output.get("apply_status").and_then(JsonValue::as_str) != Some("done") {
        return;
    }
    let same_head = output
        .get("local_line_sync")
        .and_then(|value| value.get("same_head"))
        .and_then(JsonValue::as_bool)
        == Some(true);
    let local_head_contains_finished_commit = output
        .get("local_line_sync")
        .and_then(|value| value.get("local_head_contains_landed_snapshot"))
        .and_then(JsonValue::as_bool)
        == Some(true);
    if same_head || local_head_contains_finished_commit {
        let (reason, detail) = if same_head {
            (
                "already_at_trusted_local_landed_snapshot",
                "The remote history promotion applied the Commit already held by the local target Branch; the prior local Task finish already refreshed the CLI main seed.",
            )
        } else {
            (
                "local_head_already_contains_landed_snapshot",
                "The local target Branch and CLI main seed already contain the remote applied Commit through a newer local descendant; both remain at the newer local head.",
            )
        };
        let preserved_snapshot_id = output
            .get("local_line_sync")
            .and_then(|value| string_field(value, "line_head_snapshot_id"))
            .or_else(|| normalized_text(fallback_snapshot_id));
        output["main_seed_sync"] = json!({
            "status": "skipped",
            "reason": reason,
            "line_name": fallback_target_line,
            "snapshot_id": preserved_snapshot_id,
            "landed_snapshot_id": fallback_snapshot_id,
            "detail": detail,
        });
        return;
    }
    let (target_line, target_snapshot_id) = task_finish_local_sync_target(output)
        .or_else(|| {
            let snapshot_id = string_field(output, "landed_snapshot_id")
                .or_else(|| normalized_text(fallback_snapshot_id))?;
            let line = string_field(output, "target_line")
                .unwrap_or_else(|| fallback_target_line.to_string());
            Some((line, snapshot_id))
        })
        .unwrap_or_else(|| (fallback_target_line.to_string(), String::new()));
    let task_id = task_finish_task_id(output);
    let task_status = task_finish_task_status(output);
    let seed_sync = if target_snapshot_id.is_empty() {
        json!({
            "status": "failed",
            "reason": "landed_snapshot_missing",
            "line_name": target_line,
            "detail": "Remote Finish completed, but CLI main-seed synchronization could not resolve the applied Commit.",
        })
    } else {
        (|| {
            let root = workflow_root_repo(repo)?;
            run_locked_workspace_command(&root, "ait finish CLI main-seed synchronization", || {
                let current = local_branch_head_commit_id(&root, &target_line)?;
                if current.as_deref() != Some(target_snapshot_id.as_str()) {
                    return Ok(json!({"status":"skipped","reason":"target_advanced_after_successful_apply",
                        "line_name":target_line,"snapshot_id":current}));
                }
                Ok(sync_main_seed_after_task_finish(
                    repo, task_id.as_deref(), task_status.as_deref(),
                    &target_line, &target_snapshot_id,
                ))
            })
        })().unwrap_or_else(|error: String| json!({"status":"failed","reason":"local_reconciliation_required","error":error}))
    };
    let promoted_cleanup = seed_sync
        .get("worktree_cleanup")
        .filter(|cleanup| {
            cleanup
                .get("removed")
                .and_then(JsonValue::as_bool)
                .unwrap_or(false)
        })
        .cloned();
    if let Some(output_obj) = output.as_object_mut() {
        output_obj.insert("main_seed_sync".to_string(), seed_sync.clone());
        if let Some(cleanup) = promoted_cleanup {
            output_obj.insert(
                "bound_worktree_cleanup".to_string(),
                json!({
                    "status": "removed",
                    "reason": "promoted_to_cli_main_seed",
                    "task_id": task_id,
                    "removed": true,
                    "worktree": cleanup,
                }),
            );
        }
        if let Some(actions) = output_obj
            .get_mut("applied_actions")
            .and_then(JsonValue::as_array_mut)
        {
            for action in actions.iter_mut().rev() {
                let Some(result) = action.get_mut("result") else {
                    continue;
                };
                let Some(local_sync) = result
                    .get_mut("local_sync")
                    .and_then(JsonValue::as_object_mut)
                else {
                    continue;
                };
                local_sync.insert("main_seed_sync".to_string(), seed_sync.clone());
                if let Some(workspace_restore) = local_sync
                    .get_mut("workspace_restore")
                    .and_then(JsonValue::as_object_mut)
                {
                    workspace_restore.insert("main_seed_sync".to_string(), seed_sync.clone());
                }
                break;
            }
        }
    }
}

pub(in crate::primitives) fn task_finish_force_bound_worktree_cleanup(
    repo: &RepoRuntime,
    output: &JsonValue,
) -> Result<JsonValue, String> {
    if task_finish_local_sync_failed(output) {
        return Ok(
            json!({"status":"deferred","reason":"local_reconciliation_required",
            "task_id":task_finish_task_id(output),"removed":false}),
        );
    }
    let Some(task_id) = task_finish_task_id(output) else {
        return Ok(json!({
            "status": "skipped",
            "reason": "no_task_id",
        }));
    };
    let task_status = task_finish_task_status(output).unwrap_or_else(|| "completed".to_string());
    if task_status != "completed" {
        return Ok(json!({
            "status": "skipped",
            "reason": "task_not_completed",
            "task_id": task_id,
            "task_status": task_status,
        }));
    }

    let root_repo = workflow_root_repo(repo)?;
    let existing_cleanup = task_finish_existing_bound_worktree_cleanup(output);
    let Some(bound_worktree) = workflow_find_bound_task_worktree_metadata(&root_repo, &task_id)?
    else {
        if let Some(existing_cleanup) = existing_cleanup {
            if existing_cleanup
                .get("removed")
                .and_then(JsonValue::as_bool)
                .unwrap_or(false)
            {
                return Ok(json!({
                    "status": "removed",
                    "reason": "already_removed_by_workflow_land",
                    "task_id": task_id,
                    "worktree": existing_cleanup,
                }));
            }
        }
        return Ok(json!({
            "status": "skipped",
            "reason": "no_bound_worktree",
            "task_id": task_id,
        }));
    };
    let worktree_name = required_string_field(&bound_worktree, "name")?;
    let removed = remove_one_worktree_after_authoritative_task_finish(&root_repo, &worktree_name)?;
    Ok(json!({
        "status": "removed",
        "reason": "task_land_force_close",
        "task_id": task_id,
        "worktree": removed,
        "force": true,
    }))
}

pub(in crate::primitives) fn task_finish_attach_forced_cleanup(
    repo: &RepoRuntime,
    output: &mut JsonValue,
) -> Result<(), String> {
    if output.get("apply_status").and_then(JsonValue::as_str) != Some("done") {
        return Ok(());
    }
    let cleanup = task_finish_force_bound_worktree_cleanup(repo, output).map_err(|err| {
        format!("Task finish completed, but forced bound worktree cleanup failed: {err}")
    })?;
    if let Some(output_obj) = output.as_object_mut() {
        output_obj.insert("bound_worktree_cleanup".to_string(), cleanup.clone());
        if let Some(actions) = output_obj
            .get_mut("applied_actions")
            .and_then(JsonValue::as_array_mut)
        {
            for action in actions.iter_mut().rev() {
                if action.get("code").and_then(JsonValue::as_str) != Some("complete_task") {
                    continue;
                }
                if let Some(result_obj) =
                    action.get_mut("result").and_then(JsonValue::as_object_mut)
                {
                    result_obj.insert("bound_worktree_cleanup".to_string(), cleanup);
                }
                break;
            }
        }
    }
    Ok(())
}

pub fn task_finish_payload(
    repo: &RepoRuntime,
    task_or_change_id: &str,
    remote_name: Option<&str>,
) -> Result<JsonValue, String> {
    let change_id = resolve_task_finish_change_id(repo, task_or_change_id, remote_name)?;
    workflow_task_finish_payload(repo, &change_id, remote_name)
}

pub fn task_finish_payload_scoped(
    repo: &RepoRuntime,
    task_or_change_id: &str,
    use_local_scope: bool,
    remote_name: Option<&str>,
) -> Result<JsonValue, String> {
    let mut output = if use_local_scope {
        task_finish_local_payload(repo, task_or_change_id, None)?.ok_or_else(|| {
            let task_id = task_finish_reference_task_hint(repo, task_or_change_id)
                .unwrap_or_else(|| "<task-id>".to_string());
            format!(
                "`ait task finish {task_id}` is using local data, but no unpublished local draft is ready to finish. Pass `--remote <name>` to finish the shared remote Task."
            )
        })?
    } else {
        task_finish_payload(repo, task_or_change_id, remote_name)?
    };
    attach_task_finish_contract(&mut output, use_local_scope);
    Ok(output)
}

pub(in crate::primitives) fn task_finish_exact_atomic_reference(
    repo: &RepoRuntime,
    requested: &str,
) -> Result<String, String> {
    let requested =
        normalized_text(Some(requested)).ok_or_else(|| "Task ID is required.".to_string())?;
    match task_finish_reference_family(&requested) {
        Some(TaskFinishReferenceFamily::Task) => {
            if let Ok(task_store) = repo.task_store() {
                if let Ok(task) = workflow_local_task_read_with_task_store(&task_store, &requested)
                {
                    if string_field(&task, "publication_state").as_deref() == Some("published") {
                        if let Some(remote_task_id) = string_field(&task, "published_task_id") {
                            return Ok(remote_task_id);
                        }
                    }
                }
            }
        }
        Some(TaskFinishReferenceFamily::Change) => {
            if let Ok(change_store) = repo.change_store() {
                if let Ok(change) =
                    workflow_local_change_read_with_change_store(&change_store, &requested)
                {
                    if string_field(&change, "publication_state").as_deref() == Some("published") {
                        if let Some(remote_change_ref) =
                            string_field(&change, "published_change_id")
                        {
                            return Ok(remote_change_ref);
                        }
                    }
                }
            }
        }
        None => {}
    }
    if task_finish_reference_family(&requested) != Some(TaskFinishReferenceFamily::Change)
        || requested.contains('/')
    {
        return Ok(requested);
    }
    let metadata = if repo.is_worktree() {
        current_worktree_metadata(repo)?
    } else {
        bound_task_worktree_metadata(repo, None, Some(&requested))?
    };
    let Some(metadata) = metadata else {
        return Err(
            "Remote Task finish could not resolve a Task owner for the compatibility input. Pass the Task ID."
                .to_string(),
        );
    };
    let task_id = metadata.bound_task_id.ok_or_else(|| {
        format!(
            "Bound worktree `{}` cannot derive its Task owner. Pass the Task ID.",
            metadata.name
        )
    })?;
    change_reference_for_context(Some(&task_id), &requested)
}

fn task_finish_reference_task_hint(repo: &RepoRuntime, reference: &str) -> Option<String> {
    reference
        .split_once('/')
        .map(|(task_id, _)| task_id.to_string())
        .or_else(|| {
            (task_finish_reference_family(reference) == Some(TaskFinishReferenceFamily::Task))
                .then(|| reference.to_string())
        })
        .or_else(|| {
            current_worktree_metadata(repo)
                .ok()
                .flatten()
                .and_then(|metadata| metadata.bound_task_id)
        })
}

fn task_finish_atomic_idempotency_key(
    repo: &RepoRuntime,
    task_or_change_ref: &str,
    target: Option<&str>,
    mode: &str,
) -> Result<String, String> {
    let repository_index = repo.require_repository_index()?.to_string();
    let mut bytes = Vec::new();
    for part in [
        "task-land-atomic/v2",
        repository_index.as_str(),
        task_or_change_ref,
        normalized_text(target)
            .as_deref()
            .unwrap_or("<server-base-line>"),
        mode,
    ] {
        bytes.extend_from_slice(part.as_bytes());
        bytes.push(0);
    }
    Ok(format!("task-land-atomic:{}", sha256_hex_bytes(&bytes)))
}

pub(in crate::primitives) fn task_finish_atomic_action_result(
    atomic_response: &JsonValue,
    local_sync_result: JsonValue,
) -> Result<JsonValue, String> {
    let mut result = atomic_response
        .get("land")
        .and_then(JsonValue::as_object)
        .cloned()
        .ok_or_else(|| "Task finish server response is missing Finish data.".to_string())?;
    for key in [
        "task_id",
        "change_id",
        "change_ref",
        "patchset_id",
        "target_line",
        "landed_snapshot_id",
    ] {
        if let Some(value) = atomic_response.get(key) {
            result.insert(key.to_string(), value.clone());
        }
    }
    result.insert(
        "atomic_task_land".to_string(),
        json!({
            "contract": atomic_response["contract"].clone(),
            "idempotency_key": atomic_response["idempotency_key"].clone(),
            "replayed": atomic_response["replayed"].clone(),
            "remote_mutation_count": 1,
        }),
    );
    if let Some(local_sync) = local_sync_result.get("local_sync") {
        result.insert("local_sync".to_string(), local_sync.clone());
    }
    if let Some(cleanup) = local_sync_result.get("bound_worktree_cleanup") {
        result.insert("bound_worktree_cleanup".to_string(), cleanup.clone());
    }
    if let Some(nested_result) = local_sync_result.get("result") {
        result.insert("result".to_string(), nested_result.clone());
    }
    Ok(JsonValue::Object(result))
}

pub(in crate::primitives) fn task_finish_atomic_output(
    atomic_response: &JsonValue,
    finish_action_result: JsonValue,
) -> Result<JsonValue, String> {
    let task = atomic_response
        .get("task")
        .filter(|value| value.is_object())
        .cloned()
        .ok_or_else(|| "Task finish server response is missing Task data.".to_string())?;
    let change = atomic_response
        .get("change")
        .cloned()
        .unwrap_or(JsonValue::Null);
    let patchset = atomic_response
        .get("patchset")
        .filter(|value| value.is_object())
        .cloned()
        .ok_or_else(|| "Task finish server response is missing Patchset data.".to_string())?;
    let land = atomic_response
        .get("land")
        .filter(|value| value.is_object())
        .cloned()
        .ok_or_else(|| "Task finish server response is missing Finish data.".to_string())?;
    let task_id = required_string_field(atomic_response, "task_id")?;
    let change_id = string_field(atomic_response, "change_id");
    let change_ref = string_field(atomic_response, "change_ref");
    let patchset_id = required_string_field(atomic_response, "patchset_id")?;
    let target_line = required_string_field(atomic_response, "target_line")?;
    let landed_commit_id = required_string_field(atomic_response, "landed_snapshot_id")?;
    let submission_id = land
        .get("submission_id")
        .and_then(JsonValue::as_str)
        .map(ToString::to_string);
    let complete_task_result = task.clone();
    Ok(json!({
        "contract": atomic_response["contract"].clone(),
        "repo_name": atomic_response["repo_name"].clone(),
        "repository_index": atomic_response["repository_index"].clone(),
        "task_id": task_id,
        "task_status": "completed",
        "change_id": change_id,
        "change_ref": change_ref,
        "change_status": change_ref.as_ref().map(|_|"landed"),
        "patchset_id": patchset_id,
        "target_line": target_line,
        "landed_snapshot_id": landed_commit_id,
        "task": task,
        "change": change,
        "patchset": patchset,
        "land": land,
        "history_promotion": atomic_response.get("history_promotion").cloned().unwrap_or(JsonValue::Null),
        "landing_summary": finish_action_result.clone(),
        "patchset_is_authoritative": true,
        "workspace": {
            "current_line": target_line,
            "clean": JsonValue::Null,
            "changed_count": JsonValue::Null,
            "changed_paths": [],
            "evaluation": "skipped",
            "reason": "ready_patchset_is_authoritative",
            "read_scope": "line_and_bound_worktree_metadata_only",
        },
        "atomic_task_land": {
            "contract": atomic_response["contract"].clone(),
            "idempotency_key": atomic_response["idempotency_key"].clone(),
            "replayed": atomic_response["replayed"].clone(),
            "remote_mutation_count": 1,
        },
        "applied_actions": [
            {
                "code": "submit_land",
                "result": finish_action_result,
                "delivery": "atomic_task_land"
            },
            {
                "code": "complete_task",
                "result": complete_task_result,
                "delivery": "atomic_task_land"
            }
        ],
        "mutation_receipts": [
            {
                "action": "submit_land",
                "source_action": "atomic_task_land",
                "delivery": "atomic_response",
                "change_id": atomic_response["change_id"].clone(),
                "patchset_id": atomic_response["patchset_id"].clone(),
                "submission_id": submission_id,
                "status": atomic_response["status"].clone()
            },
            {
                "action": "complete_task",
                "source_action": "atomic_task_land",
                "delivery": "atomic_response",
                "task_id": atomic_response["task_id"].clone(),
                "status": atomic_response["task_status"].clone()
            }
        ],
        "next_action": {
            "code": "done",
            "summary": "Remote Task finish completed."
        },
        "apply_status": "done",
        "apply_phase": workflow_apply_phase_payload_json(
            if atomic_response.get("replayed").and_then(JsonValue::as_bool) == Some(true) {
                "authoritative_resume"
            } else {
                "done"
            },
            "done",
            Some("The server saved the Finish, Change, target Branch, and Task completion in one operation."),
            atomic_response.get("replayed").and_then(JsonValue::as_bool) == Some(true),
        ),
    }))
}

fn task_finish_main_seed_failed(output: &JsonValue) -> bool {
    output
        .get("main_seed_sync")
        .and_then(|value| string_field(value, "status"))
        .as_deref()
        == Some("failed")
}

fn task_finish_local_sync_failed(output: &JsonValue) -> bool {
    output
        .get("local_line_sync")
        .and_then(|value| string_field(value, "status"))
        .as_deref()
        == Some("failed")
}

pub(in crate::primitives) fn task_finish_defer_bound_cleanup(
    output: &mut JsonValue,
    reason: &str,
    detail: &str,
    error: Option<&str>,
) {
    let cleanup = json!({
        "status": "deferred",
        "reason": reason,
        "task_id": task_finish_task_id(output),
        "detail": detail,
        "error": error,
        "removed": false,
    });
    if let Some(object) = output.as_object_mut() {
        object.insert("bound_worktree_cleanup".to_string(), cleanup.clone());
        if let Some(actions) = object
            .get_mut("applied_actions")
            .and_then(JsonValue::as_array_mut)
        {
            if let Some(result) = actions
                .iter_mut()
                .find(|action| {
                    action.get("code").and_then(JsonValue::as_str) == Some("submit_land")
                })
                .and_then(|action| action.get_mut("result"))
                .and_then(JsonValue::as_object_mut)
            {
                result.insert("bound_worktree_cleanup".to_string(), cleanup);
            }
        }
    }
}

fn task_finish_guarded_idempotency_key(
    base: &str,
    expected: Option<&WorkflowExpectedIdentity>,
) -> Result<String, String> {
    let Some(expected) = expected else {
        return Ok(base.to_string());
    };
    expected.validate()?;
    use sha2::{Digest, Sha256};
    let bytes =
        crate::json_support::encode_value_to_vec(&json!(expected), "Expected candidate identity")?;
    Ok(format!("{base}:guard:{:x}", Sha256::digest(bytes)))
}

pub fn task_finish_apply<F>(
    repo: &RepoRuntime,
    task_or_change_id: &str,
    remote_name: Option<&str>,
    progress: Option<F>,
) -> Result<JsonValue, String>
where
    F: FnMut(&JsonValue) -> Result<(), String>,
{
    task_finish_apply_guarded(repo, task_or_change_id, remote_name, None, progress)
}

pub(super) fn task_finish_apply_guarded<F>(
    repo: &RepoRuntime,
    task_or_change_id: &str,
    remote_name: Option<&str>,
    expected: Option<&WorkflowExpectedIdentity>,
    mut progress: Option<F>,
) -> Result<JsonValue, String>
where
    F: FnMut(&JsonValue) -> Result<(), String>,
{
    let _task_finish_range = perfetto_range!("ait.task_land.apply");
    let total_started = Instant::now();
    let preflight_started = Instant::now();
    let task_or_change_ref = task_finish_exact_atomic_reference(repo, task_or_change_id)?;
    let task_hint = task_finish_reference_task_hint(repo, &task_or_change_ref);
    guard_repo_root_pinned_bound_worktree(repo, task_hint.as_deref(), "ait task finish")?;
    guard_repo_root_bound_task_worktree(
        repo,
        task_hint.as_deref(),
        (task_finish_reference_family(&task_or_change_ref)
            == Some(TaskFinishReferenceFamily::Change))
        .then_some(task_or_change_ref.as_str()),
        "ait task finish",
    )?;
    guard_no_planning_only_artifact_drift(repo, "ait task finish")?;
    let (remote_row, repo_name) = remote_context(repo, remote_name, None)?;
    let mut closeout_remote = http_closeout_remote(repo, &remote_row)?;
    let idempotency_key =
        task_finish_atomic_idempotency_key(repo, &task_or_change_ref, Some("main"), "direct")?;
    let idempotency_key = task_finish_guarded_idempotency_key(&idempotency_key, expected)?;
    let preflight_elapsed = elapsed_ms(preflight_started);

    workflow_progress_emit(
        &mut progress,
        "starting",
        "atomic_task_land",
        (task_finish_reference_family(&task_or_change_ref)
            == Some(TaskFinishReferenceFamily::Change))
        .then_some(task_or_change_ref.as_str()),
        None,
        Some(1),
        Some("Submitting the already-ready Task finish request."),
        Some("mutation_started"),
        None,
        None,
        None,
    )?;
    let atomic_remote_started = Instant::now();
    let atomic_response = {
        let _range = perfetto_range!("ait.task_land.atomic_remote_closeout");
        closeout_remote
            .submit_task_finish_guarded(
                &task_or_change_ref,
                Some("main"),
                "direct",
                &idempotency_key,
                Some(&repo_name),
                expected,
            )
            .map_err(|error| error.to_string())?
    };
    let atomic_remote_elapsed = elapsed_ms(atomic_remote_started);
    let response_task_id = required_string_field(&atomic_response, "task_id")?;
    let response_change_id = string_field(&atomic_response, "change_id");
    let response_patchset_id = required_string_field(&atomic_response, "patchset_id")?;
    let response_target_line = required_string_field(&atomic_response, "target_line")?;
    let response_snapshot_id = required_string_field(&atomic_response, "landed_snapshot_id")?;
    workflow_progress_emit(
        &mut progress,
        "completed",
        "atomic_task_land",
        response_change_id.as_deref(),
        Some(&response_patchset_id),
        Some(1),
        None,
        Some("mutation_accepted"),
        None,
        None,
        Some("The server saved the Finish and Task completion together."),
    )?;
    let captured_bound_line = task_finish_capture_bound_branch(repo, &response_task_id);

    let local_sync_started = Instant::now();
    let local_sync_result = workflow_attach_local_finish_sync_from_atomic_response(
        repo,
        &response_task_id,
        atomic_response
            .get("land")
            .ok_or_else(|| "Task finish server response is missing Finish data.".to_string())?,
        &response_target_line,
        &response_snapshot_id,
    )
    .unwrap_or_else(|error| {
        json!({
            "status": "succeeded",
            "target_line": response_target_line,
            "landed_snapshot_id": response_snapshot_id,
            "result": {
                "target_line": response_target_line,
                "landed_snapshot_id": response_snapshot_id,
            },
            "local_sync": {
                "status": "failed",
                "reason": "atomic_response_local_line_sync_failed",
                "error": error,
                "line": response_target_line,
                "landed_snapshot_id": response_snapshot_id,
            },
            "bound_worktree_cleanup": {
                "status": "deferred",
                "reason": "local_line_sync_failed",
                "task_id": response_task_id,
                "removed": false,
            }
        })
    });
    let local_sync_elapsed = elapsed_ms(local_sync_started);
    let finish_action_result =
        task_finish_atomic_action_result(&atomic_response, local_sync_result.clone())?;
    let mut output = task_finish_atomic_output(&atomic_response, finish_action_result)?;
    if let Some(local_sync) = local_sync_result.get("local_sync") {
        output["local_line_sync"] = local_sync.clone();
    }
    if let Some(cleanup) = local_sync_result.get("bound_worktree_cleanup") {
        output["bound_worktree_cleanup"] = cleanup.clone();
    }

    let main_seed_started = Instant::now();
    if !task_finish_local_sync_failed(&output) {
        let _range = perfetto_range!("ait.task_land.cli_main_seed_sync");
        task_finish_attach_cli_main_seed_sync(
            repo,
            &mut output,
            &response_target_line,
            Some(&response_snapshot_id),
        );
    }
    let main_seed_elapsed = elapsed_ms(main_seed_started);

    let cleanup_started = Instant::now();
    let local_closeout_failed =
        task_finish_local_sync_failed(&output) || task_finish_main_seed_failed(&output);
    if local_closeout_failed {
        let (reason, detail, error) = if task_finish_main_seed_failed(&output) {
            (
                "main_seed_sync_failed",
                "Remote Finish is authoritative, but the CLI main seed was not updated. Repair the reported local path or permission issue, then rerun the same Task finish command; the server will replay without a second Finish.",
                output
                    .get("main_seed_sync")
                    .and_then(|value| string_field(value, "error")),
            )
        } else {
            (
                "local_line_sync_failed",
                "Remote Finish is authoritative, but local target-Branch synchronization failed. Repair the reported local state, then rerun the same Task finish command.",
                output
                    .get("local_line_sync")
                    .and_then(|value| string_field(value, "error")),
            )
        };
        task_finish_defer_bound_cleanup(&mut output, reason, detail, error.as_deref());
        output["bound_line_closeout"] = json!({
            "status": "deferred",
            "reason": reason,
            "task_id": response_task_id,
            "detail": detail,
        });
    } else {
        let _range = perfetto_range!("ait.task_land.force_worktree_cleanup");
        if let Err(error) = task_finish_attach_forced_cleanup(repo, &mut output) {
            output["bound_worktree_cleanup"] = json!({
                "status": "failed",
                "reason": "post_land_cleanup_failed",
                "error": error,
            });
        }
        let _range = perfetto_range!("ait.task_land.bound_line_closeout");
        let closeout_repo = workflow_root_repo(repo)?;
        task_finish_attach_bound_branch_closeout(
            &closeout_repo,
            &mut output,
            false,
            remote_name,
            captured_bound_line,
        );
    }
    {
        let _range = perfetto_range!("ait.task_land.plan_closeout_projection");
        task_finish_attach_plan_checklist_closeout(repo, &mut output, false, remote_name);
    }
    let cleanup_elapsed = elapsed_ms(cleanup_started);
    output["phase_timings_ms"] = json!({
        "preflight": preflight_elapsed,
        "atomic_remote_closeout": atomic_remote_elapsed,
        "local_line_sync": local_sync_elapsed,
        "main_seed_sync": main_seed_elapsed,
        "remaining_cleanup": cleanup_elapsed,
        "total": elapsed_ms(total_started),
    });
    attach_task_finish_contract(&mut output, false);
    Ok(output)
}

pub fn task_finish_apply_scoped<F>(
    repo: &RepoRuntime,
    task_or_change_id: &str,
    use_local_scope: bool,
    remote_name: Option<&str>,
    snapshot_message: Option<&str>,
    progress: Option<F>,
) -> Result<JsonValue, String>
where
    F: FnMut(&JsonValue) -> Result<(), String>,
{
    if use_local_scope {
        return task_finish_apply_local(
            repo,
            task_or_change_id,
            snapshot_message,
            None,
            None,
            None::<fn(&JsonValue) -> Result<(), String>>,
        )?
        .ok_or_else(|| {
            let task_id = task_finish_reference_task_hint(repo, task_or_change_id)
                .unwrap_or_else(|| "<task-id>".to_string());
            format!(
                "`ait task finish {task_id}` is using local data, but no unpublished local draft is ready to finish. Pass `--remote <name>` to finish the shared remote Task."
            )
        });
    }
    if snapshot_message.is_some() {
        return Err("`--message` is available only for local `ait task finish`; remote finish consumes an already-ready selected Patchset.".to_string());
    }
    task_finish_apply(repo, task_or_change_id, remote_name, progress)
}

// Released Rust entry points retain the same operation.
pub use task_finish_apply as task_land_apply;
pub use task_finish_apply_scoped as task_land_apply_scoped;
pub use task_finish_payload as task_land_payload;
pub use task_finish_payload_scoped as task_land_payload_scoped;

#[cfg(test)]
mod guard_tests {
    use super::*;
    #[test]
    fn guarded_atomic_key_keeps_legacy_and_binds_every_expected_field() {
        let value = json!({"repository_index":7,"patchset_id":"RT-1/P-01","revision_snapshot_id":"R","base_snapshot_id":"B"});
        let expected = WorkflowExpectedIdentity::from_value(&value).unwrap();
        let pinned = task_finish_guarded_idempotency_key("legacy-key", Some(&expected)).unwrap();
        assert_eq!(
            task_finish_guarded_idempotency_key("legacy-key", None).unwrap(),
            "legacy-key"
        );
        assert_eq!(
            pinned,
            task_finish_guarded_idempotency_key("legacy-key", Some(&expected)).unwrap()
        );
        for (field, replacement) in [
            ("repository_index", json!(8)),
            ("patchset_id", json!("RT-2/P-01")),
            ("revision_snapshot_id", json!("R2")),
            ("base_snapshot_id", json!("B2")),
        ] {
            let mut changed = value.clone();
            changed[field] = replacement;
            assert_ne!(
                pinned,
                task_finish_guarded_idempotency_key(
                    "legacy-key",
                    Some(&WorkflowExpectedIdentity::from_value(&changed).unwrap())
                )
                .unwrap()
            );
        }
    }
}
