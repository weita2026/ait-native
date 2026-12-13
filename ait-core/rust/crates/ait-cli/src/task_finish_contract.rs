use ait_core::json_support::{json, JsonValue};

pub const TASK_FINISH_CONTRACT_VERSION: &str = "task-land-plan-closeout/v1";

pub const TASK_FINISH_COMMAND_ABOUT: &str = "Finish one Task onto main. Finish locally by default; --remote explicitly selects a remote. Dirty local work requires --message to create its final commit; clean local work reuses the current branch head. Remote finish consumes an already-ready selected Patchset and rejects --message. Final Task cleanup removes the bound worktree and archives its accepted-head feature branch.";

pub const PLAN_SYNC_COMMAND_ABOUT: &str = "Sync file-backed Markdown into local Plan revision history. --remote explicitly publishes to a registered remote. Plan sync never creates a commit or advances a branch.";

pub const LOCAL_PLAN_CLOSEOUT_POLICY: &str = "automatic_exact_local_when_final_task_completed";
pub const REMOTE_PLAN_CLOSEOUT_POLICY: &str = "automatic_exact_remote_when_final_task_completed";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TaskFinishScopeContract {
    pub scope: &'static str,
    pub readiness_policy: &'static str,
    pub plan_closeout_policy: &'static str,
    pub remote_contact_policy: &'static str,
    pub recovery_policy: &'static str,
}

pub const LOCAL_TASK_FINISH_CONTRACT: TaskFinishScopeContract = TaskFinishScopeContract {
    scope: "local",
    readiness_policy: "local_admission",
    plan_closeout_policy: LOCAL_PLAN_CLOSEOUT_POLICY,
    remote_contact_policy: "explicit_only",
    recovery_policy: "idempotent_phase_resume",
};

pub const REMOTE_TASK_FINISH_CONTRACT: TaskFinishScopeContract = TaskFinishScopeContract {
    scope: "remote",
    readiness_policy: "already_ready_selected_patchset",
    plan_closeout_policy: REMOTE_PLAN_CLOSEOUT_POLICY,
    remote_contact_policy: "configured_or_explicit_remote",
    recovery_policy: "authoritative_remote_receipt_resume",
};

pub fn task_finish_scope_contract(use_local_scope: bool) -> TaskFinishScopeContract {
    if use_local_scope {
        LOCAL_TASK_FINISH_CONTRACT
    } else {
        REMOTE_TASK_FINISH_CONTRACT
    }
}

pub fn task_finish_scope_contract_json(use_local_scope: bool) -> JsonValue {
    let contract = task_finish_scope_contract(use_local_scope);
    json!({
        "version": TASK_FINISH_CONTRACT_VERSION,
        "scope": contract.scope,
        "readiness_policy": contract.readiness_policy,
        "plan_closeout_policy": contract.plan_closeout_policy,
        "remote_contact_policy": contract.remote_contact_policy,
        "recovery_policy": contract.recovery_policy,
    })
}

pub fn attach_task_finish_contract(output: &mut JsonValue, use_local_scope: bool) {
    let outcome = task_finish_closeout_outcome(output, use_local_scope);
    let recovery = (outcome == "partial").then(|| task_finish_recovery(output, use_local_scope));
    let Some(object) = output.as_object_mut() else {
        return;
    };
    object.insert(
        "task_land_contract".to_string(),
        task_finish_scope_contract_json(use_local_scope),
    );
    object.insert(
        "closeout_status".to_string(),
        JsonValue::String(outcome.to_string()),
    );
    if let Some(recovery) = recovery {
        object.insert("closeout_recovery".to_string(), recovery);
    } else {
        object.remove("closeout_recovery");
    }
}

