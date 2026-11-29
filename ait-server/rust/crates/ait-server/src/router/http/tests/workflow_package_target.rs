use super::*;
use ait_server_core::foundation::remote_binary_db::{
    BinaryDb, BinaryDbCommandScope, BinaryDbWriteTxn,
};
use ait_server_core::foundation::server_content_binary_db::{
    server_line_id_from_index, ServerBinaryLineCodec, ServerBinaryLineRecord,
};
use std::collections::BTreeSet;

async fn branch_fixture(root: &FsPath) -> (ServerState, Router, JsonValue, JsonValue) {
    let (state, app, raw, hash) = fixture(root).await;
    let package = ait_server_core::foundation::workflow_package::WorkflowPackage::unpack(
        &raw,
        &root.join("target-inputs"),
        1,
        &hash,
        usize::MAX,
    )
    .unwrap();
    let mut manifest = serde_json::to_value(package.manifest).unwrap();
    manifest["target_line"] = json!("branch-a");
    manifest["author_mode"] = json!("ai_only_experimental");
    let members = BTreeMap::from([(
        format!("trees/{PACK}"),
        fs::read(root.join("fixture-tree.zstpack")).unwrap(),
    )]);
    let (raw, hash) = archive(&manifest, &members);
    let (_, db) = state.operational_binary.repository_db(1).unwrap();
    let lines = ServerBinaryDbLineStore::<_, 1>::new(db);
    let target = lines.create_line("branch-a", 1, 101).unwrap();
    lines.create_line("branch-b", 1, 102).unwrap();
    let (status, response) = upload(&app, &raw, &hash, None).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{response}");
    let mut seal = response["expected_identity"].clone();
    assert_eq!(
        seal.as_object().unwrap().len(),
        5,
        "transition CLI response stays unchanged"
    );
    seal["target_line"] = json!("branch-a");
    seal["target_line_id"] = json!(server_line_id_from_index(target).unwrap());
    complete(&app, seal["worker_job_index"].as_u64().unwrap(), "pass").await;
    attest(&app, &seal, "ai_only_experimental").await;
    review(&app, &seal, "branch-summary", "code_review_summary").await;
    review(&app, &seal, "branch-task-approved", "task_approve").await;
    (state, app, seal, manifest)
}

fn branch_finish(seal: &JsonValue) -> JsonValue {
    let mut request = finish_request(seal);
    request["target_line"] = json!("branch-a");
    request
}

fn line_head(state: &ServerState, name: &str) -> Option<u32> {
    let (_, db) = state.operational_binary.repository_db(1).unwrap();
    let read = BinaryDbReadTxn::new(&db);
    ServerBinaryDbLineStore::<_, 1>::new(db.clone())
        .line_by_name(&read, name)
        .unwrap()
        .unwrap()
        .1
        .head_snapshot_index()
}

fn public_line_bytes(state: &ServerState) -> BTreeMap<String, Vec<u8>> {
    let (_, db) = state.operational_binary.repository_db(1).unwrap();
    let path = db
        .resolve_record_path(&ServerBinaryLineCodec::<1>::record_file())
        .unwrap();
    fs::read_dir(path.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.extension()
                .is_some_and(|ext| ext == "bin" || ext == "idx")
        })
        .map(|path| {
            (
                path.file_name().unwrap().to_string_lossy().into_owned(),
                fs::read(path).unwrap(),
            )
        })
        .collect()
}

