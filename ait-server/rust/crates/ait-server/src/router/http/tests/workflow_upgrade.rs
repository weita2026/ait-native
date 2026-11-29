use super::*;
use crate::operational_binary_runtime::initialize_installed_runtime;
use ait_server_core::foundation::remote_binary_db::{
    BinaryDbCommandScope, BinaryDbWriteTxn, FilesystemServerRemoteBinaryDb, RepoId, RepoName,
    StoreGeneration, StorePath,
};
use ait_server_core::foundation::server_binary_db_schema_registry::SERVER_BINARY_DB_BIN_SCHEMAS;
use ait_server_core::foundation::server_content_binary_db::{
    server_snapshot_hash48_from_id, ServerBinaryDbLineStore, ServerBinaryDbSnapshotStore,
    ServerBinarySnapshotPayload, ServerBinarySnapshotRecord,
};
use ait_server_core::foundation::server_workflow_store::{
    ServerWorkflowChangeStore, ServerWorkflowTaskStore,
};
use ait_server_core::foundation::server_workflow_upgrade::{
    workflow_generation_fingerprint, WorkflowGenerationAdmission,
};
use ait_server_core::foundation::workflow_binary_v0::*;
use ait_server_core::foundation::workflow_binary_v0_adapter::BinaryDbServerWorkflowV0Store;
use std::collections::BTreeSet;

