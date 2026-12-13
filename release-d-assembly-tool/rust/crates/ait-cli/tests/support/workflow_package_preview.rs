//! The public ready command seals the native would-send package before upload.
use crate::package_fixture::*;
use crate::result_reader;
use ait_core::branch_store::BranchStore;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};

const SUMMARY: &str = "Publish the exact reviewed Local package";

#[test]
fn shared_native_packs_preview_excludes_private_members_and_keeps_guarded_recovery() {
    use ait_core::binary_db::BinaryDbCommandScope;
    use ait_core::content_binary_db::{
        BinaryDbContentWriteCoordinator, BinaryDbObjectPackMemberWriteInput,
        BinaryDbObjectPackWriteInput,
    };
    use ait_core::pack_substrate::{
        default_object_pack_relative_path, read_pack_entry, read_pack_index, write_pack_archive,
        MAX_DELTA_CHAIN_READ_DEPTH, PACK_FORMAT_ZSTD_CHUNKED_V1,
    };
    use std::io::Read;
    let fixture = Fixture::new();
    let allowed: &[u8] = b"approved source content for physical package closure\n";
    let excluded: &[u8] = b"private unrelated Local content must stay Local\n";
    let id = |bytes: &[u8]| {
        ait_core::content_binary_db::blob_id_from_sha256(&Sha256::digest(bytes).into())
    };
    let allowed_id = id(allowed);
    let excluded_id = id(excluded);
    let original_id = "PCK-13579BDF2468";
    let relative = default_object_pack_relative_path(original_id);
    let original = fixture.root.join(&relative);
    fs::create_dir_all(original.parent().unwrap()).unwrap();
    let members = json!([
        {"blob_id":allowed_id,"entry_name":format!("blobs/{allowed_id}"),"data":allowed,"entry_type":"full","chain_depth":0},
        {"blob_id":excluded_id,"entry_name":format!("blobs/{excluded_id}"),"data":excluded,"entry_type":"full","chain_depth":0}]);
    let stats = write_pack_archive(
        original.to_str().unwrap(),
        original_id,
        "2026-12-08T00:00:00Z",
        &members,
    )
    .unwrap();
    let repo = fixture.repo();
    let content = repo.local_content_maintenance_store::<1>().unwrap();
    BinaryDbContentWriteCoordinator::new(
        content.blobs(),
        content.object_packs(),
        content.tree_packs(),
        content.trees(),
        content.snapshots(),
    )
    .record_object_pack_metadata(
        BinaryDbCommandScope::ContentWrite,
        &BinaryDbObjectPackWriteInput {
            pack_id: original_id.into(),
            pack_rel_path: relative,
            pack_format: PACK_FORMAT_ZSTD_CHUNKED_V1.into(),
            member_count: 2,
            total_bytes: stats["total_bytes"].as_i64().unwrap(),
            created_at: "2026-12-08T00:00:00Z".into(),
            members: [allowed, excluded]
                .into_iter()
                .map(|bytes| BinaryDbObjectPackMemberWriteInput {
                    blob_id: id(bytes),
                    sha256: format!("{:x}", Sha256::digest(bytes)),
                    size_bytes: bytes.len() as i64,
                    pack_entry_type: "full".into(),
                    pack_base_blob_id: None,
                    pack_chain_depth: 0,
                    created_at: "2026-12-08T00:00:00Z".into(),
                })
                .collect(),
        },
    )
    .unwrap();
    let excluded_tree = install_mixed_tree_pack(
        &fixture,
        &allowed_id,
        allowed.len(),
        &excluded_id,
        excluded.len(),
    );
    let original_bytes = fs::read(&original).unwrap();
    let (task, edit) = fixture.start("physical-closure");
    fs::write(edit.join("selected.txt"), allowed).unwrap();
    fixture.finish_local(&task, &edit);
    let first = preview(&fixture, &task);
    let second = preview(&fixture, &task);
    assert_eq!(
        first["expected_identity"]["package_hash"],
        second["expected_identity"]["package_hash"]
    );
    let evidence = PathBuf::from(
        first["expected_identity"]["evidence_path"]
            .as_str()
            .unwrap(),
    );
    let bytes = fs::read(evidence.join("package.tar.zst")).unwrap();
    let manifest: Value =
        serde_json::from_slice(&fs::read(evidence.join("manifest.json")).unwrap()).unwrap();
    assert!(!manifest.to_string().contains(&excluded_id));
    assert!(!manifest.to_string().contains(original_id));
    assert!(!manifest.to_string().contains(&excluded_tree));
    let final_id = manifest["revision_snapshot_id"].as_str().unwrap();
    let exported_root = manifest["content"]["snapshots"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["snapshot_id"] == final_id)
        .unwrap();
    assert_ne!(exported_root["root_tree_pack_id"], "TPK-13579BDF2468");
    let staged = tempfile::tempdir().unwrap();
    let mut found = false;
    let mut archive =
        tar::Archive::new(zstd::stream::read::Decoder::new(bytes.as_slice()).unwrap());
    for entry in archive.entries().unwrap() {
        let mut entry = entry.unwrap();
        let name = entry.path().unwrap().to_string_lossy().into_owned();
        if !name.starts_with("objects/") {
            continue;
        }
        let path = staged.path().join(name.rsplit('/').next().unwrap());
        let mut pack = Vec::new();
        entry.read_to_end(&mut pack).unwrap();
        fs::write(&path, pack).unwrap();
        let index = read_pack_index(path.to_str().unwrap()).unwrap();
        for member in index["entries"].as_array().unwrap() {
            assert_ne!(member["blob_id"], excluded_id);
            if member["blob_id"] == allowed_id {
                assert_eq!(
                    read_pack_entry(
                        path.to_str().unwrap(),
                        member["entry_name"].as_str().unwrap(),
                        None,
                        MAX_DELTA_CHAIN_READ_DEPTH
                    )
                    .unwrap(),
                    allowed
                );
                found = true;
            }
        }
    }
    assert!(found);
    let first_apply = output_json(&apply(&fixture, &task, &identity_path(&first)));
    assert_eq!(fixture.state.lock().unwrap().batches[0].bytes, bytes);
    let job = PathBuf::from(first_apply["expected_identity_path"].as_str().unwrap());
    assert_eq!(
        fixture.ready(&task, Some(&job))["expected_identity"],
        first_apply["expected_identity"]
    );
    assert_eq!(fixture.state.lock().unwrap().batches.len(), 1);
    assert_eq!(fs::read(original).unwrap(), original_bytes);
    fixture.finish(&task, &job);
    let (next, edit) = fixture.start("after-exported-root");
    fs::write(edit.join("next.txt"), "next selected source\n").unwrap();
    fixture.finish_local(&next, &edit);
    let next_preview = preview(&fixture, &next);
    let next_manifest: Value = serde_json::from_slice(
        &fs::read(
            next_preview["package_preview"]["manifest_path"]
                .as_str()
                .unwrap(),
        )
        .unwrap(),
    )
    .unwrap();
    let retained = next_manifest["content"]["snapshots"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["snapshot_id"] == final_id)
        .unwrap();
    assert_eq!(
        retained["root_tree_pack_id"],
        exported_root["root_tree_pack_id"]
    );
    assert_eq!(
        retained["root_entry_ordinal"],
        exported_root["root_entry_ordinal"]
    );
    for ready in [first, second, next_preview] {
        fs::remove_dir_all(
            ready["expected_identity"]["evidence_path"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
    }
}

fn install_mixed_tree_pack(
    fixture: &Fixture,
    allowed: &str,
    allowed_size: usize,
    excluded: &str,
    excluded_size: usize,
) -> String {
    use ait_core::binary_db::BinaryDbCommandScope;
    use ait_core::content_binary_db::{
        BinaryDbContentWriteCoordinator, BinaryDbTreeEntryWriteInput,
        BinaryDbTreePackTreeWriteInput, BinaryDbTreePackWriteInput,
    };
    use ait_core::local_commit::LocalCommitTreeReadStore;
    use ait_core::pack_substrate::{
        build_tree_pack_members, default_tree_pack_relative_path, read_tree_pack_tree_by_ordinal,
        write_tree_pack_archive, TREE_PACK_FORMAT_ZSTD_CHUNKED_V1,
    };
    let repo = fixture.repo();
    let content = repo.local_content_maintenance_store::<1>().unwrap();
    let base = content.snapshot_tree_root_locator(&fixture.head()).unwrap();
    let base_tree = read_tree_pack_tree_by_ordinal(
        fixture
            .root
            .join(default_tree_pack_relative_path(&base.root_tree_pack_id))
            .to_str()
            .unwrap(),
        base.root_entry_ordinal as usize,
    )
    .unwrap();
    let mut files=base_tree["rows"].as_array().unwrap().iter().map(|entry| json!({"path":entry["entry_name"],"blob_id":entry["target_id"],"size_bytes":entry["size_bytes"],"mode":entry["mode"]})).collect::<Vec<_>>();
    let mode = files[0]["mode"].clone();
    files.push(
        json!({"path":"selected.txt","blob_id":allowed,"size_bytes":allowed_size,"mode":mode}),
    );
    let selected = ait_core::plan_storage_sdk::build_tree_records(&json!(files)).unwrap();
    let private = ait_core::plan_storage_sdk::build_tree_records(
        &json!([{"path":"private.txt","blob_id":excluded,"size_bytes":excluded_size,"mode":mode}]),
    )
    .unwrap();
    let tree_rows = selected["tree_rows"]
        .as_array()
        .unwrap()
        .iter()
        .chain(private["tree_rows"].as_array().unwrap())
        .cloned()
        .collect::<Vec<_>>();
    let entries = selected["tree_entry_rows"]
        .as_array()
        .unwrap()
        .iter()
        .chain(private["tree_entry_rows"].as_array().unwrap())
        .cloned()
        .collect::<Vec<_>>();
    let members = build_tree_pack_members(&json!(tree_rows), &json!(entries)).unwrap();
    let id = "TPK-13579BDF2468";
    let relative = default_tree_pack_relative_path(id);
    let path = fixture.root.join(&relative);
    let stats =
        write_tree_pack_archive(path.to_str().unwrap(), id, "2026-12-08T00:00:00Z", &members)
            .unwrap();
    BinaryDbContentWriteCoordinator::new(
        content.blobs(),
        content.object_packs(),
        content.tree_packs(),
        content.trees(),
        content.snapshots(),
    )
    .record_tree_pack_metadata_with_entries(
        BinaryDbCommandScope::ContentWrite,
        &BinaryDbTreePackWriteInput {
            pack_id: id.into(),
            pack_rel_path: relative,
            pack_format: TREE_PACK_FORMAT_ZSTD_CHUNKED_V1.into(),
            tree_count: tree_rows.len() as i64,
            total_bytes: stats["total_bytes"].as_i64().unwrap(),
            created_at: "2026-12-08T00:00:00Z".into(),
            trees: tree_rows
                .iter()
                .map(|row| BinaryDbTreePackTreeWriteInput {
                    tree_id: row["tree_id"].as_str().unwrap().into(),
                    entry_count: row["entry_count"].as_i64().unwrap(),
                })
                .collect(),
        },
        &entries
            .iter()
            .map(|row| BinaryDbTreeEntryWriteInput {
                tree_id: row["tree_id"].as_str().unwrap().into(),
                entry_name: row["entry_name"].as_str().unwrap().into(),
                entry_type: row["entry_type"].as_str().unwrap().into(),
                target_id: row["target_id"].as_str().unwrap().into(),
                mode: row["mode"].as_str().unwrap().into(),
            })
            .collect::<Vec<_>>(),
    )
    .unwrap();
    private["root_tree_id"].as_str().unwrap().into()
}

#[test]
fn acknowledged_preview_retry_retains_interrupted_job_without_reprepare() {
    let fixture = Fixture::new();
    let (tasks, _) = fixture.initial_batch();
    let task = tasks.last().unwrap();
    let preview = preview(&fixture, task);
    let path = identity_path(&preview);
    let first = output_json(&apply(&fixture, task, &path));
    let identity = first["expected_identity"].clone();
    let job_path = PathBuf::from(first["expected_identity_path"].as_str().unwrap());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&job_path, fs::Permissions::from_mode(0o444)).unwrap();
    }
    let job = identity["worker_job_index"].as_u64().unwrap() as usize;
    {
        let mut state = fixture.state.lock().unwrap();
        state.reset_jobs.insert(job);
        state.reset_mode_available = true;
        state.requests.clear();
    }
    for _ in 0..2 {
        let output = apply(&fixture, task, &path);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stdout)
        );
        let result = output_json(&output);
        assert_eq!(result["expected_identity"], identity, "{result}");
        assert_eq!(result["next_action"]["code"], "ci_interrupted", "{result}");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&job_path).unwrap().permissions().mode() & 0o777,
                0o444
            );
        }
        let state = fixture.state.lock().unwrap();
        assert!(state.reprepare_requests.is_empty());
        assert_eq!(state.batches.len(), 1);
        assert!(state.requests.iter().all(|(method, _)| method == "GET"));
    }
    // The existing explicit Job-selector command still authorizes recovery.
    let recovered = fixture.ready(task, Some(&job_path));
    assert_ne!(
        recovered["expected_identity"]["worker_job_index"],
        identity["worker_job_index"]
    );
    assert_eq!(fixture.state.lock().unwrap().reprepare_requests, vec![job]);
    fs::remove_dir_all(
        preview["expected_identity"]["evidence_path"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
}

#[test]
fn acknowledged_preview_retry_rejects_redirected_or_stale_evidence_without_checkout_writes() {
    for destination in ["checkout", "shared", "stale"] {
        let fixture = Fixture::new();
        let (tasks, _) = fixture.initial_batch();
        let task = tasks.last().unwrap();
        let ready = preview(&fixture, task);
        let path = identity_path(&ready);
        assert!(apply(&fixture, task, &path).status.success());
        let mut pin = ready["expected_identity"].clone();
        let original = PathBuf::from(pin["evidence_path"].as_str().unwrap());
        let redirected = if destination == "checkout" {
            fixture.root.join("redirected-evidence")
        } else {
            fixture.scratch.join("shared-evidence")
        };
        fs::create_dir(&redirected).unwrap();
        let sentinel = redirected.join("ready.identity.json");
        fs::write(&sentinel, "keep existing bytes\n").unwrap();
        if destination == "stale" {
            fs::remove_dir_all(&original).unwrap();
        } else {
            pin["evidence_path"] = json!(redirected);
        }
        let input = fixture.identity(&pin, "retry-preview.identity.json");
        for applied in [false, true] {
            fixture.state.lock().unwrap().requests.clear();
            let mut args = vec![
                "workflow",
                "ready",
                task,
                "--remote",
                "origin",
                "--expected-identity",
                input.to_str().unwrap(),
            ];
            if applied {
                args.push("--apply");
            }
            let output = run(&fixture.root, &args);
            assert!(
                !output.status.success(),
                "{destination}: {}",
                String::from_utf8_lossy(&output.stdout)
            );
            assert_eq!(
                fs::read_to_string(&sentinel).unwrap(),
                "keep existing bytes\n"
            );
            assert!(fixture
                .state
                .lock()
                .unwrap()
                .requests
                .iter()
                .all(|(method, _)| method == "GET"));
        }
        if original.exists() {
            fs::remove_dir_all(original).unwrap();
        }
    }
}

#[cfg(unix)]
#[test]
fn acknowledged_preview_retry_rejects_shared_or_relocated_original_cache() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    for relocated in [false, true] {
        let fixture = Fixture::new();
        let (tasks, _) = fixture.initial_batch();
        let task = tasks.last().unwrap();
        let ready = preview(&fixture, task);
        assert!(apply(&fixture, task, &identity_path(&ready))
            .status
            .success());
        let pin = &ready["expected_identity"];
        let original = PathBuf::from(pin["evidence_path"].as_str().unwrap());
        let input = fixture.identity(pin, "retained-preview.identity.json");
        let checkout = fixture.root.join("redirected-cache");
        fs::create_dir(&checkout).unwrap();
        fs::set_permissions(&checkout, fs::Permissions::from_mode(0o700)).unwrap();
        let sentinel = checkout.join("ready.identity.json");
        fs::write(&sentinel, "checkout bytes must remain unchanged\n").unwrap();
        if relocated {
            fs::rename(&original, fixture.scratch.join("original-cache")).unwrap();
            symlink(&checkout, &original).unwrap();
        } else {
            fs::set_permissions(&original, fs::Permissions::from_mode(0o755)).unwrap();
        }
        for applied in [false, true] {
            fixture.state.lock().unwrap().requests.clear();
            let mut args = vec![
                "workflow",
                "ready",
                task,
                "--remote",
                "origin",
                "--expected-identity",
                input.to_str().unwrap(),
            ];
            if applied {
                args.push("--apply");
            }
            assert!(!run(&fixture.root, &args).status.success());
            assert_eq!(
                fs::read_to_string(&sentinel).unwrap(),
                "checkout bytes must remain unchanged\n"
            );
            assert!(fixture
                .state
                .lock()
                .unwrap()
                .requests
                .iter()
                .all(|(method, _)| method == "GET"));
        }
        if relocated {
            fs::remove_file(original).unwrap();
        } else {
            fs::set_permissions(&original, fs::Permissions::from_mode(0o700)).unwrap();
            fs::remove_dir_all(original).unwrap();
        }
    }
}