pub fn task_finish_closeout_outcome(output: &JsonValue, use_local_scope: bool) -> &'static str {
    if output.get("apply_status").and_then(JsonValue::as_str) != Some("done") {
        return "preview";
    }
    for key in ["local_line_sync", "main_seed_sync"] {
        if output
            .get(key)
            .and_then(JsonValue::as_object)
            .and_then(|value| value.get("status"))
            .and_then(JsonValue::as_str)
            == Some("failed")
        {
            return "partial";
        }
    }
    for key in [
        "repo_root_restore",
        "bound_worktree_cleanup",
        "bound_line_closeout",
    ] {
        if output
            .get(key)
            .and_then(JsonValue::as_object)
            .and_then(|value| value.get("status"))
            .and_then(JsonValue::as_str)
            == Some("failed")
        {
            return "partial";
        }
    }
    let plan_closeout = output
        .get("plan_checklist_closeout")
        .and_then(JsonValue::as_object);
    if output
        .get("team_finish_log")
        .is_some_and(|log| log["status"] != "synced")
    {
        return "partial";
    }
    if plan_closeout
        .and_then(|value| value.get("reason"))
        .and_then(JsonValue::as_str)
        == Some("task_still_active")
    {
        return "change_landed_task_active";
    }
    let task_status = output
        .get("task_status")
        .and_then(JsonValue::as_str)
        .or_else(|| {
            output
                .get("task")
                .and_then(|task| task.get("status"))
                .and_then(JsonValue::as_str)
        });
    if task_status != Some("completed") {
        return "change_landed_task_active";
    }
    // A promoted local Task can bind an already checked origin. The team log
    // independently verifies that exact completed item and synchronizes it.
    if !use_local_scope
        && output["team_finish_log"]["status"] == "synced"
        && output["team_finish_log"]["bound_item_completed"] == true
        && plan_closeout.is_some_and(|c| {
            c.get("reason").and_then(JsonValue::as_str) == Some("origin_plan_item_not_taskable")
        })
    {
        return "complete";
    }
    match plan_closeout
        .and_then(|value| value.get("status"))
        .and_then(JsonValue::as_str)
    {
        Some("synced") => "complete",
        Some("already_synced")
            if !use_local_scope
                && plan_closeout
                    .and_then(|value| value.get("reason"))
                    .and_then(JsonValue::as_str)
                    == Some("history_promotion_plan_lineage_prepared") =>
        {
            "complete"
        }
        Some("skipped")
            if plan_closeout
                .and_then(|value| value.get("reason"))
                .and_then(JsonValue::as_str)
                == Some("no_plan_binding") =>
        {
            "complete_unbound"
        }
        Some("deferred")
            if plan_closeout
                .and_then(|value| value.get("reason"))
                .and_then(JsonValue::as_str)
                == Some("task_still_active") =>
        {
            "change_landed_task_active"
        }
        _ => "partial",
    }
}

fn task_finish_recovery(output: &JsonValue, use_local_scope: bool) -> JsonValue {
    let task_id = output
        .get("task_id")
        .and_then(JsonValue::as_str)
        .or_else(|| {
            output
                .get("task")
                .and_then(|task| task.get("task_id"))
                .and_then(JsonValue::as_str)
        })
        .unwrap_or("<task-id>");
    let scope_flag = if use_local_scope {
        " --local".to_string()
    } else {
        output
            .get("plan_checklist_closeout")
            .and_then(|value| value.get("remote"))
            .and_then(JsonValue::as_str)
            .map(|remote| format!(" --remote '{}'", remote.replace('\'', "'\"'\"'")))
            .unwrap_or_default()
    };
    json!({
        "code": "resume_task_land_closeout",
        "idempotent": true,
        "command": format!("ait task finish {task_id}{scope_flag}"),
        "detail": "The code finish is already authoritative. Repair the reported Plan, worktree, or feature-Branch condition, then rerun task finish; completed phases are inspected and reused instead of being applied twice.",
    })
}

pub fn task_finish_exit_code(output: &JsonValue) -> u8 {
    if output.get("closeout_status").and_then(JsonValue::as_str) == Some("partial") {
        2
    } else {
        0
    }
}

