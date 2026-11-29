use super::{execute, requests::*, CliCommandId as Command, CliCompletion};
use crate::{binding_services as services, primitives};
use ait_core::json_support::JsonValue;

fn scope(request: &TaskReferenceRequest) -> services::PlanScope {
    services::PlanScope {
        local: request.local,
        remote_name: request.remote_name.clone(),
    }
}
fn value(payload: JsonValue) -> Result<(JsonValue, u8), String> {
    Ok((payload, 0))
}
pub fn cli_workflow_guide(root: impl AsRef<std::path::Path>, topic: Option<&str>) -> CliCompletion {
    execute(root, Command::WorkflowGuide, |_| {
        value(services::workflow_guide(topic)?)
    })
}

fn reference(mut payload: JsonValue, requested: &str) -> JsonValue {
    if payload.is_object() {
        payload["requested_reference"] = requested.into();
    }
    payload
}
pub fn cli_task_start(
    root: impl AsRef<std::path::Path>,
    request: TaskStartRequest,
) -> CliCompletion {
    execute(root, Command::TaskStart, |repo| {
        let mut progress = services::emit_task_start_progress;
        value(services::start_task_with_target(
            repo,
            &services::TaskStartRequest {
                title: request.title,
                source: request.source,
                intent: request.intent,
                local: request.local,
                remote_name: request.remote_name,
                edit_root: request.edit_root,
            },
            request.target_branch.as_deref(),
            request.human_progress.then_some(&mut progress),
        )?)
    })
}
pub fn cli_task_quick(
    root: impl AsRef<std::path::Path>,
    request: TaskQuickRequest,
) -> CliCompletion {
    execute(root, Command::TaskQuick, |repo| {
        let mut progress = services::emit_task_start_progress;
        value(services::quick_task_with_target(
            repo,
            &services::TaskQuickRequest {
                title: request.title,
                intent: request.intent,
                local: request.local,
                remote_name: request.remote_name,
                edit_root: request.edit_root,
            },
            request.target_branch.as_deref(),
            request.human_progress.then_some(&mut progress),
        )?)
    })
}
pub fn cli_task_list(root: impl AsRef<std::path::Path>, request: TaskListRequest) -> CliCompletion {
    execute(root, Command::TaskList, |repo| {
        let remote = request.remote_name.as_deref();
        let local = repo.task_uses_local_scope(request.local, remote)?;
        let payload = primitives::task_list(repo, local, remote)?;
        value(crate::main_app::task_inventory_result_data(
            &payload,
            request.all,
            local,
            remote,
        )?)
    })
}
pub fn cli_task_show(
    root: impl AsRef<std::path::Path>,
    request: TaskReferenceRequest,
) -> CliCompletion {
    execute(root, Command::TaskShow, |repo| {
        value(primitives::task_show(
            repo,
            &request.task_id,
            request.local,
            request.remote_name.as_deref(),
        )?)
    })
}
pub fn cli_task_audit(
    root: impl AsRef<std::path::Path>,
    request: TaskReferenceRequest,
) -> CliCompletion {
    execute(root, Command::TaskAudit, |repo| {
        value(services::audit_task(
            repo,
            &request.task_id,
            &scope(&request),
        )?)
    })
}
pub fn cli_task_finish(
    root: impl AsRef<std::path::Path>,
    request: TaskFinishRequest,
) -> CliCompletion {
    execute(root, Command::TaskFinish, |repo| {
        let payload = services::finish_task(
            repo,
            &services::TaskFinishRequest {
                task_id: request.task_id.clone(),
                local: request.local,
                remote_name: request.remote_name,
                message: request.message,
                sync_plan_markdown: request.sync_plan_markdown,
            },
        )?;
        let exit_code = crate::post_finish_hooks::task_finish_exit_code(&payload);
        Ok((reference(payload, &request.task_id), exit_code))
    })
}
pub fn cli_task_abandon(
    root: impl AsRef<std::path::Path>,
    request: TaskReferenceRequest,
) -> CliCompletion {
    execute(root, Command::TaskAbandon, |repo| {
        let result =
            services::abandon_task_with_closeout(repo, &request.task_id, &scope(&request))?;
        Ok((
            reference(result.payload, &request.task_id),
            result.exit_code,
        ))
    })
}
pub fn cli_workflow_ready(
    root: impl AsRef<std::path::Path>,
    request: WorkflowReadyRequest,
) -> CliCompletion {
    execute(root, Command::WorkflowReady, |repo| {
        let result = services::prepare_workflow(
            repo,
            &services::WorkflowReadyRequest {
                task_id: request.task_id.clone(),
                apply: request.apply,
                remote_name: request.remote_name,
                expected_identity: request.expected_identity_path,
                snapshot_message: request.commit_message,
                summary: request.summary,
                tests: request.tests,
                lint: request.lint,
                security: request.security,
                license: request.license,
                author_mode: request.author_mode,
                model: request.model,
                run_ci_once: request.run_ci_once,
            },
        )?;
        Ok((
            reference(result.payload, &request.task_id),
            result.exit_code,
        ))
    })
}
pub fn cli_workflow_finish(
    root: impl AsRef<std::path::Path>,
    request: WorkflowFinishRequest,
) -> CliCompletion {
    execute(root, Command::WorkflowFinish, |repo| {
        let result = services::finish_workflow(
            repo,
            &services::WorkflowFinishRequest {
                task_id: request.task_id.clone(),
                apply: request.apply,
                remote_name: request.remote_name,
                expected_identity: request.expected_identity_path,
                reviewer: request.reviewer,
                review_message: request.review_message,
            },
        )?;
        Ok((
            reference(result.payload, &request.task_id),
            result.exit_code,
        ))
    })
}

pub(super) fn outcome(payload: &JsonValue, exit_code: u8) -> &'static str {
    let accepted = [
        "local_land",
        "local_finish",
        "landing_summary",
        "native_receipt",
    ]
    .iter()
    .any(|field| payload[*field]["status"].as_str() == Some("succeeded"));
    let later_failure = payload["closeout_status"].as_str() == Some("partial")
        || payload["bound_worktree_cleanup"]["status"].as_str() == Some("failed")
        || payload["repo_root_restore"]["status"].as_str() == Some("failed")
        || crate::post_finish_hooks::post_finish_hooks_failed(payload);
    if later_failure || (accepted && exit_code != 0) {
        "partial"
    } else if payload["apply_status"].as_str() == Some("stopped") || exit_code != 0 {
        "blocked"
    } else {
        "ok"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ait_core::json_support::json;
    #[test]
    fn partial_closeout_preserves_accepted_apply_and_native_exit() {
        let payload = json!({"local_finish":{"status":"succeeded"},"closeout_status":"partial",
            "bound_worktree_cleanup":{"status":"failed"}});
        assert_eq!(outcome(&payload, 2), "partial");
        assert_eq!(
            outcome(
                &json!({"apply_status":"partial","closeout_status":"partial",
            "completion":{"outcome":"incomplete"}}),
                1
            ),
            "partial"
        );
        assert_eq!(outcome(&json!({"apply_status":"stopped"}), 1), "blocked");
        assert_eq!(
            outcome(&json!({"task_status":"completed","apply_status":"done"}), 0),
            "ok"
        );
    }
}
