// Native rows carry current Patchset CI only on its selected Job.
#[test]
fn terminal_worker_failure_without_suite_results_explains_cause_and_blocks_finish() {
    let (url, log, state, handle) = spawn_closeout_recovery_remote();
    let temp = init_repo(&url);
    let expected = native_ci_history_status("failed", "pending", false);
    state.lock().unwrap().native_ci_status = Some(expected.clone());
    let status = raw_cli_json_output(
        temp.path(),
        &["patchset", "ci-status", "RT-1/P-01", "--remote", "origin"],
    );
    assert_eq!(status["outcome"], "ok", "{status}");
    assert_eq!(status["data"], expected);
    assert_eq!(status["data"]["tests_status"], "pending");
    assert_eq!(status["data"]["ci_completed_at_s"], JsonValue::Null);
    let text = ait_cli::cli_result::cli_format_result(&status).unwrap();
    for expected in [
        "Worker Job 11",
        "execution failure",
        "error_kind=2",
        "No suite results recorded",
    ] {
        assert!(text.contains(expected), "{expected}: {text}");
    }
    for path in [
        "/latest_job/repository_index",
        "/latest_job/patchset_ci/ci_worker_job_index",
    ] {
        let mut unrelated = expected.clone();
        *unrelated.pointer_mut(path).unwrap() = json!(8);
        state.lock().unwrap().native_ci_status = Some(unrelated);
        let output = raw_cli_json_output(
            temp.path(),
            &["patchset", "ci-status", "RT-1/P-01", "--remote", "origin"],
        );
        let text = ait_cli::cli_result::cli_format_result(&output).unwrap();
        assert!(!text.contains("Worker Job 11"), "{text}");
    }
    let mut historical = expected.clone();
    historical["latest_job"]
        .as_object_mut()
        .unwrap()
        .remove("patchset_ci");
    state.lock().unwrap().native_ci_status = Some(historical);
    let output = raw_cli_json_output(
        temp.path(),
        &["patchset", "ci-status", "RT-1/P-01", "--remote", "origin"],
    );
    assert!(!ait_cli::cli_result::cli_format_result(&output)
        .unwrap()
        .contains("Worker Job 11"));
    let mut retrying = native_ci_history_status("queued", "pending", false);
    retrying["latest_job"]["retry_pending"] = json!(true);
    retrying["latest_job"]["error_kind"] = json!(3);
    state.lock().unwrap().native_ci_status = Some(retrying);
    let output = raw_cli_json_output(
        temp.path(),
        &["patchset", "ci-status", "RT-1/P-01", "--remote", "origin"],
    );
    assert!(!ait_cli::cli_result::cli_format_result(&output)
        .unwrap()
        .contains("failed:"));
    let mut expired = expected.clone();
    expired["latest_job"]["error_kind"] = json!(3);
    state.lock().unwrap().native_ci_status = Some(expired);
    let output = raw_cli_json_output(
        temp.path(),
        &["patchset", "ci-status", "RT-1/P-01", "--remote", "origin"],
    );
    assert!(ait_cli::cli_result::cli_format_result(&output)
        .unwrap()
        .contains("lease expired"));
    state.lock().unwrap().native_ci_status = Some(expected);
    let pin = temp.path().join("expected-ci.json");
    fs::write(&pin, encode_json(&json!({"repository_index":7,"patchset_id":"RT-1/P-01",
        "base_snapshot_id":FIXTURE_BASE_SNAPSHOT_ID,"revision_snapshot_id":FIXTURE_BASE_SNAPSHOT_ID}))).unwrap();
    let output = command_output_with_env(
        temp.path(),
        &[
            "workflow",
            "finish",
            "RT-1",
            "--apply",
            "--remote",
            "origin",
            "--expected-identity",
            pin.to_str().unwrap(),
        ],
        &[],
    );
    assert!(!output.status.success());
    let state = state.lock().unwrap();
    assert!(!state.task_completed && !state.land_submitted);
    assert_eq!(state.land_submit_mutations, 0);
    drop(state);
    assert!(log
        .lock()
        .unwrap()
        .iter()
        .all(|request| request.method == "GET"));
    handle.join().unwrap();
}

