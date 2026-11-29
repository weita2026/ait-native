use super::*;

fn authority_bytes(db: &TestDb) -> BTreeMap<String, Vec<u8>> {
    fs::read_dir(ServerRemoteBinaryDb::authority_root(db).as_path())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "bin" || x == "idx"))
        .map(|p| {
            (
                p.file_name().unwrap().to_string_lossy().into_owned(),
                fs::read(p).unwrap(),
            )
        })
        .collect()
}

#[test]
fn legacy_history_prepare_holds_unbound_source_and_stage_without_writes() {
    let db = initialized_db("legacy-history-prepare-fence");
    let snapshots = seed_history_content(&db, 65);
    let store = BinaryDbServerWorkflowV0Store::new_remote_frozen(db.clone(), "CP")
        .unwrap()
        .with_repository_index(0);
    let before = authority_bytes(&db);
    let requests = [
        (
            history_promotion_request(&snapshots[..2]),
            "HISTORY_PROMOTION_SOURCE_UNAVAILABLE",
        ),
        (
            staged_history_promotion_request(&snapshots, 0, None),
            "HISTORY_PROMOTION_STAGE_SOURCE_UNAVAILABLE",
        ),
        (
            staged_history_promotion_request(&snapshots, 1, Some("RCPT-0064/P-02")),
            "HISTORY_PROMOTION_STAGE_SOURCE_UNAVAILABLE",
        ),
        (
            json!({"actor_key_index":0,"contract":"history-promotion-correction-prepare/v2",
                "idempotency_key":"digest-only","target_line":"main",
                "expected_identity":{"repository_index":0,"patchset_id":"RCPT-0065/P-02",
                    "base_snapshot_id":snapshots[0],"revision_snapshot_id":snapshots[64]},
                "expected_receipts_sha256":"a".repeat(64),"revision_snapshot_id":snapshots[65],
                "author_mode":"ai_with_human_review","summary":"Correct the original candidate",
                "snapshots":[{"snapshot_id":snapshots[65],"created_at_s":66}]}),
            "AGGREGATE_CORRECTION_SOURCE_UNAVAILABLE",
        ),
    ];
    for (mut request, code) in requests {
        let error = store
            .prepare_history_promotion("repo", &request)
            .unwrap_err();
        assert!(error.starts_with(code), "{error}");
        request["summary"] = json!("ait-history-promotion-stage/v1 {}");
        let error = store
            .prepare_history_promotion("repo", &request)
            .unwrap_err();
        assert!(error.contains("human description"), "{error}");
        assert_eq!(authority_bytes(&db), before);
    }
}

#[test]
fn legacy_receipt_description_remains_readable_without_granting_governance() {
    let db = initialized_db("legacy-description-fence");
    seed_content(&db);
    let store = BinaryDbServerWorkflowV0Store::new_frozen(db.clone());
    let task = store
        .create_task(
            "repo",
            &json!({
                "actor_key_index":0,"title":"Original source","intent":"Keep historical data"
            }),
        )
        .unwrap();
    let task_id = task["task_id"].as_str().unwrap();
    let mut candidate = json!({"actor_key_index":0,"base_snapshot_id":"SNP-0000000000A1",
        "revision_snapshot_id":"SNP-0000000000A2","author_mode":"ai_with_human_review",
        "summary":"Original human description"});
    let patchset = store.publish_patchset(task_id, &candidate).unwrap();
    let id = patchset["patchset_id"].as_str().unwrap();
    let legacy = r#"ait-local-land-receipt/v1 {"display_summary":"  Historical description  ","entries":[]}"#;
    let mut tx =
        BinaryDbWriteTxn::begin_serving(&db, BinaryDbCommandScope::ServerWorkflow).unwrap();
    let mut row = WorkflowBinaryV0Codec::decode_frozen_patchset(
        &tx.read_record(WorkflowBinaryV0Codec::patchset_file(), 0)
            .unwrap(),
    )
    .unwrap();
    let range = tx
        .append_payload(
            WorkflowBinaryV0Codec::patchset_summary_file(),
            legacy.as_bytes(),
        )
        .unwrap();
    row.summary_offset = range.payload_offset;
    row.summary_len = range.payload_len.try_into().unwrap();
    tx.overwrite_record(
        WorkflowBinaryV0Codec::patchset_file(),
        0,
        &WorkflowBinaryV0Codec::encode_frozen_patchset(row).unwrap(),
    )
    .unwrap();
    tx.commit().unwrap();

    let before = authority_bytes(&db);
    let read = store.get_patchset(None, id).unwrap();
    assert_eq!(read["summary"], "  Historical description  ");
    assert_eq!(read["governance_authority"], false);
    assert!(store
        .run_patchset_ci(id, &json!({"trigger":"workflow_ready"}))
        .unwrap_err()
        .contains("LEGACY_PATCHSET_QUALIFICATION_UNAVAILABLE"));
    assert!(store
        .record_review(
            task_id,
            &json!({"patchset_id":id,"reviewer":"owner","action":"approve"})
        )
        .unwrap_err()
        .contains("LEGACY_PATCHSET_QUALIFICATION_UNAVAILABLE"));
    candidate["revision_snapshot_id"] = json!("SNP-0000000000A3");
    assert!(store
        .publish_patchset(task_id, &candidate)
        .unwrap_err()
        .contains("LEGACY_PATCHSET_QUALIFICATION_UNAVAILABLE"));
    assert_eq!(authority_bytes(&db), before);
}
