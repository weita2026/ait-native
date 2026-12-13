//! Resolve only the Job already selected by this ready operation.
use super::*;
use ait_core::server_operational::{RepositoryIndex, WorkerJobIndex, WorkerJobKey};
use ait_core::workflow_expected_identity::WorkflowExpectedIdentity;
use ait_core::workflow_package::{package_response_data, PackageExecution};

struct Selected {
    key: WorkerJobKey,
    task: String,
    identity: JsonValue,
    patchset_index: Option<u32>,
    ci_run_seq: Option<u64>,
}

fn index(value: &JsonValue) -> Option<u32> {
    value.as_u64().and_then(|index| u32::try_from(index).ok())
}

fn selected(state: &JsonValue, repository: u32) -> Result<Selected, String> {
    let task = crate::ci_guidance::task_id(state).ok_or("Ready has no attributable Task")?;
    if let Some(identity) = crate::ci_guidance::package_identity(state) {
        if identity.repository_index != repository {
            return Err("Package belongs to another Repository".into());
        }
        return Ok(Selected {
            key: WorkerJobKey::new(
                RepositoryIndex::new(repository),
                WorkerJobIndex::new(identity.worker_job_index),
            ),
            task,
            identity: json!(identity),
            patchset_index: None,
            ci_run_seq: None,
        });
    }
    let patchset = &state["patchset"];
    let identity = WorkflowExpectedIdentity::from_value(&json!({
        "repository_index":repository,"patchset_id":patchset["patchset_id"],
        "base_snapshot_id":patchset["base_snapshot_id"],"revision_snapshot_id":patchset["revision_snapshot_id"]
    }))?;
    identity.validate_patchset(repository, patchset)?;
    ait_core::workflow_expected_identity::validate_patchset_reference_owner(
        &identity.patchset_id,
        &task,
        patchset["change_ref"].as_str(),
    )?;
    let ci = &state["patchset_ci_status"];
    identity.validate_patchset_reference(ci)?;
    if ci["repository_index"].as_u64() != Some(u64::from(repository))
        || ci["task_id"].as_str() != Some(&task)
    {
        return Err("CI status belongs to another Repository or Task".into());
    }
    let patchset_index = index(&ci["patchset_index"]).ok_or("CI has no exact Patchset index")?;
    if patchset["patchset_index"]
        .as_u64()
        .is_some_and(|value| value != u64::from(patchset_index))
    {
        return Err("CI selected another Patchset index".into());
    }
    let ci_run_seq = ci["ci_run_seq"]
        .as_u64()
        .filter(|seq| *seq > 0)
        .ok_or("CI has no exact run sequence")?;
    let job = &ci["latest_job"];
    let worker_job_index = index(&job["worker_job_index"]).ok_or("CI has no selected Job")?;
    let selected = Selected {
        key: WorkerJobKey::new(
            RepositoryIndex::new(repository),
            WorkerJobIndex::new(worker_job_index),
        ),
        task,
        identity: json!(identity),
        patchset_index: Some(patchset_index),
        ci_run_seq: Some(ci_run_seq),
    };
    verify_job(&selected, &json!({"job":job}))?;
    Ok(selected)
}

fn verify_job(selected: &Selected, response: &JsonValue) -> Result<JsonValue, String> {
    let data = package_response_data(response)?;
    let job = &data["job"];
    if job["repository_index"].as_u64() != Some(u64::from(selected.key.repository_index.get()))
        || job["worker_job_index"].as_u64() != Some(u64::from(selected.key.worker_job_index.get()))
        || job["tombstoned"].as_bool() != Some(false)
        || job["job_kind"].as_u64() != Some(7)
        || job["job_type"].as_str() != Some("patchset.ci")
    {
        return Err(
            "Original Job readback is missing, removed or belongs to another Repository/Job".into(),
        );
    }
    if let Some(patchset) = selected.patchset_index {
        if job["patchset_index"].as_u64() != Some(u64::from(patchset))
            || job["patchset_ci"]["ci_run_seq"].as_u64() != selected.ci_run_seq
            || job["patchset_ci"]["ci_worker_job_index"] != job["worker_job_index"]
        {
            return Err("Original Job does not own this selected Patchset CI run".into());
        }
    } else {
        let identity =
            ait_core::workflow_expected_identity::PackageWorkflowExpectedIdentity::from_value(
                &selected.identity,
            )?;
        PackageExecution::from_job_response(response, &identity)?
            .ok_or("Original package association is unavailable")?;
    }
    Ok(job.clone())
}

fn context(
    repo: &RepoRuntime,
    remote_name: Option<&str>,
) -> Result<(String, u32, PlanHttpClientManager), String> {
    let remote = repo.remote_row(remote_name)?;
    let repository = repo
        .repository_index()
        .ok_or("Repository has no Server index")?;
    let client = PlanHttpClientManager::new(PlanHttpClientConfig {
        base_url: remote.url.clone(),
        repository_index: Some(repository),
        headers: repo.auth_headers(),
        ..PlanHttpClientConfig::default()
    })
    .map_err(|error| error.to_string())?;
    Ok((remote.url, repository.get(), client))
}