pub fn attach_task_audit_finish_contract(output: &mut JsonValue, use_local_scope: bool) {
    let contract = task_finish_scope_contract_json(use_local_scope);
    let task = output.get("task").filter(|value| value.is_object());
    let task_id = task
        .and_then(|value| value.get("task_id"))
        .and_then(JsonValue::as_str)
        .or_else(|| output.get("task_id").and_then(JsonValue::as_str))
        .unwrap_or("<task-id>");
    let task_status = task
        .and_then(|value| value.get("status"))
        .and_then(JsonValue::as_str)
        .unwrap_or("unknown");
    let open_changes = output
        .get("summary")
        .and_then(|value| value.get("open_changes"))
        .and_then(JsonValue::as_u64)
        .unwrap_or(0);
    let plan_id = task
        .and_then(|value| value.get("plan_id"))
        .and_then(JsonValue::as_str);
    let plan_item_ref = task
        .and_then(|value| value.get("plan_item_ref"))
        .and_then(JsonValue::as_str);
    let plan_evidence = output
        .get("bound_plan_closeout")
        .filter(|value| value.is_object())
        .cloned();
    let local_closeout_evidence = output
        .get("local_closeout_evidence")
        .filter(|value| value.is_object())
        .cloned();
    let (status, recovery) = if task_status == "completed"
        && use_local_scope
        && local_closeout_evidence
            .as_ref()
            .and_then(|value| value.get("status"))
            .and_then(JsonValue::as_str)
            == Some("done")
    {
        ("complete", JsonValue::Null)
    } else if task_status == "completed" && use_local_scope {
        (
            "inspect_or_resume_local_closeout",
            json!({
                "code": "resume_task_land_closeout",
                "idempotent": true,
                "command": format!("ait task finish {task_id} --local"),
                "detail": "The Task is completed locally. Rerun task finish to inspect and resume any exact Plan or bound-worktree closeout that did not converge.",
            }),
        )
    } else if task_status == "completed" && plan_id.is_none() {
        ("complete_unbound", JsonValue::Null)
    } else if task_status == "completed"
        && plan_evidence
            .as_ref()
            .and_then(|value| value.get("status"))
            .and_then(JsonValue::as_str)
            == Some("done")
    {
        ("complete", JsonValue::Null)
    } else if task_status == "completed"
        && plan_evidence
            .as_ref()
            .and_then(|value| value.get("status"))
            .and_then(JsonValue::as_str)
            == Some("pending")
        && plan_evidence
            .as_ref()
            .and_then(|value| value.get("artifact_path"))
            .and_then(JsonValue::as_str)
            .is_some()
    {
        let remote_name = plan_evidence
            .as_ref()
            .and_then(|value| value.get("remote"))
            .and_then(JsonValue::as_str)
            .unwrap_or("<remote>");
        (
            "partial",
            json!({
                "code": "resume_task_land_closeout",
                "idempotent": true,
                "command": format!("ait task finish {task_id} --remote {remote_name}"),
                "detail": "The exact bound item is still open in the current remote Plan head. Rerun remote Task finish to automatically close and sync it without reapplying completed code.",
            }),
        )
    } else if task_status == "completed" {
        let plan_id = plan_id.unwrap_or("<plan-id>");
        let remote_name = plan_evidence
            .as_ref()
            .and_then(|value| value.get("remote"))
            .and_then(JsonValue::as_str)
            .unwrap_or("<remote>");
        (
            "plan_closeout_unverified",
            json!({
                "code": "inspect_bound_plan",
                "idempotent": true,
                "command": format!("ait plan show {plan_id} --remote {remote_name}"),
                "detail": if plan_item_ref.is_some() {
                    "The remote Task is complete, but current evidence does not prove whether the exact bound Plan item is done. Inspect the Plan, then resume remote Task finish to converge automatic closeout."
                } else {
                    "The remote Task is complete, but its Plan binding has no exact item reference. Inspect the Plan binding before attempting closeout."
                },
            }),
        )
    } else if open_changes > 0 {
        ("pending_open_changes", JsonValue::Null)
    } else {
        ("pending_task_land", JsonValue::Null)
    };
    let Some(object) = output.as_object_mut() else {
        return;
    };
    object.insert("task_land_contract".to_string(), contract.clone());
    object.insert(
        "task_land_closeout".to_string(),
        json!({
            "status": status,
            "scope": contract["scope"].clone(),
            "plan_closeout_policy": contract["plan_closeout_policy"].clone(),
            "evidence": if use_local_scope {
                local_closeout_evidence.unwrap_or(JsonValue::Null)
            } else {
                plan_evidence.unwrap_or(JsonValue::Null)
            },
            "recovery": recovery,
        }),
    );
}

// Released Rust entry points retain the same operation.
pub use attach_task_finish_contract as attach_task_land_contract;
pub use task_finish_closeout_outcome as task_land_closeout_outcome;
pub use task_finish_exit_code as task_land_exit_code;
pub use task_finish_scope_contract as task_land_scope_contract;
pub use task_finish_scope_contract_json as task_land_scope_contract_json;

// Released Rust policy names; contract bytes remain versioned.
pub use TaskFinishScopeContract as TaskLandScopeContract;
pub use LOCAL_TASK_FINISH_CONTRACT as LOCAL_TASK_LAND_CONTRACT;
pub use REMOTE_TASK_FINISH_CONTRACT as REMOTE_TASK_LAND_CONTRACT;
pub use TASK_FINISH_CONTRACT_VERSION as TASK_LAND_CONTRACT_VERSION;

