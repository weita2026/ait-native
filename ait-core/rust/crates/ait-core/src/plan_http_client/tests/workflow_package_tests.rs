use super::*;
use crate::workflow_expected_identity::PackageWorkflowExpectedIdentity;
use crate::workflow_package::{
    EncodedWorkflowPackage, WorkflowPackageManifest, WORKFLOW_PACKAGE_MEDIA_TYPE,
};
use sha2::{Digest, Sha256};

fn identity() -> PackageWorkflowExpectedIdentity {
    PackageWorkflowExpectedIdentity {
        repository_index: 0,
        worker_job_index: 0,
        package_hash: "ab".repeat(32),
        base_snapshot_id: "SNP-000000000001".into(),
        revision_snapshot_id: "SNP-000000000002".into(),
    }
}
fn cfg() -> PlanHttpClientConfig {
    PlanHttpClientConfig {
        repository_index: Some(crate::server_operational::RepositoryIndex::new(0)),
        ..config()
    }
}

#[test]
fn package_guarded_target_requests_preserve_original_pair_and_native_response_shape() {
    use crate::workflow_expected_identity::{
        WorkflowProcessPackageExpectedIdentity, WorkflowTargetIdentity,
    };
    let native = identity();
    let bound = WorkflowProcessPackageExpectedIdentity::bind(
        native.clone(),
        WorkflowTargetIdentity {
            target_line: "A".into(),
            target_line_id: "LNE-00000001".into(),
        },
    )
    .unwrap();
    let finish =
        build_finish_workflow_package_with_target_request_spec(&cfg(), &bound, "direct", 0)
            .unwrap();
    let evidence = build_workflow_package_evidence_with_target_request_spec(
        &cfg(),
        &bound,
        "review",
        "original-key",
        0,
        json!({"comment":"review"}),
    )
    .unwrap();
    let abandon =
        build_abandon_workflow_package_with_target_request_spec(&cfg(), &bound, 0).unwrap();
    assert_eq!(finish.body.as_ref().unwrap()["target_line"], "A");
    for spec in [&finish, &evidence, &abandon] {
        let pin = &spec.body.as_ref().unwrap()["expected_identity"];
        assert_eq!(pin, &json!(bound));
        assert_eq!(pin["worker_job_index"], 0);
        assert_eq!(pin.as_object().unwrap().len(), 7);
    }
    // The legacy API remains byte-for-byte five-field input; no recursive
    // extension or inferred process seal is applied to native readback.
    let legacy = build_abandon_workflow_package_request_spec(&cfg(), &native, 0).unwrap();
    assert_eq!(legacy.body.unwrap()["expected_identity"], json!(native));
    assert_eq!(native.to_value().as_object().unwrap().len(), 5);

    let mut invalid = bound;
    invalid.target_line_id = "LNE-00000000".into();
    let mut client = PlanHttpClientManager::new(cfg()).unwrap();
    for error in [
        client
            .finish_workflow_package_with_target(&invalid, "direct")
            .unwrap_err(),
        client
            .abandon_workflow_package_with_target(&invalid)
            .unwrap_err(),
        client
            .record_workflow_package_evidence_with_target(&invalid, "review", "key", json!({}))
            .unwrap_err(),
    ] {
        assert!(error.to_string().contains("target_line_id"), "{error}");
    }
}

#[test]
fn package_finish_uses_bulk_deadline_without_changing_ordinary_requests() {
    let identity = identity();
    for default_timeout_ms in [
        PlanHttpClientConfig::default().default_timeout_ms,
        1_800_000,
    ] {
        let config = PlanHttpClientConfig {
            default_timeout_ms,
            ..cfg()
        };
        let finish =
            build_finish_workflow_package_request_spec(&config, &identity, "main", "direct", 0)
                .unwrap();
        assert_eq!(finish.timeout_ms, default_timeout_ms.max(900_000));
        let evidence = build_workflow_package_evidence_request_spec(
            &config,
            &identity,
            "attestation",
            "original-key",
            0,
            json!({}),
        )
        .unwrap();
        let abandon = build_abandon_workflow_package_request_spec(&config, &identity, 0).unwrap();
        let job = build_get_worker_job_request_spec(
            &config,
            crate::server_operational::WorkerJobKey::new(
                crate::server_operational::RepositoryIndex::new(0),
                crate::server_operational::WorkerJobIndex::new(0),
            ),
        )
        .unwrap();
        for ordinary in [evidence, abandon, job] {
            assert_eq!(ordinary.timeout_ms, default_timeout_ms);
        }
        assert_eq!(config.default_timeout_ms, default_timeout_ms);
    }
}

