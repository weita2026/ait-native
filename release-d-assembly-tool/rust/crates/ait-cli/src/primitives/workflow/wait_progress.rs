use super::*;

pub(super) struct CiWaitProgress {
    started: Instant,
    last_emit: Option<Instant>,
    signature: Option<String>,
    limit_seconds: f64,
}

impl CiWaitProgress {
    pub(super) fn new(started: Instant, limit_seconds: f64) -> Self {
        Self {
            started,
            last_emit: None,
            signature: None,
            limit_seconds,
        }
    }

    pub(super) fn observe(&mut self, state: &JsonValue, exhausted: bool) {
        let mut details = observation(state);
        details["client_wait_exhausted"] = json!(exhausted);
        let signature = details.to_string();
        if self.signature.as_ref() == Some(&signature)
            && self
                .last_emit
                .is_some_and(|last| last.elapsed() < Duration::from_secs(15))
        {
            return;
        }
        self.signature = Some(signature);
        self.last_emit = Some(Instant::now());
        let elapsed = self.started.elapsed().as_secs();
        details["client_elapsed_seconds"] = json!(elapsed);
        details["client_wait_limit_seconds"] = json!(self.limit_seconds);
        let phase = details["observed_phase"].as_str().unwrap_or("client_wait");
        let mut message = if exhausted {
            format!("Client CI wait limit reached after {elapsed}s; observed phase: {phase}.")
        } else if details["next_action_code"] != "waiting_for_ci" {
            if details["next_action_code"] == "ci_failed" {
                format!(
                    "CI wait ended with a failure after {elapsed}s; observed Job phase: {phase}."
                )
            } else {
                format!("CI wait ended after {elapsed}s; observed phase: {phase}. Inspect the final workflow result.")
            }
        } else {
            format!(
                "Client waiting for CI: {phase}; elapsed {elapsed}s, wait limit {}s.",
                self.limit_seconds
            )
        };
        if let Some(index) = details["worker_job_index"].as_u64() {
            message.push_str(&format!(" Selected Job {index}."));
        }
        if let Some(attempts) = details["attempt_count"].as_u64() {
            message.push_str(&format!(" Reported attempt count: {attempts}."));
        }
        if let Some(command) = crate::ci_guidance::inspection_command(state, None) {
            message.push_str(&format!(" Inspect read-only with `{command}`."));
            details["inspection_command"] = json!(command);
        }
        // Presentation failures must not change the authoritative ready outcome.
        let _ = crate::cli_result::diagnostic("info", "ci_wait", &message, Some(details));
    }
}

