use super::*;
use serde_json::json;

fn identity() -> Value {
    json!({"repository_index":0,"package_hash":"ab".repeat(32),"worker_job_index":0,
        "base_snapshot_id":"SNP-000000000001","revision_snapshot_id":"SNP-000000000002"})
}

#[test]
fn package_identity_preserves_zero_keys_and_rejects_mixed_missing_or_invalid_fields() {
    let parsed = PackageExpectedIdentity::parse(&identity()).unwrap();
    assert_eq!(parsed.worker_job_index, 0);
    assert_eq!(parsed.repository_index, 0);
    assert_eq!(serde_json::to_value(&parsed).unwrap(), identity());
    for field in [
        "repository_index",
        "package_hash",
        "worker_job_index",
        "base_snapshot_id",
        "revision_snapshot_id",
    ] {
        let mut missing = identity();
        missing.as_object_mut().unwrap().remove(field);
        assert!(PackageExpectedIdentity::parse(&missing).is_err());
        let mut null = identity();
        null[field] = Value::Null;
        assert!(PackageExpectedIdentity::parse(&null).is_err());
    }
    for (field, value) in [
        ("patchset_id", json!("RT-0001/P-01")),
        ("extra", json!(0)),
        ("package_hash", json!("AB".repeat(32))),
        ("package_hash", json!("00".repeat(31))),
        ("worker_job_index", json!(-1)),
        ("worker_job_index", json!(4294967296_u64)),
        ("base_snapshot_id", json!("invalid")),
    ] {
        let mut invalid = identity();
        invalid[field] = value;
        assert!(PackageExpectedIdentity::parse(&invalid).is_err());
    }
}

#[test]
fn package_finish_cannot_supply_remote_or_local_task_selectors() {
    let expected = PackageExpectedIdentity::parse(&identity()).unwrap();
    let request = json!({"contract":PACKAGE_FINISH_CONTRACT,"idempotency_key":expected.idempotency_key(),
        "actor_key_index":0,"target_line":"main","mode":"direct","expected_identity":identity()});
    PackageFinishRequest::parse(&request).unwrap();
    for field in [
        "task_or_change_ref",
        "patchset_id",
        "history_entries",
        "package",
    ] {
        let mut invalid = request.clone();
        invalid[field] = json!("not allowed");
        assert!(PackageFinishRequest::parse(&invalid).is_err());
    }
    let mut wrong_key = request;
    wrong_key["idempotency_key"] = json!("another-key");
    assert!(PackageFinishRequest::parse(&wrong_key).is_err());
}

#[test]
fn package_evidence_rejects_forged_time_results_and_group_requests() {
    let request = json!({"contract":PACKAGE_EVIDENCE_CONTRACT,"operation":"review","idempotency_key":"review-1",
        "actor_key_index":0,"expected_identity":identity(),"payload":{"reviewer":"Reviewer","action":"approve"}});
    PackageEvidenceRequest::parse(&request).unwrap();
    for field in [
        "review_id",
        "patchset_id",
        "created_at_s",
        "recorded_at_s",
        "reviewer_groups",
        "patchset_ci",
    ] {
        let mut invalid = request.clone();
        invalid["payload"][field] = json!("not allowed");
        assert!(PackageEvidenceRequest::parse(&invalid).is_err());
    }
    let mut invalid = request;
    invalid["operation"] = json!("attestation");
    invalid["payload"] = json!({"detail":{"patchset_ci":{}}});
    assert!(PackageEvidenceRequest::parse(&invalid).is_err());
}