#[test]
fn workflow_package_specs_preserve_raw_bytes_exact_zero_job_and_actor_without_metadata_commit() {
    let mut id = identity();
    let bytes = vec![0x28, 0xb5, 0x2f, 0xfd, 0, 255, 0];
    id.package_hash = format!("{:x}", Sha256::digest(&bytes));
    let package = EncodedWorkflowPackage {
        bytes: bytes.clone(),
        package_hash: id.package_hash.clone(),
    };
    let manifest = WorkflowPackageManifest {
        repository_index: 0,
        target_line: "main".into(),
        base_snapshot_id: id.base_snapshot_id.clone(),
        revision_snapshot_id: id.revision_snapshot_id.clone(),
        author_mode: "ai_with_human_review".into(),
        summary: Some("Publish completed fixture history".into()),
        history_entries: Vec::new(),
        side_history: Vec::new(),
        content: crate::repository_pack_json::ZstdBulkCommitRequest::from_json_rows(
            None,
            None,
            vec![],
            vec![],
            vec![],
            vec![],
            vec![],
            None,
        )
        .unwrap(),
    };
    let fresh =
        build_prepare_workflow_package_request_spec(&cfg(), &manifest, &package, 0, None).unwrap();
    for summary in [
        None,
        Some("{}"),
        Some("\"encoded text\""),
        Some("ait-history-promotion-stage/v1 {}"),
    ] {
        let mut invalid = manifest.clone();
        invalid.summary = summary.map(str::to_string);
        assert!(
            build_prepare_workflow_package_request_spec(&cfg(), &invalid, &package, 0, None)
                .is_err()
        );
        // No Actor registration is configured. The description error must
        // precede that persistent boundary rather than attempting registration.
        let mut client = PlanHttpClientManager::new(cfg()).unwrap();
        let error = client
            .prepare_workflow_package(&invalid, &package, None)
            .unwrap_err();
        assert!(
            error.to_string().contains(if summary.is_none() {
                "AGGREGATE_DESCRIPTION_REQUIRED"
            } else {
                "description text"
            }),
            "{error}"
        );
    }
    assert_eq!(fresh.method, "POST");
    assert_eq!(
        fresh.path,
        "/v1/native/repository-authorities/0/remote-sync/zstd-bulk/commit"
    );
    assert_eq!(fresh.headers["Content-Type"], WORKFLOW_PACKAGE_MEDIA_TYPE);
    assert_eq!(fresh.headers["X-Ait-Actor-Key-Index"], "0");
    assert!(!fresh.headers.contains_key("X-Ait-Worker-Job-Index"));
    assert_eq!(fresh.body, Some(bytes));
    let recovery =
        build_prepare_workflow_package_request_spec(&cfg(), &manifest, &package, 3, Some(&id))
            .unwrap();
    assert_eq!(recovery.headers["X-Ait-Worker-Job-Index"], "0");
    let finish =
        build_finish_workflow_package_request_spec(&cfg(), &id, "main", "direct", 3).unwrap();
    let body = finish.body.unwrap();
    assert_eq!(body["contract"], "task-land-package-guarded/v1");
    assert_eq!(
        body["idempotency_key"],
        format!("workflow-package:{}:0", id.package_hash)
    );
    assert_eq!(body["expected_identity"], id.to_value());
    assert_eq!(body.as_object().unwrap().len(), 6);
    assert!(body.get("task_or_change_ref").is_none());
    let mut different = id;
    different.worker_job_index = 1;
    different.revision_snapshot_id = "SNP-000000000003".into();
    assert!(build_prepare_workflow_package_request_spec(
        &cfg(),
        &manifest,
        &package,
        3,
        Some(&different)
    )
    .is_err());
}

#[test]
fn retained_reprepare_uses_only_empty_bytes_and_exact_existing_selectors() {
    let id = identity();
    let request = build_reprepare_workflow_package_request_spec(&cfg(), &id, 3).unwrap();
    assert_eq!(
        request.path,
        "/v1/native/repository-authorities/0/remote-sync/zstd-bulk/commit"
    );
    assert_eq!(request.headers["Content-Type"], WORKFLOW_PACKAGE_MEDIA_TYPE);
    assert_eq!(request.headers["X-Ait-Package-Sha256"], id.package_hash);
    assert_eq!(request.headers["X-Ait-Actor-Key-Index"], "3");
    assert_eq!(request.headers["X-Ait-Worker-Job-Index"], "0");
    assert_eq!(request.body, Some(Vec::new()));
    let mut foreign = id;
    foreign.repository_index = 1;
    assert!(build_reprepare_workflow_package_request_spec(&cfg(), &foreign, 3).is_err());
}

