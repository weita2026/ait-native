use super::*;
use crate::foundation::operational_binary_v0::*;
use crate::foundation::prepared_ci_runtime::{
    ManagedCiPackage, ManagedCiPackagePaths, PreparedCiTarget,
};
use crate::foundation::remote_binary_db::{BinaryDbError, StoreResult};
use crate::foundation::server_operational_job_domain::WorkerJobCompactCiEvidence;
use crate::foundation::server_operational_worker_jobs::{
    ServerOperationalWorkerJobStore, WorkerJobDomainAuthority, WorkerJobEntry,
};
use crate::foundation::workflow_binary_v0::*;
use crate::foundation::workflow_package::WorkflowPackageManifest;
use crate::foundation::workflow_package_contract::{
    PackageEvidenceRequest, PackageExpectedIdentity, PackageFinishRequest,
};
use sha2::{Digest, Sha256};
use std::sync::Arc;

struct Domain;
impl WorkerJobDomainAuthority for Domain {
    fn validate_patchset_index(&self, _: u32) -> StoreResult<()> {
        Ok(())
    }
    fn validate_snapshot_index(&self, _: u32) -> StoreResult<()> {
        Ok(())
    }
}

struct Fixture {
    _root: tempfile::TempDir,
    db: TestDb,
    workflow: BinaryDbServerWorkflowV0Store<TestDb>,
    job: WorkerJobEntry,
    identity: PackageExpectedIdentity,
    request: PackageFinishRequest,
    original: JsonValue,
    manifest: WorkflowPackageManifest,
    jobs: ServerOperationalWorkerJobStore,
}

fn fixture(tasks: usize) -> Fixture {
    fixture_with_source_change(tasks, false)
}