fn preview(fixture: &Fixture, task: &str) -> Value {
    cli(
        &fixture.root,
        &[
            "workflow",
            "ready",
            task,
            "--remote",
            "origin",
            "--summary",
            SUMMARY,
            "--author-mode",
            MODE,
        ],
    )
}

fn apply(fixture: &Fixture, task: &str, path: &Path) -> std::process::Output {
    run(
        &fixture.root,
        &[
            "workflow",
            "ready",
            task,
            "--apply",
            "--remote",
            "origin",
            "--expected-identity",
            path.to_str().unwrap(),
        ],
    )
}

fn identity_path(preview: &Value) -> PathBuf {
    PathBuf::from(
        preview["expected_identity_path"]
            .as_str()
            .expect("native preview identity path"),
    )
}

#[test]
fn retained_root_or_immutable_metadata_drift_stops_guarded_apply_before_writes() {
    for (field, value) in [
        ("root_tree_pack_id", json!("TPK-ABCDEF123456")),
        ("root_entry_ordinal", json!(77)),
        ("manifest_hash", json!("cd".repeat(32))),
        ("repository_index", json!(17)),
        ("root_tree_pack_id", Value::Null),
    ] {
        let fixture = Fixture::new();
        let (tasks, _) = fixture.initial_batch();
        let task = tasks.last().unwrap();
        let ready = preview(&fixture, task);
        {
            let mut state = fixture.state.lock().unwrap();
            let base = state.head.clone();
            state.retained_snapshots.get_mut(&base).unwrap()[field] = value;
            state.requests.clear();
        }
        assert!(
            !apply(&fixture, task, &identity_path(&ready))
                .status
                .success(),
            "{field}"
        );
        assert_no_writes(&fixture);
        fs::remove_dir_all(
            ready["expected_identity"]["evidence_path"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
    }
}

fn assert_no_writes(fixture: &Fixture) {
    let state = fixture.state.lock().unwrap();
    assert!(
        state.requests.iter().all(|(method, _)| method == "GET"),
        "{:?}",
        state.requests
    );
    assert!(state.batches.is_empty());
}

#[test]
fn canonical_missing_commit_allows_non_main_preview_but_other_404s_stay_held() {
    let fixture = Fixture::new();
    fixture
        .repo()
        .line_store()
        .unwrap()
        .create_line("release-check", Some(&fixture.base), "2026-12-13T00:00:00Z")
        .unwrap();
    let edit = fixture.scratch.join("canonical-missing-commit");
    let started = cli(
        &fixture.root,
        &[
            "task",
            "start",
            "--local",
            "--target-branch",
            "release-check",
            "--title",
            "Canonical missing Commit",
            "--intent",
            "Preview one exact source",
            "--edit-root",
            edit.to_str().unwrap(),
        ],
    );
    let task = started["task_id"].as_str().unwrap();
    fs::write(edit.join("source.txt"), "reviewed source\n").unwrap();
    let final_id = fixture.finish_local(task, &edit);
    let task_before = fixture.task(task);
    let snapshots_before = fixture.snapshots();
    {
        let mut state = fixture.state.lock().unwrap();
        state.canonical_vcs = true;
        state.target_name = "release-check".into();
        state.target_id = "LNE-00000002".into();
    }
    for detail in [
        "Unknown route".to_string(),
        format!("Unknown Commit {final_id} for repository other"),
        "Unknown Commit SNP-000000000000 for repository fixture".into(),
    ] {
        fixture.state.lock().unwrap().missing_commit_reply = Some((404, detail));
        let rejected = preview(&fixture, task);
        assert_eq!(rejected["apply_status"], "stopped", "{rejected}");
        assert_eq!(
            rejected["next_action"]["code"], "completion_unknown",
            "{rejected}"
        );
        assert_no_writes(&fixture);
    }
    fixture.state.lock().unwrap().missing_commit_reply = None;
    let ready = preview(&fixture, task);
    assert_eq!(ready["apply_status"], "preview", "{ready}");
    let pin = &ready["expected_identity"];
    assert_eq!(pin["target_branch"], "release-check");
    assert_eq!(pin["target_branch_id"], "LNE-00000002");
    assert_eq!(
        pin["base_commit_id"],
        result_reader::public_id(&fixture.base)
    );
    assert_eq!(
        pin["revision_commit_id"],
        result_reader::public_id(&final_id)
    );
    let branch = cli(
        &fixture.root,
        &["branch", "show", "release-check", "--remote", "origin"],
    );
    assert_eq!(branch["branch_id"], "LNE-00000002");
    assert_eq!(
        branch["head_commit_id"],
        result_reader::public_id(&fixture.base)
    );
    assert_eq!(fixture.task(task), task_before);
    assert_eq!(fixture.snapshots(), snapshots_before);
    assert_no_writes(&fixture);
    let state = fixture.state.lock().unwrap();
    assert_eq!(state.head, fixture.base);
    let expected = format!(
        "/v1/native/repository-authorities/0/commits/{}?include_content=false",
        result_reader::public_id(&final_id)
    );
    assert!(state
        .requests
        .iter()
        .any(|(method, path)| method == "GET" && path == &expected));
    assert!(state
        .requests
        .iter()
        .all(|(_, path)| !path.contains("/snapshots/")));
    let evidence = PathBuf::from(pin["evidence_path"].as_str().unwrap());
    fs::remove_dir_all(evidence).unwrap();
}

#[test]
fn public_preview_uploads_identical_native_manifest_bytes_and_ordered_membership() {
    let fixture = Fixture::new();
    let (tasks, final_id) = fixture.initial_batch();
    let task = tasks.last().unwrap();
    let snapshots = fixture.snapshots();
    let task_rows = tasks
        .iter()
        .map(|task| fixture.task(task))
        .collect::<Vec<_>>();
    let base = fixture.state.lock().unwrap().head.clone();
    let ready = preview(&fixture, task);
    assert_eq!(ready["apply_status"], "preview", "{ready}");
    let path = identity_path(&ready);
    assert_eq!(ready["next_action"]["code"], "prepare_package", "{ready}");
    assert_eq!(
        ready["next_action"]["command"],
        format!("ait workflow ready '{task}' --apply --remote 'origin' --expected-identity '{}'", path.display()),
        "The native preview follow-up must retain its Task, original remote, and exact identity file: {ready}"
    );
    let pin = &ready["expected_identity"];
    assert_eq!(pin["contract"], "workflow-package-preview/v1");
    assert_eq!(pin["repository_index"], 0);
    assert_eq!(pin["target_branch"], "main");
    assert_eq!(pin["target_branch_id"], "LNE-00000001");
    assert_eq!(pin["base_commit_id"], result_reader::public_id(&base));
    assert_eq!(
        pin["revision_commit_id"],
        result_reader::public_id(&final_id)
    );
    let evidence = PathBuf::from(pin["evidence_path"].as_str().unwrap());
    assert!(!evidence.starts_with(fs::canonicalize(&fixture.root).unwrap()));
    let manifest_bytes = fs::read(evidence.join("manifest.json")).unwrap();
    let manifest: Value = serde_json::from_slice(&manifest_bytes).unwrap();
    let bytes = fs::read(evidence.join("package.tar.zst")).unwrap();
    assert_eq!(
        pin["manifest_sha256"],
        format!("{:x}", Sha256::digest(&manifest_bytes))
    );
    assert_eq!(pin["package_hash"], format!("{:x}", Sha256::digest(&bytes)));
    assert_eq!(
        manifest["history_entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["local_task_id"].as_str().unwrap())
            .collect::<Vec<_>>(),
        tasks.iter().map(String::as_str).collect::<Vec<_>>()
    );
    assert_eq!(fixture.snapshots(), snapshots);
    assert_eq!(
        tasks
            .iter()
            .map(|task| fixture.task(task))
            .collect::<Vec<_>>(),
        task_rows
    );
    assert_no_writes(&fixture);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&evidence).unwrap().permissions().mode() & 0o077,
            0
        );
        for file in ["manifest.json", "package.tar.zst", "identity.json"] {
            assert_eq!(
                fs::metadata(evidence.join(file))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o077,
                0
            );
        }
    }
    cli(
        &fixture.root,
        &["config", "set", "--default-author-mode", "human_only"],
    );
    let public_pin = fixture.identity(pin, "copied-public-preview.identity.json");
    let output = apply(&fixture, task, &public_pin);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    let result = output_json(&output);
    assert_eq!(result["next_action"]["code"], "done", "{result}");
    assert!(result["expected_identity"]
        .get("worker_job_index")
        .is_some());
    let job_path = PathBuf::from(result["expected_identity_path"].as_str().unwrap());
    assert_ne!(job_path, path);
    let selected = fixture.state.lock().unwrap().batches[0].clone();
    assert_eq!(selected.manifest, manifest);
    assert_eq!(selected.bytes, bytes);
    assert_eq!(fixture.snapshots(), snapshots);
    // Reusing the preview resumes the original selected Job, never uploads again.
    let resumed = apply(&fixture, task, &path);
    assert!(resumed.status.success());
    assert_eq!(
        output_json(&resumed)["expected_identity"],
        result["expected_identity"]
    );
    assert_eq!(fixture.state.lock().unwrap().batches.len(), 1);
    fs::remove_dir_all(evidence).unwrap();
}

