use super::*;
use ait_server_core::foundation::server_content_binary_db::server_line_id_from_index;
use ait_server_core::foundation::workflow_package::WorkflowPackage;
use ait_server_core::foundation::workflow_package_contract::{
    parse_package_hash, PACKAGE_V2_CONTENT_TYPE, PACKAGE_V2_MANIFEST_CONTRACT,
    PACKAGE_V2_RUNNER_CONTRACT,
};

const SIDE: &str = "SNP-000000000003";
const MERGE: &str = "SNP-000000000004";
const FINAL: &str = "SNP-000000000005";
const UNRELATED: &str = "SNP-000000000006";
const REPLAYED: &str = "SNP-000000000007";
const V3: &str = "ait.runner.native-job.v3";

struct MixedFixture {
    state: ServerState,
    app: Router,
    manifest: JsonValue,
    members: BTreeMap<String, Vec<u8>>,
    v1: Vec<u8>,
    v1_hash: String,
    alpha: u32,
}

impl MixedFixture {
    async fn new(root: &FsPath) -> Self {
        let (state, app, v1, v1_hash) = fixture(root).await;
        let mut manifest = serde_json::to_value(
            WorkflowPackage::read_sealed_manifest(
                &v1,
                parse_package_hash(&v1_hash).unwrap(),
                1,
                usize::MAX,
            )
            .unwrap(),
        )
        .unwrap();
        let mut side = receipt("LSET-0002", BASE, SIDE, 201);
        side["changes"] = json!([{"local_change_id":"C-01","local_change_ref":"LSET-0002/C-01",
            "expected_remote_change_ref":null,"change":{"title":"Alpha change","base_line":"alpha","fork_snapshot_id":BASE}}]);
        side["snapshots"][0]["local_change_ref"] = json!("LSET-0002/C-01");
        let mut merge = snapshot(MERGE, Some(BASE), 202);
        merge["parent_snapshot_ids"] = json!([BASE, SIDE]);
        manifest["contract"] = json!(PACKAGE_V2_MANIFEST_CONTRACT);
        manifest["author_mode"] = json!("ai_only_experimental");
        manifest["revision_snapshot_id"] = json!(FINAL);
        manifest["history_entries"] = json!([
            receipt("LSET-0003", BASE, MERGE, 202),
            receipt("LSET-0004", MERGE, FINAL, 203)
        ]);
        manifest["side_history"] = json!([{
            "local_line_index":0,"local_line_name":"alpha","history_entries":[side]
        }]);
        manifest["content"]["snapshots"] = json!([
            snapshot(SIDE, Some(BASE), 201),
            merge,
            snapshot(FINAL, Some(MERGE), 203)
        ]);
        let members = BTreeMap::from([(
            format!("trees/{PACK}"),
            fs::read(root.join("fixture-tree.zstpack")).unwrap(),
        )]);
        let (_, db) = state.operational_binary.repository_db(1).unwrap();
        let alpha = ServerBinaryDbLineStore::<_, 1>::new(db)
            .create_line("alpha", 1, 101)
            .unwrap();
        Self {
            state,
            app,
            manifest,
            members,
            v1,
            v1_hash,
            alpha,
        }
    }

    async fn prepare(&self) -> (Vec<u8>, String, JsonValue) {
        let (raw, hash) = archive(&self.manifest, &self.members);
        let (status, ready) =
            upload_media(&self.app, &raw, &hash, None, PACKAGE_V2_CONTENT_TYPE).await;
        assert_eq!(status, StatusCode::ACCEPTED, "{ready}");
        (raw, hash, ready["expected_identity"].clone())
    }
}

fn receipt(task: &str, pre: &str, result_commit: &str, time: u64) -> JsonValue {
    json!({"local_task_id":task,"expected_remote_task_id":null,
        "task":{"title":format!("Source {task}"),"intent":"Publish exact mixed history"},
        "pre_land_target_snapshot_id":pre,"landed_snapshot_id":result_commit,"landed_at_s":time + 10,
        "changes":[],"snapshots":[{"snapshot_id":result_commit,"created_at_s":time,"local_change_ref":null}]})
}

async fn claim(app: &Router, job: u64, contracts: &[&str]) -> (StatusCode, JsonValue) {
    call(
        app,
        "POST",
        &format!("{ROUTE}/worker-jobs/{job}:claim"),
        Some(json!({"accepted_runtime_contracts":contracts})),
    )
    .await
}

