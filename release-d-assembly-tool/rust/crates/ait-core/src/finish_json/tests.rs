use super::*;
use crate::server_operational::RepositoryIndex;
use std::collections::BTreeMap;

fn config() -> PlanHttpClientConfig {
    PlanHttpClientConfig {
        base_url: "https://example.invalid/api/".to_string(),
        repository_index: Some(RepositoryIndex::new(7)),
        headers: BTreeMap::from([(String::from("X-Test"), String::from("yes"))]),
        default_timeout_ms: 5000,
        retry_attempts: 2,
        retry_backoff_ms: 7,
        pool_max_idle_per_host: 3,
    }
}

#[test]
fn land_json_builds_request_specs_and_bodies() {
    let land = FinishJson::stateless();
    let atomic = land
        .build_submit_task_finish_request_spec(
            &config(),
            "RCT-1/C-01",
            Some("main"),
            "merge",
            "task-land-atomic:123",
            Some("legacy-name"),
        )
        .unwrap();
    assert_eq!(atomic.path, "/v1/native/repository-authorities/7/task-land");
    assert_eq!(
        atomic.body,
        Some(json!({
            "contract": "task-land-atomic/v2",
            "idempotency_key": "task-land-atomic:123",
            "task_or_change_ref": "RCT-1/C-01",
            "target_line": "main",
            "mode": "merge",
        }))
    );

    let submit = land
        .build_submit_finish_request_spec(
            &config(),
            "C-1",
            Some("P-C-1-1"),
            "main",
            "merge",
            Some("repo"),
        )
        .unwrap();
    assert_eq!(submit.method, "POST");
    assert_eq!(
        submit.path,
        "/v1/native/repository-authorities/7/changes/C-1:submit"
    );
    assert_eq!(
        submit.body,
        Some(json!({
            "patchset_id": "P-C-1-1",
            "target_line": "main",
            "mode": "merge",
        }))
    );

    let get = land
        .build_get_finish_request_spec(&config(), "LAND-1", Some("repo"))
        .unwrap();
    assert_eq!(get.method, "GET");
    assert_eq!(get.path, "/v1/native/repository-authorities/7/lands/LAND-1");
    assert!(get.body.is_none());

    let retry = land
        .build_retry_finish_request_spec(&config(), "LAND-1", Some("retry"), Some("repo"))
        .unwrap();
    assert_eq!(retry.method, "POST");
    assert_eq!(
        retry.path,
        "/v1/native/repository-authorities/7/lands/LAND-1:retry"
    );
    assert_eq!(retry.body, Some(json!({ "reason": "retry" })));
    assert_eq!(
        land.build_submit_finish_body(None, "main", "merge")
            .unwrap()["patchset_id"],
        JsonValue::Null
    );
}

#[test]
fn atomic_task_land_spec_requires_exact_repository_scope_and_bounds_identity() {
    let land = FinishJson::stateless();
    let mut unscoped = config();
    unscoped.repository_index = None;
    let by_name = land
        .build_submit_task_finish_request_spec(
            &unscoped,
            "RCT-1",
            None,
            "direct",
            "stable-key",
            Some("repo/name"),
        )
        .unwrap_err();
    assert!(by_name.to_string().contains("repository_index is required"));

    let missing_scope = land
        .build_submit_task_finish_request_spec(
            &unscoped,
            "RCT-1",
            None,
            "direct",
            "stable-key",
            None,
        )
        .unwrap_err();
    assert!(missing_scope
        .to_string()
        .contains("repository_index is required"));

    let oversized = "x".repeat(257);
    let oversized_error = land
        .build_submit_task_finish_request_spec(
            &config(),
            "RCT-1",
            None,
            "direct",
            &oversized,
            Some("repo"),
        )
        .unwrap_err();
    assert!(oversized_error.to_string().contains("must not exceed 256"));
}

#[test]
fn land_json_extracts_landing_state_and_recovers_submission() {
    let land = FinishJson::stateless();
    let change = json!({
        "change_id": "RCC-1",
        "landing_summary": {
            "status": "succeeded",
            "submission_id": "LAND-1",
            "result": {"landed_snapshot_id": "SNP-2"}
        }
    });
    let change_map = change.as_object().unwrap();
    let landing_summary = change_map
        .get("landing_summary")
        .and_then(JsonValue::as_object);

    assert!(land.change_effectively_finished(change_map, landing_summary));
    assert!(land.change_has_finish_evidence(&change));
    assert_eq!(
        land.finish_summary_status(landing_summary).as_str(),
        "succeeded"
    );
    assert_eq!(
        land.finish_summary_submission_id(landing_summary)
            .as_deref(),
        Some("LAND-1")
    );
    assert_eq!(
        land.finish_summary_result(landing_summary)["landed_snapshot_id"],
        "SNP-2"
    );

    let recovered = land
        .recover_finish_submission_from_change_state(&change, "RCC-FALLBACK")
        .unwrap();
    assert_eq!(recovered["status"], "succeeded");
    assert_eq!(recovered["submission_id"], "LAND-1");
    assert_eq!(recovered["response_recovery"]["action"], "submit_land");
    assert_eq!(recovered["response_recovery"]["change_id"], "RCC-1");
}

