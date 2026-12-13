use super::*;

enum Reply {
    Json(u16, JsonValue),
    Disconnect,
}

fn handshake(canonical: bool) -> JsonValue {
    let mut value = json!({"ready":true,"contract_version":"ait.agent_server_protocol.v2",
        "package_version":"1.2.3","authority_backend":"binary_v0",
        "repository_identity":"repository_index","operational_capabilities":{
            "contract":crate::server_operational::SERVER_OPERATIONAL_CAPABILITY_CONTRACT}});
    if canonical {
        value["operational_capabilities"]["vcs_vocabulary_v1"] = json!(true);
        value["operational_capabilities"]["task_finish_vocabulary_v1"] = json!(true);
    }
    value
}

fn server(replies: Vec<Reply>) -> (String, JoinHandle<Vec<(String, JsonValue)>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let handle = thread::spawn(move || {
        let mut trace = Vec::new();
        for reply in replies {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut bytes = Vec::new();
            let body_start = loop {
                let mut buffer = [0; 4096];
                let count = stream.read(&mut buffer).unwrap();
                assert_ne!(count, 0, "request ended before its declared body");
                bytes.extend_from_slice(&buffer[..count]);
                let Some(start) = find_header_end(&bytes) else {
                    continue;
                };
                let headers = String::from_utf8_lossy(&bytes[..start]);
                let length = headers
                    .lines()
                    .find_map(|line| {
                        let (key, value) = line.split_once(':')?;
                        key.eq_ignore_ascii_case("content-length")
                            .then(|| value.trim().parse::<usize>().unwrap())
                    })
                    .unwrap_or(0);
                if bytes.len() >= start + length {
                    break start;
                }
            };
            let first_line = String::from_utf8_lossy(&bytes[..body_start])
                .lines()
                .next()
                .unwrap()
                .to_string();
            let body = if bytes.len() == body_start {
                JsonValue::Null
            } else {
                crate::json_support::JsonCodec::parse_slice_with_error_prefix(
                    &bytes[body_start..],
                    "VCS fixture request",
                )
                .unwrap()
            };
            trace.push((first_line, body));
            let Reply::Json(status, value) = reply else {
                continue;
            };
            let body = crate::json_support::JsonCodec::encode_value(
                &value,
                crate::json_support::JsonEncodeOptions::compact(),
            )
            .unwrap();
            write!(stream, "HTTP/1.1 {status} Response\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        }
        trace
    });
    (format!("http://{address}"), handle)
}

fn client(url: String) -> PlanHttpClientManager {
    let mut cfg = config();
    cfg.base_url = url;
    cfg.retry_attempts = 0;
    PlanHttpClientManager::new(cfg).unwrap()
}

#[test]
fn wire_selection_preserves_branch_cas_and_native_readback_in_both_vocabularies() {
    for canonical in [false, true] {
        let response = if canonical {
            json!({"branch_name":"feature/vcs","head_commit_id":"CMT-0123456789ab"})
        } else {
            json!({"line_name":"feature/vcs","head_snapshot_id":"SNP-0123456789ab"})
        };
        let (url, server) = server(vec![
            Reply::Json(200, handshake(canonical)),
            Reply::Json(200, response),
        ]);
        let mut client = client(url);
        assert_eq!(client.get_server_handshake().unwrap()["ready"], true);
        let result = client
            .update_remote_line(
                "fixture",
                "feature/vcs",
                Some("SNP-0123456789ab"),
                Some("SNP-0123456789ab"),
            )
            .unwrap();
        assert_eq!(result["line_name"], "feature/vcs");
        assert_eq!(result["head_snapshot_id"], "SNP-0123456789ab");
        let trace = server.join().unwrap();
        assert_eq!(trace.len(), 2);
        assert_eq!(trace[0].0, "GET /v1/handshake HTTP/1.1");
        assert_eq!(
            trace[1].0,
            format!(
                "PUT /v1/native/repository-authorities/7/{}/feature%2Fvcs HTTP/1.1",
                if canonical { "branches" } else { "lines" }
            )
        );
        assert_eq!(
            trace[1].1,
            if canonical {
                json!({"head_commit_id":"CMT-0123456789ab","expected_head_commit_id":"CMT-0123456789ab"})
            } else {
                json!({"head_snapshot_id":"SNP-0123456789ab","expected_head_snapshot_id":"SNP-0123456789ab"})
            }
        );
    }
}

#[test]
fn failed_or_malformed_handshake_sends_no_branch_mutation() {
    let mut malformed = handshake(true);
    malformed["operational_capabilities"]["vcs_vocabulary_v1"] = json!("true");
    for reply in [
        Reply::Json(503, json!({"detail":"not ready"})),
        Reply::Json(200, malformed),
        Reply::Json(200, json!({})),
    ] {
        let (url, server) = server(vec![reply]);
        let mut client = client(url);
        assert!(client
            .update_remote_line("fixture", "topic", None, None)
            .is_err());
        assert_eq!(client.inspect().request_count, 1);
        assert_eq!(
            server
                .join()
                .unwrap()
                .iter()
                .map(|row| row.0.as_str())
                .collect::<Vec<_>>(),
            ["GET /v1/handshake HTTP/1.1"]
        );
    }
}

#[test]
fn rejected_or_uncertain_write_is_never_replayed_under_the_legacy_vocabulary() {
    for reply in [
        Reply::Json(400, json!({"detail":"stale expected head"})),
        Reply::Disconnect,
    ] {
        let (url, server) = server(vec![Reply::Json(200, handshake(true)), reply]);
        let mut client = client(url);
        client.config.retry_attempts = 3;
        let error = client
            .update_remote_line(
                "fixture",
                "topic",
                Some("SNP-0123456789ab"),
                Some("SNP-111111111111"),
            )
            .unwrap_err();
        if error.remote_status().is_some() {
            assert_eq!(error.remote_status(), Some(400));
        }
        assert_eq!(client.inspect().request_count, 2, "{error}");
        assert_eq!(client.inspect().retry_count, 0, "{error}");
        let trace = server.join().unwrap();
        assert_eq!(trace.len(), 2);
        assert_eq!(
            trace[1].0,
            "PUT /v1/native/repository-authorities/7/branches/topic HTTP/1.1"
        );
        assert!(trace[1].1.get("head_snapshot_id").is_none());
        assert_eq!(trace[1].1["expected_head_commit_id"], "CMT-111111111111");
    }
}

#[test]
fn failed_handshake_refresh_does_not_reuse_an_earlier_vocabulary_for_a_write() {
    let (url, server) = server(vec![
        Reply::Json(200, handshake(true)),
        Reply::Json(503, json!({"detail":"not ready"})),
        Reply::Json(503, json!({"detail":"not ready"})),
    ]);
    let mut client = client(url);
    client.get_server_handshake().unwrap();
    assert!(client.get_server_handshake().is_err());
    assert!(client
        .update_remote_line("fixture", "topic", None, None)
        .is_err());
    assert_eq!(client.inspect().request_count, 3);
    let trace = server.join().unwrap();
    assert!(trace
        .iter()
        .all(|row| row.0 == "GET /v1/handshake HTTP/1.1"));
}

#[test]
fn canonical_commit_existence_and_shared_reads_keep_one_native_identity() {
    let id = "SNP-0123456789ab";
    let current = "CMT-0123456789ab";
    let literal = json!({"snapshot_id":"caller text", "line_name":"caller branch"});
    let (url, server) = server(vec![
        Reply::Json(200, handshake(true)),
        Reply::Json(200, json!({"commit_id":current,"metadata":literal})),
        Reply::Json(
            200,
            json!({"checked_commits":1,"present":[current],"missing":[]}),
        ),
        Reply::Json(200, json!({"missing_commit_ids":[current]})),
        Reply::Json(
            200,
            json!({"task_id":"RCT-1","target_branch":"feature/vcs","base_commit_id":current}),
        ),
    ]);
    let mut client = client(url);
    let commit = client
        .get_remote_commit("fixture", current, false, None)
        .unwrap();
    assert_eq!(commit["snapshot_id"], id);
    assert_eq!(commit["metadata"], literal);
    let existence = client
        .get_remote_commits_existence("fixture", &[id.into()])
        .unwrap();
    assert_eq!(
        existence,
        json!({"checked_snapshots":1,"present":[id],"missing":[]})
    );
    let request = crate::repository_pack_json::ZstdBulkPlanRequest {
        snapshot_ids: vec![id.into()],
        object_packs: Vec::new(),
        tree_packs: Vec::new(),
    };
    let spec = build_plan_remote_zstd_bulk_typed_request_spec(&client.config, "fixture", &request)
        .unwrap();
    assert_eq!(
        client.execute_json(spec).unwrap().unwrap(),
        json!({"missing_snapshot_ids":[id]})
    );
    let task = client.get_task("RCT-1", Some("fixture")).unwrap();
    assert_eq!(task["target_line"], "feature/vcs");
    assert_eq!(task["base_snapshot_id"], id);
    assert_eq!(client.inspect().request_count, 5);
    let trace = server.join().unwrap();
    assert_eq!(
        trace[1].0,
        format!("GET /v1/native/repository-authorities/7/commits/{current}?include_content=false HTTP/1.1")
    );
    assert_eq!(
        trace[2].0,
        "POST /v1/native/repository-authorities/7/commits:exists HTTP/1.1"
    );
    assert_eq!(trace[2].1, json!({"commit_ids":[current]}));
    assert_eq!(trace[3].0, "POST /v1/native/repository-authorities/7/remote-sync/zstd-bulk/plan?vocabulary=canonical HTTP/1.1");
    assert_eq!(
        trace[3].1,
        json!({"commit_ids":[current],"object_packs":[],"tree_packs":[]})
    );
    assert_eq!(
        trace[4].0,
        "GET /v1/native/repository-authorities/7/tasks/RCT-1?vocabulary=canonical HTTP/1.1"
    );
}

#[test]
fn changing_authority_requires_its_own_handshake_before_a_branch_write() {
    let (first_url, first) = server(vec![Reply::Json(200, handshake(true))]);
    let (second_url, second) = server(vec![
        Reply::Json(200, handshake(false)),
        Reply::Json(200, json!({"line_name":"topic","head_snapshot_id":null})),
    ]);
    let mut client = client(first_url);
    client.get_server_handshake().unwrap();
    client.config.base_url = second_url;
    client
        .update_remote_branch("fixture", "topic", None, None)
        .unwrap();
    assert_eq!(first.join().unwrap().len(), 1);
    let trace = second.join().unwrap();
    assert_eq!(trace[0].0, "GET /v1/handshake HTTP/1.1");
    assert_eq!(
        trace[1].0,
        "PUT /v1/native/repository-authorities/7/lines/topic HTTP/1.1"
    );
    assert_eq!(trace[1].1, json!({"head_snapshot_id":null}));
}

#[test]
fn a_forged_vcs_request_url_is_rejected_before_handshake_or_mutation() {
    let mut client = client("http://127.0.0.1:1".into());
    let mut spec =
        build_update_remote_branch_request_spec(&client.config, "fixture", "topic", None, None)
            .unwrap();
    spec.url = "http://127.0.0.1:2/v1/native/repository-authorities/7/branches/topic".into();
    let error = client.execute_json(spec).unwrap_err();
    assert!(
        error.to_string().contains("same configured authority"),
        "{error}"
    );
    assert_eq!(client.inspect().request_count, 0);
}

#[test]
fn finish_capability_selects_atomic_write_and_receipt_independently_of_vcs() {
    for vcs in [false, true] {
        for finish in [false, true] {
            let mut capabilities = handshake(false);
            capabilities["operational_capabilities"]["vcs_vocabulary_v1"] = json!(vcs);
            capabilities["operational_capabilities"]["task_finish_vocabulary_v1"] = json!(finish);
            let receipt = if finish {
                json!({"result_commit_id":"CMT-0123456789AB", "pre_finish_target_commit_id":null})
            } else {
                json!({"landed_snapshot_id":"SNP-0123456789AB", "pre_land_target_snapshot_id":null})
            };
            let task = if finish {
                json!({"task_id":"RCT-1", "successful_finish":receipt})
            } else {
                json!({"task_id":"RCT-1", "successful_land":receipt})
            };
            let (url, server) = server(vec![
                Reply::Json(200, capabilities),
                Reply::Json(200, receipt.clone()),
                Reply::Json(200, receipt),
                Reply::Json(200, task),
            ]);
            let mut cfg = config();
            cfg.base_url = url;
            let mut client = resolved_actor_client(cfg);
            let applied = client
                .submit_task_finish("RCT-1", Some("topic"), "direct", "same-original-key", None)
                .unwrap();
            let read = client.get_finish("RCT-1/L-01", None).unwrap();
            let task = client.get_task("RCT-1", None).unwrap();
            assert_eq!(applied, read);
            assert_eq!(applied["landed_snapshot_id"], "SNP-0123456789AB");
            assert!(applied["pre_land_target_snapshot_id"].is_null());
            assert_eq!(task["successful_land"], applied);
            let trace = server.join().unwrap();
            assert_eq!(trace[0].0, "GET /v1/handshake HTTP/1.1");
            assert_eq!(
                trace[1].0,
                format!(
                    "POST /v1/native/repository-authorities/7/{} HTTP/1.1",
                    if finish { "task-finish" } else { "task-land" }
                )
            );
            assert_eq!(trace[1].1["contract"], "task-land-atomic/v2");
            assert_eq!(trace[1].1["idempotency_key"], "same-original-key");
            assert_eq!(
                trace[1].1[if finish {
                    "target_branch"
                } else {
                    "target_line"
                }],
                "topic"
            );
            assert_eq!(
                trace[2].0,
                format!(
                    "GET /v1/native/repository-authorities/7/{}/RCT-1%2FL-01 HTTP/1.1",
                    if finish { "finishes" } else { "lands" }
                )
            );
            assert_eq!(
                trace[3].0,
                format!(
                    "GET /v1/native/repository-authorities/7/tasks/RCT-1{} HTTP/1.1",
                    if finish { "?vocabulary=canonical" } else { "" }
                )
            );
        }
    }
}

#[test]
fn finish_package_route_preserves_the_entire_versioned_exchange() {
    for canonical in [false, true] {
        let request = json!({"contract":"task-land-package-guarded/v1", "target_line":"topic", "expected_identity":{"revision_snapshot_id":"SNP-0123456789AB"}});
        let response = json!({"contract":"task-land-package-guarded/v1", "landed_snapshot_id":"SNP-0123456789AB", "successful_land":{"pre_land_target_snapshot_id":null}});
        let (url, server) = server(vec![
            Reply::Json(200, handshake(canonical)),
            Reply::Json(200, response.clone()),
        ]);
        let mut cfg = config();
        cfg.base_url = url;
        let mut client = resolved_actor_client(cfg);
        let spec = build_plan_http_request_spec(
            &client.config,
            reqwest::Method::POST,
            "/v1/native/repository-authorities/7/task-land",
            vec![],
            Some(request.clone()),
        )
        .unwrap();
        assert_eq!(client.execute_json(spec).unwrap(), Some(response));
        let trace = server.join().unwrap();
        let mut expected = request;
        expected["actor_key_index"] = json!(0);
        assert_eq!(trace[1].1, expected);
        assert_eq!(
            trace[1].0,
            format!(
                "POST /v1/native/repository-authorities/7/{} HTTP/1.1",
                if canonical {
                    "task-finish"
                } else {
                    "task-land"
                }
            )
        );
    }
}

#[test]
fn malformed_finish_capability_and_conflicting_aliases_send_no_write() {
    for conflict in [false, true] {
        let mut capabilities = handshake(true);
        if !conflict {
            capabilities["operational_capabilities"]["task_finish_vocabulary_v1"] = json!("true");
        }
        let (url, server) = server(vec![Reply::Json(200, capabilities)]);
        let mut cfg = config();
        cfg.base_url = url;
        let mut client = resolved_actor_client(cfg);
        let body = json!({"contract":"task-land-atomic/v2", "landed_snapshot_id":"SNP-0123456789AB", "result_commit_id":"CMT-0123456789AB"});
        let spec = build_plan_http_request_spec(
            &client.config,
            reqwest::Method::POST,
            "/v1/native/repository-authorities/7/task-land",
            vec![],
            Some(body),
        )
        .unwrap();
        assert!(client.execute_json(spec).is_err());
        assert_eq!(client.inspect().request_count, 1);
        assert_eq!(server.join().unwrap().len(), 1);
    }
}

#[test]
fn failed_or_ambiguous_finish_write_never_replays_another_spelling() {
    for failure in [
        Reply::Disconnect,
        Reply::Json(409, json!({"error":"STALE_EXPECTED_HEAD"})),
    ] {
        let (url, server) = server(vec![Reply::Json(200, handshake(true)), failure]);
        let mut cfg = config();
        cfg.base_url = url;
        let mut client = resolved_actor_client(cfg);
        assert!(client
            .submit_task_finish(
                "RCT-1",
                Some("topic"),
                "direct",
                "original-idempotency",
                None
            )
            .is_err());
        assert_eq!(client.inspect().request_count, 2);
        let trace = server.join().unwrap();
        assert_eq!(trace.len(), 2);
        assert_eq!(
            trace[1].0,
            "POST /v1/native/repository-authorities/7/task-finish HTTP/1.1"
        );
    }
}

#[test]
fn ordinary_queue_gets_capture_the_selector_and_normalize_only_declared_finish_paths() {
    let native = json!({"items":[{"task":{"status":"completed","workflow_state":"ready_to_land"},"workflow":{"state":"ready_to_land"},"changes":{"landed":2},"attention":{"ready_to_land":true},"next_action":"land"}],"summary":{"ready_to_land":1},"policy":{"action":"land","status":"landed"},"land_requests":[{"target_line_index":3,"land":{"status":"landed"}}],"permissions":{"land":true,"snapshot_id":"token"}});
    let canonical_reply = json!({"items":[{"task":{"status":"completed","workflow_state":"ready_to_finish"},"workflow":{"state":"ready_to_finish"},"changes":{"finished":2},"attention":{"ready_to_finish":true},"next_action":"finish"}],"summary":{"ready_to_finish":1},"policy":{"action":"land","status":"landed"},"land_requests":[{"target_line_index":3,"land":{"status":"landed"}}],"permissions":{"land":true,"snapshot_id":"token"}});
    for canonical in [false, true] {
        let (url, server) = server(vec![
            Reply::Json(200, handshake(canonical)),
            Reply::Json(
                200,
                if canonical {
                    canonical_reply.clone()
                } else {
                    native.clone()
                },
            ),
        ]);
        let mut client = client(url);
        let spec = build_plan_http_request_spec(
            &client.config,
            reqwest::Method::GET,
            "/v1/native/repository-authorities/7/read/task-queue",
            vec![],
            None,
        )
        .unwrap();
        assert_eq!(client.execute_json(spec).unwrap(), Some(native.clone()));
        let trace = server.join().unwrap();
        assert_eq!(trace[0].0, "GET /v1/handshake HTTP/1.1");
        assert_eq!(
            trace[1].0,
            format!(
                "GET /v1/native/repository-authorities/7/read/task-queue{} HTTP/1.1",
                if canonical {
                    "?vocabulary=canonical"
                } else {
                    ""
                }
            )
        );
    }
}

#[test]
fn canonical_receipt_get_keeps_selected_commit_distinct_from_result_and_preserves_raw_result_json()
{
    let raw = "{\"line_action\":\"legacy bytes\",\"snapshot_action\":null}";
    let reply = json!({"submission_id":"RCT-1/L-01", "target_branch_index":0,"finish_seq":1,"branch_action":null,
        "result_commit_id":"CMT-000000000003", "revision_commit_id":"CMT-000000000002",
        "result":{"selected_revision_commit_id":"CMT-000000000002","branch_action":"moved","commit_action":null},"result_json":raw});
    let (url, server) = server(vec![
        Reply::Json(200, handshake(true)),
        Reply::Json(200, reply),
    ]);
    let mut client = client(url);
    let read = client.get_finish("RCT-1/L-01", None).unwrap();
    assert_eq!(read["target_line_index"], 0);
    assert_eq!(read["land_seq"], 1);
    assert!(read["line_action"].is_null());
    assert_eq!(read["landed_snapshot_id"], "SNP-000000000003");
    assert_eq!(read["revision_snapshot_id"], "SNP-000000000002");
    assert_eq!(
        read["result"]["selected_revision_snapshot_id"],
        "SNP-000000000002"
    );
    assert_eq!(read["result"]["line_action"], "moved");
    assert!(read["result"]["snapshot_action"].is_null());
    assert_eq!(read["result_json"], raw);
    let trace = server.join().unwrap();
    assert_eq!(
        trace[1].0,
        "GET /v1/native/repository-authorities/7/finishes/RCT-1%2FL-01 HTTP/1.1"
    );
}
