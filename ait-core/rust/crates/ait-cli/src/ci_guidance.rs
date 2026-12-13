use ait_core::json_support::{json, JsonValue};
use ait_core::workflow_expected_identity::{
    PackageWorkflowExpectedIdentity, WorkflowProcessExpectedIdentityInput,
};

fn text(value: &JsonValue, path: &str) -> Option<String> {
    value
        .pointer(path)?
        .as_str()
        .filter(|value| !value.trim().is_empty())
        .map(str::to_string)
}

pub(crate) fn argument(value: &str) -> String {
    if !value.is_empty()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_./:".contains(&byte))
    {
        value.to_string()
    } else {
        format!("'{}'", value.replace('\'', "'\\''"))
    }
}

fn public_patchset(value: &str) -> String {
    let parts = value.split('/').collect::<Vec<_>>();
    match parts.as_slice() {
        [task, change, patchset] if change.starts_with("C-") && patchset.starts_with("P-") => {
            format!("{task}/{patchset}")
        }
        _ => value.to_string(),
    }
}

pub(crate) fn package_identity(state: &JsonValue) -> Option<PackageWorkflowExpectedIdentity> {
    if state["mode"] != "workflow_package" && !state["package_execution"].is_object() {
        return None;
    }
    let value = state.get("expected_identity")?;
    match WorkflowProcessExpectedIdentityInput::from_value(value).ok()? {
        WorkflowProcessExpectedIdentityInput::Package(identity) => Some(identity),
        WorkflowProcessExpectedIdentityInput::PackageBound(identity) => {
            Some(identity.native_identity())
        }
        _ => None,
    }
}

pub(crate) fn task_id(state: &JsonValue) -> Option<String> {
    text(state, "/task/task_id").or_else(|| text(state, "/task_id"))
}

pub(crate) fn patchset_id(state: &JsonValue) -> Option<String> {
    text(state, "/patchset/patchset_id")
}

pub(crate) fn known_job_index(state: &JsonValue) -> Option<u32> {
    package_identity(state)
        .map(|identity| identity.worker_job_index)
        .or_else(|| {
            let job = &state["job"];
            if let (Some(expected), Some(actual)) = (
                state["repository_index"].as_u64(),
                job["repository_index"].as_u64(),
            ) {
                if expected != actual {
                    return None;
                }
            }
            if state["mode"] != "workflow_package" {
                if let (Some(task), Some(owner)) = (task_id(state), job["task_id"].as_str()) {
                    if task != owner {
                        return None;
                    }
                }
            }
            state
                .get("worker_job_index")
                .and_then(JsonValue::as_u64)
                .or_else(|| job["worker_job_index"].as_u64())
                .and_then(|index| u32::try_from(index).ok())
        })
}

pub(crate) fn inspection_command(state: &JsonValue, remote_name: Option<&str>) -> Option<String> {
    if state["mode"] == "workflow_package"
        && patchset_id(state).is_none()
        && known_job_index(state).is_none()
    {
        return Some(format!(
            "ait task show {} --local",
            argument(&task_id(state)?)
        ));
    }
    let remote = remote_name
        .map(str::to_string)
        .or_else(|| text(state, "/resolved_remote_name"))
        .or_else(|| text(state, "/remote_name"))?;
    let command = if let Some(patchset) = patchset_id(state) {
        format!(
            "ait patchset ci-status {}",
            argument(&public_patchset(&patchset))
        )
    } else if let Some(index) = known_job_index(state) {
        format!("ait repo jobs --worker-job-index {index}")
    } else {
        format!("ait task show {}", argument(&task_id(state)?))
    };
    Some(if remote.starts_with('-') {
        format!("{command} --remote={}", argument(&remote))
    } else {
        format!("{command} --remote {}", argument(&remote))
    })
}

pub(crate) fn missing_patchset_message(task: &str, remote_name: Option<&str>) -> String {
    let state = json!({"task_id":task});
    let inspection = inspection_command(&state, remote_name)
        .map(|command| format!(" Inspect read-only with `{command}`."))
        .unwrap_or_else(|| {
            " Inspect this Task read-only in its original remote scope.".to_string()
        });
    format!("Task {task} has no current Patchset.{inspection} Preserve any existing package or Job; this does not authorize another publication or CI run.")
}

