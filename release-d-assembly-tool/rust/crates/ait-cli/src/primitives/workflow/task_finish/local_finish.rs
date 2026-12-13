//! Local Task finish selects the frozen Task head; a Change never selects content.
use super::*;

// Normalize only this exact Task/candidate diagnostic. Accept the released
// native spelling alongside current Commit and Branch terminology.
fn public_incorporation_detail(task: &str, candidate: &str, detail: &str) -> Option<String> {
    let remaining = detail.strip_prefix(&format!("Task {task} selected revision `"))?;
    let (selected, remaining) = remaining
        .split_once("` is not incorporated in final Commit `")
        .or_else(|| remaining.split_once("` is not incorporated in final Snapshot `"))?;
    let guidance = remaining.strip_prefix(candidate)?.strip_prefix("`. ")?;
    let guidance = match guidance {
        "The current Line already matches the target; inspect and restore the complete reviewed Task work before finishing."
        | "The current branch already matches the target; inspect and restore the complete reviewed Task work before finishing." =>
            "The current branch already matches the target; inspect and restore the complete reviewed Task work before finishing.",
        "Restore the complete reviewed Task candidate before finishing." => guidance,
        _ => return None,
    };
    Some(format!(
        "Task {task} selected revision `{}` is not incorporated in final commit `{}`. {guidance}",
        crate::commit_identity::public_commit_id(selected),
        crate::commit_identity::public_commit_id(candidate),
    ))
}

pub(super) fn payload(
    repo: &RepoRuntime,
    reference: &str,
    remote: Option<&str>,
) -> Result<Option<JsonValue>, String> {
    if remote.is_some() {
        return Ok(None);
    }
    let requested = normalized_text(Some(reference)).ok_or("Task ID is required")?;
    let store = repo.task_store()?;
    let task_id = if is_task_id(&requested) {
        requested.clone()
    } else {
        let Some(change) = task_finish_local_change_id(repo, &requested)? else {
            return Ok(None);
        };
        required_string_field(
            &workflow_local_change_read_with_change_store(&repo.change_store()?, &change)?,
            "task_id",
        )?
    };
    let task = workflow_local_task_read_with_task_store(&store, &task_id)?;
    if string_field(&task, "publication_state").as_deref() == Some("published") {
        return Ok(None);
    }
    let receipt = store
        .local_task_receipt(&task_id)
        .map_err(|e| e.to_string())?;
    let status = required_string_field(&task, "status")?;
    if receipt.is_none() && status != "active" {
        return Err(format!(
            "Task {task_id} is {status} and cannot receive another finish"
        ));
    }
    let binding = local_task_target_binding(repo, &task_id)?;
    let target = required_string_field(&binding, "target_line")?;
    Ok(Some(
        json!({"mode":"local","status":if receipt.is_some(){"finished_closeout_recovery"}else{"ready"},
        "task_id":task_id,"task_status":status,"task":task,"target_line":target,"line_name":target,
        "already_finished":receipt.is_some(),"receipt":receipt,"binding":binding,
        "next_action":{"code":"finish_task","command":format!("ait task finish {task_id} --local"),"summary":"Finish the Task's complete Commit once, then resume only unfinished closeout phases."}}),
    ))
}

pub(super) fn apply(
    repo: &RepoRuntime,
    reference: &str,
    message: Option<&str>,
    target: Option<&str>,
    remote: Option<&str>,
) -> Result<Option<JsonValue>, String> {
    if remote.is_some() {
        return Ok(None);
    }
    // Task-scoped callers already hold their Task workspace lock. All finish
    // writers acquire the canonical root second, through head commit/restore.
    let root = workflow_root_repo(repo)?;
    let mut result =
        run_locked_workspace_command(&root, "ait Local finish target synchronization", || {
            apply_locked(repo, reference, message, target, remote)
        })?;
    if let Some(output) = result
        .as_mut()
        .filter(|value| value["apply_status"] == "done")
    {
        let target = required_string_field(output, "target_line")?;
        let candidate = required_string_field(output, "landed_snapshot_id")?;
        if output["bound_worktree_cleanup"]["status"].as_str() != Some("failed")
            && output["repo_root_restore"]["status"].as_str() != Some("failed")
        {
            task_finish_attach_cli_main_seed_sync(&root, output, &target, Some(&candidate));
        } else {
            output["main_seed_sync"] = json!({"status":"pending","reason":"task_closeout_recovery_pending","line_name":target});
        }
        task_finish_attach_plan_markdown_materialization(&root, output);
        task_finish_attach_plan_checklist_closeout(&root, output, true, None);
    }
    Ok(result)
}