#[tokio::test]
async fn production_router_upgrades_metadata_and_reopens_without_manual_admission() {
    let root = TestDirectory::new("production-metadata-upgrade");
    let config =
        ServerBinaryLifecycleConfig::from_server_data_root(root.0.join("server-data")).unwrap();
    initialize_installed_runtime(&config).unwrap();
    let source = config.activation().unwrap().unwrap();
    let pointer = fs::read(&config.activation_pointer).unwrap();
    let shared_root = source.generation_root.join("repositories/1");
    let db = FilesystemServerRemoteBinaryDb::serving_authority(
        RepoId::new("1"),
        RepoName::new("ait-server"),
        StorePath::new(shared_root.clone()),
        StoreGeneration::new(1),
    );
    let workflow = BinaryDbServerWorkflowV0Store::new_remote_frozen(db.clone(), "SE")
        .unwrap()
        .with_repository_index(1);
    workflow
        .resolve_user_actor(
            &ait_server_core::foundation::workflow_binary_v0_adapter::UserActorIdentity::new(
                "fixture",
                "fixture@example.test",
            )
            .unwrap(),
        )
        .unwrap();
    let main = ServerBinaryDbLineStore::<_, 1>::new(db.clone())
        .create_line("main", 0, 100)
        .unwrap();
    let mut historical_tasks = Vec::new();
    for title in [
        "historical first association",
        "historical second association",
    ] {
        let task = workflow
            .create_task(
                "ait-server",
                &json!({"actor_key_index":0,"title":title,"intent":"Preserve shared immutable history"}),
            )
            .unwrap();
        workflow.create_change("ait-server", &json!({"actor_key_index":0,"task_id":task["task_id"],"title":"A different first old Change title","base_line":"main"})).unwrap();
        historical_tasks.push(task);
    }
    let shared_id = "SNP-0000000000D7";
    let shared = ServerBinaryDbSnapshotStore::<_, 1>::new(db)
        .append_snapshot(
            shared_id,
            ServerBinarySnapshotRecord {
                actor_index_plus1: 0,
                snapshot_meta: 0,
                history_flags: 0,
                payload_len: 0,
                payload_offset: 0,
                snapshot_hash48: server_snapshot_hash48_from_id(shared_id).unwrap(),
                parent_snapshot_index_plus1: 0,
                root_tree_pack_index_plus1: 0,
                root_entry_ordinal: 0,
                line_index_plus1: main + 1,
                manifest_hash: [0; 32],
                file_count: 0,
                total_bytes: 0,
                created_at_s: 123,
            },
            &ServerBinarySnapshotPayload {
                line_name: "main".into(),
                message: None,
            },
        )
        .unwrap();
    for index in 0..4 {
        let directory = source
            .generation_root
            .join("repositories")
            .join(index.to_string());
        for schema in SERVER_BINARY_DB_BIN_SCHEMAS
            .iter()
            .filter(|schema| schema.layout_id == 2)
        {
            let path = directory.join(schema.path);
            let mut bytes = fs::read(&path).unwrap();
            let widths = match schema.path {
                "task.bin" => Some((64, 60)),
                "change.bin" => Some((72, 68)),
                "snapshot.bin" => Some((92, 88)),
                "land.bin" => Some((52, 48)),
                "plan.bin" => Some((52, 48)),
                "plan_revision.bin" => Some((60, 56)),
                _ => None,
            };
            if let Some((width, prefix)) = widths {
                bytes = [
                    bytes[..4].to_vec(),
                    bytes[4..]
                        .chunks_exact(width)
                        .flat_map(|row| row[..prefix].iter().copied())
                        .collect(),
                ]
                .concat();
            }
            bytes[..4].copy_from_slice(&1u32.to_le_bytes());
            fs::write(path, bytes).unwrap();
        }
        fs::write(
            directory.join("snapshot_link_payload.bin"),
            1u32.to_le_bytes(),
        )
        .unwrap();
    }
    let mut links = 1u32.to_le_bytes().to_vec();
    let mut retired = 1u32.to_le_bytes().to_vec();
    let mut owners = 1u32.to_le_bytes().to_vec();
    for task in 0u32..2 {
        let mut row = vec![0; 40];
        row[2..4].copy_from_slice(&10u16.to_le_bytes());
        row[4..12].copy_from_slice(&(retired.len() as u64).to_le_bytes());
        row[12..16].copy_from_slice(&task.to_le_bytes());
        row[20..24].copy_from_slice(&shared.to_le_bytes());
        row[32..40].copy_from_slice(&123u64.to_le_bytes());
        links.extend_from_slice(&row);
        retired.extend_from_slice(&[0; 10]);
        owners.extend_from_slice(
            &WorkflowBinaryV0Codec::encode_task_snapshot_index(V0OrdinalIndexRecord {
                latest_index_plus1: task + 1,
                count: 1,
                next_ordinal: 1,
                reserved0: 0,
            })
            .unwrap(),
        );
    }
    fs::write(shared_root.join("snapshot_link.bin"), links).unwrap();
    fs::write(shared_root.join("snapshot_link_payload.bin"), retired).unwrap();
    fs::write(shared_root.join("task_snapshot_index.bin"), owners).unwrap();
    let old = workflow_generation_fingerprint(&source.generation_root).unwrap();
    let app = build_router(config.clone());
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/healthz")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let current = workflow_generation_fingerprint(&source.generation_root).unwrap();
    assert_ne!(current, old);
    assert_eq!(fs::read(&config.activation_pointer).unwrap(), pointer);
    assert_eq!(fs::read(shared_root.join("change.bin")).unwrap().len(), 4);
    let links = fs::read(shared_root.join("snapshot_link.bin")).unwrap();
    assert_eq!(links.len(), 4 + 2 * 22);
    for (task, raw) in links[4..].chunks_exact(22).enumerate() {
        let link = WorkflowBinaryV0Codec::decode_snapshot_link(raw).unwrap();
        assert_eq!(link.task_index, task as u32);
        assert_eq!(link.content_snapshot_index, shared);
        assert_eq!(link.created_at_s, 123);
        assert_eq!(link.snapshot_ordinal, 0);
        assert_eq!(link.change_index_plus1, 0);
    }
    for index in 0..4 {
        let directory = source
            .generation_root
            .join("repositories")
            .join(index.to_string());
        assert!(!directory.join("snapshot_link_payload.bin").exists());
        for schema in SERVER_BINARY_DB_BIN_SCHEMAS {
            assert_eq!(
                &fs::read(directory.join(schema.path)).unwrap()[..4],
                schema.layout_id.to_le_bytes()
            );
        }
    }
    let real = workflow.create_change("ait-server", &json!({"actor_key_index":0,"task_id":historical_tasks[0]["task_id"],"title":"A real target-layout revision","base_line":"main"})).unwrap();
    assert_eq!(real["change_id"], "C-01");
    let current = workflow_generation_fingerprint(&source.generation_root).unwrap();
    drop(app);
    let reopened = build_router(config.clone());
    assert_eq!(
        workflow_generation_fingerprint(&source.generation_root).unwrap(),
        current
    );
    assert_eq!(config.activation().unwrap().unwrap(), source);
    assert_eq!(
        fs::read(shared_root.join("change.bin")).unwrap().len(),
        4 + 72
    );
    drop(reopened);
}