#[tokio::test]
async fn public_initialized_lines_reject_head_changes_and_keep_exact_capture_content_only() {
    let root = TestDirectory::new("public-line-authority");
    let (state, app, _, _) = fixture(root.path()).await;
    let (status, task) = call(&app, "POST", &format!("{ROUTE}/tasks"), Some(json!({"actor_key_index":0,"title":"Exact capture","intent":"Capture without public target advancement"}))).await;
    assert!(status.is_success(), "{task}");
    let task_id = task["task_id"].as_str().unwrap();
    let authoring_line = format!("feature/{}", task_id.to_ascii_lowercase());
    let (_, db) = state.operational_binary.repository_db(1).unwrap();
    let lines = ServerBinaryDbLineStore::<_, 1>::new(db);
    lines.create_line("branch-a", 1, 101).unwrap();
    lines.create_line(&authoring_line, 1, 102).unwrap();
    let (status, value) = call(&app, "POST", &format!("{ROUTE}/remote-sync/zstd-bulk/commit"), Some(json!({"actor_key_index":0,"contract":"ait.remote_sync.zstd_bulk.commit.v1","snapshots":[snapshot(REVISION,Some(BASE),200)]}))).await;
    assert!(status.is_success(), "{value}");
    for name in ["main", "branch-a", authoring_line.as_str()] {
        let before = public_line_bytes(&state);
        for requested in [json!(REVISION), JsonValue::Null] {
            let (status, value) = call(
                &app,
                "PUT",
                &format!("{ROUTE}/lines/{name}"),
                Some(json!({"head_snapshot_id":requested,"expected_head_snapshot_id":BASE})),
            )
            .await;
            assert_eq!(status, StatusCode::CONFLICT, "{value}");
            assert!(
                value
                    .to_string()
                    .contains("GOVERNED_TARGET_LINE_REQUIRES_LAND"),
                "{value}"
            );
            assert_eq!(public_line_bytes(&state), before);
        }
        let (status, value) = call(
            &app,
            "PUT",
            &format!("{ROUTE}/lines/{name}"),
            Some(json!({"head_snapshot_id":BASE,"expected_head_snapshot_id":BASE})),
        )
        .await;
        assert!(status.is_success(), "{value}");
        assert_eq!(public_line_bytes(&state), before);
        let (status, value) = call(&app, "POST", &format!("{ROUTE}/remote-sync/zstd-bulk/commit"), Some(json!({"actor_key_index":0,"contract":"ait.remote_sync.zstd_bulk.commit.v1","snapshots":[snapshot("SNP-00000000CA00",Some(BASE),300)],"line_update":{"line_name":name,"head_snapshot_id":"SNP-00000000CA00","expected_head_snapshot_id":BASE}}))).await;
        assert_eq!(status, StatusCode::CONFLICT, "{value}");
        assert!(
            value
                .to_string()
                .contains("GOVERNED_TARGET_LINE_REQUIRES_LAND"),
            "{value}"
        );
        assert_eq!(public_line_bytes(&state), before);
    }

    let mut captured = snapshot("SNP-00000000CA01", Some(BASE), 301);
    captured["line_name"] = json!(authoring_line);
    let capture = json!({"actor_key_index":0,"contract":"ait.remote_sync.zstd_bulk.capture.v1","snapshots":[captured],"line_update":null,
        "capture_binding":{"contract":"ait.snapshot_capture_binding.v2","repository_index":1,"snapshot_id":"SNP-00000000CA01","task_id":task_id,"change_ref":null,"line_name":authoring_line}});
    let (status, value) = call(
        &app,
        "POST",
        &format!("{ROUTE}/remote-sync/zstd-bulk/commit"),
        Some(capture.clone()),
    )
    .await;
    assert!(status.is_success(), "{value}");
    let (status, saved) = call(
        &app,
        "GET",
        &format!("{ROUTE}/snapshots/SNP-00000000CA01"),
        None,
    )
    .await;
    assert!(status.is_success(), "{saved}");
    assert_eq!(saved["capture_binding"]["task_id"], task_id);
    assert!(saved["capture_binding"]["change_ref"].is_null());
    let before = public_line_bytes(&state);
    let (status, value) = call(
        &app,
        "POST",
        &format!("{ROUTE}/remote-sync/zstd-bulk/commit"),
        Some(capture),
    )
    .await;
    assert!(status.is_success(), "{value}");
    assert_eq!(public_line_bytes(&state), before);
    for name in ["main", "branch-a", authoring_line.as_str()] {
        assert_eq!(line_head(&state, name), Some(0));
    }
}