pub use attach_task_audit_finish_contract as attach_task_audit_land_contract;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scope_matrix_keeps_local_and_remote_plan_policies_distinct() {
        assert_eq!(
            task_finish_scope_contract(true).plan_closeout_policy,
            LOCAL_PLAN_CLOSEOUT_POLICY
        );
        assert_eq!(
            task_finish_scope_contract(false).plan_closeout_policy,
            REMOTE_PLAN_CLOSEOUT_POLICY
        );
        assert_eq!(
            task_finish_scope_contract(true).remote_contact_policy,
            "explicit_only"
        );
    }

    #[test]
    fn completed_local_audit_is_terminal_only_with_converged_closeout_evidence() {
        let mut complete = json!({
            "task": {
                "task_id": "LCT-8",
                "status": "completed",
                "plan_id": "PR-8",
                "plan_item_ref": "release/fix"
            },
            "summary": {"open_changes": 0},
            "local_closeout_evidence": {"status": "done", "scope": "local"},
        });
        attach_task_audit_finish_contract(&mut complete, true);
        assert_eq!(complete["task_land_closeout"]["status"], "complete");
        assert!(complete["task_land_closeout"]["recovery"].is_null());
        assert_eq!(complete["task_land_closeout"]["evidence"]["status"], "done");

        let mut incomplete = json!({
            "task": {
                "task_id": "LCT-8",
                "status": "completed",
                "plan_id": "PR-8",
                "plan_item_ref": "release/fix"
            },
            "summary": {"open_changes": 0},
            "local_closeout_evidence": {"status": "incomplete", "scope": "local"},
        });
        attach_task_audit_finish_contract(&mut incomplete, true);
        assert_eq!(
            incomplete["task_land_closeout"]["status"],
            "inspect_or_resume_local_closeout"
        );
        assert_eq!(
            incomplete["task_land_closeout"]["recovery"]["command"],
            "ait task finish LCT-8 --local"
        );
    }

    #[test]
    fn local_bound_closeout_failure_is_partial_and_uses_exit_two() {
        let mut payload = json!({
            "apply_status": "done",
            "task_status": "completed",
            "plan_checklist_closeout": {"status": "failed", "error": "fixture"},
        });
        attach_task_finish_contract(&mut payload, true);
        assert_eq!(payload["closeout_status"], "partial");
        assert_eq!(task_finish_exit_code(&payload), 2);
    }

    #[test]
    fn remote_plan_failure_is_partial_and_retry_preserves_explicit_remote() {
        let mut payload = json!({
            "apply_status": "done",
            "task": {"task_id": "RCT-1", "status": "completed"},
            "plan_checklist_closeout": {"status": "failed", "remote": "review-server"}
        });
        attach_task_finish_contract(&mut payload, false);
        assert_eq!(payload["closeout_status"], "partial");
        assert_eq!(task_finish_exit_code(&payload), 2);
        assert_eq!(
            payload["closeout_recovery"]["command"],
            "ait task finish RCT-1 --remote 'review-server'"
        );
        payload["plan_checklist_closeout"]["status"] = json!("synced");
        attach_task_finish_contract(&mut payload, false);
        assert_eq!(payload["closeout_status"], "complete");
        assert_eq!(task_finish_exit_code(&payload), 0);
        assert!(payload.get("closeout_recovery").is_none());
    }

    #[test]
    fn non_final_local_change_does_not_close_the_task_or_fail_the_command() {
        let mut payload = json!({
            "apply_status": "done",
            "task_status": "active",
            "plan_checklist_closeout": {
                "status": "deferred",
                "reason": "task_still_active"
            },
        });
        attach_task_finish_contract(&mut payload, true);
        assert_eq!(payload["closeout_status"], "change_landed_task_active");
        assert_eq!(task_finish_exit_code(&payload), 0);
        assert!(payload.get("closeout_recovery").is_none());
    }

    #[test]
    fn remote_post_land_cleanup_failure_is_partial_and_recoverable() {
        let mut payload = json!({
            "apply_status": "done",
            "task_id": "RCT-4",
            "change_id": "RCT-4/C-02",
            "task_status": "completed",
            "bound_worktree_cleanup": {
                "status": "failed",
                "error": "fixture"
            },
            "plan_checklist_closeout": {
                "status": "synced"
            },
        });
        attach_task_finish_contract(&mut payload, false);
        assert_eq!(payload["closeout_status"], "partial");
        assert_eq!(task_finish_exit_code(&payload), 2);
        assert_eq!(
            payload["closeout_recovery"]["command"],
            "ait task finish RCT-4"
        );
        assert_eq!(payload["closeout_recovery"]["idempotent"], true);
    }

    #[test]
    fn feature_line_closeout_failure_is_partial_and_recoverable() {
        let mut payload = json!({
            "apply_status": "done",
            "change_id": "RCT-5/C-01",
            "task_status": "completed",
            "bound_line_closeout": {
                "status": "failed",
                "reason": "feature_line_closeout_failed",
                "error": "head drift"
            },
            "plan_checklist_closeout": {
                "status": "deferred",
                "reason": "fixture_plan_pending"
            },
        });
        attach_task_finish_contract(&mut payload, false);
        assert_eq!(payload["closeout_status"], "partial");
        assert_eq!(task_finish_exit_code(&payload), 2);
        assert!(payload["closeout_recovery"]["detail"]
            .as_str()
            .unwrap()
            .contains("feature-Branch"));
    }

    #[test]
    fn task_audit_requires_evidence_before_recommending_remote_plan_sync() {
        let mut payload = json!({
            "task": {
                "task_id": "RCT-8",
                "status": "completed",
                "plan_id": "PR-8",
                "plan_item_ref": "release/fix"
            },
            "summary": {"open_changes": 0},
        });
        attach_task_audit_finish_contract(&mut payload, false);
        assert_eq!(
            payload["task_land_closeout"]["status"],
            "plan_closeout_unverified"
        );
        assert_eq!(
            payload["task_land_closeout"]["plan_closeout_policy"],
            REMOTE_PLAN_CLOSEOUT_POLICY
        );
        assert_eq!(
            payload["task_land_closeout"]["recovery"]["code"],
            "inspect_bound_plan"
        );
    }

    #[test]
    fn task_audit_done_plan_evidence_closes_without_recovery() {
        let mut payload = json!({
            "task": {
                "task_id": "RCT-8",
                "status": "completed",
                "plan_id": "PR-8",
                "plan_item_ref": "release/fix"
            },
            "summary": {"open_changes": 0},
            "bound_plan_closeout": {
                "status": "done",
                "remote": "origin",
                "plan_id": "PR-8",
                "plan_item_ref": "release/fix"
            }
        });
        attach_task_audit_finish_contract(&mut payload, false);
        assert_eq!(payload["task_land_closeout"]["status"], "complete");
        assert!(payload["task_land_closeout"]["recovery"].is_null());
    }

    #[test]
    fn task_audit_open_plan_evidence_emits_exact_sync_command() {
        let mut payload = json!({
            "task": {
                "task_id": "RCT-8",
                "status": "completed",
                "plan_id": "PR-8",
                "plan_item_ref": "release/fix"
            },
            "summary": {"open_changes": 0},
            "bound_plan_closeout": {
                "status": "pending",
                "remote": "origin",
                "artifact_path": "docs/sprints/release.md"
            }
        });
        attach_task_audit_finish_contract(&mut payload, false);
        assert_eq!(payload["task_land_closeout"]["status"], "partial");
        assert_eq!(
            payload["task_land_closeout"]["recovery"]["command"],
            "ait task finish RCT-8 --remote origin"
        );
    }
}

#[cfg(test)]
mod team_log_tests {
    use super::*;
    #[test]
    fn failed_team_document_sync_is_recoverable_without_reopening_task() {
        let mut output = json!({"apply_status":"done","task_status":"completed","task_id":"RT-1","plan_checklist_closeout":{"status":"synced","remote":"origin"},"team_finish_log":{"status":"pending","error":"offline"}});
        attach_task_finish_contract(&mut output, false);
        assert_eq!(output["task_status"], "completed");
        assert_eq!(output["closeout_status"], "partial");
        assert_eq!(task_finish_exit_code(&output), 2);
        assert!(output["closeout_recovery"]["command"]
            .as_str()
            .unwrap()
            .contains("RT-1"));
        output["team_finish_log"]["status"] = json!("synced");
        attach_task_finish_contract(&mut output, false);
        assert_eq!(output["closeout_status"], "complete");
    }
}