#[test]
fn abandonment_uses_its_own_tag_on_the_exact_bare_job_route_without_runner_lease_or_evidence_operation(
) {
    let id = identity();
    let request = build_abandon_workflow_package_request_spec(&cfg(), &id, 0).unwrap();
    assert_eq!(request.method, "POST");
    assert_eq!(
        request.path,
        "/v1/native/repository-authorities/0/worker-jobs/0"
    );
    let body = request.body.unwrap();
    assert_eq!(body.as_object().unwrap().len(), 4);
    assert_eq!(body["contract"], "workflow-package-abandon/v1");
    assert_eq!(body["actor_key_index"], 0);
    assert_eq!(body["expected_identity"], json!(id));
    assert_eq!(
        body["idempotency_key"],
        format!("workflow-package-abandon:{}:0", id.package_hash)
    );
    for state in ["abandoning", "abandoned", "unknown"] {
        let value = json!({"expected_identity":id,"state":state});
        assert!(crate::workflow_package::PackageAbandonment::from_value(&value, &id).is_ok());
    }
    for value in [
        json!({"expected_identity":id,"state":"cancelled"}),
        json!({"expected_identity":id}),
        json!({"state":"abandoned"}),
    ] {
        assert!(crate::workflow_package::PackageAbandonment::from_value(&value, &id).is_err());
    }
    let mut wrong = id.clone();
    wrong.worker_job_index = 1;
    assert!(crate::workflow_package::PackageAbandonment::from_value(
        &json!({"expected_identity":wrong,"state":"abandoned"}),
        &id
    )
    .is_err());
}

#[test]
fn startup_health_http503_keeps_nullable_progress_and_never_enters_generic_busy_retry() {
    let (url, server) = spawn_scripted_http_server(vec![
        (
            503,
            r#"{"ready":false,"phase":"future_phase","processed":4,"total":null,"last_progress_at":"2026-10-20T00:00:00Z"}"#,
        ),
        (
            200,
            r#"{"ready":true,"phase":null,"processed":null,"total":null,"last_progress_at":null}"#,
        ),
    ]);
    let mut config = cfg();
    config.base_url = url;
    let mut manager = PlanHttpClientManager::new(config).unwrap();
    let upgrading = manager.get_upgrade_health().unwrap();
    assert!(!upgrading.ready);
    assert_eq!(upgrading.processed, Some(4));
    assert_eq!(upgrading.total, None);
    assert_eq!(upgrading.progress().unwrap().phase, "future_phase");
    let ready = manager.get_upgrade_health().unwrap();
    assert!(ready.ready);
    assert!(ready.progress().is_none());
    assert_eq!(manager.inspect().retry_count, 0);
    assert_eq!(server.join().unwrap(), ["GET", "GET"]);
}

#[test]
fn lost_package_finish_response_is_not_automatically_resubmitted_even_with_global_retries() {
    for canonical in [false, true] {
        assert_lost_package_mutation_has_no_transport_replay(false, false, canonical);
    }
}

#[test]
fn lost_target_bound_finish_never_drops_original_pair_or_replays_as_legacy_input() {
    for canonical in [false, true] {
        assert_lost_package_mutation_has_no_transport_replay(false, true, canonical);
    }
}

#[test]
fn lost_retained_reprepare_response_is_not_automatically_resubmitted() {
    assert_lost_package_mutation_has_no_transport_replay(true, false, false);
}