/// A delivery failure is separate from absent or pending suite evidence.
pub(crate) fn terminal_worker_notice(ci: &JsonValue) -> Option<String> {
    let job = &ci["latest_job"];
    let repository = u32::try_from(ci["repository_index"].as_u64()?).ok()?;
    let patchset = u32::try_from(ci["patchset_index"].as_u64()?).ok()?;
    let index = u32::try_from(job["worker_job_index"].as_u64()?).ok()?;
    let run = ci["ci_run_seq"].as_u64().filter(|run| *run > 0)?;
    ait_core::workflow_expected_identity::validate_patchset_reference_owner(
        ci["patchset_id"].as_str()?,
        ci["task_id"].as_str()?,
        ci["change_ref"].as_str(),
    )
    .ok()?;
    if job["repository_index"].as_u64() != Some(u64::from(repository))
        || job["patchset_index"].as_u64() != Some(u64::from(patchset))
        || job["patchset_ci"]["ci_run_seq"].as_u64() != Some(run)
        || job["patchset_ci"]["ci_worker_job_index"].as_u64() != Some(u64::from(index))
        || job["job_kind"].as_u64() != Some(7)
        || job["job_type"] != "patchset.ci"
        || job["tombstoned"].as_bool() != Some(false)
        || job["state"] != "failed"
        || job["state_kind"].as_u64() != Some(4)
        || job["outcome_kind"].as_u64() != Some(5)
        || job["retry_pending"].as_bool() != Some(false)
    {
        return None;
    }
    let error = job["error_kind"].as_u64()?;
    let cause = match error {
        2 => "execution failure",
        3 => "lease expired",
        _ => "recorded Worker failure",
    };
    let mut message = format!("Worker Job {index} (Repository {repository}) failed: {cause} (error_kind={error}, outcome_kind=5).");
    if ci["suite_result_count"].as_u64() == Some(0) {
        message.push_str(" No suite results recorded.");
    }
    message.push_str(" Inspect this Job in its original remote scope.");
    Some(message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absent_patchset_does_not_invent_a_patchset_or_job() {
        let state = json!({"task_id":"RT-1","resolved_remote_name":"review server"});
        assert_eq!(
            inspection_command(&state, None).unwrap(),
            "ait task show RT-1 --remote 'review server'"
        );
        assert!(inspection_command(&json!({}), None).is_none());
        assert!(inspection_command(&json!({"task_id":"RT-1"}), None).is_none());
    }

    #[test]
    fn known_package_job_zero_uses_its_own_read_only_query() {
        let state = json!({"mode":"workflow_package","task_id":"LT-1","expected_identity":{
            "repository_index":0,"worker_job_index":0,"package_hash":"a".repeat(64),
            "base_snapshot_id":"SNP-000000000001","revision_snapshot_id":"SNP-000000000002"}});
        assert_eq!(
            inspection_command(&state, Some("original")).unwrap(),
            "ait repo jobs --worker-job-index 0 --remote original"
        );
        let mut bound = state.clone();
        bound["expected_identity"]["target_line"] = json!("main");
        bound["expected_identity"]["target_line_id"] = json!("LNE-00000001");
        assert_eq!(
            inspection_command(&bound, Some("original")).unwrap(),
            "ait repo jobs --worker-job-index 0 --remote original"
        );
        bound["expected_identity"]
            .as_object_mut()
            .unwrap()
            .remove("target_line_id");
        assert_eq!(known_job_index(&bound), None);
        let mut malformed = state;
        malformed["expected_identity"]["package_hash"] = json!("unverified");
        assert_eq!(
            inspection_command(&malformed, Some("original")).unwrap(),
            "ait task show LT-1 --local"
        );
    }

    #[test]
    fn real_patchset_keeps_its_public_identity_and_original_scope() {
        let state = json!({"task_id":"RT-1","patchset":{"patchset_id":"RT-1/C-02/P-03"}});
        assert_eq!(
            inspection_command(&state, Some("review-server")).unwrap(),
            "ait patchset ci-status RT-1/P-03 --remote review-server"
        );
    }

    #[test]
    fn explicitly_reported_job_needs_neither_a_patchset_nor_a_package() {
        let state = json!({"task_id":"RT-1","worker_job_index":0});
        assert_eq!(
            inspection_command(&state, Some("original")).unwrap(),
            "ait repo jobs --worker-job-index 0 --remote original"
        );
        assert!(inspection_command(&state, None).is_none());
        assert_eq!(state["worker_job_index"], 0);
        let state = json!({"task_id":"RT-1","worker_job_index":null,"repository_index":7,
            "job":{"worker_job_index":0,"repository_index":7,"task_id":"RT-1"}});
        assert_eq!(known_job_index(&state), Some(0));
        let mut foreign = state;
        foreign["job"]["task_id"] = json!("RT-2");
        assert_eq!(known_job_index(&foreign), None);
    }
}
