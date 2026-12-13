use super::*;

fn fixture(label: &str) -> (TestDb, BinaryDbServerWorkflowV0Store<TestDb>) {
    let db = initialized_db(label);
    seed_content(&db);
    let store = BinaryDbServerWorkflowV0Store::new(db.clone());
    store.create_task("repo", &json!({"actor_key_index":0,"title":"Descriptions","intent":"Preserve original description bytes"})).unwrap();
    (db, store)
}

fn publish(
    store: &BinaryDbServerWorkflowV0Store<TestDb>,
    summary: &str,
) -> Result<JsonValue, String> {
    store.publish_patchset("T-0001", &json!({"actor_key_index":0,"base_snapshot_id":"SNP-0000000000A1","revision_snapshot_id":"SNP-0000000000A2","summary":summary,"author_mode":"ai_with_human_review"}))
}

fn files(db: &TestDb) -> BTreeMap<&'static str, Vec<u8>> {
    SERVER_BINARY_DB_BIN_SCHEMAS
        .iter()
        .map(|schema| {
            (
                schema.path,
                fs::read(db.authority_root().as_path().join(schema.path)).unwrap(),
            )
        })
        .collect()
}

#[test]
fn summary_publish_preserves_original_bytes_and_native_index() {
    let (db, store) = fixture("summary-original-bytes");
    let original = include_str!("../../../../tests/fixtures/unicode/original-description.txt");
    let published = publish(&store, original).unwrap();
    assert_eq!(published["summary"], original);
    assert_eq!(published["patchset_index"], 0);
    let read = BinaryDbReadTxn::new(&db);
    let patchset = WorkflowBinaryV0Codec::decode_patchset(
        &read
            .read_record(WorkflowBinaryV0Codec::patchset_file(), 0)
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        read.read_payload(
            WorkflowBinaryV0Codec::patchset_summary_file(),
            patchset.summary_offset,
            u32::from(patchset.summary_len)
        )
        .unwrap(),
        original.as_bytes()
    );
}

#[test]
fn summary_publish_rejects_json_before_effects_including_candidate_retry() {
    let (db, store) = fixture("summary-invalid-content");
    for existing in [false, true] {
        if existing {
            publish(&store, "Original description").unwrap();
        }
        let before = files(&db);
        for summary in [
            "{}",
            "[1]",
            "123",
            "true",
            "null",
            "\"description\"",
            "  ait-history-promotion-stage/v1 {}",
        ] {
            assert!(publish(&store, summary)
                .unwrap_err()
                .contains("Patchset summary"));
            assert_eq!(files(&db), before, "{summary}");
        }
    }
}

#[test]
fn legacy_summary_readback_recovers_text_without_rewriting_stored_envelope() {
    let (db, store) = fixture("summary-legacy-readback");
    publish(&store, "Initial description").unwrap();
    let description = include_str!("../../../../tests/fixtures/unicode/actual-description.txt");
    for (envelope, expected) in [
        (
            json!({"display_summary":description,"entries":[]}),
            json!(description),
        ),
        (
            json!({"display_summary":null,"entries":[]}),
            JsonValue::Null,
        ),
    ] {
        let raw = format!("ait-history-promotion/v1 {envelope}");
        let mut tx =
            BinaryDbWriteTxn::begin_serving(&db, BinaryDbCommandScope::ServerWorkflow).unwrap();
        let mut patchset = WorkflowBinaryV0Codec::decode_patchset(
            &tx.read_record(WorkflowBinaryV0Codec::patchset_file(), 0)
                .unwrap(),
        )
        .unwrap();
        let range = tx
            .append_payload(
                WorkflowBinaryV0Codec::patchset_summary_file(),
                raw.as_bytes(),
            )
            .unwrap();
        patchset.summary_offset = range.payload_offset;
        patchset.summary_len = u16::try_from(range.payload_len).unwrap();
        tx.overwrite_record(
            WorkflowBinaryV0Codec::patchset_file(),
            0,
            &WorkflowBinaryV0Codec::encode_patchset(patchset).unwrap(),
        )
        .unwrap();
        tx.commit().unwrap();
        let before = files(&db);
        let projected = store.get_patchset(None, "T-0001/P-01").unwrap();
        assert_eq!(projected["summary"], expected);
        assert_eq!(projected["patchset_index"], 0);
        assert_eq!(files(&db), before);
    }
}
