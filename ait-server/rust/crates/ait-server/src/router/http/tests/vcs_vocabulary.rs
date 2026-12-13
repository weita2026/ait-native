use super::*;
use ait_server_core::foundation::pack_substrate::{
    build_tree_pack_members, write_tree_pack_archive,
};
use ait_server_core::foundation::remote_binary_db::{BinaryDbCommandScope, BinaryDbWriteTxn};
use ait_server_core::foundation::server_content_binary_db::{
    server_snapshot_hash48_from_id, ServerBinaryDbSnapshotStore,
    ServerBinaryRepositoryContentStore, ServerBinarySnapshotPayload, ServerBinarySnapshotRecord,
    SERVER_CONTENT_BINARY_LAYOUT_ID,
};

fn fixture(root: &FsPath) -> Router {
    fixture_with_state(root).1
}

fn fixture_with_state(root: &FsPath) -> (ServerState, Router) {
    let state = fresh_state(root);
    let (_, db) = state.operational_binary.repository_db(0).unwrap();
    let content = ServerBinaryRepositoryContentStore::new(db.clone());
    let pack_id = "TPK-000000000001";
    let pack = content.tree_pack_path(pack_id);
    fs::create_dir_all(pack.parent().unwrap()).unwrap();
    let members = build_tree_pack_members(
        &json!([{"tree_id":"TRE-00000000000000000001","entry_count":0}]),
        &json!([]),
    )
    .unwrap();
    let mut pack_metadata = write_tree_pack_archive(
        pack.to_str().unwrap(),
        pack_id,
        "2026-01-01T00:00:00Z",
        &members,
    )
    .unwrap();
    pack_metadata["pack_id"] = json!(pack_id);
    pack_metadata["created_at"] = json!("2026-01-01T00:00:00Z");
    let mut tx =
        BinaryDbWriteTxn::begin(&db, BinaryDbCommandScope::ServerRemoteSyncCommit).unwrap();
    content
        .append_tree_pack_in_tx(&mut tx, &pack_metadata, &[])
        .unwrap();
    tx.commit().unwrap();
    drop(tx);
    let store = ServerBinaryDbSnapshotStore::<_, SERVER_CONTENT_BINARY_LAYOUT_ID>::new(db);
    for id in ["SNP-0000000000A1", "SNP-0000000000A2"] {
        store
            .append_snapshot(
                id,
                ServerBinarySnapshotRecord {
                    actor_index_plus1: 0,
                    snapshot_meta: ServerBinarySnapshotRecord::META_HAS_ROOT_LOCATOR,
                    history_flags: 0,
                    payload_len: 0,
                    payload_offset: 0,
                    snapshot_hash48: server_snapshot_hash48_from_id(id).unwrap(),
                    parent_snapshot_index_plus1: 0,
                    root_tree_pack_index_plus1: 1,
                    root_entry_ordinal: 0,
                    line_index_plus1: 1,
                    manifest_hash: [0; 32],
                    file_count: 0,
                    total_bytes: 0,
                    created_at_s: 1_786_000_000,
                },
                &ServerBinarySnapshotPayload {
                    line_name: "main".into(),
                    message: None,
                },
            )
            .unwrap();
    }
    let app = build_router_with_state(state.clone());
    (state, app)
}