fn fixture_with_source_change(tasks: usize, include_source_change: bool) -> Fixture {
    let root = tempfile::tempdir().unwrap();
    let original = initialized_db("accepted-zero");
    let authority = root.path().join("0");
    fs::rename(original.authority_root().as_path(), &authority).unwrap();
    let db = TestDb::test_fixture(
        RepoId::new("REPO-V0"),
        RepoName::new("repo"),
        StorePath::new(authority.clone()),
        StoreGeneration::new(1),
    );
    seed_content(&db);
    let ids = ["SNP-0000000000A1", "SNP-0000000000A2", "SNP-0000000000A3"];
    let mut entries = (0..tasks)
        .map(|i| {
            json!({
                "local_task_id":format!("LT-{:04}", i+1), "expected_remote_task_id":null,
                "task":{"title":format!("Source {i}"),"intent":"Publish original completed source"},
                "pre_land_target_snapshot_id":ids[i], "landed_snapshot_id":ids[i+1],
                "landed_at_s":100+i, "changes":[],
                "snapshots":[{"snapshot_id":ids[i+1],"created_at_s":1,"local_change_ref":null}]
            })
        })
        .collect::<Vec<_>>();
    if include_source_change {
        entries[0]["changes"] = json!([{
            "local_change_id":"C-01","local_change_ref":"LT-0001/C-01",
            "expected_remote_change_ref":null,
            "change":{"title":"Original source Change","base_line":"main","fork_snapshot_id":ids[0]}
        }]);
        entries[0]["snapshots"][0]["local_change_ref"] = json!("LT-0001/C-01");
    }
    let manifest: WorkflowPackageManifest = serde_json::from_value(json!({
        "contract":"workflow-package/v1","repository_index":0,"target_line":"main",
        "base_snapshot_id":ids[0],"revision_snapshot_id":ids[tasks],
        "author_mode":"ai_with_human_review","summary":"Publish original source history","history_entries":entries,
        "content":{"object_packs":[],"tree_packs":[],"blob_locators":[],
            "tree_locators":[],"snapshots":[],"line_update":null,"capture_binding":null}
    }))
    .unwrap();
    let workflow = BinaryDbServerWorkflowV0Store::new_remote_frozen(db.clone(), "")
        .unwrap()
        .with_repository_index(0);
    let actor = workflow
        .resolve_user_actor(&UserActorIdentity::new("Reviewer", "reviewer@example.test").unwrap())
        .unwrap();
    let jobs = ServerOperationalWorkerJobStore::new(0, &authority, Arc::new(Domain)).unwrap();
    jobs.initialize().unwrap();
    let worktree = root.path().join("managed/job");
    fs::create_dir_all(worktree.join("source")).unwrap();
    fs::write(worktree.join("package.zst"), b"sealed zero fixture").unwrap();
    let source = ManagedCiPackage::open(
        0,
        ManagedCiPackagePaths {
            managed_root: root.path().join("managed"),
            sources: worktree.join("source"),
            package: worktree.join("package.zst"),
            worktree,
        },
        Sha256::digest(b"sealed zero fixture").into(),
        PreparedCiTarget {
            target_line: "main".into(),
            base_snapshot_id: manifest.base_snapshot_id.clone(),
            revision_snapshot_id: manifest.revision_snapshot_id.clone(),
        },
    )
    .unwrap();
    let job = jobs.enqueue_prepared_ci(source.clone(), 1, 100).unwrap();
    jobs.with_exclusive_queue(|queue| {
        let running = queue.replace(
            job.key.worker_job_index,
            ServerWorkerJobRecord {
                state_kind: WORKER_JOB_STATE_RUNNING,
                attempt_count: 1,
                locked_at_s: 200,
                updated_at_s: 200,
                ..job.record
            },
        )?;
        jobs.commit_prepared_ci_result(
            running,
            WorkerJobCompactCiEvidence {
                ci_completed_at_s: 900,
                ci_run_seq: 1,
                selected_suite_count: 1,
                suite_result_count: 1,
                blocking_failure_count: 0,
                overall_status: CI_STATUS_PASS,
                tests_status: CI_STATUS_PASS,
                lint_status: CI_STATUS_PASS,
            },
        )?;
        queue.replace(
            job.key.worker_job_index,
            ServerWorkerJobRecord {
                state_kind: WORKER_JOB_STATE_SUCCEEDED,
                outcome_kind: WORKER_JOB_OUTCOME_COMPLETED,
                locked_at_s: 0,
                updated_at_s: 901,
                ..running.record
            },
        )?;
        Ok(())
    })
    .unwrap();
    let identity = source.expected_identity(job.key).unwrap();
    for (operation, payload, at) in [
        (
            "review",
            json!({"reviewer":"Reviewer","reviewer_kind":"user","action":"approve"}),
            1001,
        ),
        (
            "review",
            json!({"reviewer":"Reviewer","reviewer_kind":"user","action":"code_review_summary"}),
            1002,
        ),
        (
            "review",
            json!({"reviewer":"Reviewer","reviewer_kind":"user","action":"task_approve"}),
            1003,
        ),
        (
            "attestation",
            json!({"author_mode":"ai_with_human_review","verification_state":"pass",
            "require_tests_pass":true,"require_lint_pass":true,"require_human_review":true}),
            1004,
        ),
    ] {
        let request = PackageEvidenceRequest::parse(&json!({
            "contract":"workflow-package-evidence/v1","operation":operation,
            "idempotency_key":format!("{operation}-{at}"),"actor_key_index":actor,
            "expected_identity":identity,"payload":payload,
        }))
        .unwrap();
        let accepted = workflow
            .validate_package_evidence(&request, &manifest.author_mode)
            .unwrap();
        jobs.prepared_ci_runtime()
            .accept_evidence(job.key, request, accepted, at)
            .unwrap();
    }
    let prepared = workflow
        .prepare_workflow_package_history(&manifest, &identity)
        .unwrap();
    let committed = jobs
        .finish_prepared_ci(
            &db,
            job.key.worker_job_index,
            source.sha256(),
            |tx, context| {
                workflow
                    .publish_workflow_package_in_write(
                        tx,
                        prepared,
                        &identity,
                        actor,
                        context.evidence,
                        &context.actions,
                        "direct",
                    )
                    .map_err(BinaryDbError::invalid_domain_data)
            },
        )
        .unwrap();
    let request = PackageFinishRequest::parse(&json!({
        "contract":"task-land-package-guarded/v1","idempotency_key":identity.idempotency_key(),
        "actor_key_index":actor,"target_line":"main","mode":"direct","expected_identity":identity
    }))
    .unwrap();
    Fixture {
        _root: root,
        db,
        workflow,
        job: jobs.get(job.key.worker_job_index).unwrap(),
        identity,
        request,
        original: committed.result,
        manifest,
        jobs,
    }
}

fn bytes(f: &Fixture) -> BTreeMap<String, Vec<u8>> {
    fs::read_dir(f.db.authority_root().as_path())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            matches!(
                path.extension().and_then(|s| s.to_str()),
                Some("bin" | "idx")
            )
        })
        .map(|path| {
            (
                path.file_name().unwrap().to_str().unwrap().into(),
                fs::read(path).unwrap(),
            )
        })
        .collect()
}