#[test]
fn guarded_package_inputs_accept_paired_native_targets_without_changing_response_identity() {
    let expected = PackageExpectedIdentity::parse(&identity()).unwrap();
    let mut request = json!({"contract":PACKAGE_FINISH_CONTRACT,"idempotency_key":expected.idempotency_key(),
        "actor_key_index":0,"target_line":"main","mode":"direct","expected_identity":identity()});
    request["expected_identity"]["target_line"] = json!("main");
    request["expected_identity"]["target_line_id"] = json!("LNE-00000001");
    let parsed = PackageFinishRequest::parse(&request).unwrap();
    assert_eq!(
        serde_json::to_value(parsed.expected_identity).unwrap(),
        identity()
    );
    assert_eq!(
        BranchTargetPin::from_request(&request)
            .unwrap()
            .unwrap()
            .branch_index,
        0
    );
    for (field, value) in [
        ("target_line_id", json!("LNE-00000000")),
        ("target_line_id", json!(0)),
        ("target_line_id", Value::Null),
        ("target_line", Value::Null),
        ("target_line", json!("elsewhere")),
        ("patchset_id", json!("RT-0001/P-01")),
        ("extra", json!(true)),
    ] {
        let mut invalid = request.clone();
        invalid["expected_identity"][field] = value;
        assert!(PackageFinishRequest::parse(&invalid).is_err(), "{invalid}");
    }
    for field in ["target_line", "target_line_id"] {
        let mut invalid = request.clone();
        invalid["expected_identity"]
            .as_object_mut()
            .unwrap()
            .remove(field);
        assert!(PackageFinishRequest::parse(&invalid).is_err());
    }
    assert!(
        crate::foundation::server_content_binary_db::server_line_id_from_index(u32::MAX).is_err()
    );
}

#[test]
fn abandonment_target_pin_stays_request_only_when_preserving_exact_cancellation_retries() {
    let expected = PackageExpectedIdentity::parse(&identity()).unwrap();
    let mut request = json!({"contract":PACKAGE_ABANDON_CONTRACT,"actor_key_index":0,
        "expected_identity":identity(),
        "idempotency_key":format!("workflow-package-abandon:{}:{}",expected.package_hash,expected.worker_job_index)});
    let legacy = PackageAbandonRequest::parse(&request).unwrap();
    request["expected_identity"]["target_line"] = json!("main");
    request["expected_identity"]["target_line_id"] = json!("LNE-00000001");
    let guarded = PackageAbandonRequest::parse(&request).unwrap();
    assert!(guarded.target_pin.is_some());
    assert_eq!(
        serde_json::to_value(&guarded).unwrap(),
        serde_json::to_value(&legacy).unwrap()
    );
    request["target_pin"] = json!({"target_line":"main","line_index":0});
    assert!(PackageAbandonRequest::parse(&request).is_err());
}

#[test]
fn package_request_budgets_precede_typed_decode() {
    let expected = PackageExpectedIdentity::parse(&identity()).unwrap();
    let mut finish = json!({"contract":PACKAGE_FINISH_CONTRACT,"actor_key_index":0,
        "idempotency_key":expected.idempotency_key(),"target_line":"main","mode":"direct","expected_identity":identity()});
    let mut abandon = json!({"contract":PACKAGE_ABANDON_CONTRACT,"actor_key_index":0,
        "idempotency_key":format!("workflow-package-abandon:{}:{}",expected.package_hash,expected.worker_job_index),"expected_identity":identity()});
    let mut evidence = json!({"contract":PACKAGE_EVIDENCE_CONTRACT,"actor_key_index":0,
        "idempotency_key":"review-1","operation":"review","expected_identity":identity(),
        "payload":{"reviewer":"Reviewer","action":"approve"}});
    PackageFinishRequest::parse(&finish).unwrap();
    PackageAbandonRequest::parse(&abandon).unwrap();
    PackageEvidenceRequest::parse(&evidence).unwrap();
    let oversized = "x".repeat(2 * 1024 * 1024);
    finish["idempotency_key"] = json!(oversized);
    abandon["idempotency_key"] = json!(oversized);
    evidence["idempotency_key"] = json!(oversized);
    for error in [
        PackageFinishRequest::parse(&finish).err(),
        PackageAbandonRequest::parse(&abandon).err(),
        PackageEvidenceRequest::parse(&evidence).err(),
    ] {
        assert!(error
            .expect("oversize must be rejected before decoding")
            .contains("JSON request budget"));
    }
    evidence["idempotency_key"] = json!("review-1");
    let mut deep = Value::Null;
    for _ in 0..130 {
        deep = json!([deep]);
    }
    evidence["payload"]["extra"] = deep;
    assert!(PackageEvidenceRequest::parse(&evidence)
        .err()
        .unwrap()
        .contains("JSON request nesting"));
}