async fn advance_line(state: &ServerState, app: &Router, name: &str, id: &str, parent: &str) {
    let content = json!({"contract":"ait.remote_sync.zstd_bulk.commit.v1","actor_key_index":0,
        "object_packs":[],"tree_packs":[],"blob_locators":[],"tree_locators":[],
        "snapshots":[snapshot(id, Some(parent), 400)]});
    let (status, result) = call(
        app,
        "POST",
        &format!("{ROUTE}/remote-sync/zstd-bulk/commit"),
        Some(content),
    )
    .await;
    assert!(status.is_success(), "{result}");
    let (_, db) = state.operational_binary.repository_db(1).unwrap();
    let read = BinaryDbReadTxn::new(&db);
    let index = ait_server_core::foundation::server_content_binary_db::ServerBinaryDbSnapshotStore::<_, 1>::new(db.clone())
        .snapshot_by_id(&read, id).unwrap().unwrap().0;
    drop(read);
    ServerBinaryDbLineStore::<_, 1>::new(db)
        .set_line_head(name, index + 1, 401)
        .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sealed_branch_rejects_redirects_then_finishes_and_replays_on_original_target() {
    let root = TestDirectory::new("sealed-branch-finish");
    let (state, app, seal, _) = branch_fixture(root.path()).await;
    let (_, observed) = read_selection(
        &app,
        &format!("{ROUTE}/worker-jobs/{}", seal["worker_job_index"]),
    )
    .await;
    assert_eq!(
        observed["package_execution"]["sealed_selection"],
        json!({
            "target_line":"branch-a","target_line_id":seal["target_line_id"],
            "source_members":[{"local_task_id":"LSET-0001","changes":[],
                "snapshots":[{"snapshot_id":REVISION,"local_change_ref":null}]}]
        })
    );
    let mut redirected = branch_finish(&seal);
    redirected["target_line"] = json!("main");
    let mut wrong_id = branch_finish(&seal);
    wrong_id["expected_identity"]["target_line_id"] = json!("LNE-00000001");
    let mut resealed_redirect = branch_finish(&seal);
    resealed_redirect["target_line"] = json!("branch-b");
    resealed_redirect["expected_identity"]["target_line"] = json!("branch-b");
    resealed_redirect["expected_identity"]["target_line_id"] = json!("LNE-00000003");
    let mut targetless = branch_finish(&seal);
    targetless["expected_identity"]
        .as_object_mut()
        .unwrap()
        .remove("target_line");
    targetless["expected_identity"]
        .as_object_mut()
        .unwrap()
        .remove("target_line_id");
    for request in [redirected, wrong_id, resealed_redirect, targetless] {
        let (status, result) =
            call(&app, "POST", &format!("{ROUTE}/task-land"), Some(request)).await;
        assert!(status.is_client_error(), "{result}");
        assert_eq!(line_head(&state, "main"), Some(0));
        assert_eq!(line_head(&state, "branch-a"), Some(0));
        assert_eq!(line_head(&state, "branch-b"), Some(0));
    }
    advance_line(&state, &app, "branch-b", PEER, BASE).await;
    let other_head = line_head(&state, "branch-b");
    // Authoring Line is main; only the sealed branch is the application target.
    let request = branch_finish(&seal);
    let (status, result) = call(
        &app,
        "POST",
        &format!("{ROUTE}/task-land"),
        Some(request.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{result}");
    assert_eq!(result["expected_identity"].as_object().unwrap().len(), 5);
    assert_eq!(line_head(&state, "main"), Some(0));
    assert_eq!(line_head(&state, "branch-b"), other_head);
    assert_ne!(line_head(&state, "branch-a"), Some(0));
    let (_, db) = state.operational_binary.repository_db(1).unwrap();
    let count = db.record_count(WorkflowBinaryV0Codec::land_file()).unwrap();
    advance_line(&state, &app, "branch-a", ORIGINAL_TASK, REVISION).await;
    let later_head = line_head(&state, "branch-a");
    let (status, retry) = call(
        &app,
        "POST",
        &format!("{ROUTE}/task-land"),
        Some(request.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{retry}");
    assert_eq!(retry["submission_id"], result["submission_id"]);
    assert_eq!(line_head(&state, "branch-a"), later_head);
    assert_eq!(
        db.record_count(WorkflowBinaryV0Codec::land_file()).unwrap(),
        count
    );
    drop(db);
    drop(app);
    drop(state);
    let runtime = Arc::new(
        OperationalBinaryRuntime::open_generation(
            root.path().join("generation"),
            root.path().join("runtime-worker-leases.bin"),
            60,
            15,
        )
        .unwrap(),
    );
    let state = state_from_operational(runtime);
    let app = build_router_with_state(state.clone());
    let mut redirected = request.clone();
    redirected["target_line"] = json!("main");
    redirected["expected_identity"]["target_line"] = json!("main");
    redirected["expected_identity"]["target_line_id"] = json!("LNE-00000001");
    let (status, rejected) = call(
        &app,
        "POST",
        &format!("{ROUTE}/task-land"),
        Some(redirected),
    )
    .await;
    assert!(status.is_client_error(), "{rejected}");
    let (status, recovered) =
        call(&app, "POST", &format!("{ROUTE}/task-land"), Some(request)).await;
    assert_eq!(status, StatusCode::OK, "{recovered}");
    assert_native_retry(&recovered, &result);
    assert_eq!(line_head(&state, "branch-a"), later_head);
    assert_eq!(line_head(&state, "main"), Some(0));
    let (_, db) = state.operational_binary.repository_db(1).unwrap();
    assert_eq!(
        db.record_count(WorkflowBinaryV0Codec::land_file()).unwrap(),
        count
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn prepared_branch_rejects_archive_delete_and_same_name_replacement() {
    for change in ["archive", "rename", "delete", "replace", "stale"] {
        let root = TestDirectory::new(&format!("sealed-branch-{change}"));
        let (state, app, seal, _) = branch_fixture(root.path()).await;
        let (_, db) = state.operational_binary.repository_db(1).unwrap();
        let lines = ServerBinaryDbLineStore::<_, 1>::new(db.clone());
        if change == "archive" {
            lines.archive_line("branch-a", 300).unwrap();
        } else if change == "stale" {
            advance_line(&state, &app, "branch-a", PEER, BASE).await;
        } else {
            let read = BinaryDbReadTxn::new(&db);
            let (index, mut record) = lines.line_by_name(&read, "branch-a").unwrap().unwrap();
            drop(read);
            let mut tx =
                BinaryDbWriteTxn::begin_serving(&db, BinaryDbCommandScope::ServerContent).unwrap();
            if change == "rename" {
                let range = tx
                    .append_payload(ServerBinaryLineCodec::<1>::payload_file(), b"renamed-a")
                    .unwrap();
                record.line_name_len = 9;
                record.line_name_offset = range.payload_offset;
                tx.append_index_candidate(ServerBinaryLineCodec::<1>::name_index(),
                    &ait_server_core::foundation::server_content_binary_db::server_line_name_hash64(b"renamed-a").to_le_bytes(), index).unwrap();
            } else {
                record.line_meta |= ServerBinaryLineRecord::META_TOMBSTONE;
            }
            tx.overwrite_record(
                ServerBinaryLineCodec::<1>::record_file(),
                index,
                &ServerBinaryLineCodec::<1>::encode_record(&record).unwrap(),
            )
            .unwrap();
            tx.commit().unwrap();
            if change == "replace" {
                lines.create_line("branch-a", 1, 301).unwrap();
            }
        }
        let (_, observed) = read_selection(
            &app,
            &format!("{ROUTE}/worker-jobs/{}", seal["worker_job_index"]),
        )
        .await;
        // This reports the original prepared pair, including after a rename,
        // replacement or head move. It never grants authority to finish.
        assert_eq!(
            observed["package_execution"]["sealed_selection"]["target_line"],
            "branch-a"
        );
        assert_eq!(
            observed["package_execution"]["sealed_selection"]["target_line_id"],
            seal["target_line_id"]
        );
        let (status, result) = call(
            &app,
            "POST",
            &format!("{ROUTE}/task-land"),
            Some(branch_finish(&seal)),
        )
        .await;
        assert!(status.is_client_error(), "{change}: {result}");
        assert_eq!(line_head(&state, "main"), Some(0));
        assert_eq!(
            db.record_count(WorkflowBinaryV0Codec::land_file()).unwrap(),
            0
        );
        if change == "archive" {
            let mut abandon = json!({"contract":"workflow-package-abandon/v1","actor_key_index":0,
                "expected_identity":seal,"idempotency_key":format!("workflow-package-abandon:{}:{}",seal["package_hash"].as_str().unwrap(),seal["worker_job_index"].as_u64().unwrap())});
            let path = format!("{ROUTE}/worker-jobs/{}", seal["worker_job_index"]);
            let mut wrong = abandon.clone();
            wrong["expected_identity"]["target_line_id"] = json!("LNE-00000001");
            let (status, result) = call(&app, "POST", &path, Some(wrong)).await;
            assert!(status.is_client_error(), "{result}");
            let (status, result) = call(&app, "POST", &path, Some(abandon.clone())).await;
            assert_eq!(status, StatusCode::OK, "{result}");
            assert_eq!(result["state"], "abandoned");
            let (status, replay) = call(&app, "POST", &path, Some(abandon.clone())).await;
            assert_eq!(status, StatusCode::OK, "{replay}");
            assert_eq!(replay, result);
            abandon["expected_identity"]["target_line_id"] = json!("LNE-00000001");
            assert!(call(&app, "POST", &path, Some(abandon))
                .await
                .0
                .is_client_error());
            let (status, job) = call(&app, "GET", &path, None).await;
            assert_eq!(status, StatusCode::OK, "{job}");
            assert!(job["package_execution"].is_null(), "{job}");
        }
    }
}

fn source_entry(task: u32, base: &str, revision: &str, time: u64) -> JsonValue {
    json!({"local_task_id":format!("LSET-{task:04}"),"expected_remote_task_id":null,
        "task":{"title":format!("Source {task}"),"intent":"Preserve the original completed source"},
        "pre_land_target_snapshot_id":base,"landed_snapshot_id":revision,"landed_at_s":time+1,
        "changes":[],"snapshots":[{"snapshot_id":revision,"created_at_s":time,"local_change_ref":null}]})
}

fn batch_manifest(
    template: &JsonValue,
    target: &str,
    entries: Vec<JsonValue>,
    snapshots: Vec<JsonValue>,
) -> JsonValue {
    let mut manifest = template.clone();
    manifest["target_line"] = json!(target);
    manifest["author_mode"] = json!("ai_only_experimental");
    manifest["base_snapshot_id"] = entries[0]["pre_land_target_snapshot_id"].clone();
    manifest["revision_snapshot_id"] = entries.last().unwrap()["landed_snapshot_id"].clone();
    manifest["history_entries"] = json!(entries);
    manifest["content"]["snapshots"] = json!(snapshots);
    manifest
}

async fn prepare_batch(
    app: &Router,
    manifest: &JsonValue,
    members: &BTreeMap<String, Vec<u8>>,
    line_id: &str,
) -> JsonValue {
    let (raw, hash) = archive(manifest, members);
    let (status, prepared) = upload(app, &raw, &hash, None).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{prepared}");
    let mut seal = prepared["expected_identity"].clone();
    seal["target_line"] = manifest["target_line"].clone();
    seal["target_line_id"] = json!(line_id);
    seal
}

async fn qualify_batch(app: &Router, seal: &JsonValue) {
    complete(app, seal["worker_job_index"].as_u64().unwrap(), "pass").await;
    attest(app, seal, "ai_only_experimental").await;
    review(app, seal, "summary", "code_review_summary").await;
    review(app, seal, "approved", "task_approve").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn successive_branch_packages_then_explicit_main_integration_preserve_both_lines() {
    const INTEGRATION: &str = "SNP-000000000008";
    const MAIN_NEXT: &str = "SNP-000000000009";
    const MAIN_FINAL: &str = "SNP-00000000000A";
    let root = TestDirectory::new("branch-successive-integration");
    let (state, app, raw, hash) = fixture(root.path()).await;
    let package = ait_server_core::foundation::workflow_package::WorkflowPackage::unpack(
        &raw,
        &root.path().join("integration-inputs"),
        1,
        &hash,
        usize::MAX,
    )
    .unwrap();
    let template = serde_json::to_value(package.manifest).unwrap();
    let (_, db) = state.operational_binary.repository_db(1).unwrap();
    let lines = ServerBinaryDbLineStore::<_, 1>::new(db.clone());
    let branch = lines.create_line("branch-a", 1, 101).unwrap();
    lines.create_line("branch-b", 1, 102).unwrap();
    let branch_id = server_line_id_from_index(branch).unwrap();
    let members = BTreeMap::from([(
        format!("trees/{PACK}"),
        fs::read(root.path().join("fixture-tree.zstpack")).unwrap(),
    )]);
    let mut accepted_branches = Vec::new();
    for rows in [
        [(1, BASE, REVISION, 200), (2, REVISION, ORIGINAL_TASK, 300)],
        [
            (3, ORIGINAL_TASK, ORIGINAL_CHANGE, 400),
            (4, ORIGINAL_CHANGE, TESTED_TASK, 500),
        ],
    ] {
        let manifest = batch_manifest(
            &template,
            "branch-a",
            rows.iter()
                .map(|&(task, base, revision, time)| source_entry(task, base, revision, time))
                .collect(),
            rows.iter()
                .map(|&(_, base, revision, time)| snapshot(revision, Some(base), time))
                .collect(),
        );
        let seal = prepare_batch(&app, &manifest, &members, &branch_id).await;
        qualify_batch(&app, &seal).await;
        let (status, result) = call(
            &app,
            "POST",
            &format!("{ROUTE}/task-land"),
            Some(branch_finish(&seal)),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{result}");
        assert_eq!(result["entries"].as_array().unwrap().len(), 2);
        assert_eq!(line_head(&state, "main"), Some(0));
        accepted_branches.push((seal, result));
    }
    let read = BinaryDbReadTxn::new(&db);
    let original_records = [
        WorkflowBinaryV0Codec::task_file(),
        WorkflowBinaryV0Codec::patchset_file(),
        WorkflowBinaryV0Codec::snapshot_link_file(),
        WorkflowBinaryV0Codec::land_file(),
    ]
    .into_iter()
    .map(|file| {
        let rows = (0..read.record_count(file.clone()).unwrap())
            .map(|index| read.read_record(file.clone(), index).unwrap())
            .collect::<Vec<_>>();
        (file, rows)
    })
    .collect::<Vec<_>>();
    drop(read);
    let (_, pinned) = call(
        &app,
        "GET",
        &format!("{ROUTE}/snapshots/{TESTED_TASK}"),
        None,
    )
    .await;
    let mut integration = snapshot(INTEGRATION, Some(BASE), 700);
    integration["parent_snapshot_ids"] = json!([BASE, TESTED_TASK]);
    let main = batch_manifest(
        &template,
        "main",
        vec![
            source_entry(6, BASE, INTEGRATION, 700),
            source_entry(7, INTEGRATION, MAIN_NEXT, 800),
            source_entry(8, MAIN_NEXT, MAIN_FINAL, 900),
        ],
        vec![
            integration,
            snapshot(MAIN_NEXT, Some(INTEGRATION), 800),
            snapshot(MAIN_FINAL, Some(MAIN_NEXT), 900),
        ],
    );

    // Content alone cannot introduce an unpublished A owner. It must not be
    // silently reassigned to the integration Task or given a main receipt.
    let mut unmapped = main.clone();
    unmapped["content"]["snapshots"]
        .as_array_mut()
        .unwrap()
        .insert(0, snapshot(TESTED_CHANGE, Some(TESTED_TASK), 600));
    unmapped["content"]["snapshots"][1]["parent_snapshot_ids"] = json!([BASE, TESTED_CHANGE]);
    let before = counts(&state);
    let (raw, hash) = archive(&unmapped, &members);
    let (status, result) = upload(&app, &raw, &hash, None).await;
    assert!(status.is_client_error(), "{result}");
    assert!(
        result.to_string().contains("UNMAPPED_INTEGRATION_SOURCE"),
        "{result}"
    );
    assert_eq!(counts(&state), before);

    let main_seal = prepare_batch(&app, &main, &members, "LNE-00000001").await;
    let sealed = main_seal.clone();
    let (status, result) = finish(&app, &main_seal).await;
    assert!(status.is_client_error(), "{result}");
    // Later A acceptance has its own source and CI. The main candidate retains
    // the exact previously pinned A parent and its own Job/hash/target.
    let later_a = batch_manifest(
        &template,
        "branch-a",
        vec![source_entry(5, TESTED_TASK, TESTED_CHANGE, 600)],
        vec![snapshot(TESTED_CHANGE, Some(TESTED_TASK), 600)],
    );
    let later_seal = prepare_batch(&app, &later_a, &members, &branch_id).await;
    qualify_batch(&app, &later_seal).await;
    let (status, result) = call(
        &app,
        "POST",
        &format!("{ROUTE}/task-land"),
        Some(branch_finish(&later_seal)),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{result}");
    let branch_head = line_head(&state, "branch-a");
    assert_eq!(main_seal, sealed);
    assert_ne!(
        main_seal["worker_job_index"],
        later_seal["worker_job_index"]
    );
    complete(
        &app,
        main_seal["worker_job_index"].as_u64().unwrap(),
        "pass",
    )
    .await;
    attest(&app, &main_seal, "ai_only_experimental").await;
    let (status, result) = finish(&app, &main_seal).await;
    assert!(status.is_client_error(), "{result}");
    review(&app, &main_seal, "summary", "code_review_summary").await;
    review(&app, &main_seal, "approved", "task_approve").await;
    let (status, result) = finish(&app, &main_seal).await;
    assert_eq!(status, StatusCode::OK, "{result}");
    assert_eq!(result["entries"].as_array().unwrap().len(), 3);
    let mapped = result["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["remote_task_id"].as_str().unwrap())
        .collect::<BTreeSet<_>>();
    assert_eq!(mapped.len(), 3);
    for (seal, accepted) in accepted_branches {
        assert!(accepted["entries"]
            .as_array()
            .unwrap()
            .iter()
            .all(|entry| !mapped.contains(entry["remote_task_id"].as_str().unwrap())));
        let (status, replayed) = call(
            &app,
            "POST",
            &format!("{ROUTE}/task-land"),
            Some(branch_finish(&seal)),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{replayed}");
        assert_native_retry(&replayed, &accepted);
    }
    let (_, retained) = call(
        &app,
        "GET",
        &format!("{ROUTE}/snapshots/{TESTED_TASK}"),
        None,
    )
    .await;
    assert_eq!(retained, pinned);
    for (id, parents, entry) in [
        (INTEGRATION, json!([BASE, TESTED_TASK]), 0),
        (MAIN_NEXT, json!([INTEGRATION]), 1),
        (MAIN_FINAL, json!([MAIN_NEXT]), 2),
    ] {
        let (status, projected) = call(&app, "GET", &format!("{ROUTE}/snapshots/{id}"), None).await;
        assert_eq!(status, StatusCode::OK, "{projected}");
        assert_eq!(projected["parent_snapshot_ids"], parents);
        assert_eq!(
            projected["workflow_owner"]["task_id"],
            result["entries"][entry]["remote_task_id"]
        );
    }
    assert_eq!(line_head(&state, "branch-a"), branch_head);
    assert_eq!(line_head(&state, "branch-b"), Some(0));
    let read = BinaryDbReadTxn::new(&db);
    for (file, rows) in original_records {
        for (index, row) in rows.into_iter().enumerate() {
            assert_eq!(read.read_record(file.clone(), index as u32).unwrap(), row);
        }
    }
    assert_eq!(
        read.record_count(WorkflowBinaryV0Codec::task_file())
            .unwrap(),
        8
    );
    assert_eq!(
        read.record_count(WorkflowBinaryV0Codec::snapshot_link_file())
            .unwrap(),
        8
    );
    assert_eq!(
        read.record_count(WorkflowBinaryV0Codec::land_file())
            .unwrap(),
        4
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn branch_reset_retains_original_resources_and_requires_explicit_new_ci_and_review() {
    let root = TestDirectory::new("branch-reset-explicit-replacement");
    let (state, app, original, manifest) = branch_fixture(root.path()).await;
    let old_job = original["worker_job_index"].as_u64().unwrap();
    let hash = original["package_hash"].as_str().unwrap().to_owned();
    drop(app);
    drop(state);
    let reopened = Arc::new(
        OperationalBinaryRuntime::open_generation(
            root.path().join("generation"),
            root.path().join("runtime-worker-leases.bin"),
            60,
            15,
        )
        .unwrap(),
    );
    let state = state_from_operational(reopened);
    let app = build_router_with_state(state.clone());
    let before = state
        .operational_binary
        .list_worker_jobs(1, None, 100)
        .unwrap()["count"]
        .clone();
    let (status, retained) = upload(&app, &[], &hash, Some(old_job as u32)).await;
    assert!(status.is_client_error(), "{retained}");
    assert!(
        retained.to_string().contains("TARGET_BINDING_UNAVAILABLE"),
        "{retained}"
    );
    assert_eq!(
        state
            .operational_binary
            .list_worker_jobs(1, None, 100)
            .unwrap()["count"],
        before
    );
    let original_path = root
        .path()
        .join("workflow-packages/generation/1")
        .join(&hash)
        .join(old_job.to_string());
    assert!(original_path.join("package.zst").is_file());
    let members = BTreeMap::from([(
        format!("trees/{PACK}"),
        fs::read(root.path().join("fixture-tree.zstpack")).unwrap(),
    )]);
    let (raw, replacement_hash) = archive(&manifest, &members);
    assert_eq!(replacement_hash, hash);
    let (status, prepared) = upload(&app, &raw, &hash, None).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{prepared}");
    let mut replacement = prepared["expected_identity"].clone();
    replacement["target_line"] = original["target_line"].clone();
    replacement["target_line_id"] = original["target_line_id"].clone();
    let new_job = replacement["worker_job_index"].as_u64().unwrap();
    assert_ne!(new_job, old_job);
    let (status, result) = call(
        &app,
        "POST",
        &format!("{ROUTE}/task-land"),
        Some(branch_finish(&replacement)),
    )
    .await;
    assert!(status.is_client_error(), "{result}");
    complete(&app, new_job, "pass").await;
    let (status, result) = call(
        &app,
        "POST",
        &format!("{ROUTE}/task-land"),
        Some(branch_finish(&replacement)),
    )
    .await;
    assert!(status.is_client_error(), "{result}");
    attest(&app, &replacement, "ai_only_experimental").await;
    review(&app, &replacement, "fresh-summary", "code_review_summary").await;
    review(&app, &replacement, "fresh-approval", "task_approve").await;
    let (status, result) = call(
        &app,
        "POST",
        &format!("{ROUTE}/task-land"),
        Some(branch_finish(&replacement)),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{result}");
    assert!(
        original_path.join("package.zst").is_file(),
        "fresh preparation does not adopt orphaned original resources"
    );
    assert_eq!(line_head(&state, "main"), Some(0));
}