fn replay(f: &Fixture) -> JsonValue {
    f.workflow
        .lookup_workflow_package_finish(f.job, &f.request)
        .unwrap()
        .unwrap()
}

#[test]
fn accepted_zero_change_replay_preserves_only_native_facts_after_reopen_or_head_move() {
    for tasks in [1, 2] {
        let mut f = fixture(tasks);
        if tasks == 1 {
            ServerBinaryDbLineStore::<_, 1>::new(f.db.clone())
                .set_line_head("main", 3, 5000)
                .unwrap();
        }
        f.workflow = BinaryDbServerWorkflowV0Store::new_remote_frozen(f.db.clone(), "")
            .unwrap()
            .with_repository_index(0);
        let before = bytes(&f);
        for _ in 0..2 {
            let result = replay(&f);
            assert_eq!(
                result["expected_identity"],
                serde_json::to_value(&f.identity).unwrap()
            );
            assert_eq!(result["outcome"], "incomplete");
            assert_eq!(result["entries"], json!([]));
            assert_eq!(result["patchset_id"], f.original["patchset_id"]);
            assert_eq!(result["submission_id"], f.original["submission_id"]);
            assert!(f.workflow.selected_package_job_is_accepted(f.job).unwrap());
            assert_eq!(bytes(&f), before);
        }
    }
}

#[test]
fn accepted_zero_change_description_cannot_supply_or_erase_membership() {
    let f = fixture(2);
    let path =
        f.db.resolve_payload_path(&WorkflowBinaryV0Codec::patchset_summary_file())
            .unwrap();
    let original = fs::read(&path).unwrap();
    let expected = replay(&f);
    for description in [b"a human edit".to_vec(), Vec::new(), original] {
        fs::write(&path, description).unwrap();
        let before = bytes(&f);
        assert_eq!(replay(&f), expected);
        assert_eq!(bytes(&f), before);
    }
}

#[test]
fn accepted_zero_change_requires_exact_native_job_candidate_and_receipt() {
    for variant in ["task", "patchset", "base", "revision", "duplicate"] {
        let f = fixture(2);
        let mut tx = BinaryDbWriteTxn::begin(&f.db, BinaryDbCommandScope::ServerLand).unwrap();
        let mut land = WorkflowBinaryV0Codec::decode_land(
            &tx.read_record(WorkflowBinaryV0Codec::land_file(), 0)
                .unwrap(),
        )
        .unwrap();
        match variant {
            "task" => land.task_index = 0,
            "patchset" => land.patchset_index = 100,
            "base" => land.pre_land_target_snapshot_index_plus1 = 2,
            "revision" => land.landed_snapshot_index_plus1 = 1,
            "duplicate" => {
                land.land_ordinal += 1;
                land.previous_task_land_index_plus1 = 1;
                let index = tx
                    .append_record(
                        WorkflowBinaryV0Codec::land_file(),
                        &WorkflowBinaryV0Codec::encode_land(land).unwrap(),
                    )
                    .unwrap();
                let file = WorkflowBinaryV0Codec::chain_index_file("task_land_index.bin");
                let mut inventory = WorkflowBinaryV0Codec::decode_inventory_index(
                    &tx.read_record(file.clone(), land.task_index).unwrap(),
                )
                .unwrap();
                inventory.latest_index_plus1 = index + 1;
                inventory.count += 1;
                tx.overwrite_record(
                    file,
                    land.task_index,
                    &WorkflowBinaryV0Codec::encode_inventory_index(inventory).unwrap(),
                )
                .unwrap();
            }
            _ => unreachable!(),
        }
        if variant != "duplicate" {
            tx.overwrite_record(
                WorkflowBinaryV0Codec::land_file(),
                0,
                &WorkflowBinaryV0Codec::encode_land(land).unwrap(),
            )
            .unwrap();
        }
        tx.commit().unwrap();
        let before = bytes(&f);
        assert!(
            f.workflow
                .lookup_workflow_package_finish(f.job, &f.request)
                .is_err(),
            "{variant}"
        );
        assert_eq!(bytes(&f), before);
    }
}