#[test]
fn guarded_preview_rejects_identity_payload_manifest_and_source_selection_drift_before_writes() {
    let fixture = Fixture::new();
    let (tasks, _) = fixture.initial_batch();
    let task = tasks.last().unwrap();
    let ready = preview(&fixture, task);
    let path = identity_path(&ready);
    let pin = ready["expected_identity"].clone();
    for (field, value) in [
        ("repository_index", json!(1)),
        ("repo_name", json!("other")),
        ("authority_sha256", json!("12".repeat(32))),
        ("target_branch", json!("other")),
        ("target_branch_id", json!("LNE-00000002")),
        ("base_commit_id", json!("CMT-111111111111")),
        ("revision_commit_id", json!("CMT-222222222222")),
        ("source_head_commit_id", json!("CMT-333333333333")),
        ("package_hash", json!("34".repeat(32))),
        ("plan_inputs_sha256", json!("56".repeat(32))),
        ("summary", json!("Changed package summary")),
        ("author_mode", json!("human_only")),
    ] {
        let mut changed = pin.clone();
        changed[field] = value;
        let changed_path = fixture.identity(&changed, "changed.preview.json");
        fixture.state.lock().unwrap().requests.clear();
        let output = apply(&fixture, task, &changed_path);
        assert!(
            !output.status.success(),
            "{field}: {}",
            String::from_utf8_lossy(&output.stdout)
        );
        assert_no_writes(&fixture);
    }
    assert!(!apply(&fixture, &tasks[0], &path).status.success());
    for args in [
        ["--summary", "Changed description"],
        ["--author-mode", "human_only"],
    ] {
        let output = run(
            &fixture.root,
            &[
                "workflow",
                "ready",
                task,
                "--apply",
                "--remote",
                "origin",
                "--expected-identity",
                path.to_str().unwrap(),
                args[0],
                args[1],
            ],
        );
        assert!(!output.status.success());
        assert_no_writes(&fixture);
    }
    let finish = run(
        &fixture.root,
        &[
            "workflow",
            "finish",
            task,
            "--apply",
            "--remote",
            "origin",
            "--expected-identity",
            path.to_str().unwrap(),
        ],
    );
    assert!(!finish.status.success());
    assert_no_writes(&fixture);
    let evidence = PathBuf::from(pin["evidence_path"].as_str().unwrap());
    for file in ["package.tar.zst", "manifest.json"] {
        let file = evidence.join(file);
        let original = fs::read(&file).unwrap();
        let mut changed = original.clone();
        changed.push(b'!');
        fs::write(&file, changed).unwrap();
        assert!(!apply(&fixture, task, &path).status.success());
        assert_no_writes(&fixture);
        fs::write(&file, original).unwrap();
    }
    // A coherent manifest edit also changes exact source order and payload hash.
    let file = evidence.join("manifest.json");
    let mut manifest: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    manifest["history_entries"]
        .as_array_mut()
        .unwrap()
        .reverse();
    fs::write(file, manifest.to_string()).unwrap();
    assert!(!apply(&fixture, task, &path).status.success());
    assert_no_writes(&fixture);
    fs::remove_dir_all(evidence).unwrap();
}

