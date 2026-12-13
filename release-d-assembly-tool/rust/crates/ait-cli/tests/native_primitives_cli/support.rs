#[path = "../support/cli_binary.rs"]
mod cli_binary;
#[path = "../support/cli_result.rs"]
mod cli_result_contract;
#[path = "../support/native_home.rs"]
mod native_home;
#[path = "../../../../test_text.rs"]
mod test_text;

use ait_cli::init_surface::{init_repo as initialize_repo, InitRequest};
use ait_cli::primitives::{
    task_finish_apply, task_finish_payload, workflow_task_finish_apply, workflow_ready_payload,
};
use ait_cli::runtime::RepoRuntime;
use ait_core::json_support::{json, JsonCodec, JsonEncodeOptions, JsonValue};
use ait_core::branch_store::BranchStore;
use ait_core::local_commit::LocalCommitTreeReadStore;
use ait_core::pack_substrate::{PACK_FORMAT_ZSTD_CHUNKED_V1, TREE_PACK_FORMAT_ZSTD_CHUNKED_V1};
use ait_core::remote_sync_local_store::{
    RemoteSyncLocalStoreContext, RemoteSyncZstdLocalPlanSource, ZstdBulkLocalPlan,
};
use ait_core::repository_pack_json::{
    JsonPayloadContract, ZstdBulkCommitRequest, ZstdImportManifestJson, ZstdImportManifestPayload,
    ZSTD_IMPORT_MANIFEST_CONTRACT_NAME,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use tempfile::TempDir;
use tiny_http::{Response, Server};

const FIXTURE_BASE_SNAPSHOT_ID: &str = "SNP-C95DCC8C7848";
const FIXTURE_BASE_SOURCE: &str = "pub fn example() -> &'static str { \"ok\" }\n";
const FIXTURE_REVISION_SNAPSHOT_ID: &str = "SNP-A11CE5EED001";
const FIXTURE_FINISHED_SNAPSHOT_ID: &str = "SNP-A11CE5EED002";
const FIXTURE_REPOSITORY_INDEX: u32 = 7;

struct WritableTreeOnDrop(PathBuf);

impl WritableTreeOnDrop {
    fn new(path: PathBuf) -> Self {
        Self(path)
    }
}

impl Drop for WritableTreeOnDrop {
    fn drop(&mut self) {
        fn make_writeable(path: &Path) {
            let Ok(metadata) = fs::symlink_metadata(path) else {
                return;
            };
            if metadata.file_type().is_symlink() {
                return;
            }
            if metadata.is_dir() {
                if let Ok(entries) = fs::read_dir(path) {
                    for entry in entries.flatten() {
                        make_writeable(&entry.path());
                    }
                }
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mut permissions = metadata.permissions();
                let minimum_mode = if metadata.is_dir() { 0o700 } else { 0o200 };
                permissions.set_mode(permissions.mode() | minimum_mode);
                let _ = fs::set_permissions(path, permissions);
            }
            #[cfg(windows)]
            if metadata.permissions().readonly() {
                use std::os::windows::{ffi::OsStrExt, fs::MetadataExt};
                use windows_sys::Win32::Storage::FileSystem::{
                    SetFileAttributesW, FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_READONLY,
                };
                let attributes = metadata.file_attributes() & !FILE_ATTRIBUTE_READONLY;
                let wide: Vec<_> = path.as_os_str().encode_wide().chain(Some(0)).collect();
                // SAFETY: The NUL-terminated buffer lives through the call. Clear
                // only the read-only bit on this fixture, never its access rules.
                unsafe {
                    SetFileAttributesW(
                        wide.as_ptr(),
                        if attributes == 0 { FILE_ATTRIBUTE_NORMAL } else { attributes },
                    );
                }
            }
        }

        make_writeable(&self.0);
    }
}

fn parse_json(text: &str) -> JsonValue {
    JsonCodec::parse_value_with_error_prefix(text, "Invalid JSON").unwrap()
}

fn parse_json_bytes(bytes: &[u8]) -> JsonValue {
    JsonCodec::parse_slice_with_error_prefix(bytes, "Invalid JSON").unwrap()
}

fn parse_cli_json_bytes(bytes: &[u8]) -> JsonValue {
    let value = parse_json_bytes(bytes);
    match value["contract"].as_str() {
        Some("ait-cli-result/v2") => {
            assert_ne!(
                value["error"]["code"], "RESULT_PROJECTION_FAILED",
                "Native completion failed its governed result contract: {value}"
            );
            assert!(ait_cli::cli_result::CliCommandId::from_canonical(
                value["command"].as_str().unwrap()
            )
            .is_some());
            value["data"].clone()
        }
        Some(contract) if contract.starts_with("ait-cli-result/") => {
            panic!("unexpected CLI result version: {contract}")
        }
        _ => value,
    }
}

fn cli_error_text(output: &Output) -> String {
    if let Ok(result) = JsonCodec::parse_slice_with_error_prefix(&output.stdout, "CLI error") {
        if result["contract"] == "ait-cli-result/v2" {
            ait_cli::cli_result::read_diagnostics(&output.stderr).unwrap();
            return result["error"]["message"]
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| encode_json(&result["data"]));
        }
    }
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn public_id(native: &str) -> String {
    ait_core::commit_identity::public_commit_id(native).into_owned()
}

fn native_id(public: &str) -> String {
    ait_core::commit_identity::native_commit_id(public).unwrap()
}

fn parse_json_file(path: impl AsRef<Path>) -> JsonValue {
    parse_json(&fs::read_to_string(path).unwrap())
}

fn encode_json(value: &JsonValue) -> String {
    JsonCodec::encode_value(value, JsonEncodeOptions::compact()).unwrap()
}

fn encode_json_pretty(value: &JsonValue) -> String {
    JsonCodec::encode_value(value, JsonEncodeOptions::pretty()).unwrap()
}

fn encode_json_vec(value: &JsonValue) -> Vec<u8> {
    JsonCodec::encode_value_to_vec(value, JsonEncodeOptions::compact()).unwrap()
}

#[derive(Clone, Debug)]
struct RecordedRequest {
    method: String,
    url: String,
    body: String,
}

#[derive(Default)]
struct RecoveryRemoteState {
    remote_head_snapshot_id: Option<String>,
    shared: Arc<Mutex<FakeRemoteState>>,
    published_patchset: Option<JsonValue>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum CloseoutMutationBoundary {
    MutateBeforeResponse,
    MutationInFlight,
    RetryableBusyAfterMutation,
    TimeoutBeforeMutation,
}

#[derive(Default)]
struct CloseoutResponseGate {
    // (entered, released), independent of the mutable acceptance state.
    state: Mutex<(bool, bool)>,
    changed: Condvar,
}

impl CloseoutResponseGate {
    fn pause(&self) {
        let mut state = self.state.lock().unwrap();
        state.0 = true;
        self.changed.notify_all();
        let (state, _) = self
            .changed
            .wait_timeout_while(state, Duration::from_secs(2), |state| !state.1)
            .unwrap();
        assert!(state.1, "fixture response gate was not released");
    }

    fn wait_until_entered(&self) {
        let (state, _) = self
            .changed
            .wait_timeout_while(
                self.state.lock().unwrap(),
                Duration::from_secs(2),
                |state| !state.0,
            )
            .unwrap();
        assert!(state.0, "fixture response gate was not reached");
    }

    fn release(&self) {
        self.state.lock().unwrap().1 = true;
        self.changed.notify_all();
    }
}

#[derive(Clone, Copy)]
enum FinishResponseFault {
    TargetBranch,
    Mode,
    MissingReplayed,
}

struct CloseoutRecoveryRemoteState {
    revision_change: bool,
    accepted: Option<JsonValue>,
    finish_response_fault: Option<FinishResponseFault>,
    recorded_reviews: Vec<JsonValue>,
    plan_closeout: Option<CloseoutPlanFixture>,
    guarded_base_snapshot_id: Option<String>,
    land_submitted: bool,
    task_completed: bool,
    enforce_reviewer_workflow: bool,
    code_review_recorded: bool,
    task_review_recorded: bool,
    existing_task_review_kind: Option<String>,
    omit_task_review_kind: bool,
    policy_evaluated: bool,
    // An absent result has no recorded requirements; other fixtures retain
    // their existing Policy row and track evaluation by this workflow.
    unrecorded_policy: bool,
    patchset_revision_snapshot_id: Option<String>,
    runner_ci_result: Option<(PathBuf, bool)>,
    native_ci_status: Option<JsonValue>,
    ai_only_candidate: bool,
    land_boundary: CloseoutMutationBoundary,
    task_boundary: CloseoutMutationBoundary,
    land_response_delay: Duration,
    task_response_delay: Duration,
    land_submit_attempts: usize,
    land_submit_mutations: usize,
    task_close_attempts: usize,
    task_close_mutations: usize,
    land_mutation_in_flight: bool,
    atomic_task_land_idempotency_key: Option<String>,
    fixture_seed: u64,
    response_gate: Option<Arc<CloseoutResponseGate>>,
}

impl Default for CloseoutRecoveryRemoteState {
    fn default() -> Self {
        Self {
            revision_change: false,
            accepted: None,
            finish_response_fault: None,
            recorded_reviews: Vec::new(),
            plan_closeout: None,
            guarded_base_snapshot_id: None,
            land_submitted: false,
            task_completed: false,
            enforce_reviewer_workflow: false,
            code_review_recorded: true,
            task_review_recorded: true,
            existing_task_review_kind: None,
            omit_task_review_kind: false,
            policy_evaluated: true,
            unrecorded_policy: false,
            patchset_revision_snapshot_id: None,
            runner_ci_result: None,
            native_ci_status: None,
            ai_only_candidate: false,
            land_boundary: CloseoutMutationBoundary::MutateBeforeResponse,
            task_boundary: CloseoutMutationBoundary::MutateBeforeResponse,
            land_response_delay: Duration::from_millis(150),
            task_response_delay: Duration::from_millis(150),
            land_submit_attempts: 0,
            land_submit_mutations: 0,
            task_close_attempts: 0,
            task_close_mutations: 0,
            land_mutation_in_flight: false,
            atomic_task_land_idempotency_key: None,
            fixture_seed: 0,
            response_gate: None,
        }
    }
}

impl CloseoutRecoveryRemoteState {
    fn reset_iteration(
        &mut self,
        fixture_seed: u64,
        land_boundary: CloseoutMutationBoundary,
        land_response_delay: Duration,
        task_boundary: CloseoutMutationBoundary,
        task_response_delay: Duration,
    ) {
        self.land_submitted = false;
        self.accepted = None;
        self.finish_response_fault = None;
        self.recorded_reviews.clear();
        self.plan_closeout = None;
        self.guarded_base_snapshot_id = None;
        self.task_completed = false;
        self.enforce_reviewer_workflow = false;
        self.code_review_recorded = true;
        self.task_review_recorded = true;
        self.policy_evaluated = true;
        self.patchset_revision_snapshot_id = None;
        self.ai_only_candidate = false;
        self.land_boundary = land_boundary;
        self.task_boundary = task_boundary;
        self.land_response_delay = land_response_delay;
        self.task_response_delay = task_response_delay;
        self.land_submit_attempts = 0;
        self.land_submit_mutations = 0;
        self.task_close_attempts = 0;
        self.task_close_mutations = 0;
        self.land_mutation_in_flight = false;
        self.atomic_task_land_idempotency_key = None;
        self.fixture_seed = fixture_seed;
        self.response_gate = None;
    }
}

struct CloseoutPlanFixture {
    plan: JsonValue,
    revisions: Vec<JsonValue>,
    fail_sync: bool,
}

impl CloseoutPlanFixture {
    fn bound_task(&self, completed: bool) -> JsonValue {
        json!({
            "task_id":"RT-1", "status":if completed { "completed" } else { "active" },
            "plan_id":self.plan["plan_id"],
            "origin_plan_revision_id":self.revisions[0]["plan_revision_id"],
            "plan_item_ref":"finish/ship"
        })
    }
}

struct CloseoutRecoveryServerHandle {
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
    requests: Arc<Mutex<Vec<thread::JoinHandle<()>>>>,
}

impl CloseoutRecoveryServerHandle {
    fn join(mut self) -> thread::Result<()> {
        self.stop.store(true, Ordering::Release);
        self.handle.take().expect("closeout server handle").join()?;
        let deadline = Instant::now() + Duration::from_secs(2);
        let requests = std::mem::take(&mut *self.requests.lock().unwrap());
        for request in requests {
            while !request.is_finished() {
                assert!(
                    Instant::now() < deadline,
                    "fixture handler did not stop: {}",
                    request.thread().name().unwrap_or("unnamed")
                );
                thread::sleep(Duration::from_millis(1));
            }
            request.join()?;
        }
        Ok(())
    }
}

impl Drop for CloseoutRecoveryServerHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

#[derive(Default)]
struct FakeRemoteState {
    accepted_atomic: Option<JsonValue>,
    fail_current_change_read: bool,
    recorded_review_requests: Vec<JsonValue>,
    committed_snapshots: BTreeMap<String, JsonValue>,
    durable_task: Option<DurableTaskFixture>,
    unsupported_review_actor_identity: bool,
    omit_snapshot_dag: bool,
    review_readback_kind_override: Option<String>,
    recorded_actor_reviews: Vec<JsonValue>,
    change_rows_override: Option<Vec<JsonValue>>,
    remote_head_snapshot_id: Option<String>,
    remote_line_override: Option<JsonValue>,
    fail_line_read: bool,
    selected_patchset_id: Option<String>,
    selected_patchset_base_snapshot_id: Option<String>,
    selected_patchset_revision_snapshot_id: Option<String>,
    force_no_selected_patchset: bool,
    land_submit_base_stale_converged: bool,
    base_stale_converged_submitted: bool,
    omit_landing_summary_after_base_stale_converged: bool,
    land_submitted: bool,
    task_completed: bool,
    atomic_plan: Option<JsonValue>,
    atomic_task_start: Option<JsonValue>,
    fail_atomic_task_start: bool,
    zstd_import_fixture: Option<ZstdRemoteImportFixture>,
}

#[derive(Clone)]
struct ZstdRemoteImportFixture {
    manifests: BTreeMap<String, ZstdImportManifestPayload>,
    object_packs: BTreeMap<String, Vec<u8>>,
    tree_packs: BTreeMap<String, Vec<u8>>,
}

fn write_file(path: &Path, content: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    let mut handle = fs::File::create(path).unwrap();
    handle.write_all(content.as_bytes()).unwrap();
}

fn local_line_head(root: &Path, line_name: &str) -> Option<String> {
    RepoRuntime::discover_from_path(root)
        .unwrap()
        .line_store()
        .unwrap()
        .line_by_name(line_name)
        .unwrap()
        .and_then(|line| line.head_snapshot_id)
}

fn seed_binary_line(root: &Path, line_name: &str, snapshot_id: &str) {
    let native_snapshot_id = native_id(snapshot_id);
    let snapshot_id = native_snapshot_id.as_str();
    let repo = RepoRuntime::discover_from_path(root).unwrap();
    let lines = repo.line_store().unwrap();
    if lines.line_by_name(line_name).unwrap().is_none() {
        lines
            .create_line(line_name, Some(snapshot_id), "2026-06-08T00:00:00Z")
            .unwrap();
    } else {
        lines
            .set_line_head(line_name, Some(snapshot_id), "2026-06-08T00:00:00Z")
            .unwrap();
    }
}

fn init_repo_with_fixture_workflow(base_url: &str) -> TempDir {
    init_repo_with_fixture_workflow_at(base_url, TempDir::new().unwrap())
}

fn init_repo_with_fixture_workflow_at(base_url: &str, temp: TempDir) -> TempDir {
    let root = temp.path();
    write_file(&root.join("src/lib.rs"), FIXTURE_BASE_SOURCE);
    initialize_repo(&InitRequest {
        root: root.to_path_buf(),
        name: Some("fixture-ait".to_string()),
        default_line: "main".to_string(),
        policy_profile: "prototype".to_string(),
        default_author_mode: "ai_with_human_review".to_string(),
        default_model: None,
        repair_existing: false,
    })
    .unwrap();
    // Remote fixtures bind the historical source-only Snapshot ID below.
    // Init scaffolding is covered by init_cli and is not part of that tree.
    fs::remove_file(root.join(".aitignore")).unwrap();
    write_file(
        &root.join(".ait/config.json"),
        r#"{
  "repo_name": "fixture-ait",
  "repository_index": 7,
  "agent_teams": true,
  "id_namespace_prefix": "",
  "default_line": "main",
  "default_remote": "origin",
  "remotes": {
    "origin": {
      "remote_id": 1,
      "url": "BASE_URL",
      "repo_name": "fixture-ait",
      "created_at": "2026-06-08T00:00:00Z"
    }
  },
  "workflow_default_scope": "remote",
  "task_default_scope": "remote",
  "sprint": "off",
  "plan_task_binding": {"mode": "off"},
  "user_name": "Fixture User",
  "user_email": "fixture@example.com"
}"#
        .replace("BASE_URL", base_url)
        .as_str(),
    );
    let base_snapshot = seed_snapshot_payload(root, "fixture base snapshot");
    assert_eq!(
        base_snapshot["snapshot_id"].as_str(),
        Some(FIXTURE_BASE_SNAPSHOT_ID),
        "fixture base Snapshot identity changed"
    );

    temp
}

fn init_repo(base_url: &str) -> TempDir {
    init_repo_with_fixture_workflow(base_url)
}

fn init_repo_without_workflow_rows(base_url: &str) -> TempDir {
    init_repo_with_fixture_workflow(base_url)
}

fn assert_fixture_repo_is_zstd_only_compatible(root: &Path) {
    let repo = RepoRuntime::discover_from_path(root).unwrap();
    let store = repo.remote_sync_local_store::<1>().unwrap();
    let plan = store
        .zstd_bulk_local_plan(
            &RemoteSyncLocalStoreContext::new(root),
            &[FIXTURE_BASE_SNAPSHOT_ID.to_string()],
            &BTreeSet::new(),
        )
        .unwrap();
    let object_formats = plan
        .object_packs
        .values()
        .filter_map(|pack| pack.metadata["pack_format"].as_str().map(str::to_string))
        .collect::<Vec<_>>();
    let tree_formats = plan
        .tree_packs
        .values()
        .filter_map(|pack| pack.metadata["pack_format"].as_str().map(str::to_string))
        .collect::<Vec<_>>();
    assert!(
        object_formats
            .iter()
            .all(|format| format == PACK_FORMAT_ZSTD_CHUNKED_V1),
        "fixture object packs must be zstd-only: {object_formats:?}"
    );
    assert!(
        tree_formats
            .iter()
            .all(|format| format == TREE_PACK_FORMAT_ZSTD_CHUNKED_V1),
        "fixture tree packs must be zstd-only: {tree_formats:?}"
    );
}

fn remove_manifest_forbidden_fields(row: &mut JsonValue, fields: &[&str]) {
    if let Some(object) = row.as_object_mut() {
        for field in fields {
            object.remove(*field);
        }
    }
}

fn zstd_pack_entry_names_by_blob_id(local_plan: &ZstdBulkLocalPlan) -> BTreeMap<String, String> {
    let mut entry_names = BTreeMap::new();
    for pack in local_plan.object_packs.values() {
        let Some(entries) = pack
            .metadata
            .get("pack_index")
            .and_then(|index| index.get("entries"))
            .and_then(JsonValue::as_array)
        else {
            continue;
        };
        for entry in entries {
            let Some(blob_id) = entry.get("blob_id").and_then(JsonValue::as_str) else {
                continue;
            };
            let Some(entry_name) = entry.get("entry_name").and_then(JsonValue::as_str) else {
                continue;
            };
            entry_names.insert(blob_id.to_string(), entry_name.to_string());
        }
    }
    entry_names
}

fn snapshot_blob_ids_for_manifest(repo_root: &Path, snapshot_id: &str) -> BTreeSet<String> {
    let native_snapshot_id = native_id(snapshot_id);
    let snapshot_id = native_snapshot_id.as_str();
    let repo = RepoRuntime::discover_from_path(repo_root).unwrap();
    repo.local_snapshot_operation_store::<1>(repo_root)
        .unwrap()
        .snapshot_tree_file_rows(Some(snapshot_id))
        .unwrap()
        .into_iter()
        .map(|row| row.blob_id)
        .collect()
}

fn zstd_import_manifest_from_local_plan(
    repo_root: &Path,
    repo_name: &str,
    snapshot_id: &str,
    local_plan: &ZstdBulkLocalPlan,
) -> ZstdImportManifestPayload {
    let entry_names = zstd_pack_entry_names_by_blob_id(local_plan);
    let snapshot_blob_ids = snapshot_blob_ids_for_manifest(repo_root, snapshot_id);
    let object_packs = local_plan
        .object_packs
        .values()
        .map(|pack| {
            let mut row = pack.metadata.clone();
            remove_manifest_forbidden_fields(
                &mut row,
                &[
                    "generation_key",
                    "repo_name",
                    "repo_id",
                    "status",
                    "pack_path",
                    "pack_index",
                ],
            );
            row
        })
        .collect::<Vec<_>>();
    let tree_packs = local_plan
        .tree_packs
        .values()
        .map(|pack| {
            let mut row = pack.metadata.clone();
            remove_manifest_forbidden_fields(
                &mut row,
                &[
                    "generation_key",
                    "repo_name",
                    "repo_id",
                    "status",
                    "pack_path",
                    "pack_index",
                ],
            );
            row
        })
        .collect::<Vec<_>>();
    let blob_locators = local_plan
        .blob_locators
        .iter()
        .filter(|(blob_id, _)| snapshot_blob_ids.contains(*blob_id))
        .map(|(blob_id, locator)| {
            let mut row = locator.clone();
            remove_manifest_forbidden_fields(
                &mut row,
                &["generation_key", "storage_path", "storage_kind"],
            );
            row.as_object_mut().unwrap().insert(
                "pack_entry_name".to_string(),
                json!(entry_names.get(blob_id).unwrap()),
            );
            row
        })
        .collect::<Vec<_>>();
    let tree_locators = local_plan
        .tree_locators
        .values()
        .map(|locator| {
            let mut row = locator.clone();
            remove_manifest_forbidden_fields(&mut row, &["generation_key"]);
            row
        })
        .collect::<Vec<_>>();
    let mut snapshot_row = local_plan.snapshots.get(snapshot_id).unwrap().clone();
    snapshot_row
        .as_object_mut()
        .unwrap()
        .entry("snapshot_kind".to_string())
        .or_insert_with(|| json!("line"));
    let commit = ZstdBulkCommitRequest::from_json_rows(
        Some("ait.remote_sync.zstd_bulk.commit.v1".to_string()),
        None,
        object_packs,
        tree_packs,
        blob_locators,
        tree_locators,
        vec![snapshot_row],
        None,
    )
    .unwrap();
    let manifest = ZstdImportManifestPayload {
        contract: ZSTD_IMPORT_MANIFEST_CONTRACT_NAME.to_string(),
        repo_name: repo_name.to_string(),
        snapshot_id: snapshot_id.to_string(),
        snapshots: commit.snapshots,
        object_packs: commit.object_packs,
        tree_packs: commit.tree_packs,
        blob_locators: commit.blob_locators,
        tree_locators: commit.tree_locators,
        line_update: None,
    };
    ZstdImportManifestJson::stateless()
        .validate_domain(&manifest)
        .unwrap();
    manifest
}

fn zstd_remote_import_fixture_from_repo(
    repo_root: &Path,
    snapshot_id: &str,
) -> ZstdRemoteImportFixture {
    let ctx = RemoteSyncLocalStoreContext::new(repo_root);
    let repo = RepoRuntime::discover_from_path(repo_root).unwrap();
    let store = repo.remote_sync_local_store::<1>().unwrap();
    let local_plan = store
        .zstd_bulk_local_plan(
            &ctx,
            std::slice::from_ref(&snapshot_id.to_string()),
            &BTreeSet::new(),
        )
        .unwrap();
    let manifest =
        zstd_import_manifest_from_local_plan(repo_root, "fixture-ait", snapshot_id, &local_plan);
    let object_packs = local_plan
        .object_packs
        .values()
        .map(|pack| (pack.pack_id.clone(), fs::read(&pack.pack_abs_path).unwrap()))
        .collect::<BTreeMap<_, _>>();
    let tree_packs = local_plan
        .tree_packs
        .values()
        .map(|pack| (pack.pack_id.clone(), fs::read(&pack.pack_abs_path).unwrap()))
        .collect::<BTreeMap<_, _>>();
    ZstdRemoteImportFixture {
        manifests: BTreeMap::from_iter([(snapshot_id.to_string(), manifest)]),
        object_packs,
        tree_packs,
    }
}

fn assert_zstd_snapshot_download_logged(logged: &[RecordedRequest], snapshot_id: &str) {
    assert!(logged.iter().any(|row| row.method == "GET"
        && row.url
            == format!(
                "/v1/native/repository-authorities/7/remote-sync/zstd-bulk/import-manifests/{snapshot_id}"
            )));
    assert!(logged.iter().any(|row| row.method == "GET"
        && row.url.starts_with(
            "/v1/native/repository-authorities/7/remote-sync/zstd-bulk/object-packs/"
        )));
    assert!(logged.iter().any(|row| row.method == "GET"
        && row
            .url
            .starts_with("/v1/native/repository-authorities/7/remote-sync/zstd-bulk/tree-packs/")));
    assert!(!logged.iter().any(|row| row.url.ends_with(":pack")));
}

fn link_fixture_authority(root: &Path, worktree: &Path) {
    #[cfg(unix)]
    use std::os::unix::fs::symlink as symlink_dir;
    #[cfg(windows)]
    use std::os::windows::fs::symlink_dir;
    symlink_dir(root.join(".ait"), worktree.join(".ait")).unwrap();
}

fn init_worktree_repo_with_rt1_publication(
    base_url: &str,
    _publish_rt1: bool,
) -> (TempDir, std::path::PathBuf) {
    let temp = init_repo_with_fixture_workflow(base_url);
    let physical_root = temp.path().canonicalize().unwrap();
    let root = physical_root.as_path();
    let worktree = root.join("rt-1");
    fs::create_dir_all(worktree.join("src")).unwrap();
    link_fixture_authority(root, &worktree);
    write_file(
        &worktree.join(".ait-worktree.json"),
        &encode_json_pretty(&json!({
            "current_line": "feature/rt-1", "repo_root": root,
            "workspace_root": worktree, "worktree_name": "rt-1",
        })),
    );
    write_file(
        &root.join("src/lib.rs"),
        "pub fn repo_root_version() -> &'static str { \"root\" }\n",
    );
    write_file(
        &worktree.join("src/lib.rs"),
        "pub fn worktree_version() -> &'static str { \"worktree override\" }\n",
    );
    seed_binary_line(root, "feature/rt-1", FIXTURE_BASE_SNAPSHOT_ID);
    write_file(
        &root.join(".ait/worktrees/rt-1.json"),
        &encode_json_pretty(&json!({
            "name": "rt-1", "path": worktree, "repo_root": root,
            "line_name": "feature/rt-1", "bound_task_id": "RT-1", "bound_change_id": "RC-1",
            "auto_created_for_task": true, "fork_snapshot_id": FIXTURE_BASE_SNAPSHOT_ID,
            "forked_from_line": "main", "target_base_line": "main",
            "rebase_state": "idle", "rebase_conflict_paths": [],
        })),
    );
    let path = root.join(".ait/worktrees/rt-1.json");
    let mut metadata = parse_json_file(&path);
    metadata["capture_remote_name"] = json!("origin");
    metadata["capture_remote_url"] = json!(base_url.trim_end_matches('/'));
    metadata["capture_repository_index"] = json!(FIXTURE_REPOSITORY_INDEX);
    write_file(&path, &encode_json_pretty(&metadata));
    (temp, worktree)
}

fn init_worktree_repo(base_url: &str) -> (TempDir, std::path::PathBuf) {
    init_worktree_repo_with_rt1_publication(base_url, true)
}

fn restore_fixture_canonical_base(root: &Path) {
    write_file(&root.join("src/lib.rs"), FIXTURE_BASE_SOURCE);
}

fn init_local_draft_worktree_repo(base_url: &str) -> (TempDir, std::path::PathBuf) {
    init_worktree_repo_with_rt1_publication(base_url, false)
}

fn init_cli_local_draft_worktree_repo(base_url: &str) -> (TempDir, PathBuf, JsonValue) {
    let temp = init_repo(base_url);
    let started = json_output(
        temp.path(),
        &[
            "task",
            "start",
            "--local",
            "--title",
            "Native local task",
            "--intent",
            "exercise authoritative local workflow state",
        ],
    );
    assert_eq!(started["task_id"].as_str(), Some("LT-0001"));
    assert!(started.get("change").is_none_or(JsonValue::is_null));
    let worktree = started["worktree"]["open_path"]
        .as_str()
        .or_else(|| started["worktree"]["path"].as_str())
        .map(PathBuf::from)
        .expect("local task start worktree path");
    (temp, worktree, started)
}

// Model an already published optional revision. Initial Task fixtures keep no Change.
fn use_published_revision_fixture(worktree: &Path, state: &Arc<Mutex<FakeRemoteState>>) {
    let overlay = parse_json_file(worktree.join(".ait-worktree.json"));
    let root = PathBuf::from(overlay["repo_root"].as_str().unwrap());
    let name = overlay["worktree_name"].as_str().unwrap();
    let path = root.join(".ait/worktrees").join(format!("{name}.json"));
    let mut metadata = parse_json_file(&path);
    metadata["bound_change_id"] = json!("C-01");
    write_file(&path, &encode_json_pretty(&metadata));
    let mut state = state.lock().unwrap();
    state.selected_patchset_id = Some("RT-1/C-01/P-01".into());
    state.change_rows_override = Some(vec![
        json!({"task_id":"RT-1","change_id":"C-01","change_ref":"RT-1/C-01",
        "status":"active","base_line":"main","fork_snapshot_id":FIXTURE_BASE_SNAPSHOT_ID}),
    ]);
}

fn create_local_revision_fixture(worktree: &Path, task_id: &str, title: &str) -> JsonValue {
    write_file(&worktree.join("revision-candidate.txt"), title);
    let candidate = json_output(worktree, &["commit", task_id, "-m", title]);
    json_output(
        worktree,
        &[
            "change",
            "create",
            task_id,
            "--local",
            "--title",
            title,
            "--fork-commit",
            candidate["commit_id"].as_str().unwrap(),
        ],
    )
}

fn init_registered_worktree(
    root: &Path,
    name: &str,
    line_name: &str,
    bound_task_id: Option<&str>,
    bound_change_id: Option<&str>,
    auto_created_for_task: bool,
    cleanup_policy: Option<&str>,
) -> std::path::PathBuf {
    let canonical_root = root.canonicalize().unwrap();
    let root = canonical_root.as_path();
    let worktree = root.join(name);
    fs::create_dir_all(worktree.join("src")).unwrap();
    link_fixture_authority(root, &worktree);
    write_file(
        &worktree.join(".ait-worktree.json"),
        &encode_json_pretty(&json!({
            "current_line": line_name, "repo_root": root,
            "workspace_root": worktree, "worktree_name": name,
        })),
    );
    write_file(
        &worktree.join("src/lib.rs"),
        "pub fn auxiliary_worktree() -> &'static str { \"ok\" }\n",
    );
    seed_binary_line(root, line_name, FIXTURE_BASE_SNAPSHOT_ID);

    let mut metadata = json!({
        "name": name,
        "path": worktree.display().to_string(),
        "repo_root": root.display().to_string(),
        "line_name": line_name,
        "fork_snapshot_id": FIXTURE_BASE_SNAPSHOT_ID,
        "forked_from_line": "main",
        "target_base_line": "main",
        "rebase_state": "idle",
        "rebase_conflict_paths": [],
        "created_at": "2026-06-08T00:00:00Z",
        "auto_created_for_task": auto_created_for_task,
    });
    if let Some(task_id) = bound_task_id {
        metadata["bound_task_id"] = JsonValue::String(task_id.to_string());
    }
    if let Some(change_id) = bound_change_id {
        metadata["bound_change_id"] = JsonValue::String(change_id.to_string());
    }
    if let Some(policy) = cleanup_policy {
        metadata["cleanup_policy"] = JsonValue::String(policy.to_string());
    }
    write_file(
        &root
            .join(".ait")
            .join("worktrees")
            .join(format!("{name}.json")),
        &(encode_json_pretty(&metadata) + "\n"),
    );
    worktree
}

#[test]
fn native_fixture_worktree_paths_preserve_json_metacharacters() {
    #[cfg(unix)]
    let temp = tempfile::Builder::new().prefix("json-quote\"-back\\slash-").tempdir().unwrap();
    #[cfg(not(unix))]
    let temp = TempDir::new().unwrap();
    let temp = init_repo_with_fixture_workflow_at("https://example.test", temp);
    let root = temp.path().canonicalize().unwrap();
    let worktree = init_registered_worktree(&root, "json-path", "feature/json-path", None, None, false, None);
    let overlay = parse_json_file(worktree.join(".ait-worktree.json"));
    let registration = parse_json_file(root.join(".ait/worktrees/json-path.json"));
    assert_eq!(overlay["repo_root"], json!(root));
    assert_eq!(overlay["workspace_root"], json!(worktree));
    assert_eq!(registration["repo_root"], json!(root));
    assert_eq!(registration["path"], json!(worktree));
    let repo = RepoRuntime::discover_from_path(&worktree).unwrap();
    assert_eq!(repo.authoritative_repo_root(), root);
    assert!(repo.is_worktree());
}

fn snapshot_blob_size(workspace_root: &Path, snapshot_id: &str, path: &str) -> i64 {
    let native_snapshot_id = native_id(snapshot_id);
    let snapshot_id = native_snapshot_id.as_str();
    let repo = RepoRuntime::discover_from_path(workspace_root).unwrap();
    repo.local_snapshot_operation_store::<1>(workspace_root)
        .unwrap()
        .snapshot_tree_path_file_rows(snapshot_id, &[path.to_string()])
        .unwrap()
        .get(path)
        .unwrap_or_else(|| panic!("snapshot {snapshot_id} does not contain {path}"))
        .size_bytes
}

fn cargo_bin() -> Command {
    let binary = option_env!("CARGO_BIN_EXE_ait-cli")
        .map(PathBuf::from)
        .filter(|path| path.exists())
        .unwrap_or_else(|| {
            let current_exe = std::env::current_exe().unwrap();
            current_exe
                .parent()
                .and_then(Path::parent)
                .unwrap_or_else(|| Path::new("."))
                .join("ait-cli")
        });
    let mut command = Command::new(cli_binary::selected(binary));
    command
        .env_remove("CODEX_THREAD_ID")
        .env_remove("CODEX_SESSION_ID")
        .env_remove("CLAUDE_CODE_HOST_SESSION_ID")
        .env_remove("OPENCODE_SESSION_ID")
        .env_remove("OPENCODE")
        .env_remove("ANTIGRAVITY_CONVERSATION_ID")
        .env_remove("ANTIGRAVITY_AGENT")
        .env_remove("ANTIGRAVITY_LS_ADDRESS")
        .env_remove("ANTIGRAVITY_CSRF_TOKEN")
        .env_remove("ANTIGRAVITY_PROJECT_ID")
        .env_remove("ANTIGRAVITY_APP_DATA_DIR")
        .env_remove("ANTIGRAVITY_EXECUTABLE_DATA_DIR");
    command
}

fn command_output_with_env(root: &Path, args: &[&str], envs: &[(&str, &str)]) -> Output {
    let mut command = cargo_bin();
    command
        .current_dir(root)
        .args(args)
        .env("CODEX_HOME", native_home::path());
    for (key, value) in envs {
        command.env(key, value);
    }
    let output = command.output().unwrap();
    cli_binary::capture(&command, &output);
    output
}

fn json_output_with_env(root: &Path, args: &[&str], envs: &[(&str, &str)]) -> JsonValue {
    let owned_args = fixture_commit_args(root, args);
    let borrowed = owned_args.iter().map(String::as_str).collect::<Vec<_>>();
    let output = command_output_with_env(root, &borrowed, envs);
    assert!(
        output.status.success(),
        "stdout:\n{}\n\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    parse_cli_json_bytes(&output.stdout)
}

fn json_output(root: &Path, args: &[&str]) -> JsonValue {
    json_output_with_env(root, args, &[])
}

fn diff_paths(data: &JsonValue, selection: &str) -> JsonValue {
    json!(data["files"]
        .as_array()
        .expect("complete per-path diff entries")
        .iter()
        .filter(|file| selection == "changed_paths"
            || file["change_kind"] == selection
            || file["workspace_status"] == selection)
        .map(|file| file["path"].clone())
        .collect::<Vec<_>>())
}

fn raw_cli_json_output(root: &Path, args: &[&str]) -> JsonValue {
    let owned_args = fixture_commit_args(root, args);
    let borrowed = owned_args.iter().map(String::as_str).collect::<Vec<_>>();
    let output = command_output_with_env(root, &borrowed, &[]);
    assert!(
        output.status.success(),
        "stdout:\n{}\n\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    parse_json_bytes(&output.stdout)
}

fn action_result<'a>(payload: &'a JsonValue, code: &str) -> &'a JsonValue {
    payload["applied_actions"]
        .as_array()
        .and_then(|actions| {
            actions
                .iter()
                .find(|row| row["code"].as_str() == Some(code))
        })
        .and_then(|row| row.get("result"))
        .unwrap_or_else(|| {
            panic!(
                "missing applied action {code} in payload:\n{}",
                encode_json_pretty(payload)
            )
        })
}

// Seed imported/pre-governance history through the storage fixture boundary.
// Public authoring behavior is exercised by explicit Task CLI tests.
fn seed_snapshot_payload(root: &Path, message: &str) -> JsonValue {
    use ait_core::local_commit::LocalCommitWriteStore;
    let repo = RepoRuntime::discover_from_path(root).unwrap();
    let store = repo
        .local_snapshot_operation_store::<1>(&repo.workspace_root())
        .unwrap();
    let payload = store
        .create_snapshot(
            &repo.repo_name(),
            &repo.current_line_name().unwrap(),
            Some(message),
            repo.is_worktree(),
        )
        .unwrap();
    repo.set_worktree_materialized_snapshot(payload["snapshot_id"].as_str())
        .unwrap();
    payload
}

fn seed_snapshot(root: &Path, message: &str) -> String {
    seed_snapshot_payload(root, message)["snapshot_id"]
        .as_str()
        .unwrap()
        .to_string()
}

// Historical remote fixtures use globally numbered RC-* Changes. Prepare
// their content through the existing guarded internal API; public Snapshot
// CLI coverage uses real Task-owned C-* references instead.
fn checkpoint_bound_worktree_fixture(root: &Path, message: &str) -> JsonValue {
    let repo = RepoRuntime::discover_from_path(root).unwrap();
    ait_cli::primitives::snapshot_create(&repo, Some(message))
        .expect("legacy fixture must retain its active Task/worktree authoring checks")
}

fn fixture_commit_args(root: &Path, args: &[&str]) -> Vec<String> {
    let mut output = args.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    if args.first() != Some(&"commit") {
        return output;
    }
    let reference_index = 1;
    if args
        .get(reference_index)
        .is_none_or(|arg| arg.starts_with('-'))
        && !args.contains(&"--task-id")
        && !args.contains(&"--change-id")
    {
        let overlay_path = root.join(".ait-worktree.json");
        if overlay_path.exists() {
            let overlay = parse_json_file(overlay_path);
            let name = overlay["worktree_name"].as_str().unwrap();
            let metadata =
                parse_json_file(root.join(".ait/worktrees").join(format!("{name}.json")));
            let task_id = metadata["bound_task_id"].as_str().unwrap();
            let reference = match metadata["bound_change_id"].as_str() {
                Some(change_id) => format!("{task_id}/{change_id}"),
                None => task_id.to_string(),
            };
            output.insert(reference_index, reference);
        }
    }
    output
}

fn disable_default_remote(root: &Path) {
    let config_path = root.join(".ait/config.json");
    let mut config = parse_json_file(&config_path);
    config
        .as_object_mut()
        .expect("fixture config must be an object")
        .remove("default_remote");
    write_file(&config_path, &(encode_json_pretty(&config) + "\n"));
}