fn assert_lost_package_mutation_has_no_transport_replay(
    retained: bool,
    bound: bool,
    canonical: bool,
) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let server = thread::spawn(move || {
        if !retained {
            let (mut handshake, _) = listener.accept().unwrap();
            handshake
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let mut request = Vec::new();
            let mut buffer = [0; 4096];
            while find_header_end(&request).is_none() {
                let count = handshake.read(&mut buffer).unwrap();
                assert!(count > 0);
                request.extend_from_slice(&buffer[..count]);
            }
            assert!(String::from_utf8_lossy(&request).starts_with("GET /v1/handshake "));
            let body = json!({"ready":true,"authority_backend":"binary_v0",
            "repository_identity":"repository_index","package_version":"1.2.3",
            "contract_version":"ait.agent_server_protocol.v2","operational_capabilities":{
                "contract":crate::server_operational::SERVER_OPERATIONAL_CAPABILITY_CONTRACT,
                "vcs_vocabulary_v1":!canonical,"task_finish_vocabulary_v1":canonical
            }})
            .to_string();
            write!(handshake, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        }
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let mut request = Vec::new();
        let mut buffer = [0; 4096];
        loop {
            let count = stream.read(&mut buffer).unwrap();
            assert!(count > 0);
            request.extend_from_slice(&buffer[..count]);
            if let Some(end) = find_header_end(&request) {
                let headers = String::from_utf8_lossy(&request[..end]);
                let length = headers
                    .lines()
                    .find_map(|line| {
                        line.split_once(':')
                            .filter(|(key, _)| key.eq_ignore_ascii_case("content-length"))
                            .map(|(_, value)| value.trim().parse::<usize>().unwrap())
                    })
                    .unwrap_or(0);
                if request.len() >= end + length {
                    break;
                }
            }
        }
        let path = if retained {
            "remote-sync/zstd-bulk/commit"
        } else if canonical {
            "task-finish"
        } else {
            "task-land"
        };
        assert!(String::from_utf8_lossy(&request)
            .starts_with(&format!("POST /v1/native/repository-authorities/0/{path} ")));
        if retained {
            let end = find_header_end(&request).unwrap();
            assert_eq!(request.len(), end);
        }
        if !retained {
            let end = find_header_end(&request).unwrap();
            let body: Value = serde_json::from_slice(&request[end..]).unwrap();
            let mut expected_identity = json!(identity());
            if bound {
                expected_identity["target_line"] = json!("A");
                expected_identity["target_line_id"] = json!("LNE-00000001");
            }
            let expected = json!({"contract":"task-land-package-guarded/v1",
                "idempotency_key":format!("workflow-package:{}:0","ab".repeat(32)),
                "actor_key_index":0,"target_line":if bound {"A"} else {"main"},
                "mode":"direct","expected_identity":expected_identity});
            assert_eq!(body, expected);
            assert_eq!(&request[end..], expected.to_string().as_bytes());
        }
        drop(stream);
        listener.set_nonblocking(true).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_millis(250);
        let mut extra = 0;
        while std::time::Instant::now() < deadline {
            if let Ok((stream, _)) = listener.accept() {
                extra += 1;
                drop(stream);
            }
            thread::sleep(Duration::from_millis(5));
        }
        extra
    });
    let mut config = cfg();
    config.base_url = url;
    config.retry_attempts = 3;
    let mut manager = resolved_actor_client(config);
    let result = if retained {
        manager.reprepare_workflow_package(&identity())
    } else if bound {
        use crate::workflow_expected_identity::{
            WorkflowProcessPackageExpectedIdentity, WorkflowTargetIdentity,
        };
        let identity = WorkflowProcessPackageExpectedIdentity::bind(
            identity(),
            WorkflowTargetIdentity {
                target_line: "A".into(),
                target_line_id: "LNE-00000001".into(),
            },
        )
        .unwrap();
        manager.finish_workflow_package_with_target(&identity, "direct")
    } else {
        manager.finish_workflow_package(&identity(), "main", "direct")
    };
    assert!(result.is_err());
    assert_eq!(manager.inspect().retry_count, 0);
    assert_eq!(manager.config.retry_attempts, 3);
    assert_eq!(server.join().unwrap(), 0);
}

#[test]
fn native_bound_job_observation_permits_only_exact_repository_job_cleanup_replay() {
    for (job, bound, reads) in [
        (
            r#"{"job":{"repository_index":0,"worker_job_index":0,"tombstoned":false,"patchset_index":0}}"#,
            true,
            2,
        ),
        (
            r#"{"job":{"repository_index":1,"worker_job_index":0,"tombstoned":false,"patchset_index":1}}"#,
            false,
            1,
        ),
        (
            r#"{"job":{"repository_index":0,"worker_job_index":1,"tombstoned":false,"patchset_index":1}}"#,
            false,
            1,
        ),
        (
            r#"{"job":{"repository_index":0,"worker_job_index":0,"tombstoned":true,"patchset_index":1}}"#,
            false,
            1,
        ),
        (
            r#"{"job":{"repository_index":0,"worker_job_index":0,"tombstoned":false,"patchset_index":4294967296}}"#,
            false,
            2,
        ),
        (
            r#"{"job":{"repository_index":0,"worker_job_index":0,"tombstoned":false,"patchset_index":null},"package_execution":null}"#,
            false,
            1,
        ),
        (
            r#"{"job":{"repository_index":0,"worker_job_index":0,"tombstoned":false}}"#,
            false,
            1,
        ),
    ] {
        let mut replies = vec![(200, job)];
        if reads == 2 {
            replies.push((404, "{}"));
        }
        let (url, server) = spawn_scripted_http_server(replies);
        let mut config = cfg();
        config.base_url = url;
        config.retry_attempts = 0;
        let mut manager = PlanHttpClientManager::new(config).unwrap();
        let (completion, observed) =
            manager.observe_workflow_package_completion(&identity(), "main", &[], "fixture");
        assert_eq!(observed, bound, "{job}");
        assert_eq!(
            completion.outcome,
            crate::workflow_package::PackageCompletionOutcome::Unknown
        );
        assert!(completion.entries.is_empty());
        assert_eq!(server.join().unwrap(), vec!["GET"; reads]);
    }
}