fn native_ci_history_row(index: u64, state: &str, error_kind: u64) -> JsonValue {
    let state_kind = match state {
        "queued" => 1,
        "running" => 2,
        "succeeded" => 3,
        "failed" => 4,
        _ => unreachable!(),
    };
    json!({"repository_index":7,"worker_job_index":index,"job_kind":7,
        "job_type":"patchset.ci","state_kind":state_kind,"state":state,"diagnostic_status":state,
        "retry_pending":false,"outcome_kind":match state {"succeeded"=>1,"failed"=>5,_=>0},
        "error_kind":error_kind,"attempt_count":usize::from(state != "queued"),"max_attempts":1,
        "patchset_index":1,"snapshot_index":null,"available_at_s":100,
        "locked_at_s":if state == "queued" {0}else{101},"created_at_s":100,"updated_at_s":102,
        "tombstoned":false})
}

fn native_ci_history_status(state: &str, tests_status: &str, completed: bool) -> JsonValue {
    let has_suites = completed && tests_status != "none";
    let mut selected = native_ci_history_row(11, state, if state == "failed" { 2 } else { 0 });
    selected["patchset_ci"] = json!({"patchset_index":1,"ci_worker_job_index":11,"ci_run_seq":2,
        "ci_completed_at_s":if completed {103}else{0},
        "selected_suite_count":usize::from(has_suites),"suite_result_count":usize::from(has_suites),
        "blocking_failure_count":usize::from(tests_status == "fail"),
        "overall_status":if completed {tests_status}else{"none"},
        "tests_status":if completed {tests_status}else{"none"},"lint_status":"none"});
    json!({"available":true,"repository_index":7,"patchset_index":1,"patchset_id":"RT-1/P-01",
        "task_id":"RT-1","change_id":null,"change_ref":null,"ci_run_seq":2,
        "ci_completed_at_s":if completed {json!(103)}else{JsonValue::Null},
        "tests_status":tests_status,"overall_status":if completed {tests_status}else{"none"},
        "lint_status":"none","selected_suite_count":usize::from(has_suites),
        "suite_result_count":usize::from(has_suites),"blocking_failure_count":usize::from(tests_status == "fail"),
        "has_runnable_evidence":true,"selected_suite_ids":[],"suite_results":[],
        "latest_job":selected,"recent_jobs":[selected,native_ci_history_row(10,"failed",3)]})
}

#[test]
fn native_ci_running_and_terminal_rows_preserve_public_outcomes_and_preview_gates() {
    for (job_state, tests_status, completed) in [
        ("queued", "pending", false),
        ("running", "pending", false),
        ("succeeded", "pass", true),
        ("succeeded", "fail", true),
        ("succeeded", "none", true),
        ("failed", "pending", false),
    ] {
        let (url, log, state, handle) = spawn_closeout_recovery_remote();
        let temp = init_repo(&url);
        let expected = native_ci_history_status(job_state, tests_status, completed);
        {
            let mut state = state.lock().unwrap();
            state.native_ci_status = Some(expected.clone());
            state.code_review_recorded = false;
            state.task_review_recorded = false;
            state.policy_evaluated = false;
        }
        let before = json_output(temp.path(), &["diff", "--name-only"]);
        let status = raw_cli_json_output(
            temp.path(),
            &["patchset", "ci-status", "RT-1/P-01", "--remote", "origin"],
        );
        assert_eq!(status["outcome"], "ok", "{status}");
        assert_eq!(status["data"], expected, "{status}");
        let preview = raw_cli_json_output(
            temp.path(),
            &["workflow", "finish", "RT-1", "--remote", "origin"],
        );
        assert_eq!(preview["outcome"], "ok", "{preview}");
        let data = &preview["data"];
        assert_eq!(
            data["patchset_ci_status"]["tests_status"], tests_status,
            "{preview}"
        );
        if !completed {
            assert_eq!(
                data["patchset_ci_status"]["latest_job"],
                expected["latest_job"]
            );
        }
        assert_eq!(
            data["patchset_ci_status"]["ci_completed_at_s"],
            expected["ci_completed_at_s"]
        );
        if !completed || tests_status == "none" {
            assert_ne!(data["patchset_ci_status"]["has_runnable_evidence"], true);
        }
        let ready = data["steps"]
            .as_array()
            .unwrap()
            .iter()
            .find(|step| step["code"] == "ready")
            .unwrap();
        assert_eq!(
            ready["status"],
            if tests_status == "pass" {
                "done"
            } else {
                "pending"
            },
            "{preview}"
        );
        assert_ne!(data["next_action"]["code"], "done", "{preview}");
        let after = json_output(temp.path(), &["diff", "--name-only"]);
        assert_eq!(after["files"], before["files"]);
        {
            let state = state.lock().unwrap();
            assert!(!state.land_submitted && !state.task_completed);
            assert!(
                !state.code_review_recorded
                    && !state.task_review_recorded
                    && !state.policy_evaluated
            );
        }
        handle.join().unwrap();
        assert!(log.lock().unwrap().iter().all(|row| row.method == "GET"));
    }
}