#[test]
fn guarded_preview_rejects_changed_local_head_remote_base_and_target_before_writes() {
    for drift in [
        "repository",
        "server_repository",
        "local_head",
        "remote_base",
        "target_id",
        "missing_target",
        "null_target",
    ] {
        let fixture = Fixture::new();
        let (tasks, final_id) = fixture.initial_batch();
        let task = tasks.last().unwrap();
        let ready = preview(&fixture, task);
        let path = identity_path(&ready);
        match drift {
            "server_repository" => {
                fixture.state.lock().unwrap().repository_override = Some(
                    json!({"repository_index":0,"repository_name":"other","namespace":"","policy_flags":0,"tombstoned":false}),
                );
            }
            "repository" => {
                let config_path = fixture.root.join(".ait/config.json");
                let mut config: Value =
                    serde_json::from_slice(&fs::read(&config_path).unwrap()).unwrap();
                config["repository_index"] = json!(1);
                fs::write(config_path, config.to_string()).unwrap();
            }
            "local_head" => {
                let (later, edit) = fixture.start("later");
                fs::write(edit.join("later.txt"), "later\n").unwrap();
                fixture.finish_local(&later, &edit);
            }
            "remote_base" => fixture.state.lock().unwrap().head = final_id,
            "target_id" => fixture.state.lock().unwrap().target_id = "LNE-00000002".into(),
            "missing_target" => fixture.state.lock().unwrap().target_missing = true,
            "null_target" => fixture.state.lock().unwrap().target_null_head = true,
            _ => unreachable!(),
        }
        fixture.state.lock().unwrap().requests.clear();
        assert!(!apply(&fixture, task, &path).status.success(), "{drift}");
        assert_no_writes(&fixture);
        fs::remove_dir_all(
            ready["expected_identity"]["evidence_path"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
    }
}

#[test]
fn read_only_preview_missing_or_null_target_never_initializes_it() {
    for missing in [false, true] {
        let fixture = Fixture::new();
        let (tasks, _) = fixture.initial_batch();
        fixture.state.lock().unwrap().target_missing = missing;
        fixture.state.lock().unwrap().target_null_head = !missing;
        let before = fixture.snapshots();
        let output = run(
            &fixture.root,
            &[
                "workflow",
                "ready",
                tasks.last().unwrap(),
                "--remote",
                "origin",
                "--summary",
                SUMMARY,
            ],
        );
        assert!(!output.status.success());
        assert_eq!(fixture.snapshots(), before);
        assert_no_writes(&fixture);
    }
}

#[test]
fn named_target_preview_preserves_its_exact_branch_and_ordered_source_receipts() {
    let fixture = Fixture::new();
    let base = fixture.head();
    fixture
        .repo()
        .line_store()
        .unwrap()
        .create_line("preview-topic", Some(&base), "2026-12-08T00:00:00Z")
        .unwrap();
    fixture.state.lock().unwrap().target_name = "preview-topic".into();
    let mut tasks = Vec::new();
    let mut final_id = base;
    for label in ["topic-first", "topic-second"] {
        let edit = fixture.scratch.join(label);
        let started = cli(
            &fixture.root,
            &[
                "task",
                "start",
                "--local",
                "--title",
                label,
                "--intent",
                label,
                "--target-branch",
                "preview-topic",
                "--edit-root",
                edit.to_str().unwrap(),
            ],
        );
        let task = started["task_id"].as_str().unwrap().to_string();
        fs::write(edit.join(format!("{label}.txt")), label).unwrap();
        final_id = fixture.finish_local(&task, &edit);
        tasks.push(task);
    }
    let ready = preview(&fixture, tasks.last().unwrap());
    assert_eq!(ready["expected_identity"]["target_branch"], "preview-topic");
    assert_eq!(
        ready["expected_identity"]["target_branch_id"],
        "LNE-00000001"
    );
    assert_eq!(
        ready["expected_identity"]["revision_commit_id"],
        result_reader::public_id(&final_id)
    );
    assert_no_writes(&fixture);
    let path = identity_path(&ready);
    let result = apply(&fixture, tasks.last().unwrap(), &path);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stdout)
    );
    let state = fixture.state.lock().unwrap();
    assert_eq!(state.batches[0].manifest["target_line"], "preview-topic");
    assert_eq!(
        state.batches[0].manifest["history_entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["local_task_id"].as_str().unwrap())
            .collect::<Vec<_>>(),
        tasks.iter().map(String::as_str).collect::<Vec<_>>()
    );
    fs::remove_dir_all(
        ready["expected_identity"]["evidence_path"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
}

#[test]
fn site_shaped_preview_selects_only_the_single_branch_task_after_the_remote_base() {
    let fixture = Fixture::new();
    let base = fixture.head();
    let (excluded, main_head) = fixture.initial_batch();
    let branch = fixture
        .repo()
        .line_store()
        .unwrap()
        .create_line("observatory-public", Some(&base), "2026-12-08T00:00:00Z")
        .unwrap();
    assert_ne!(branch.line_id, "LNE-0000008B");
    {
        let mut state = fixture.state.lock().unwrap();
        state.target_name = "observatory-public".into();
        state.target_id = "LNE-0000008B".into();
    }
    let edit = fixture.scratch.join("isolated-site");
    let started = cli(
        &fixture.root,
        &[
            "task",
            "start",
            "--local",
            "--title",
            "Isolated Site source",
            "--intent",
            "Seal one completed branch source",
            "--target-branch",
            "observatory-public",
            "--edit-root",
            edit.to_str().unwrap(),
        ],
    );
    let task = started["task_id"].as_str().unwrap();
    fs::write(edit.join("site.html"), "<main>Isolated source</main>\n").unwrap();
    let final_id = fixture.finish_local(task, &edit);
    let ready = preview(&fixture, task);
    let evidence = PathBuf::from(
        ready["expected_identity"]["evidence_path"]
            .as_str()
            .unwrap(),
    );
    let manifest: Value =
        serde_json::from_slice(&fs::read(evidence.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(
        ready["expected_identity"]["target_branch_id"],
        "LNE-0000008B"
    );
    assert_eq!(manifest["base_snapshot_id"], base);
    assert_eq!(manifest["revision_snapshot_id"], final_id);
    let entries = manifest["history_entries"].as_array().unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0]["local_task_id"], task);
    assert!(entries[0]["changes"].as_array().unwrap().is_empty());
    assert_eq!(entries[0]["snapshots"].as_array().unwrap().len(), 1);
    assert_eq!(entries[0]["snapshots"][0]["snapshot_id"], final_id);
    assert!(excluded.iter().all(|id| entries
        .iter()
        .all(|row| row["local_task_id"] != id.as_str())));
    assert_eq!(fixture.head(), main_head);
    assert_eq!(ready["package_preview"]["source_count"], 1);
    assert!(ready.get("source_history").is_none());
    assert_no_writes(&fixture);
    let output = apply(&fixture, task, &identity_path(&ready));
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert_eq!(fixture.state.lock().unwrap().batches[0].manifest, manifest);
    fs::remove_dir_all(evidence).unwrap();
}

#[test]
fn unpublished_plan_inputs_stop_read_only_preview_without_implicit_plan_sync() {
    let fixture = Fixture::new();
    let config_path = fixture.root.join(".ait/config.json");
    let mut config: Value = serde_json::from_slice(&fs::read(&config_path).unwrap()).unwrap();
    config["sprint"] = json!("on");
    config["plan_task_binding"] = json!({"mode":"required"});
    fs::write(config_path, config.to_string()).unwrap();
    fs::create_dir_all(fixture.root.join("docs/sprints")).unwrap();
    fs::write(fixture.root.join("docs/sprints/preview.md"), "# Preview [plan-ref: fixture/preview]\n\n- [ ] Build a source. [ref: fixture/preview/source]\n").unwrap();
    let edit = fixture.scratch.join("plan-source");
    let started = cli(
        &fixture.root,
        &[
            "task",
            "start",
            "--local",
            "--from",
            "docs/sprints/preview.md#fixture/preview/source",
            "--intent",
            "Plan-bound package",
            "--edit-root",
            edit.to_str().unwrap(),
        ],
    );
    let task = started["task_id"].as_str().unwrap();
    fs::write(edit.join("planned.txt"), "Plan-bound source\n").unwrap();
    fixture.finish_local(task, &edit);
    let snapshots = fixture.snapshots();
    let output = run(
        &fixture.root,
        &[
            "workflow",
            "ready",
            task,
            "--remote",
            "origin",
            "--summary",
            SUMMARY,
        ],
    );
    assert!(!output.status.success());
    assert!(
        result_reader::error_text(&output).contains("unpublished"),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert_no_writes(&fixture);
    assert_eq!(fixture.snapshots(), snapshots);
}

#[test]
fn lost_guarded_upload_acknowledgement_never_selects_another_job_even_after_new_preview() {
    let fixture = Fixture::new();
    let (tasks, _) = fixture.initial_batch();
    let task = tasks.last().unwrap();
    let first = preview(&fixture, task);
    let path = identity_path(&first);
    fixture.state.lock().unwrap().lose_prepare_response = true;
    assert!(!apply(&fixture, task, &path).status.success());
    assert_eq!(fixture.state.lock().unwrap().batches.len(), 1);
    for fresh_preview in [false, true] {
        let pin = if fresh_preview {
            preview(&fixture, task)
        } else {
            first.clone()
        };
        fixture.state.lock().unwrap().requests.clear();
        let output = apply(&fixture, task, &identity_path(&pin));
        assert!(!output.status.success());
        assert!(result_reader::error_text(&output).contains("UPLOAD_ACKNOWLEDGEMENT_UNKNOWN"));
        assert!(fixture
            .state
            .lock()
            .unwrap()
            .requests
            .iter()
            .all(|(method, _)| method == "GET"));
        assert_eq!(fixture.state.lock().unwrap().batches.len(), 1);
        if fresh_preview {
            fs::remove_dir_all(pin["expected_identity"]["evidence_path"].as_str().unwrap())
                .unwrap();
        }
    }
    fs::remove_dir_all(
        first["expected_identity"]["evidence_path"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
}

#[test]
fn changed_plan_artifact_stops_guarded_upload_without_implicit_sync() {
    for during_final_read in [false, true] {
        let fixture = Fixture::new();
        let (tasks, _) = fixture.initial_batch();
        let task = tasks.last().unwrap();
        let artifact = fixture.root.join("docs/preview-plan.md");
        fs::create_dir_all(artifact.parent().unwrap()).unwrap();
        fs::write(&artifact, "# Preview inputs [plan-ref: fixture/preview-inputs]\n\n- [ ] Keep this exact input. [ref: fixture/preview-inputs/keep]\n").unwrap();
        cli(
            &fixture.root,
            &["plan", "sync", "docs/preview-plan.md", "--local"],
        );
        let ready = preview(&fixture, task);
        let snapshots = fixture.snapshots();
        if during_final_read {
            let mut state = fixture.state.lock().unwrap();
            state.target_reads = 0;
            state.plan_drift_on_second_target_read = Some(artifact.clone());
        } else {
            let mut changed = fs::read_to_string(&artifact).unwrap();
            changed.push_str("\nChanged Plan inputs before guarded ready.\n");
            fs::write(artifact, changed).unwrap();
        }
        fixture.state.lock().unwrap().requests.clear();
        let result = apply(&fixture, task, &identity_path(&ready));
        assert!(!result.status.success());
        assert_no_writes(&fixture);
        assert_eq!(fixture.snapshots(), snapshots);
        fs::remove_dir_all(
            ready["expected_identity"]["evidence_path"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
    }
}