async fn call(router: &Router, method: &str, path: &str, body: &str) -> (StatusCode, JsonValue) {
    let response = router
        .clone()
        .oneshot(
            Request::builder()
                .method(method)
                .uri(path)
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    (status, response_json(response).await)
}

fn authority_bytes(root: &FsPath) -> BTreeMap<String, Option<Vec<u8>>> {
    [
        "line.bin",
        "line_name_payload.bin",
        "line_name.idx",
        "snapshot.bin",
        "snapshot_payload.bin",
        "snapshot_id.idx",
        "snapshot_parent_edge.bin",
        "task.bin",
        "change.bin",
        "patchset.bin",
        "land.bin",
        "worker_job.bin",
    ]
    .into_iter()
    .map(|name| {
        (
            name.to_string(),
            fs::read(root.join("generation/repositories/0").join(name)).ok(),
        )
    })
    .collect()
}

#[tokio::test]
async fn canonical_audit_preserves_ready_and_completed_finish_receipt() {
    use crate::binary_runtime::RoutedBinaryWorkflowStore;
    let directory = TestDirectory::new("vcs-http-ready-audit");
    let (state, router) = fixture_with_state(directory.path());
    let root = "/v1/native/repository-authorities/0";
    let (status, handshake) = call(&router, "GET", "/v1/handshake", "").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        handshake["operational_capabilities"]["vcs_vocabulary_v1"],
        true
    );
    assert_eq!(
        handshake["operational_capabilities"]["task_finish_vocabulary_v1"],
        true
    );
    super::actor_registration::register(&router, super::actor_registration::request_for(&state, 0))
        .await;
    let (status, branch) = call(
        &router,
        "PUT",
        &format!("{root}/branches/main"),
        r#"{"head_commit_id":"CMT-0000000000A1","expected_head_commit_id":null}"#,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{branch}");
    let (status, task) = call(
        &router,
        "POST",
        &format!("{root}/tasks"),
        r#"{"actor_key_index":0,"title":"Ready audit","intent":"Keep readiness separate from Finish"}"#,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{task}");
    let task_id = task["task_id"].as_str().unwrap();
    let (status, change) = call(
        &router,
        "POST",
        &format!("{root}/changes"),
        &json!({"actor_key_index":0,"task_id":task_id,"title":"Audited Change","base_line":"main"})
            .to_string(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{change}");
    let change_ref = change["change_ref"].as_str().unwrap();
    let change_path = change_ref.replace('/', "%2F");
    let branch_name = format!("feature/{}", task_id.to_ascii_lowercase());
    let (status, branch) = call(
        &router,
        "PUT",
        &format!("{root}/branches/{branch_name}"),
        r#"{"head_commit_id":"CMT-0000000000A1","expected_head_commit_id":null}"#,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{branch}");
    let (status, captured) = call(
        &router,
        "POST",
        &format!("{root}/remote-sync/zstd-bulk/commit"),
        &json!({"actor_key_index":0,"contract":"ait.remote_sync.zstd_bulk.capture.v1",
            "object_packs":[],"tree_packs":[],"blob_locators":[],"tree_locators":[],
            "snapshots":[{"snapshot_id":"SNP-0000000000A3","parent_snapshot_id":"SNP-0000000000A1",
                "root_tree_pack_id":"TPK-000000000001","root_entry_ordinal":0,
                "line_name":branch_name,"file_count":0,"total_bytes":0,
                "manifest_hash":"00".repeat(32),"created_at":"2026-12-01T00:00:01Z"}],
            "capture_binding":{"contract":"ait.snapshot_capture_binding.v2","repository_index":0,
                "snapshot_id":"SNP-0000000000A3","task_id":task_id,"change_ref":change_ref,"line_name":branch_name}})
            .to_string(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{captured}");
    let (status, patchset) = call(
        &router,
        "POST",
        &format!("{root}/changes/{change_path}/patchsets"),
        &json!({"actor_key_index":0,"base_snapshot_id":"SNP-0000000000A1",
            "revision_snapshot_id":"SNP-0000000000A3","summary":"Ready audit candidate",
            "author_mode":"ai_with_human_review"})
        .to_string(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{patchset}");
    let patchset_id = patchset["patchset_id"].as_str().unwrap();
    let (_, workflow) = state
        .workflow_service
        .as_any()
        .downcast_ref::<RoutedBinaryWorkflowStore>()
        .unwrap()
        .store_for_repo("0")
        .unwrap();
    workflow
        .record_review(
            change_ref,
            &json!({"patchset_id":patchset_id,
        "reviewer":"Fixture reviewer","reviewer_kind":"user","action":"approve"}),
        )
        .unwrap();
    let run = workflow
        .run_patchset_ci(patchset_id, &json!({"trigger":"workflow_ready"}))
        .unwrap();
    workflow.complete_patchset_ci(patchset_id, &json!({"patchset_id":patchset_id,
        "ci_run_seq":run["ci_run_seq"],"selected_suite_count":1,"suite_result_count":1,
        "blocking_failure_count":0,"overall_status":"pass","tests_status":"pass","lint_status":"pass"})).unwrap();
    workflow
        .put_attestation(
            patchset_id,
            &json!({"verification_state":"pass",
        "require_tests_pass":true,"require_lint_pass":true,"require_human_review":true}),
        )
        .unwrap();
    assert_eq!(
        workflow.evaluate_policy(patchset_id).unwrap()["decision"],
        "pass"
    );
    let before = authority_bytes(directory.path());
    let audit_path = format!("{root}/read/tasks/{task_id}/audit");
    let (status, audit) = call(
        &router,
        "GET",
        &format!("{audit_path}?vocabulary=canonical"),
        "",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{audit}");
    let (status, legacy) = call(&router, "GET", &audit_path, "").await;
    assert_eq!(status, StatusCode::OK, "{legacy}");
    assert_eq!(audit["summary"]["finished_changes"].as_u64(), Some(0));
    assert_eq!(legacy["summary"]["landed_changes"].as_u64(), Some(0));
    assert!(audit["summary"].get("landed_changes").is_none());
    for pointer in ["/summary/verdict", "/verdict/code", "/verdict/status"] {
        assert_eq!(
            audit.pointer(pointer).and_then(JsonValue::as_str),
            Some("ready_to_finish")
        );
        assert_eq!(
            legacy.pointer(pointer).and_then(JsonValue::as_str),
            Some("ready_to_land")
        );
    }
    assert!(audit.get("finish").unwrap().is_null());
    assert!(legacy.get("land").unwrap().is_null());
    assert!(audit.get("land").is_none());
    assert!(legacy.get("finish").is_none());
    assert_eq!(audit["task"]["status"].as_str(), Some("active"));
    assert_eq!(legacy["task"]["status"], audit["task"]["status"]);
    assert_eq!(authority_bytes(directory.path()), before);

    let (status, accepted) = call(
        &router,
        "POST",
        &format!("{root}/task-finish"),
        &json!({"actor_key_index":0,"contract":"task-land-atomic-guarded/v2",
            "idempotency_key":"audit-completed-receipt","task_or_change_ref":task_id,
            "target_branch":"main","mode":"direct",
            "expected_identity":{"repository_index":0,"patchset_id":patchset_id,
                "base_snapshot_id":"SNP-0000000000A1","revision_snapshot_id":"SNP-0000000000A3"}})
        .to_string(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{accepted}");
    let submission = accepted["finish"]["submission_id"].as_str().unwrap();
    let after = authority_bytes(directory.path());
    let (status, audit) = call(
        &router,
        "GET",
        &format!("{audit_path}?vocabulary=canonical"),
        "",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{audit}");
    let (status, legacy) = call(&router, "GET", &audit_path, "").await;
    assert_eq!(status, StatusCode::OK, "{legacy}");
    let changes = audit["changes"].as_array().unwrap();
    let legacy_changes = legacy["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 1);
    assert_eq!(legacy_changes.len(), 1);
    assert_eq!(changes[0]["status"], "finished");
    assert_eq!(legacy_changes[0]["status"], "landed");
    assert_eq!(changes[0]["change_ref"].as_str(), Some(change_ref));
    assert_eq!(legacy_changes[0]["change_ref"].as_str(), Some(change_ref));
    assert_eq!(audit["summary"]["finished_changes"].as_u64(), Some(1));
    assert_eq!(legacy["summary"]["landed_changes"].as_u64(), Some(1));
    assert!(audit["summary"].get("landed_changes").is_none());
    assert!(legacy["summary"].get("finished_changes").is_none());
    for value in [&audit, &legacy] {
        assert_eq!(value["task"]["status"], "completed");
        assert_eq!(value["summary"]["verdict"], "task_completed");
        assert_eq!(value["verdict"]["code"], "task_completed");
        assert_eq!(value["verdict"]["status"], "task_completed");
    }
    let receipt = audit["finish"].as_object().unwrap();
    let legacy_receipt = legacy["land"].as_object().unwrap();
    assert!(audit.get("land").is_none());
    assert!(legacy.get("finish").is_none());
    assert_eq!(receipt["submission_id"].as_str(), Some(submission));
    assert_eq!(legacy_receipt["submission_id"].as_str(), Some(submission));
    assert!(receipt["finish_seq"].as_u64().is_some());
    assert!(legacy_receipt["land_seq"].as_u64().is_some());
    assert_eq!(receipt["finish_seq"], legacy_receipt["land_seq"]);
    assert!(receipt.get("land_seq").is_none());
    assert!(receipt["target_branch_index"].as_u64().is_some());
    assert_eq!(
        receipt["target_branch_index"],
        legacy_receipt["target_line_index"]
    );
    assert!(receipt.get("target_line_index").is_none());
    assert_eq!(receipt["branch_action"], legacy_receipt["line_action"]);
    assert!(receipt.get("line_action").is_none());
    assert_eq!(receipt["result_commit_id"], "CMT-0000000000A3");
    assert_eq!(legacy_receipt["landed_snapshot_id"], "SNP-0000000000A3");
    assert!(receipt["result_json"].is_string());
    assert_eq!(receipt["result_json"], legacy_receipt["result_json"]);
    assert_eq!(authority_bytes(directory.path()), after);
}

#[tokio::test]
async fn canonical_and_legacy_commit_branch_routes_share_one_authority_and_guard() {
    let directory = TestDirectory::new("vcs-http");
    let router = fixture(directory.path());
    let (status, handshake) = call(&router, "GET", "/v1/handshake", "").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        handshake["operational_capabilities"]["vcs_vocabulary_v1"],
        true
    );
    assert_eq!(
        handshake["operational_capabilities"]["task_finish_vocabulary_v1"],
        true
    );
    let root = "/v1/native/repository-authorities/0";
    let (status, current) = call(
        &router,
        "POST",
        &format!("{root}/commits:exists"),
        r#"{"commit_ids":["CMT-0000000000A1","CMT-0000000000FF"]}"#,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{current}");
    assert_eq!(
        current,
        json!({"repo_name":"ait-core","repository_index":0,"checked_commits":2,
        "present":["CMT-0000000000A1"],"missing":["CMT-0000000000FF"]})
    );
    let (_, prior) = call(
        &router,
        "POST",
        &format!("{root}/snapshots:exists"),
        r#"{"snapshot_ids":["SNP-0000000000A1"]}"#,
    )
    .await;
    assert_eq!(
        prior,
        json!({"repo_name":"ait-core","repository_index":0,"checked_snapshots":1,"present":["SNP-0000000000A1"],"missing":[]})
    );
    let (status, branch) = call(
        &router,
        "PUT",
        &format!("{root}/branches/feature/vcs"),
        r#"{"head_commit_id":"CMT-0000000000A1","expected_head_commit_id":null}"#,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{branch}");
    assert_eq!(branch["branch_name"], "feature/vcs");
    assert_eq!(branch["head_commit_id"], "CMT-0000000000A1");
    assert!(branch["branch_id"].as_str().unwrap().starts_with("LNE-"));
    assert!(branch.get("line_name").is_none());
    let (_, legacy) = call(&router, "GET", &format!("{root}/lines/feature/vcs"), "").await;
    assert_eq!(legacy["line_id"], branch["branch_id"]);
    assert_eq!(legacy["line_name"], "feature/vcs");
    assert_eq!(legacy["head_snapshot_id"], "SNP-0000000000A1");
    let (status, read) = call(
        &router,
        "GET",
        &format!("{root}/commits/CMT-0000000000A1"),
        "",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{read}");
    assert_eq!(read["commit_id"], "CMT-0000000000A1");
    assert!(read.get("snapshot_id").is_none());
    let (status, branches) = call(&router, "GET", &format!("{root}/branches"), "").await;
    assert_eq!(status, StatusCode::OK, "{branches}");
    assert!(branches
        .as_array()
        .unwrap()
        .iter()
        .any(|row| row["branch_id"] == branch["branch_id"] && row["branch_name"] == "feature/vcs"));

    let before = authority_bytes(directory.path());
    let (status, stale) = call(
        &router,
        "PUT",
        &format!("{root}/branches/feature/vcs"),
        r#"{"head_commit_id":"CMT-0000000000A1","expected_head_commit_id":"CMT-0000000000A2"}"#,
    )
    .await;
    // The existing direct branch CAS reports stale input as a bad request.
    assert_eq!(status, StatusCode::BAD_REQUEST, "{stale}");
    assert!(stale["error"].as_str().unwrap().contains("head advanced"));
    assert_eq!(authority_bytes(directory.path()), before);
    let (status, governed) = call(
        &router,
        "PUT",
        &format!("{root}/branches/feature/vcs"),
        r#"{"head_commit_id":"CMT-0000000000A2","expected_head_commit_id":"CMT-0000000000A1"}"#,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{governed}");
    assert!(governed["error"]
        .as_str()
        .unwrap()
        .contains("GOVERNED_TARGET_LINE_REQUIRES_LAND"));
    assert_eq!(authority_bytes(directory.path()), before);
    let (status, _) = call(
        &router,
        "PUT",
        &format!("{root}/lines/feature/vcs?vocabulary=canonical"),
        r#"{"head_commit_id":"CMT-0000000000A1"}"#,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        authority_bytes(directory.path()),
        before,
        "idempotent replay must not write"
    );
    let (status, closed) = call(
        &router,
        "POST",
        &format!("{root}/branches/feature/vcs:close"),
        r#"{"status":"archived"}"#,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{closed}");
    assert_eq!(closed["branch_id"], branch["branch_id"]);
    assert_eq!(closed["status"], "archived");
}

#[tokio::test]
async fn canonical_rejections_use_current_vcs_names_without_authority_effects() {
    let directory = TestDirectory::new("vcs-http-diagnostics");
    let router = fixture(directory.path());
    let root = "/v1/native/repository-authorities/0";
    let before = authority_bytes(directory.path());
    for (method, tail, body, status, message) in [
        (
            "GET",
            "commits/CMT-0000000000FF",
            "",
            StatusCode::NOT_FOUND,
            "Unknown Commit",
        ),
        (
            "GET",
            "branches/missing",
            "",
            StatusCode::NOT_FOUND,
            "Unknown Branch",
        ),
        (
            "POST",
            "branches/main:close",
            r#"{"status":3}"#,
            StatusCode::BAD_REQUEST,
            "Branch close payload",
        ),
        (
            "POST",
            "task-finish",
            "{}",
            StatusCode::BAD_REQUEST,
            "Atomic Task Finish requires task_or_change_ref.",
        ),
        (
            "POST",
            "task-land",
            "{}",
            StatusCode::BAD_REQUEST,
            "Atomic Task Finish requires task_or_change_ref.",
        ),
    ] {
        let (actual_status, result) = call(&router, method, &format!("{root}/{tail}"), body).await;
        assert_eq!(actual_status, status, "{tail}: {result}");
        assert!(
            result["error"].as_str().unwrap().contains(message),
            "{tail}: {result}"
        );
        assert_eq!(authority_bytes(directory.path()), before, "{tail}");
    }
}

#[tokio::test]
async fn invalid_vocabulary_and_conditionals_have_no_authority_side_effects() {
    let directory = TestDirectory::new("vcs-http-negative");
    let router = fixture(directory.path());
    let root = "/v1/native/repository-authorities/0";
    let before = authority_bytes(directory.path());
    for (tail, body) in [
        ("branches/new", r#"{"head_snapshot_id":"SNP-0000000000A1"}"#),
        ("lines/new", r#"{"head_commit_id":"CMT-0000000000A1"}"#),
        ("branches/new?vocabulary=commit", r#"{}"#),
        ("branches/new?line_name=x", r#"{}"#),
        ("lines/new?branch_name=x", r#"{}"#),
        ("branches/new?branch_name=x&branch_name=y", r#"{}"#),
        (
            "branches/new",
            r#"{"contract":"ait.runner.native-job.v3","head_snapshot_id":"SNP-0000000000A1"}"#,
        ),
        (
            "branches/new",
            r#"{"contract":"task-land-package-guarded/v1","head_snapshot_id":"SNP-0000000000A1"}"#,
        ),
        (
            "branches/new?vocabulary=canonical&vocabulary=canonical",
            r#"{}"#,
        ),
        (
            "branches/new",
            r#"{"head_commit_id":"CMT-0000000000A1","expected_head_commit_id":7}"#,
        ),
        (
            "branches/new",
            r#"{"head_commit_id":"CMT-0000000000A1","expected_head_commit_id":[]}"#,
        ),
        (
            "branches/new",
            r#"{"head_commit_id":"CMT-0000000000A1","expected_head_commit_id":" "}"#,
        ),
        (
            "branches/new",
            r#"{"head_commit_id":"CMT-0000000000A1","expected_head_commit_id":null,"expected_head_snapshot_id":null}"#,
        ),
        (
            "branches/new",
            r#"{"head_commit_id":"CMT-0000000000A1","expected_head_commit_id":null,"expected_head_commit_id":"CMT-0000000000A2"}"#,
        ),
    ] {
        let (status, error) = call(&router, "PUT", &format!("{root}/{tail}"), body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{tail}: {error}");
        assert_eq!(authority_bytes(directory.path()), before, "{tail}");
    }
    for body in [
        r#"{"line_update":{"line_name":"new","head_snapshot_id":"SNP-0000000000A1","expected_head_snapshot_id":7}}"#,
        r#"{"line_update":{"line_name":"new","head_snapshot_id":"SNP-0000000000A1","expected_head_snapshot_id":[]}}"#,
    ] {
        let (status, error) = call(
            &router,
            "POST",
            &format!("{root}/remote-sync/zstd-bulk/commit"),
            body,
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{error}");
        assert_eq!(authority_bytes(directory.path()), before);
    }
}

#[tokio::test]
async fn canonical_bulk_plan_pull_and_import_project_the_same_commits() {
    let directory = TestDirectory::new("vcs-http-bulk");
    let router = fixture(directory.path());
    let root = "/v1/native/repository-authorities/0/remote-sync/zstd-bulk";
    let before = authority_bytes(directory.path());
    let (status, plan) = call(
        &router, "POST", &format!("{root}/plan?vocabulary=canonical"),
        r#"{"commit_ids":["CMT-0000000000A1","CMT-0000000000FF"],"object_packs":[],"tree_packs":[]}"#,
    ).await;
    assert_eq!(status, StatusCode::OK, "{plan}");
    assert_eq!(
        plan["checked_commit_ids"],
        json!(["CMT-0000000000A1", "CMT-0000000000FF"])
    );
    assert_eq!(plan["present_commit_ids"], json!(["CMT-0000000000A1"]));
    assert_eq!(plan["missing_commit_ids"], json!(["CMT-0000000000FF"]));
    let (status, manifest) = call(
        &router,
        "GET",
        &format!("{root}/import-manifests/CMT-0000000000A1?vocabulary=canonical"),
        "",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{manifest}");
    assert_eq!(manifest["commit_id"], "CMT-0000000000A1");
    assert_eq!(manifest["commits"][0]["commit_id"], "CMT-0000000000A1");
    assert!(manifest.get("snapshots").is_none());
    let (status, pull) = call(
        &router, "POST", &format!("{root}/pull-manifests?vocabulary=canonical"),
        r#"{"contract":"ait.remote_sync.zstd_bulk.pull_manifest.request.v1","head_commit_id":"CMT-0000000000A1","have_commit_ids":[]}"#,
    ).await;
    assert_eq!(status, StatusCode::OK, "{pull}");
    assert_eq!(pull["head_commit_id"], "CMT-0000000000A1");
    assert_eq!(pull["commits"][0]["commit_id"], "CMT-0000000000A1");
    assert_eq!(authority_bytes(directory.path()), before);
}

#[tokio::test]
async fn canonical_head_reads_keep_get_status_and_empty_body() {
    let directory = TestDirectory::new("vcs-http-head");
    let router = fixture(directory.path());
    let before = authority_bytes(directory.path());
    for tail in ["branches", "commits/CMT-0000000000A1"] {
        let response = router
            .clone()
            .oneshot(
                Request::builder()
                    .method("HEAD")
                    .uri(format!("/v1/native/repository-authorities/0/{tail}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK, "{tail}");
        assert!(to_bytes(response.into_body()).await.unwrap().is_empty());
    }
    assert_eq!(authority_bytes(directory.path()), before);
}

#[tokio::test]
async fn package_media_and_finish_contract_keep_branch_validation() {
    let directory = TestDirectory::new("vcs-http-package-context");
    let router = fixture(directory.path());
    let before = authority_bytes(directory.path());
    let mut statuses = Vec::new();
    for (tail, content_type, body) in [
        (
            "branches/media-v1",
            "application/vnd.ait.workflow-package.v1+zstd",
            r#"{"head_snapshot_id":"SNP-0000000000A1"}"#,
        ),
        (
            "branches/media-v2",
            "application/vnd.ait.workflow-package.v2+zstd",
            r#"{"head_snapshot_id":"SNP-0000000000A1"}"#,
        ),
        (
            "branches/nested/task-land",
            "application/json",
            r#"{"contract":"task-land-package-guarded/v1","head_snapshot_id":"SNP-0000000000A1"}"#,
        ),
    ] {
        let response = router
            .clone()
            .oneshot(
                Request::builder()
                    .method("PUT")
                    .uri(format!("/v1/native/repository-authorities/0/{tail}"))
                    .header("content-type", content_type)
                    .body(Body::from(body))
                    .unwrap(),
            )
            .await
            .unwrap();
        statuses.push(response.status());
    }
    assert_eq!(statuses, vec![StatusCode::BAD_REQUEST; 3]);
    assert_eq!(authority_bytes(directory.path()), before);
}

#[tokio::test]
async fn opaque_package_upload_keeps_its_decoder_and_unrelated_routes_keep_encoding() {
    let directory = TestDirectory::new("vcs-http-package");
    let router = fixture(directory.path());
    let before = authority_bytes(directory.path());
    let mut replies = Vec::new();
    for selector in ["", "?vocabulary=canonical"] {
        let response = router.clone().oneshot(Request::builder().method("POST")
            .uri(format!("/v1/native/repository-authorities/0/remote-sync/zstd-bulk/commit{selector}"))
            .header("content-type", "application/vnd.ait.workflow-package.v1+zstd")
            .body(Body::from(vec![0xFF, 0])).unwrap()).await.unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        replies.push(response_json(response).await);
    }
    assert_eq!(replies[0], replies[1]);
    assert!(replies[0]["error"]
        .as_str()
        .unwrap()
        .contains("Package upload requires"));
    let mut finish_replies = Vec::new();
    for route in ["task-land", "task-finish"] {
        for selector in ["", "?vocabulary=canonical"] {
            let (status, reply) = call(
                &router,
                "POST",
                &format!("/v1/native/repository-authorities/0/{route}{selector}"),
                r#"{"contract":"task-land-package-guarded/v1","target_line":"main"}"#,
            )
            .await;
            assert_eq!(status, StatusCode::BAD_REQUEST);
            finish_replies.push(reply);
        }
    }
    assert!(finish_replies
        .iter()
        .all(|reply| reply == &finish_replies[0]));
    assert!(
        finish_replies[0]["error"]
            .as_str()
            .unwrap()
            .contains("expected_identity"),
        "{}",
        finish_replies[0]
    );
    let (status, _) = call(&router, "GET", "/healthz?vocabulary=unsupported", "").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(authority_bytes(directory.path()), before);
}