fn admitted_retained_fixture(
    root: &FsPath,
) -> (ServerBinaryLifecycleConfig, Arc<OperationalBinaryRuntime>) {
    let config =
        ServerBinaryLifecycleConfig::from_server_data_root(root.join("server-data")).unwrap();
    initialize_installed_runtime(&config).unwrap();
    let source = config.activation().unwrap().unwrap();
    let db = FilesystemServerRemoteBinaryDb::serving_authority(
        RepoId::new("1"),
        RepoName::new("ait-server"),
        StorePath::new(source.generation_root.join("repositories/1")),
        StoreGeneration::new(1),
    );
    let lines = ServerBinaryDbLineStore::<_, 1>::new(db.clone());
    let line = lines.create_line("main", 0, 1).unwrap();
    let snapshots = ServerBinaryDbSnapshotStore::<_, 1>::new(db.clone());
    for (id, parent, time) in [("SNP-0000000000A1", 0, 1), ("SNP-0000000000A2", 1, 2)] {
        snapshots
            .append_snapshot(
                id,
                ServerBinarySnapshotRecord {
                    actor_index_plus1: 0,
                    snapshot_meta: 0,
                    history_flags: 0,
                    payload_len: 0,
                    payload_offset: 0,
                    snapshot_hash48: server_snapshot_hash48_from_id(id).unwrap(),
                    parent_snapshot_index_plus1: parent,
                    root_tree_pack_index_plus1: 0,
                    root_entry_ordinal: 0,
                    line_index_plus1: line + 1,
                    manifest_hash: [0; 32],
                    file_count: 0,
                    total_bytes: 0,
                    created_at_s: time,
                },
                &ServerBinarySnapshotPayload {
                    line_name: "main".into(),
                    message: None,
                },
            )
            .unwrap();
    }
    lines.set_line_head("main", 1, 3).unwrap();
    let store = BinaryDbServerWorkflowV0Store::new_remote_frozen(db.clone(), "SE").unwrap();
    store
        .resolve_user_actor(
            &ait_server_core::foundation::workflow_binary_v0_adapter::UserActorIdentity::new(
                "fixture",
                "fixture@example.test",
            )
            .unwrap(),
        )
        .unwrap();
    store
        .create_task(
            "ait-server",
            &json!({"actor_key_index":0,"title":"Task primary identity","intent":"Retain the real revision"}),
        )
        .unwrap();
    store
        .create_change(
            "ait-server",
            &json!({"actor_key_index":0,"task_id":"RSET-0001","title":"Deleted initial content","base_line":"main"}),
        )
        .unwrap();
    let mut tx =
        BinaryDbWriteTxn::begin_serving(&db, BinaryDbCommandScope::ServerWorkflow).unwrap();
    let mut initial = WorkflowBinaryV0Codec::decode_change(
        &tx.read_record(WorkflowBinaryV0Codec::change_file(), 0)
            .unwrap(),
    )
    .unwrap();
    let title =
        WorkflowBinaryV0Codec::encode_single_text_payload("Retained correction", "Change title")
            .unwrap();
    let range = tx
        .append_payload(WorkflowBinaryV0Codec::change_payload_file(), &title)
        .unwrap();
    let retained = V0ChangeRecord {
        change_meta: CHANGE_LIFECYCLE_ARCHIVED,
        change_state: CHANGE_STATE_CANCELED,
        change_ordinal: 1,
        previous_change_index_plus1: 1,
        fork_snapshot_index_plus1: 2,
        payload_offset: range.payload_offset,
        payload_len: range.payload_len as u16,
        archived_at_s: initial.updated_at_s,
        ..initial
    };
    initial.change_meta = CHANGE_LIFECYCLE_ARCHIVED | CHANGE_META_SUPERSEDED;
    tx.overwrite_record(
        WorkflowBinaryV0Codec::change_file(),
        0,
        &WorkflowBinaryV0Codec::encode_change(initial).unwrap(),
    )
    .unwrap();
    tx.append_record(
        WorkflowBinaryV0Codec::change_file(),
        &WorkflowBinaryV0Codec::encode_change(retained).unwrap(),
    )
    .unwrap();
    for name in [
        "change_patchset_index.bin",
        "change_land_index.bin",
        "change_snapshot_index.bin",
    ] {
        tx.append_record(
            WorkflowBinaryV0Codec::chain_index_file(name),
            &WorkflowBinaryV0Codec::encode_inventory_index(V0InventoryIndexRecord::default())
                .unwrap(),
        )
        .unwrap();
    }
    tx.overwrite_record(
        WorkflowBinaryV0Codec::chain_index_file("task_change_index.bin"),
        0,
        &WorkflowBinaryV0Codec::encode_ordinal_index(V0OrdinalIndexRecord {
            latest_index_plus1: 2,
            count: 2,
            next_ordinal: 2,
            reserved0: 0,
        })
        .unwrap(),
    )
    .unwrap();
    tx.commit().unwrap();
    drop(tx);
    store
        .create_task(
            "ait-server",
            &json!({"actor_key_index":0,"title":"No Change","intent":"Exact zero-Change query"}),
        )
        .unwrap();
    store
        .create_task(
            "ait-server",
            &json!({"actor_key_index":0,"title":"Multiple real Changes","intent":"Do not select only open revisions"}),
        )
        .unwrap();
    store
        .create_change(
            "ait-server",
            &json!({"actor_key_index":0,"task_id":"RSET-0003","title":"First real revision","base_line":"main"}),
        )
        .unwrap();
    let mut tx =
        BinaryDbWriteTxn::begin_serving(&db, BinaryDbCommandScope::ServerWorkflow).unwrap();
    let first = WorkflowBinaryV0Codec::decode_change(
        &tx.read_record(WorkflowBinaryV0Codec::change_file(), 2)
            .unwrap(),
    )
    .unwrap();
    let title = WorkflowBinaryV0Codec::encode_single_text_payload(
        "Other terminal revision",
        "Change title",
    )
    .unwrap();
    let range = tx
        .append_payload(WorkflowBinaryV0Codec::change_payload_file(), &title)
        .unwrap();
    let second = V0ChangeRecord {
        change_meta: CHANGE_LIFECYCLE_ARCHIVED,
        change_state: CHANGE_STATE_CANCELED,
        change_ordinal: 1,
        previous_change_index_plus1: 3,
        fork_snapshot_index_plus1: 2,
        payload_offset: range.payload_offset,
        payload_len: range.payload_len as u16,
        archived_at_s: first.updated_at_s,
        ..first
    };
    tx.append_record(
        WorkflowBinaryV0Codec::change_file(),
        &WorkflowBinaryV0Codec::encode_change(second).unwrap(),
    )
    .unwrap();
    for name in [
        "change_patchset_index.bin",
        "change_land_index.bin",
        "change_snapshot_index.bin",
    ] {
        tx.append_record(
            WorkflowBinaryV0Codec::chain_index_file(name),
            &WorkflowBinaryV0Codec::encode_inventory_index(V0InventoryIndexRecord::default())
                .unwrap(),
        )
        .unwrap();
    }
    tx.overwrite_record(
        WorkflowBinaryV0Codec::chain_index_file("task_change_index.bin"),
        2,
        &WorkflowBinaryV0Codec::encode_ordinal_index(V0OrdinalIndexRecord {
            latest_index_plus1: 4,
            count: 2,
            next_ordinal: 2,
            reserved0: 0,
        })
        .unwrap(),
    )
    .unwrap();
    tx.commit().unwrap();
    drop(tx);
    for index in 0..4 {
        let root = source
            .generation_root
            .join("repositories")
            .join(index.to_string());
        for schema in SERVER_BINARY_DB_BIN_SCHEMAS
            .iter()
            .filter(|schema| schema.layout_id == 2)
        {
            let path = root.join(schema.path);
            let mut bytes = fs::read(&path).unwrap();
            let widths = match schema.path {
                "task.bin" => Some((64, 60)),
                "change.bin" => Some((72, 68)),
                "snapshot.bin" => Some((92, 88)),
                "land.bin" => Some((52, 48)),
                "plan.bin" => Some((52, 48)),
                "plan_revision.bin" => Some((60, 56)),
                _ => None,
            };
            if let Some((width, prefix)) = widths {
                bytes = [
                    bytes[..4].to_vec(),
                    bytes[4..]
                        .chunks_exact(width)
                        .flat_map(|row| row[..prefix].iter().copied())
                        .collect(),
                ]
                .concat();
            }
            bytes[..4].copy_from_slice(&1u32.to_le_bytes());
            fs::write(path, bytes).unwrap();
        }
        fs::write(root.join("snapshot_link_payload.bin"), 1u32.to_le_bytes()).unwrap();
    }
    let fingerprint = workflow_generation_fingerprint(&source.generation_root).unwrap();
    let admission = WorkflowGenerationAdmission {
        source_fingerprint: fingerprint.clone(),
        initial_changes_by_repository: (0..4)
            .map(|index| {
                (
                    index,
                    if index == 1 {
                        BTreeSet::from([0])
                    } else {
                        BTreeSet::new()
                    },
                )
            })
            .collect(),
        incoming_changes_by_repository: (0..4).map(|index| (index, BTreeSet::new())).collect(),
        historical_dispositions_by_repository: (0..4)
            .map(|index| (index, Default::default()))
            .collect(),
    };
    let converted =
        OperationalBinaryRuntime::ensure_from_config_with_disposition(&config, Some(&admission))
            .unwrap();
    assert_eq!(config.activation().unwrap().unwrap(), source);
    assert_ne!(
        workflow_generation_fingerprint(&source.generation_root).unwrap(),
        fingerprint
    );
    drop(converted);
    let reopened = Arc::new(OperationalBinaryRuntime::ensure_from_config(&config).unwrap());
    (config, reopened)
}