pub(super) fn hint(
    repo: &RepoRuntime,
    state: &JsonValue,
    remote: Option<&str>,
) -> Result<JsonValue, String> {
    let (server, repository, mut client) = context(repo, remote)?;
    let selected = selected(state, repository)?;
    let response = client
        .get_worker_job(selected.key)
        .map_err(|error| error.to_string())?;
    let job = verify_job(&selected, &response)?;
    let package_queued = selected.patchset_index.is_some() || {
        let identity =
            ait_core::workflow_expected_identity::PackageWorkflowExpectedIdentity::from_value(
                &selected.identity,
            )?;
        let execution = PackageExecution::from_job_response(&response, &identity)?
            .ok_or("Original package association is unavailable")?;
        execution.ci_state == ait_core::workflow_package::PackageCiState::Queued
            && execution.availability == ait_core::workflow_package::PackageAvailability::Available
            && execution.recoverable
    };
    let eligible = job_state(&job) == "queued"
        && job["state_kind"].as_u64() == Some(1)
        && job["attempt_count"].as_u64() == Some(0)
        && job["max_attempts"]
            .as_u64()
            .is_some_and(|maximum| maximum > 0)
        && job["retry_pending"].as_bool() == Some(false)
        && package_queued;
    let worker_job_index = selected.key.worker_job_index.get();
    Ok(
        json!({"code":if eligible {RUNNER_HINT_CODE} else {"original_ci_job_observed"},"server_url":server,"repository_index":repository,
            "worker_job_index":worker_job_index,"task_id":selected.task,"expected_identity":selected.identity,
            "eligible":eligible,"observed_job":job,"patchset_index":selected.patchset_index,"ci_run_seq":selected.ci_run_seq,
            "detail":"Normal remote CI is claimed by a resident Worker; the submit/query client does not need Runner. An explicit local fallback may attempt only this verified, never-attempted queued Job. Running, retried, terminal or unknown Jobs are observed without another execution.",
            "command":if eligible {json!(format!("ait-runner run-job --server {server} --repository-index {repository} --worker-job-index {worker_job_index} --attempt-root <fresh-empty-dir>"))} else {JsonValue::Null}
        }),
    )
}

pub(crate) fn observe_after_attempt(
    repo: &RepoRuntime,
    state: &JsonValue,
    remote: Option<&str>,
    outcome: &mut JsonValue,
) {
    match hint(repo, state, remote) {
        Ok(observed) => {
            outcome["observed_job"] = observed["observed_job"].clone();
            outcome["wait_for_ci"] = json!(
                outcome["status"] != "spawn_failed"
                    && matches!(
                        job_state(&observed["observed_job"]).as_str(),
                        "queued" | "running" | "succeeded" | "failed"
                    )
            );
        }
        Err(error) => {
            outcome["observation_error"] = json!(error);
            outcome["wait_for_ci"] = json!(false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn formal() -> JsonValue {
        let job = json!({"repository_index":7,"worker_job_index":19,"job_kind":7,
            "job_type":"patchset.ci","tombstoned":false,"patchset_index":4,
            "state":"queued","state_kind":1,"attempt_count":0,"retry_pending":false,
            "patchset_ci":{"ci_worker_job_index":19,"ci_run_seq":3}});
        json!({"task":{"task_id":"RT-1"},"patchset":{"task_id":"RT-1","patchset_id":"RT-1/P-02",
            "patchset_index":4,"base_snapshot_id":"SNP-000000000001","revision_snapshot_id":"SNP-000000000002"},
            "patchset_ci_status":{"repository_index":7,"task_id":"RT-1","patchset_id":"RT-1/P-02",
                "patchset_index":4,"ci_run_seq":3,"latest_job":job}})
    }

    #[test]
    fn formal_selection_rejects_foreign_repository_task_patchset_and_run() {
        let state = formal();
        let binding = selected(&state, 7).unwrap();
        assert_eq!(binding.key.worker_job_index.get(), 19);
        for (path, value) in [
            ("/patchset_ci_status/repository_index", json!(8)),
            ("/patchset_ci_status/task_id", json!("RT-2")),
            ("/patchset_ci_status/patchset_id", json!("RT-1/P-01")),
            ("/patchset_ci_status/latest_job/repository_index", json!(8)),
            ("/patchset_ci_status/latest_job/patchset_index", json!(5)),
            (
                "/patchset_ci_status/latest_job/patchset_ci/ci_run_seq",
                json!(2),
            ),
            (
                "/patchset_ci_status/latest_job/patchset_ci/ci_worker_job_index",
                json!(0),
            ),
            ("/patchset_ci_status/latest_job/tombstoned", json!(true)),
        ] {
            let mut changed = state.clone();
            *changed.pointer_mut(path).unwrap() = value;
            assert!(selected(&changed, 7).is_err(), "{path}");
        }
    }

    #[test]
    fn package_readback_requires_the_full_original_identity_and_job_pair() {
        let identity = json!({"repository_index":0,"worker_job_index":0,"package_hash":"ab".repeat(32),
            "base_snapshot_id":"SNP-000000000001","revision_snapshot_id":"SNP-000000000002"});
        let state =
            json!({"mode":"workflow_package","task_id":"LT-0001","expected_identity":identity});
        let binding = selected(&state, 0).unwrap();
        let response = json!({"job":{"repository_index":0,"worker_job_index":0,"job_kind":7,
            "job_type":"patchset.ci","tombstoned":false},"package_execution":{
            "expected_identity":identity,"ci_state":"queued","availability":"available","recoverable":true}});
        assert!(verify_job(&binding, &response).is_ok());
        for (path, value) in [
            ("/job/repository_index", json!(1)),
            ("/job/worker_job_index", json!(1)),
            (
                "/package_execution/expected_identity/package_hash",
                json!("cd".repeat(32)),
            ),
            (
                "/package_execution/expected_identity/revision_snapshot_id",
                json!("SNP-000000000003"),
            ),
        ] {
            let mut changed = response.clone();
            *changed.pointer_mut(path).unwrap() = value;
            assert!(verify_job(&binding, &changed).is_err(), "{path}");
        }
    }
}