fn apply_locked(
    repo: &RepoRuntime,
    reference: &str,
    message: Option<&str>,
    target: Option<&str>,
    remote: Option<&str>,
) -> Result<Option<JsonValue>, String> {
    let Some(initial) = payload(repo, reference, remote)? else {
        return Ok(None);
    };
    let task_id = required_string_field(&initial, "task_id")?;
    let root = workflow_root_repo(repo)?;
    let store = repo.task_store()?;
    let old = store
        .local_task_receipt(&task_id)
        .map_err(|e| e.to_string())?;
    if old.is_none() {
        // Preserve the existing Plan drift diagnostic before checking content
        // that has no retained Plan or canonical root copy.
        guard_no_planning_only_artifact_drift(repo, "ait task finish")?;
    }
    crate::primitives::worktree::guard_uncollected_markdown(
        repo,
        &repo.workspace_root(),
        if old.is_some() {
            "Task closeout after successful apply"
        } else {
            "local Task finish"
        },
    )?;
    let captured = task_finish_capture_bound_branch(&root, &task_id);
    let mut automatic = None;
    let (candidate, target, pre, association) = if let Some(receipt) = old.as_ref() {
        if let Some(requested) = normalized_text(target) {
            if string_field(receipt, "target_line").as_deref() != Some(requested.as_str()) {
                return Err("Task already finished onto a different target".into());
            }
        }
        if repo.is_worktree()
            && !workflow_workspace_status(repo, None, None)?["clean"]
                .as_bool()
                .unwrap_or(false)
        {
            return Err("Task apply already succeeded, but its worktree has new changes; preserve them before closeout recovery".into());
        }
        if repo.is_worktree() {
            let head = string_field(
                &local_branch_row(repo, &repo.current_line_name()?)?,
                "head_snapshot_id",
            );
            if head != string_field(receipt, "landed_snapshot_id") {
                return Err("Task apply already succeeded, but its worktree Branch has a different Commit; preserve it before closeout recovery".into());
            }
        }
        (
            required_string_field(receipt, "landed_snapshot_id")?,
            required_string_field(receipt, "target_line")?,
            string_field(receipt, "pre_land_target_snapshot_id"),
            string_field(receipt, "change_ref"),
        )
    } else {
        guard_repo_root_pinned_bound_worktree(repo, Some(&task_id), "ait task finish")?;
        guard_repo_root_bound_task_worktree(repo, Some(&task_id), None, "ait task finish")?;
        let metadata = current_worktree_metadata(repo)?
            .ok_or("Task finish requires its registered worktree")?;
        if metadata.bound_task_id.as_deref() != Some(task_id.as_str()) {
            return Err("Task finish is outside its exact bound worktree".into());
        }
        let bound_target = required_string_field(&initial["binding"], "target_line")?;
        if normalized_text(target).is_some_and(|requested| requested != bound_target) {
            return Err("Finish target differs from the original bound worktree target; finish cannot retarget a Task".into());
        }
        let pre = string_field(&local_branch_row(repo, &bound_target)?, "head_snapshot_id");
        let restore_root = canonical_finish_restore_applies(&root, &bound_target)?;
        let clean = workflow_workspace_status(repo, None, None)?["clean"]
            .as_bool()
            .unwrap_or(false);
        if !clean {
            let message = normalized_text(message).ok_or_else(|| {
                // Presentation only: an unverified caller keeps the original
                // diagnostic, and --message retains its existing semantics.
                let reviewer = crate::agent_teams::enabled(repo)
                    && crate::agent_teams::opencode_reviewer_role_present(repo);
                dirty_finish_guidance(&task_id, reviewer)
            })?;
            let check = |rows: &[ait_core::local_commit::CommitFileRow]| {
                preflight_workspace_capture(&root, pre.as_deref(), rows)
            };
            automatic = Some(commit_create_for_reference_with_preflight(
                repo,
                reference,
                Some(&message),
                restore_root
                    .then_some(&check as ait_core::local_commit::CommitCapturePreflight<'_>),
            )?);
        }
        let line = repo.current_line_name()?;
        let candidate = string_field(&local_branch_row(repo, &line)?, "head_snapshot_id")
            .ok_or("Task Branch has no final Commit")?;
        let target = bound_target;
        if metadata
            .target_base_line
            .as_deref()
            .is_some_and(|line| line != target)
        {
            return Err("Finish target differs from the bound worktree target; recover the original binding before finish".into());
        }
        preflight_canonical_finish(&root, &target, pre.as_deref(), &candidate)?;
        let ownership = store
            .snapshot_ownership_rows(std::slice::from_ref(&candidate))
            .map_err(|e| e.to_string())?;
        let association = ownership
            .iter()
            .find(|row| string_field(row, "task_id").as_deref() == Some(task_id.as_str()))
            .and_then(|row| string_field(row, "change_id"))
            .filter(|id| !id.is_empty())
            .map(|id| format!("{task_id}/{id}"));
        (candidate, target, pre, association)
    };
    let pending = repo
        .is_worktree()
        .then(|| repo.workspace_root().join(".ait-worktree/cursor.bin"));
    let receipt = match store.finish_local_task(
        &task_id,
        &candidate,
        &target,
        pre.as_deref(),
        association.as_deref(),
        pending.as_deref(),
    ) {
        Ok(receipt) => receipt,
        Err(error) => {
            if let Some(receipt) = store
                .local_task_receipt(&task_id)
                .map_err(|e| e.to_string())?
            {
                if string_field(&receipt, "landed_snapshot_id").as_deref()
                    != Some(candidate.as_str())
                    || string_field(&receipt, "target_line").as_deref() != Some(target.as_str())
                {
                    return Err(error.to_string());
                }
                return Ok(Some(
                    json!({"mode":"local","apply_status":"partial","execution_status":"applied",
                    "task_id":task_id,"task_status":workflow_local_task_read_with_task_store(&store,&task_id)?["status"],
                    "local_finish":receipt,"task_closeout":{"status":"failed","error":error.to_string()},
                    "next_action":{"code":"resume_closeout","command":format!("ait task finish {task_id} --local"),
                    "summary":"Apply succeeded. Retry only unfinished Task closeout; preserve the successful receipt."}}),
                ));
            }
            let detail = error.to_string();
            if let Some(detail) = public_incorporation_detail(&task_id, &candidate, &detail) {
                return Err(detail);
            }
            if detail.contains("target changed") || detail.contains("expected target history") {
                let line = repo.current_line_name()?;
                let target_head =
                    string_field(&local_branch_row(repo, &target)?, "head_snapshot_id")
                        .unwrap_or_else(|| "<empty>".into());
                return Err(format!("{detail}\nCandidate selection: {}\nCurrent branch `{line}` head: {}\nTarget branch `{target}` head: {}\nRun `ait worktree rebase --onto {target}` before retrying the frozen Task candidate.",if automatic.is_some(){"new workspace commit"}else{"complete Task branch commit"},crate::commit_identity::public_commit_id(&candidate),crate::commit_identity::public_commit_id(&target_head)));
            }
            return Err(detail);
        }
    };
    let binding = local_task_target_binding(repo, &task_id)?;
    let task = workflow_local_task_read_with_task_store(&store, &task_id)?;
    let change = association
        .as_ref()
        .map(|reference| {
            workflow_local_change_read_with_change_store(&repo.change_store()?, reference)
        })
        .transpose()?;
    let target_head = string_field(&local_branch_row(repo, &target)?, "head_snapshot_id");
    let restore = if target_head.as_deref() != Some(candidate.as_str()) {
        json!({"status":"skipped","reason":"target_advanced_after_successful_apply","target_snapshot_id":target_head})
    } else {
        workflow_repo_root_restore_after_finish(repo, &target, pre.as_deref(), Some(&candidate))
            .unwrap_or_else(|error| json!({"status":"failed","error":error}))
    };
    let cleanup = if string_field(&restore, "status").as_deref() == Some("failed") {
        json!({"status":"skipped","reason":"repo_root_restore_failed"})
    } else {
        workflow_bound_worktree_cleanup_after_local_finish(
            &root,
            &task_id,
            "completed",
            if association.is_some() {
                "landed"
            } else {
                "task_receipt"
            },
        )
        .unwrap_or_else(|error| json!({"status":"failed","error":error,"task_id":task_id}))
    };
    let mut output = json!({"mode":"local","apply_status":"done","execution_status":if old.is_some(){"already_finished"}else{"applied"},
        "task_id":task_id,"task_status":"completed","task_status_before":initial["task_status"],"task":task,
        "change_id":association.as_deref().and_then(|r|r.rsplit_once('/').map(|(_,id)|id)),"change_ref":association,
        "change_status":change.as_ref().and_then(|row|string_field(row,"status")),"change":change,
        "target_line":target,"line_name":target,"landed_snapshot_id":candidate,"previous_target_head_snapshot_id":pre,
        "local_finish":receipt,"binding":binding,"auto_snapshot":automatic,"current_line":root.current_line_name()?,
        "workspace_action":restore["status"],"repo_root_restore":restore,"bound_worktree_cleanup":cleanup,"open_peer_change_count":0});
    task_finish_attach_bound_branch_closeout(&root, &mut output, true, None, captured);
    Ok(Some(output))
}

fn dirty_finish_guidance(task_id: &str, verified_opencode_reviewer: bool) -> String {
    if verified_opencode_reviewer {
        return format!("Workspace is dirty while reviewing Task {task_id}. Return authored changes to the Developer for a new candidate, then independently review that exact candidate before finishing.");
    }
    format!("Workspace is dirty; pass --message to `ait task finish {task_id} --local` or capture a Commit first")
}

#[cfg(test)]
mod tests {
    #[test]
    fn dirty_finish_hint_returns_reviewer_authorship_to_the_developer() {
        let reviewer = super::dirty_finish_guidance("LT-0002", true);
        assert!(reviewer.contains("Developer for a new candidate"));
        assert!(!reviewer.contains("--message"));
        assert_eq!(super::dirty_finish_guidance("LT-0002", false),
            "Workspace is dirty; pass --message to `ait task finish LT-0002 --local` or capture a Commit first");
    }
}
