//! Task-aware local Plan dispatch without changing the Plan-only store reader.
use super::*;
use ait_core::plan_command::build_plan_inspect_command_payload_json;
use ait_core::plan_command_execution::execute_plan_show_command_request_json;
use ait_core::task_workflow_store::list_tasks_with_task_workflow_task_store;

pub(super) fn lock_admission(
    repo: &RepoRuntime,
    plan_id: &str,
    item_ref: &str,
) -> Result<RepoFileLock, String> {
    // Keep the active-owner read and Task/worktree creation in one scope, also
    // when an in-process caller borrows the outer workspace command lock.
    use sha2::{Digest, Sha256};
    let mut key = Sha256::new();
    key.update((plan_id.len() as u64).to_le_bytes());
    key.update(plan_id.as_bytes());
    key.update(item_ref.as_bytes());
    let parent = repo
        .authoritative_repo_root()
        .join(".ait/local-plan-task-admission");
    fs::create_dir_all(&parent).map_err(|error| error.to_string())?;
    let path = parent.join(format!("{:x}.lock", key.finalize()));
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&path)
        .map_err(|error| error.to_string())?;
    fs2::FileExt::try_lock_exclusive(&file).map_err(|error| format!(
        "Local Task admission for Plan `{plan_id}` item `{item_ref}` is busy; retry after the current start completes: {error}"
    ))?;
    Ok(RepoFileLock { file })
}

pub(crate) fn inspect(repo: &RepoRuntime, request: &JsonValue) -> Result<JsonValue, String> {
    if request["scope"].as_str() != Some("local") {
        return Err("Local Plan ownership inspection requires local scope.".into());
    }
    let shown = execute_plan_show_command_request_json(&request.to_string())?;
    let (plan, revision) = if request
        .get("revision")
        .is_some_and(|value| !value.is_null())
    {
        (
            shown
                .get("plan")
                .cloned()
                .ok_or("Plan show omitted its Plan")?,
            shown
                .get("revision")
                .cloned()
                .ok_or("Plan show omitted its revision")?,
        )
    } else {
        (shown, JsonValue::Null)
    };
    let repo_name = repo.repo_name();
    let mut active = Vec::new();
    for task in list_tasks_with_task_workflow_task_store(&repo.task_store()?)
        .map_err(|error| error.to_string())?
    {
        if required_string_field(&task, "repo_name")? != repo_name {
            continue;
        }
        match required_string_field(&task, "status")?.as_str() {
            "active" => active.push(task),
            "completed" | "abandoned" => {}
            status => {
                return Err(format!(
                    "Unknown local Task status `{status}` during Plan inspection"
                ))
            }
        }
    }
    build_plan_inspect_command_payload_json(
        &json!({
            "scope": "local", "repo_name": repo_name, "remote": JsonValue::Null,
            "plan": plan, "revision": revision, "tasks": active,
            "local_shadow": JsonValue::Null,
        })
        .to_string(),
    )
}
