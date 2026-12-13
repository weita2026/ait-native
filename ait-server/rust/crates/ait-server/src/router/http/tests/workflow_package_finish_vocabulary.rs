use super::*;

async fn read_ready(app: &Router, path: &str) -> (StatusCode, JsonValue) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let result = call(app, "GET", path, None).await;
        if result.0 != StatusCode::SERVICE_UNAVAILABLE {
            return result;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "read model did not warm: {}",
            result.1
        );
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn canonical_finish_preserves_package_identity_governance_and_one_apply() {
    let root = TestDirectory::new("package-finish-vocabulary");
    let (state, app, raw, hash) = fixture(root.path()).await;
    let (status, ready) = upload(&app, &raw, &hash, None).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{ready}");
    let identity = &ready["expected_identity"];
    let job = identity["worker_job_index"].as_u64().unwrap();
    complete(&app, job, "pass").await;
    let request = finish_request(identity);
    let path = format!("{ROUTE}/task-finish");
    let (status, blocked) = call(&app, "POST", &path, Some(request.clone())).await;
    assert_eq!(status, StatusCode::CONFLICT, "{blocked}");
    no_publication(&state);

    attest(&app, identity, "ai_with_human_review").await;
    evidence(
        &app,
        identity,
        "human",
        "review",
        json!({
            "reviewer":"Alice", "reviewer_kind":"user", "action":"approve"
        }),
    )
    .await;
    review(&app, identity, "summary", "code_review_summary").await;
    review(&app, identity, "task-approved", "task_approve").await;
    let (status, accepted) = call(&app, "POST", &path, Some(request.clone())).await;
    assert_eq!(status, StatusCode::OK, "{accepted}");
    assert_eq!(accepted["outcome"], "confirmed");
    assert_eq!(accepted["expected_identity"], *identity);
    assert_eq!(accepted["entries"][0]["local_task_id"], "LSET-0001");
    let after = counts(&state);
    let submission = accepted["submission_id"].as_str().unwrap();
    let submission_path = submission.replace('/', "%2F");
    let task = accepted["entries"][0]["remote_task_id"].as_str().unwrap();

    let (status, receipt) = call(
        &app,
        "GET",
        &format!("{ROUTE}/finishes/{submission_path}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{receipt}");
    assert_eq!(receipt["submission_id"], submission);
    assert_eq!(receipt["result_commit_id"], "CMT-000000000002");
    assert!(receipt.get("landed_snapshot_id").is_none());
    assert!(receipt["target_branch_index"].is_number());
    assert!(receipt.get("target_line_index").is_none());
    let (status, legacy) = call(
        &app,
        "GET",
        &format!("{ROUTE}/lands/{submission_path}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{legacy}");
    assert_eq!(legacy["submission_id"], receipt["submission_id"]);
    assert_eq!(legacy["landed_snapshot_id"], REVISION);
    assert_eq!(legacy["target_line_index"], receipt["target_branch_index"]);
    assert_eq!(legacy["land_seq"], receipt["finish_seq"]);
    assert_eq!(legacy["line_action"], receipt["branch_action"]);
    assert_eq!(
        legacy["result"]["line_action"],
        receipt["result"]["branch_action"]
    );
    assert_eq!(
        legacy["result"]["snapshot_action"],
        receipt["result"]["commit_action"]
    );
    assert_eq!(
        receipt["result"]["selected_revision_commit_id"],
        "CMT-000000000002"
    );
    assert_eq!(legacy["result_json"], receipt["result_json"]);
    assert!(legacy.get("result_commit_id").is_none());
    let (status, current) = call(
        &app,
        "GET",
        &format!("{ROUTE}/tasks/{task}?vocabulary=canonical"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{current}");
    assert_eq!(current["successful_finish"]["submission_id"], submission);
    assert_eq!(current["status"], "completed");
    assert!(current.get("successful_land").is_none());
    let (status, changes) = call(
        &app,
        "GET",
        &format!("{ROUTE}/changes?vocabulary=canonical"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{changes}");
    let (status, legacy_changes) = call(&app, "GET", &format!("{ROUTE}/changes"), None).await;
    assert_eq!(status, StatusCode::OK, "{legacy_changes}");
    assert_eq!(
        changes.as_array().unwrap().len(),
        legacy_changes.as_array().unwrap().len()
    );
    for (current, legacy) in changes
        .as_array()
        .unwrap()
        .iter()
        .zip(legacy_changes.as_array().unwrap())
    {
        assert_eq!(current["change_id"], legacy["change_id"]);
        if legacy["status"] == "landed" {
            assert_eq!(current["status"], "finished");
        }
    }
    let (status, queue) = read_ready(
        &app,
        &format!("{ROUTE}/read/task-queue?vocabulary=canonical"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{queue}");
    let (status, legacy_queue) = call(&app, "GET", &format!("{ROUTE}/read/task-queue"), None).await;
    assert_eq!(status, StatusCode::OK, "{legacy_queue}");
    assert_eq!(queue["count"], legacy_queue["count"]);
    assert_eq!(
        queue["summary"]["ready_to_finish"],
        legacy_queue["summary"]["ready_to_land"]
    );
    assert!(queue["summary"].get("ready_to_land").is_none());
    let (status, audit) = call(
        &app,
        "GET",
        &format!("{ROUTE}/read/tasks/{task}/audit?vocabulary=canonical"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{audit}");
    let (status, legacy_audit) = call(
        &app,
        "GET",
        &format!("{ROUTE}/read/tasks/{task}/audit"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{legacy_audit}");
    assert_eq!(audit["summary"]["finished_changes"].as_u64(), Some(0));
    assert_eq!(legacy_audit["summary"]["landed_changes"].as_u64(), Some(0));
    assert_eq!(audit["task"]["status"], legacy_audit["task"]["status"]);
    assert!(audit["summary"].get("landed_changes").is_none());
    assert_eq!(audit["finish"]["submission_id"], submission);
    assert_eq!(
        audit["finish"]["finish_seq"].as_u64(),
        receipt["finish_seq"].as_u64()
    );
    assert!(audit["finish"]["finish_seq"].is_u64());
    assert!(audit["finish"].get("land_seq").is_none());
    let (status, replayed) = call(&app, "POST", &path, Some(request)).await;
    assert_eq!(status, StatusCode::OK, "{replayed}");
    assert_native_retry(&replayed, &accepted);
    assert_eq!(counts(&state), after);
}