// Explicit new Local work is selected by the caller. No correction/v2 digest
// or failure automatically creates this Task or infers the old source set.
#[test]
fn package_explicit_new_correction_task_preserves_terminal_and_active_original_owners() {
    for legacy_candidate in [false, true] {
        let f = fixture_with_source_change(2, true);
        let actor = f.request.actor_key_index;
        let active = f.original["entries"][0]["remote_task_id"].as_str().unwrap();
        let terminal = f.original["entries"][1]["remote_task_id"].as_str().unwrap();
        let snapshots = ServerBinaryDbSnapshotStore::<_, 1>::new(f.db.clone());
        let read = BinaryDbReadTxn::new(&f.db);
        let (parent, template) = snapshots
            .snapshot_by_id(&read, "SNP-0000000000A3")
            .unwrap()
            .unwrap();
        drop(read);
        let candidate_id = "SNP-0000000000A5";
        let line = format!("feature/{}", active.to_ascii_lowercase());
        let line_index = ServerBinaryDbLineStore::<_, 1>::new(f.db.clone())
            .create_line(&line, parent + 1, 1900)
            .unwrap();
        snapshots
            .append_snapshot(
                candidate_id,
                ServerBinarySnapshotRecord {
                    snapshot_hash48: server_snapshot_hash48_from_id(candidate_id).unwrap(),
                    parent_snapshot_index_plus1: parent + 1,
                    line_index_plus1: line_index + 1,
                    created_at_s: 1900,
                    ..template.clone()
                },
                &ServerBinarySnapshotPayload {
                    line_name: line.clone(),
                    message: None,
                },
            )
            .unwrap();
        let mut capture =
            BinaryDbWriteTxn::begin(&f.db, BinaryDbCommandScope::ServerSnapshotCapture).unwrap();
        f.workflow.record_snapshot_capture_in_write(&mut capture, &json!({
            "contract":"ait.snapshot_capture_binding.v2","repository_index":0,"task_id":active,
            "change_ref":null,"snapshot_id":candidate_id,"line_name":line,
        }), false, actor + 1).unwrap();
        capture.commit().unwrap();
        let old = f
            .workflow
            .publish_patchset(
                active,
                &json!({
                    "actor_key_index":actor,"base_snapshot_id":"SNP-0000000000A3",
                    "revision_snapshot_id":candidate_id,"author_mode":"ai_with_human_review",
                    "summary":"Original candidate awaiting correction"
                }),
            )
            .unwrap();
        assert_eq!(old["patchset_id"], format!("{active}/P-01"));
        // An ordinary active-Task finding creates its real Change in the same
        // Task. It is not represented as a fabricated completed Local Change.
        let correction = f
            .workflow
            .create_change(
                "repo",
                &json!({
                    "actor_key_index":actor,"task_id":active,"title":"Address active Task finding",
                    "base_line":"main","fork_snapshot_id":candidate_id
                }),
            )
            .unwrap();
        assert_eq!(correction["task_id"], active);
        assert_eq!(
            BinaryDbReadTxn::new(&f.db)
                .record_count(WorkflowBinaryV0Codec::task_file())
                .unwrap(),
            2
        );
        assert!(f
            .workflow
            .create_change(
                "repo",
                &json!({
                    "actor_key_index":actor,"task_id":terminal,"title":"Must not reopen",
                    "base_line":"main"
                })
            )
            .unwrap_err()
            .contains("terminal"));
        if legacy_candidate {
            // Isolated historical fixture: the native candidate is real and
            // unaccepted. Its old machine payload cannot qualify new work.
            let mut tx =
                BinaryDbWriteTxn::begin(&f.db, BinaryDbCommandScope::ServerWorkflow).unwrap();
            let mut record = WorkflowBinaryV0Codec::decode_frozen_patchset(
                &tx.read_record(WorkflowBinaryV0Codec::patchset_file(), 1)
                    .unwrap(),
            )
            .unwrap();
            let raw = WorkflowBinaryV0Codec::encode_single_text_payload(
                "ait-history-promotion/v1 {\"entries\":[]}",
                "legacy fixture",
            )
            .unwrap();
            record.summary_offset = tx
                .append_payload(WorkflowBinaryV0Codec::patchset_summary_file(), &raw)
                .unwrap()
                .payload_offset;
            record.summary_len = raw.len().try_into().unwrap();
            tx.overwrite_record(
                WorkflowBinaryV0Codec::patchset_file(),
                1,
                &WorkflowBinaryV0Codec::encode_frozen_patchset(record).unwrap(),
            )
            .unwrap();
            tx.commit().unwrap();
        }
        snapshots
            .append_snapshot(
                "SNP-0000000000A4",
                ServerBinarySnapshotRecord {
                    snapshot_hash48: server_snapshot_hash48_from_id("SNP-0000000000A4").unwrap(),
                    parent_snapshot_index_plus1: parent + 1,
                    created_at_s: 2000,
                    ..template
                },
                &ServerBinarySnapshotPayload {
                    line_name: "main".into(),
                    message: Some("Explicit new Local correction Task".into()),
                },
            )
            .unwrap();
        let mut manifest = f.manifest.clone();
        manifest.base_snapshot_id = "SNP-0000000000A3".into();
        manifest.revision_snapshot_id = "SNP-0000000000A4".into();
        manifest.summary =
            Some("Correct the published source through explicitly selected new work".into());
        for (entry, mapping) in manifest
            .history_entries
            .iter_mut()
            .zip(f.original["entries"].as_array().unwrap())
        {
            entry.expected_remote_task_id =
                Some(mapping["remote_task_id"].as_str().unwrap().into());
            for (change, mapped) in entry
                .changes
                .iter_mut()
                .zip(mapping["changes"].as_array().unwrap())
            {
                change.expected_remote_change_ref =
                    Some(mapped["remote_change_ref"].as_str().unwrap().into());
            }
        }
        manifest.history_entries.push(serde_json::from_value(json!({
            "local_task_id":"LT-0003","expected_remote_task_id":null,
            "task":{"title":"Explicit correction","intent":"Complete new work on the original Local target"},
            "pre_land_target_snapshot_id":"SNP-0000000000A3","landed_snapshot_id":"SNP-0000000000A4",
            "landed_at_s":2100,"changes":[],"snapshots":[{"snapshot_id":"SNP-0000000000A4","created_at_s":2000,"local_change_ref":null}]
        })).unwrap());
        let old_bytes = bytes(&f);
        let preserved_files = [
            (WorkflowBinaryV0Codec::task_file(), 0),
            (WorkflowBinaryV0Codec::task_file(), 1),
            (WorkflowBinaryV0Codec::change_file(), 0),
            (WorkflowBinaryV0Codec::change_file(), 1),
        ];
        let old_owners = preserved_files
            .iter()
            .map(|(file, index)| {
                BinaryDbReadTxn::new(&f.db)
                    .read_record(file.clone(), *index)
                    .unwrap()
            })
            .collect::<Vec<_>>();
        let path = f._root.path().join("managed/explicit-correction");
        fs::create_dir_all(path.join("source")).unwrap();
        fs::write(
            path.join("package.zst"),
            b"explicitly selected fresh correction package",
        )
        .unwrap();
        let source = ManagedCiPackage::open(
            0,
            ManagedCiPackagePaths {
                managed_root: f._root.path().join("managed"),
                sources: path.join("source"),
                package: path.join("package.zst"),
                worktree: path,
            },
            Sha256::digest(b"explicitly selected fresh correction package").into(),
            PreparedCiTarget {
                target_line: "main".into(),
                base_snapshot_id: manifest.base_snapshot_id.clone(),
                revision_snapshot_id: manifest.revision_snapshot_id.clone(),
            },
        )
        .unwrap();
        let job = f.jobs.enqueue_prepared_ci(source.clone(), 1, 2200).unwrap();
        let identity = source.expected_identity(job.key).unwrap();
        let ci = WorkerJobCompactCiEvidence {
            ci_completed_at_s: 2300,
            ci_run_seq: 1,
            selected_suite_count: 1,
            suite_result_count: 1,
            blocking_failure_count: 0,
            overall_status: CI_STATUS_PASS,
            tests_status: CI_STATUS_PASS,
            lint_status: CI_STATUS_PASS,
        };
        f.jobs
            .with_exclusive_queue(|queue| {
                let running = queue.replace(
                    job.key.worker_job_index,
                    ServerWorkerJobRecord {
                        state_kind: WORKER_JOB_STATE_RUNNING,
                        attempt_count: 1,
                        locked_at_s: 2250,
                        updated_at_s: 2250,
                        ..job.record
                    },
                )?;
                f.jobs.commit_prepared_ci_result(running, ci)?;
                queue.replace(
                    job.key.worker_job_index,
                    ServerWorkerJobRecord {
                        state_kind: WORKER_JOB_STATE_SUCCEEDED,
                        outcome_kind: WORKER_JOB_OUTCOME_COMPLETED,
                        locked_at_s: 0,
                        updated_at_s: 2301,
                        ..running.record
                    },
                )?;
                Ok(())
            })
            .unwrap();
        // Passing CI alone cannot consume this new Task. Each governance fact
        // comes from this new selected execution, never the original Job.
        let prepared = f
            .workflow
            .prepare_workflow_package_history(&manifest, &identity)
            .unwrap();
        assert!(f
            .jobs
            .finish_prepared_ci(
                &f.db,
                job.key.worker_job_index,
                source.sha256(),
                |tx, context| {
                    f.workflow
                        .publish_workflow_package_in_write(
                            tx,
                            prepared,
                            &identity,
                            actor,
                            context.evidence,
                            &context.actions,
                            "direct",
                        )
                        .map_err(BinaryDbError::invalid_domain_data)
                }
            )
            .is_err());
        assert_eq!(
            BinaryDbReadTxn::new(&f.db)
                .record_count(WorkflowBinaryV0Codec::task_file())
                .unwrap(),
            2
        );
        for (operation, payload, at) in [
            (
                "review",
                json!({"reviewer":"Reviewer","reviewer_kind":"user","action":"approve"}),
                2401,
            ),
            (
                "review",
                json!({"reviewer":"Reviewer","reviewer_kind":"user","action":"code_review_summary"}),
                2402,
            ),
            (
                "review",
                json!({"reviewer":"Reviewer","reviewer_kind":"user","action":"task_approve"}),
                2403,
            ),
            (
                "attestation",
                json!({"author_mode":"ai_with_human_review","verification_state":"pass","require_tests_pass":true,"require_lint_pass":true,"require_human_review":true}),
                2404,
            ),
        ] {
            let request=PackageEvidenceRequest::parse(&json!({"contract":"workflow-package-evidence/v1","operation":operation,"idempotency_key":format!("explicit-{at}"),"actor_key_index":actor,"expected_identity":identity,"payload":payload})).unwrap();
            let accepted = f
                .workflow
                .validate_package_evidence(&request, &manifest.author_mode)
                .unwrap();
            f.jobs
                .prepared_ci_runtime()
                .accept_evidence(job.key, request, accepted, at)
                .unwrap();
        }
        let prepared = f
            .workflow
            .prepare_workflow_package_history(&manifest, &identity)
            .unwrap();
        let committed = f
            .jobs
            .finish_prepared_ci(
                &f.db,
                job.key.worker_job_index,
                source.sha256(),
                |tx, context| {
                    f.workflow
                        .publish_workflow_package_in_write(
                            tx,
                            prepared,
                            &identity,
                            actor,
                            context.evidence,
                            &context.actions,
                            "direct",
                        )
                        .map_err(BinaryDbError::invalid_domain_data)
                },
            )
            .unwrap();
        let result = committed.result;
        assert_eq!(
            &result["entries"].as_array().unwrap()[..2],
            f.original["entries"].as_array().unwrap().as_slice()
        );
        assert_eq!(result["patchset_id"], "RT-0003/P-01");
        let after = bytes(&f);
        for file in [
            "patchset.bin",
            "patchset_summary_payload.bin",
            "snapshot_link.bin",
            "land.bin",
        ] {
            assert!(
                after[file].starts_with(&old_bytes[file]),
                "old {file} changed"
            );
        }
        let read = BinaryDbReadTxn::new(&f.db);
        for ((file, index), old) in preserved_files.iter().zip(&old_owners) {
            assert_eq!(&read.read_record(file.clone(), *index).unwrap(), old);
        }
        assert_eq!(
            read.record_count(WorkflowBinaryV0Codec::task_file())
                .unwrap(),
            3
        );
        assert_eq!(
            read.record_count(WorkflowBinaryV0Codec::patchset_file())
                .unwrap(),
            3
        );
        assert_eq!(
            read.record_count(WorkflowBinaryV0Codec::land_file())
                .unwrap(),
            2
        );
        assert!(
            read.record_count(WorkflowBinaryV0Codec::policy_file())
                .unwrap()
                >= 2
        );
        drop(read);
        let bound = f.jobs.get(job.key.worker_job_index).unwrap();
        assert_eq!(bound.record.patchset_index_plus1, 3);
        let request=PackageFinishRequest::parse(&json!({"contract":"task-land-package-guarded/v1","idempotency_key":identity.idempotency_key(),"actor_key_index":actor,"target_line":"main","mode":"direct","expected_identity":identity})).unwrap();
        let before_retry = bytes(&f);
        let replay = f
            .workflow
            .lookup_workflow_package_finish(bound, &request)
            .unwrap()
            .unwrap();
        assert_eq!(replay["outcome"], "incomplete");
        assert_eq!(replay["patchset_id"], result["patchset_id"]);
        assert_eq!(bytes(&f), before_retry);
        validate_frozen_server_workflow_v0(&f.db).unwrap();
    }
}