#[test]
fn released_rust_codec_and_finish_builder_are_one_operation() {
    let old = crate::land_json::LandJson::stateless();
    let current = FinishJson::stateless();
    let config = PlanHttpClientConfig {
        base_url: "http://127.0.0.1:1".into(),
        repository_index: Some(crate::server_operational::RepositoryIndex::new(7)),
        ..PlanHttpClientConfig::default()
    };
    let legacy = old
        .build_submit_task_land_request_spec(
            &config,
            "RCT-1",
            Some("topic"),
            "direct",
            "original-key",
            None,
        )
        .unwrap();
    let canonical = current
        .build_submit_task_finish_request_spec(
            &config,
            "RCT-1",
            Some("topic"),
            "direct",
            "original-key",
            None,
        )
        .unwrap();
    assert_eq!(legacy, canonical);
}

#[test]
fn exact_task_receipt_reader_normalizes_both_vocabularies_without_inferring_acceptance() {
    let receipt = json!({
        "repository_index":7, "target_branch_index":0, "task_id":"RCT-1", "change_id":null, "change_ref":null,
        "patchset_id":"RCT-1/P-01", "submission_id":"RCT-1/L-01", "target_branch":"topic",
        "base_commit_id":"CMT-000000000001", "revision_commit_id":"CMT-000000000002",
        "result_commit_id":"CMT-000000000003", "pre_finish_target_commit_id":null,
        "created_at":"2026-12-12T00:00:00Z", "updated_at":"2026-12-12T00:00:01Z", "status":"succeeded", "mode":"merge"
    });
    let task = json!({"task_id":"RCT-1", "status":"completed", "current_patchset_id":"RCT-1/P-09", "successful_finish":receipt});
    let codec = FinishJson::stateless();
    let accepted = codec
        .task_successful_receipt(&task, "RCT-1", Some(7))
        .unwrap()
        .unwrap();
    assert_eq!(accepted["patchset_id"], "RCT-1/P-01");
    assert_eq!(accepted["landed_snapshot_id"], "SNP-000000000003");
    assert_eq!(accepted["revision_snapshot_id"], "SNP-000000000002");
    assert!(accepted["pre_land_target_snapshot_id"].is_null());
    let legacy = json!({"task_id":"RCT-1", "successful_land":accepted});
    assert_eq!(
        codec
            .task_successful_receipt(&legacy, "RCT-1", Some(7))
            .unwrap(),
        Some(accepted)
    );
    for field in ["created_at", "pre_finish_target_commit_id", "submission_id"] {
        let mut incomplete = task.clone();
        incomplete["successful_finish"]
            .as_object_mut()
            .unwrap()
            .remove(field);
        assert!(
            codec
                .task_successful_receipt(&incomplete, "RCT-1", Some(7))
                .is_err(),
            "{field}"
        );
    }
    for invalid in [JsonValue::Null, json!(4294967296_u64)] {
        let mut invalid_task = task.clone();
        invalid_task["successful_finish"]["target_branch_index"] = invalid;
        assert!(codec
            .task_successful_receipt(&invalid_task, "RCT-1", Some(7))
            .is_err());
    }
    let mut foreign = task.clone();
    foreign["successful_finish"]["task_id"] = json!("RCT-2");
    assert!(codec
        .task_successful_receipt(&foreign, "RCT-1", Some(7))
        .is_err());
    let mut conflict = task.clone();
    conflict["successful_land"] = JsonValue::Null;
    assert!(codec
        .task_successful_receipt(&conflict, "RCT-1", Some(7))
        .is_err());
    assert!(codec
        .task_successful_receipt(
            &json!({"task_id":"RCT-1", "status":"completed", "head_commit_id":"CMT-000000000003"}),
            "RCT-1",
            Some(7)
        )
        .is_err());
    assert!(codec
        .task_successful_receipt(
            &json!({"task_id":"RCT-1", "successful_finish":null}),
            "RCT-1",
            Some(7)
        )
        .unwrap()
        .is_none());
}