async fn exact_retained_change(router: &Router) -> JsonValue {
    let response = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/v1/native/repository-authorities/1/changes/RSET-0001%2FC-01")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    response_json(response).await
}

#[tokio::test]
async fn startup_upgrade_get_change_returns_retained_c01_after_reopen_without_query_writes() {
    let directory = TestDirectory::new("retained-c01-http");
    let (config, reopened) = admitted_retained_fixture(directory.path());
    let active = config.activation().unwrap().unwrap();
    let before = workflow_generation_fingerprint(&active.generation_root).unwrap();
    let router = build_router_with_state(state_from_operational(reopened));
    let change = exact_retained_change(&router).await;
    assert_eq!(change["task_id"], "RSET-0001");
    assert_eq!(change["change_ref"], "RSET-0001/C-01");
    assert_eq!(change["title"], "Retained correction");
    assert_eq!(change["status"], "abandoned");
    assert_eq!(change["fork_snapshot_id"], "SNP-0000000000A2");
    let stale = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/v1/native/repository-authorities/1/changes/RSET-0001%2FC-02")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert!(!stale.status().is_success());
    let bare = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/v1/native/repository-authorities/1/changes/RSET-0001")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bare.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        workflow_generation_fingerprint(&active.generation_root).unwrap(),
        before
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "run explicitly with AIT_CAPTURE_TEST_CLI pointing to the exact companion CLI build"]
async fn actual_cli_inspects_converted_terminal_c01_by_exact_remote_task_identity() {
    let directory = TestDirectory::new("retained-c01-paired-cli");
    let fixture_root = directory.path().canonicalize().unwrap();
    let (config, reopened) = admitted_retained_fixture(&fixture_root);
    let router = build_router_with_state(state_from_operational(reopened));
    let expected = exact_retained_change(&router).await;
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        axum::Server::from_tcp(listener)
            .unwrap()
            .serve(router.into_make_service())
            .await
            .unwrap();
    });
    let cli = super::snapshot_capture::CaptureCli {
        executable: PathBuf::from(
            env::var_os("AIT_CAPTURE_TEST_CLI").expect("set exact companion CLI executable"),
        ),
        native_home: fixture_root.join("native-home"),
    };
    fs::create_dir_all(&cli.native_home).unwrap();
    let client = fixture_root.join("ait-server");
    fs::create_dir(&client).unwrap();
    cli.json(&client, &["init", "--json"]);
    cli.json(
        &client,
        &[
            "config",
            "set",
            "--sprint",
            "off",
            "--agent-teams",
            "disabled",
            "--id-namespace-prefix",
            "SE",
            "--user-name",
            "query-test",
            "--user-email",
            "query-test@example.test",
            "--json",
        ],
    );
    cli.json(
        &client,
        &["remote", "add", "origin", &url, "--default", "--json"],
    );
    let active = config.activation().unwrap().unwrap();
    let before = workflow_generation_fingerprint(&active.generation_root).unwrap();
    for reference in ["RSET-0001/C-01", "RSET-0001"] {
        let actual = cli.json(
            &client,
            &["change", "show", reference, "--remote", "origin", "--json"],
        );
        for field in [
            "task_id",
            "change_ref",
            "title",
            "status",
            "fork_snapshot_id",
        ] {
            assert_eq!(actual[field], expected[field], "{reference}: {field}");
        }
    }
    cli.rejects(
        &client,
        &[
            "change",
            "show",
            "RSET-0002",
            "--remote",
            "origin",
            "--json",
        ],
        "has no Change",
    );
    cli.rejects(
        &client,
        &[
            "change",
            "show",
            "RSET-0003",
            "--remote",
            "origin",
            "--json",
        ],
        "has multiple Changes",
    );
    let terminal = cli.json(
        &client,
        &[
            "change",
            "show",
            "RSET-0003/C-02",
            "--remote",
            "origin",
            "--json",
        ],
    );
    assert_eq!(terminal["title"], "Other terminal revision");
    assert_eq!(terminal["status"], "abandoned");
    assert_eq!(
        workflow_generation_fingerprint(&active.generation_root).unwrap(),
        before
    );
    server.abort();
}