async fn download(
    app: &Router,
    job: u64,
    hash: &str,
    media: &str,
    claimed: &JsonValue,
) -> Response {
    let request = Request::builder()
        .uri(format!("{ROUTE}/worker-jobs/{job}"))
        .header("accept", media)
        .header("x-ait-package-sha256", hash)
        .header(
            "x-ait-worker-attempt-count",
            claimed["attempt_count"].as_u64().unwrap().to_string(),
        )
        .header(
            "x-ait-worker-lease-token",
            claimed["lease_token"].as_str().unwrap(),
        )
        .body(Body::empty())
        .unwrap();
    app.clone().oneshot(request).await.unwrap()
}

async fn approve(app: &Router, identity: &JsonValue) {
    attest(app, identity, "ai_only_experimental").await;
    review(app, identity, "summary", "code_review_summary").await;
    review(app, identity, "task", "task_approve").await;
}

#[tokio::test]
async fn mixed_package_negotiates_exact_bytes_and_only_applies_its_main_finish() {
    let root = TestDirectory::new("mixed-package-acceptance");
    let f = MixedFixture::new(root.path()).await;
    let (raw, hash, identity) = f.prepare().await;
    let job = identity["worker_job_index"].as_u64().unwrap();
    let (status, refused) = claim(&f.app, job, &[V3]).await;
    assert!(!status.is_success(), "{refused}");
    let (_, queued) = call(&f.app, "GET", &format!("{ROUTE}/worker-jobs/{job}"), None).await;
    assert_eq!(queued["job"]["attempt_count"], 0);
    assert_eq!(
        queued["package_execution"]["author_mode"],
        "ai_only_experimental"
    );
    assert_eq!(queued["package_execution"]["expected_identity"], identity);
    assert!(queued["package_execution"]
        .get("sealed_selection")
        .is_none());
    let (_, selected) = read_selection(&f.app, &format!("{ROUTE}/worker-jobs/{job}")).await;
    assert_eq!(selected["package_execution"]["expected_identity"], identity);
    assert_eq!(
        selected["package_execution"]["sealed_selection"],
        json!({
            "target_line":"main","target_line_id":"LNE-00000001",
            "source_members":[
                {"local_task_id":"LSET-0003","changes":[],"snapshots":[{"snapshot_id":MERGE,"local_change_ref":null}]},
                {"local_task_id":"LSET-0004","changes":[],"snapshots":[{"snapshot_id":FINAL,"local_change_ref":null}]},
                {"local_task_id":"LSET-0002","changes":[{"local_change_id":"C-01","local_change_ref":"LSET-0002/C-01"}],
                    "snapshots":[{"snapshot_id":SIDE,"local_change_ref":"LSET-0002/C-01"}]}
            ]
        })
    );

    let v1 = prepare_package(&f.app, &f.v1, &f.v1_hash).await;
    let v1_job = v1["expected_identity"]["worker_job_index"]
        .as_u64()
        .unwrap();
    let (status, old) = call(&f.app, "POST", "/v1/native/worker-jobs:claim",
        Some(json!({"accepted_runtime_contracts":[V3],"accepted_job_kinds":[7],"repository_indexes":[1]}))).await;
    assert_eq!(status, StatusCode::OK, "{old}");
    let old = &old["claimed_job"];
    assert_eq!(old["worker_job_index"], v1_job);
    assert_eq!(old["runtime_request"]["source"]["kind"], "workflow_package");
    let original = download(&f.app, v1_job, &f.v1_hash, PACKAGE_CONTENT_TYPE, old).await;
    assert_eq!(original.status(), StatusCode::OK);
    assert_eq!(to_bytes(original.into_body()).await.unwrap(), f.v1);
    assert_eq!(
        download(&f.app, v1_job, &f.v1_hash, PACKAGE_V2_CONTENT_TYPE, old)
            .await
            .status(),
        StatusCode::CONFLICT
    );

    let (status, claimed) = claim(&f.app, job, &[V3, PACKAGE_V2_RUNNER_CONTRACT]).await;
    assert_eq!(status, StatusCode::OK, "{claimed}");
    let claimed = &claimed["claimed_job"];
    assert_eq!(claimed["attempt_count"], 1);
    assert_eq!(
        claimed["runtime_request"]["source"]["kind"],
        "workflow_package_v2"
    );
    assert_eq!(
        download(&f.app, job, &hash, PACKAGE_CONTENT_TYPE, claimed)
            .await
            .status(),
        StatusCode::CONFLICT
    );
    let response = download(&f.app, job, &hash, PACKAGE_V2_CONTENT_TYPE, claimed).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[CONTENT_TYPE], PACKAGE_V2_CONTENT_TYPE);
    assert_eq!(to_bytes(response.into_body()).await.unwrap(), raw);
    complete_claimed(&f.app, job, "pass", claimed).await;
    approve(&f.app, &identity).await;
    let (status, result) = finish(&f.app, &identity).await;
    assert_eq!(status, StatusCode::OK, "{result}");
    let entries = result["entries"].as_array().unwrap();
    assert_eq!(
        entries
            .iter()
            .map(|entry| entry["local_task_id"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["LSET-0002", "LSET-0003", "LSET-0004"]
    );
    assert_eq!(counts(&f.state)[2], 1);
    assert_eq!(counts(&f.state)[6], 1);
    let (_, main) = call(&f.app, "GET", &format!("{ROUTE}/lines/main"), None).await;
    let (_, alpha) = call(&f.app, "GET", &format!("{ROUTE}/lines/alpha"), None).await;
    assert_eq!(main["head_snapshot_id"], FINAL, "{main}");
    assert_eq!(alpha["head_snapshot_id"], BASE, "{alpha}");
    let before = counts(&f.state);
    let (status, retry) = finish(&f.app, &identity).await;
    assert_eq!(status, StatusCode::OK, "{retry}");
    assert_native_retry(&retry, &result);
    assert_eq!(counts(&f.state), before);

    let mut side = f.manifest.clone();
    let mut entry = side["side_history"][0]["history_entries"][0].clone();
    entry["expected_remote_task_id"] = entries[0]["remote_task_id"].clone();
    entry["changes"][0]["expected_remote_change_ref"] =
        entries[0]["changes"][0]["remote_change_ref"].clone();
    side.as_object_mut().unwrap().remove("side_history");
    side["contract"] = json!("workflow-package/v1");
    side["target_line"] = json!("alpha");
    side["revision_snapshot_id"] = json!(SIDE);
    side["history_entries"] = json!([entry]);
    side["content"]["snapshots"] = json!([snapshot(SIDE, Some(BASE), 201)]);
    let (raw, hash) = archive(&side, &f.members);
    let (status, ready) = upload(&f.app, &raw, &hash, None).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{ready}");
    let mut alpha_identity = ready["expected_identity"].clone();
    alpha_identity["target_line"] = json!("alpha");
    alpha_identity["target_line_id"] = json!(server_line_id_from_index(f.alpha).unwrap());
    complete(
        &f.app,
        alpha_identity["worker_job_index"].as_u64().unwrap(),
        "pass",
    )
    .await;
    approve(&f.app, &alpha_identity).await;
    let mut request = finish_request(&alpha_identity);
    request["target_line"] = json!("alpha");
    let (status, accepted) =
        call(&f.app, "POST", &format!("{ROUTE}/task-land"), Some(request)).await;
    assert_eq!(status, StatusCode::OK, "{accepted}");
    assert_eq!(accepted["entries"], json!([entries[0]]));
    assert_eq!(counts(&f.state)[0], before[0]);
    assert_eq!(counts(&f.state)[6], before[6] + 1);
}

#[tokio::test]
async fn mixed_package_preflight_rejects_bad_media_and_unproven_sources_before_admission() {
    let root = TestDirectory::new("mixed-package-preflight");
    let f = MixedFixture::new(root.path()).await;
    let (raw, hash) = archive(&f.manifest, &f.members);
    let (status, wrong) = upload(&f.app, &raw, &hash, None).await;
    assert!(
        !status.is_success() && wrong.to_string().contains("media type"),
        "{wrong}"
    );
    for (kind, expected) in [
        ("missing", "lacks an exact advancing source"),
        ("ambiguous", "ambiguous introducing merge"),
        ("unrelated", "unrelated Commit content"),
        (
            "unrelated-main-owner",
            "outside its original and tested history",
        ),
        ("unrelated-main-fork", "Mixed main Change fork"),
        ("unrelated-side-fork", "Mixed side Change fork"),
        ("missing-pack", "missing tested root pack"),
    ] {
        let mut manifest = f.manifest.clone();
        let mut members = f.members.clone();
        match kind {
            "missing" => manifest["content"]["snapshots"][1]["parent_snapshot_ids"] = json!([BASE]),
            "ambiguous" => {
                manifest["content"]["snapshots"][1]["parent_snapshot_ids"] =
                    json!([BASE, SIDE, UNRELATED]);
                manifest["content"]["snapshots"]
                    .as_array_mut()
                    .unwrap()
                    .insert(1, snapshot(UNRELATED, Some(SIDE), 204));
            }
            "unrelated"
            | "unrelated-main-owner"
            | "unrelated-main-fork"
            | "unrelated-side-fork" => {
                manifest["content"]["snapshots"]
                    .as_array_mut()
                    .unwrap()
                    .push(snapshot(UNRELATED, Some(SIDE), 204));
                let main = &mut manifest["history_entries"][1];
                if kind == "unrelated-main-owner" {
                    main["snapshots"].as_array_mut().unwrap().push(json!({
                        "snapshot_id":UNRELATED,"created_at_s":204,"local_change_ref":null
                    }));
                }
                if kind == "unrelated-main-fork" {
                    main["changes"] = json!([{
                        "local_change_id":"C-01","local_change_ref":"LSET-0004/C-01",
                        "expected_remote_change_ref":null,
                        "change":{"title":"Unrelated fork","base_line":"main","fork_snapshot_id":UNRELATED}
                    }]);
                    main["snapshots"][0]["local_change_ref"] = json!("LSET-0004/C-01");
                }
                if kind == "unrelated-side-fork" {
                    manifest["side_history"][0]["history_entries"][0]["changes"][0]["change"]
                        ["fork_snapshot_id"] = json!(UNRELATED);
                }
            }
            "missing-pack" => {
                manifest["content"]["tree_packs"] = json!([]);
                manifest["content"]["tree_locators"] = json!([]);
                members.clear();
            }
            _ => unreachable!(),
        }
        let (raw, hash) = archive(&manifest, &members);
        let (status, rejected) =
            upload_media(&f.app, &raw, &hash, None, PACKAGE_V2_CONTENT_TYPE).await;
        assert!(!status.is_success(), "{kind}: {rejected}");
        assert!(
            rejected.to_string().contains(expected),
            "{kind}: {rejected}"
        );
    }
    let (_, jobs) = call(&f.app, "GET", &format!("{ROUTE}/worker-jobs"), None).await;
    assert_eq!(jobs["count"], 0);
    no_publication(&f.state);
}

#[cfg(any(unix, windows))]
#[tokio::test]
async fn mixed_package_reprepares_the_same_sealed_bytes_using_the_original_empty_request() {
    let root = TestDirectory::new("mixed-package-retained-reprepare");
    let f = MixedFixture::new(root.path()).await;
    let (raw, hash, original) = f.prepare().await;
    let job = original["worker_job_index"].as_u64().unwrap();
    let (status, claim_body) = claim(&f.app, job, &[V3, PACKAGE_V2_RUNNER_CONTRACT]).await;
    assert_eq!(status, StatusCode::OK, "{claim_body}");
    complete_claimed(&f.app, job, "pass", &claim_body["claimed_job"]).await;
    drop(f);
    let (_state, app) = restart::reopen(root.path());
    let (status, replacement) = upload(&app, &[], &hash, Some(job as u32)).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{replacement}");
    let replacement = &replacement["expected_identity"];
    let next = replacement["worker_job_index"].as_u64().unwrap();
    assert_ne!(job, next);
    assert_eq!(replacement["package_hash"], original["package_hash"]);
    let (status, claimed) = claim(&app, next, &[V3, PACKAGE_V2_RUNNER_CONTRACT]).await;
    assert_eq!(status, StatusCode::OK, "{claimed}");
    let response = download(
        &app,
        next,
        &hash,
        PACKAGE_V2_CONTENT_TYPE,
        &claimed["claimed_job"],
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(to_bytes(response.into_body()).await.unwrap(), raw);
}

#[tokio::test]
async fn mixed_package_can_keep_original_main_checkpoint_with_its_tested_replay() {
    let root = TestDirectory::new("mixed-package-main-replay");
    let mut f = MixedFixture::new(root.path()).await;
    f.manifest["revision_snapshot_id"] = json!(REPLAYED);
    f.manifest["history_entries"][1]["snapshots"]
        .as_array_mut()
        .unwrap()
        .push(json!({"snapshot_id":REPLAYED,"created_at_s":205,"local_change_ref":null}));
    f.manifest["content"]["snapshots"]
        .as_array_mut()
        .unwrap()
        .push(snapshot(REPLAYED, Some(MERGE), 205));
    let (_, _, identity) = f.prepare().await;
    assert_eq!(identity["revision_snapshot_id"], REPLAYED);
    no_publication(&f.state);
}