#[test]
fn native_ci_failed_job_detail_keeps_own_diagnostic_without_current_ci() {
    let (url, log, state, handle) = spawn_closeout_recovery_remote();
    let temp = init_repo(&url);
    let expected = native_ci_history_status("succeeded", "pass", true);
    state.lock().unwrap().native_ci_status = Some(expected.clone());
    let inventory = raw_cli_json_output(
        temp.path(),
        &["repo", "jobs", "--limit", "2", "--remote", "origin"],
    );
    assert_eq!(inventory["outcome"], "ok", "{inventory}");
    assert_eq!(inventory["data"]["jobs"], expected["recent_jobs"]);
    let detail = raw_cli_json_output(
        temp.path(),
        &[
            "repo",
            "jobs",
            "--worker-job-index",
            "10",
            "--remote",
            "origin",
        ],
    );
    assert_eq!(detail["outcome"], "ok", "{detail}");
    assert_eq!(detail["data"]["job"], expected["recent_jobs"][1]);
    assert_eq!(detail["data"]["job"]["diagnostic_status"], "failed");
    assert_eq!(detail["data"]["job"]["error_kind"], 3);
    assert!(detail["data"]["job"].get("patchset_ci").is_none());
    assert!(detail["data"]["job"].get("suite_results").is_none());
    handle.join().unwrap();
    assert!(log.lock().unwrap().iter().all(|row| row.method == "GET"));
}

#[test]
fn native_ci_public_projection_rejects_malformed_native_job_facts() {
    for (field, wrong) in [
        ("error_kind", json!("3")),
        ("ci_completed_at_s", JsonValue::Null),
        ("suite_result_count", json!("0")),
    ] {
        let (url, log, state, handle) = spawn_closeout_recovery_remote();
        let temp = init_repo(&url);
        let mut status = native_ci_history_status("queued", "pending", false);
        if field == "error_kind" {
            status["latest_job"][field] = wrong;
        } else {
            status["latest_job"]["patchset_ci"][field] = wrong;
        }
        state.lock().unwrap().native_ci_status = Some(status);
        let output = command_output_with_env(
            temp.path(),
            &["patchset", "ci-status", "RT-1/P-01", "--remote", "origin"],
            &[],
        );
        let result = parse_json_bytes(&output.stdout);
        // The result contract preserves the domain read's exit status even
        // when the completion rejects malformed Server data.
        assert_eq!(output.status.code(), Some(0), "{field}: {result}");
        assert_eq!(result["outcome"], "error", "{result}");
        assert_eq!(result["data"]["native_exit_code"], 0);
        assert_eq!(result["data"]["native_outcome"], "ok");
        assert_eq!(
            result["error"]["code"], "RESULT_PROJECTION_FAILED",
            "{result}"
        );
        handle.join().unwrap();
        assert!(log.lock().unwrap().iter().all(|row| row.method == "GET"));
    }
}