fn observation(state: &JsonValue) -> JsonValue {
    let code = state
        .pointer("/next_action/code")
        .and_then(JsonValue::as_str)
        .unwrap_or("");
    let waiting = code == "waiting_for_ci";
    let mut result = json!({"observed_phase":if waiting {"client_wait"} else {"state_changed"},"next_action_code":code});
    if let Some(task) = crate::ci_guidance::task_id(state) {
        result["task_id"] = json!(task);
    }
    if let Some(patchset) = crate::ci_guidance::patchset_id(state) {
        result["patchset_id"] = json!(patchset);
    }
    if let Some(index) = crate::ci_guidance::known_job_index(state) {
        result["worker_job_index"] = json!(index);
    }
    if let Some(identity) = crate::ci_guidance::package_identity(state) {
        result["worker_job_index"] = json!(identity.worker_job_index);
        if let Ok(execution) = ait_core::json_support::JsonCodec::from_value_deserializable::<
            ait_core::workflow_package::PackageExecution,
        >(state["package_execution"].clone())
        {
            if execution.expected_identity == identity {
                let phase = state["package_execution"]["ci_state"]
                    .as_str()
                    .unwrap_or("");
                if matches!(phase, "queued" | "running") || !waiting {
                    result["observed_phase"] = json!(phase);
                }
            }
        }
        return result;
    }
    let Some(patchset) = crate::ci_guidance::patchset_id(state) else {
        return result;
    };
    let ci = &state["patchset_ci_status"];
    if ci["patchset_id"].as_str().is_some_and(|id| id != patchset) {
        return result;
    }
    let job = &ci["latest_job"];
    if job["patchset_id"].as_str().is_some_and(|id| id != patchset) {
        return result;
    }
    for (parent, child) in [
        (&ci["repository_index"], &job["repository_index"]),
        (&ci["patchset_index"], &job["patchset_index"]),
        (&ci["ci_run_seq"], &job["patchset_ci"]["ci_run_seq"]),
        (
            &job["worker_job_index"],
            &job["patchset_ci"]["ci_worker_job_index"],
        ),
    ] {
        if parent.is_number() && child.is_number() && parent != child {
            return result;
        }
    }
    let phase = job["state"]
        .as_str()
        .or_else(|| job["diagnostic_status"].as_str())
        .unwrap_or("");
    // A previous completed Job can remain visible while a new request is pending.
    // Its delivery outcome is not the result of the requested CI run.
    if waiting && !matches!(phase, "queued" | "running" | "claimed") {
        return result;
    }
    if let Some(index) = job["worker_job_index"]
        .as_u64()
        .and_then(|index| u32::try_from(index).ok())
    {
        result["worker_job_index"] = json!(index);
        result["observed_phase"] = json!(if phase == "succeeded" {
            "job_delivery_succeeded"
        } else {
            phase
        });
        for key in [
            "attempt_count",
            "max_attempts",
            "error_kind",
            "outcome_kind",
            "started_at_s",
            "completed_at_s",
        ] {
            if let Some(value) = job[key].as_u64() {
                result[key] = json!(value);
            }
        }
        if !waiting && phase == "failed" {
            if let Some(diagnostic) = job["diagnostic_status"].as_str() {
                if matches!(
                    diagnostic,
                    "execution_timeout" | "timed_out" | "lease_expired"
                ) {
                    result["observed_phase"] = json!(diagnostic);
                }
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queued_zero_is_reported_without_inventing_execution_or_timeout() {
        let state = json!({"task":{"task_id":"RT-1"},"patchset":{"patchset_id":"RT-1/P-01"},
            "next_action":{"code":"waiting_for_ci"},"patchset_ci_status":{"latest_job":{
                "worker_job_index":0,"state":"queued","attempt_count":0}}});
        let observed = observation(&state);
        assert_eq!(observed["observed_phase"], "queued");
        assert_eq!(observed["worker_job_index"], 0);
        assert_eq!(observed["attempt_count"], 0);
        assert!(observed.get("execution_timeout_seconds").is_none());
        assert!(observed.get("started_at_s").is_none());
    }

    #[test]
    fn historical_completed_jobs_do_not_describe_a_new_pending_request() {
        for status in ["succeeded", "failed"] {
            let state = json!({"patchset":{"patchset_id":"RT-1/P-01"},"next_action":{"code":"waiting_for_ci"},
                "patchset_ci_status":{"latest_job":{"worker_job_index":8,"state":status,"attempt_count":1}}});
            let observed = observation(&state);
            assert_eq!(observed["observed_phase"], "client_wait");
            assert!(observed.get("worker_job_index").is_none());
        }
    }

    #[test]
    fn foreign_patchset_job_is_not_attributed_and_explicit_terminal_timeout_is() {
        let mut state = json!({"patchset":{"patchset_id":"RT-1/P-01"},"next_action":{"code":"ci_failed"},
            "patchset_ci_status":{"latest_job":{"worker_job_index":0,"patchset_id":"RT-2/P-01",
                "state":"failed","diagnostic_status":"execution_timeout","attempt_count":1}}});
        assert!(observation(&state).get("worker_job_index").is_none());
        state["patchset_ci_status"]["latest_job"]["patchset_id"] = json!("RT-1/P-01");
        assert_eq!(observation(&state)["observed_phase"], "execution_timeout");
    }

    #[test]
    fn current_status_must_not_attribute_a_different_repository_run_or_job() {
        let state = json!({"patchset":{"patchset_id":"RT-1/P-01"},
            "next_action":{"code":"waiting_for_ci"},"patchset_ci_status":{
                "repository_index":7,"patchset_index":3,"ci_run_seq":2,
                "latest_job":{"worker_job_index":0,"repository_index":7,"patchset_index":3,
                    "state":"running","attempt_count":1,
                    "patchset_ci":{"ci_run_seq":2,"ci_worker_job_index":0}}}});
        assert_eq!(observation(&state)["observed_phase"], "running");
        for path in [
            "/patchset_ci_status/latest_job/repository_index",
            "/patchset_ci_status/latest_job/patchset_index",
            "/patchset_ci_status/latest_job/patchset_ci/ci_run_seq",
            "/patchset_ci_status/latest_job/patchset_ci/ci_worker_job_index",
        ] {
            let mut foreign = state.clone();
            *foreign.pointer_mut(path).unwrap() = json!(99);
            let observed = observation(&foreign);
            assert_eq!(observed["observed_phase"], "client_wait");
            assert!(observed.get("worker_job_index").is_none());
        }
    }
}
