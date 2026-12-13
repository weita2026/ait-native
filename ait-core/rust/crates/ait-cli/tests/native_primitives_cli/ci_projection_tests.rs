#[test]
fn native_pending_ci_projection_preserves_attempt_zero_and_finish_preflight() {
    assert_native_ci_projection(false, true);
}

#[test]
fn native_completed_ci_projection_preserves_success_and_failure_gates() {
    assert_native_ci_projection(true, true);
    assert_native_ci_projection(true, false);
}

fn assert_native_ci_projection(completed: bool, passes: bool) {
    let (url, log, state, handle) = spawn_closeout_recovery_remote();
    let temp = init_repo(&url);
    let execution = TempDir::new().unwrap();
    let marker = execution.path().join("runner-completed");
    if completed {
        fs::write(&marker, "completed\n").unwrap();
    }
    state.lock().unwrap().runner_ci_result = Some((marker, passes));
    let status = json_output(
        temp.path(),
        &["patchset", "ci-status", "RT-1/P-01", "--remote", "origin"],
    );
    let expected = if !completed {
        "pending"
    } else if passes {
        "pass"
    } else {
        "fail"
    };
    assert_eq!(status["tests_status"], expected, "{status}");
    assert_eq!(status["latest_job"]["worker_job_index"], 11);
    assert_eq!(status["latest_job"]["repository_index"], 7);
    assert_eq!(status["latest_job"]["patchset_index"], 1);
    assert_eq!(
        status["latest_job"]["attempt_count"],
        usize::from(completed)
    );
    assert_eq!(
        status["latest_job"]["state"],
        if completed { "succeeded" } else { "queued" }
    );
    assert_eq!(status["latest_job"]["outcome_kind"], usize::from(completed));
    assert_eq!(status["latest_job"]["error_kind"], 0);
    assert_eq!(status["ci_completed_at_s"].is_null(), !completed);
    assert_eq!(status["recent_jobs"][0], status["latest_job"]);
    let preflight = json_output(
        temp.path(),
        &["workflow", "finish", "RT-1", "--remote", "origin"],
    );
    assert_eq!(
        preflight["patchset_ci_status"]["tests_status"], expected,
        "{preflight}"
    );
    if !completed {
        assert_eq!(
            preflight["next_action"]["code"], "workflow_ready",
            "{preflight}"
        );
    } else if passes {
        assert_ne!(
            preflight["next_action"]["code"], "waiting_for_ci",
            "{preflight}"
        );
    } else {
        assert_ne!(preflight["next_action"]["code"], "done", "{preflight}");
    }
    let ready = preflight["steps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|step| step["code"] == "ready")
        .unwrap();
    assert_eq!(
        ready["status"],
        if completed && passes {
            "done"
        } else {
            "pending"
        },
        "{preflight}"
    );
    assert!(!state.lock().unwrap().land_submitted);
    assert!(!state.lock().unwrap().task_completed);
    handle.join().unwrap();
    assert!(log.lock().unwrap().iter().all(|row| row.method == "GET"));
}
