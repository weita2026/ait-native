#[path = "support/cli_binary.rs"]
mod cli_binary;
#[path = "support/native_home.rs"]
mod native_home;
#[path = "support/workflow_repository.rs"]
mod workflow_repository;

use serde_json::{json, Value};
use std::fs;
use std::net::TcpListener;
use std::path::Path;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;
use tiny_http::{Response, Server};

struct Remote {
    url: String,
    requests: Arc<Mutex<Vec<(String, String)>>>,
    stopped: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl Remote {
    fn new(vcs: bool, finish: Value, wrong_shape: bool) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = Server::from_listener(listener, None).unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let stopped = Arc::new(AtomicBool::new(false));
        let (trace, stop) = (requests.clone(), stopped.clone());
        let handle = thread::spawn(move || {
            while !stop.load(Ordering::SeqCst) {
                let Some(mut request) = server.recv_timeout(Duration::from_millis(50)).unwrap()
                else {
                    continue;
                };
                let method = request.method().as_str().to_string();
                let path = request.url().to_string();
                let mut body = String::new();
                request.as_reader().read_to_string(&mut body).unwrap();
                assert!(body.is_empty(), "read-only CLI sent a body: {body}");
                trace.lock().unwrap().push((method.clone(), path.clone()));
                let canonical = finish == true;
                let task = task(canonical && !wrong_shape);
                let suffix = if canonical {
                    "?vocabulary=canonical"
                } else {
                    ""
                };
                let (status, payload) = match (method.as_str(), path.as_str()) {
                    ("GET", "/v1/handshake") => (
                        200,
                        json!({
                        "ready":true,"contract_version":"ait.agent_server_protocol.v2",
                        "package_version":"1.2.3","authority_backend":"binary_v0",
                        "repository_identity":"repository_index","operational_capabilities":{
                            "contract":ait_core::server_operational::SERVER_OPERATIONAL_CAPABILITY_CONTRACT,
                            "vcs_vocabulary_v1":vcs,"task_finish_vocabulary_v1":finish
                        }}),
                    ),
                    ("GET", path)
                        if path == format!("/v1/native/repository-authorities/7/tasks{suffix}") =>
                    {
                        (200, json!([task]))
                    }
                    ("GET", path)
                        if path
                            == format!(
                                "/v1/native/repository-authorities/7/tasks/RT-1003{suffix}"
                            ) =>
                    {
                        (200, task)
                    }
                    ("GET", path)
                        if path.split('?').next()
                            == Some("/v1/native/repository-authorities/7/read/queue-summary") =>
                    {
                        let mut summary = json!({"attention_required":0,"ready_to_complete":0});
                        summary[if canonical {
                            "ready_to_finish"
                        } else {
                            "ready_to_land"
                        }] = json!(0);
                        (
                            200,
                            json!({"task_queue":{"count":0,"items":[],"summary":summary},
                            "reviewer_inbox":{"count":0,"items":[]}}),
                        )
                    }
                    ("GET", path)
                        if path.split('?').next()
                            == Some(
                                "/v1/native/repository-authorities/7/read/tasks/RT-1003/audit",
                            ) =>
                    {
                        (200, audit(canonical, true))
                    }
                    ("GET", path)
                        if path.split('?').next()
                            == Some(
                                "/v1/native/repository-authorities/7/read/tasks/RT-1004/audit",
                            ) =>
                    {
                        (200, audit(canonical, false))
                    }
                    _ => (404, json!({"error":format!("Unexpected {method} {path}")})),
                };
                request
                    .respond(Response::from_string(payload.to_string()).with_status_code(status))
                    .unwrap();
            }
        });
        Self {
            url,
            requests,
            stopped,
            handle: Some(handle),
        }
    }
}

impl Drop for Remote {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::SeqCst);
        self.handle.take().unwrap().join().unwrap();
    }
}

// Explicit wire fixtures keep selected revision, previous head and applied
// result distinct. The receipt's opaque stored JSON is deliberately legacy.
fn task(canonical: bool) -> Value {
    let mut task = json!({"task_id":"RT-1003","title":"Accepted fixture","status":"completed",
        "created_at":"2026-12-12T00:00:00Z","updated_at":"2026-12-12T00:01:00Z"});
    let mut receipt = json!({"repository_index":7,"task_id":"RT-1003","submission_id":"RT-1003/L-01",
        "patchset_id":"RT-1003/P-02","change_id":null,"change_ref":null,
        "status":"succeeded","mode":"direct","created_at":"2026-12-12T00:00:00Z",
        "updated_at":"2026-12-12T00:01:00Z","result_json":"{\"land_seq\":9}"});
    if canonical {
        receipt.as_object_mut().unwrap().extend(
            json!({
                "target_branch":"feature/finish","target_branch_index":0,"finish_seq":9,
                "base_commit_id":"CMT-000000000001","revision_commit_id":"CMT-000000000002",
                "result_commit_id":"CMT-000000000003","pre_finish_target_commit_id":null,
                "branch_action":null,"result":{"selected_revision_commit_id":"CMT-000000000002",
                    "branch_action":"advanced","commit_action":null}
            })
            .as_object()
            .unwrap()
            .clone(),
        );
        task["successful_finish"] = receipt;
    } else {
        receipt.as_object_mut().unwrap().extend(
            json!({
                "target_line":"feature/finish","target_line_index":0,"land_seq":9,
                "base_snapshot_id":"SNP-000000000001","revision_snapshot_id":"SNP-000000000002",
                "landed_snapshot_id":"SNP-000000000003","pre_land_target_snapshot_id":null,
                "line_action":null,"result":{"selected_revision_snapshot_id":"SNP-000000000002",
                    "line_action":"advanced","snapshot_action":null}
            })
            .as_object()
            .unwrap()
            .clone(),
        );
        task["successful_land"] = receipt;
    }
    task
}

fn audit(canonical: bool, completed: bool) -> Value {
    let mut task = task(canonical);
    let receipt_key = if canonical {
        "successful_finish"
    } else {
        "successful_land"
    };
    let receipt = task[receipt_key].clone();
    if !completed {
        task["task_id"] = json!("RT-1004");
        task["status"] = json!("active");
        task[receipt_key] = Value::Null;
    }
    let decision = if completed {
        "task_completed"
    } else if canonical {
        "ready_to_finish"
    } else {
        "ready_to_land"
    };
    let task_id = task["task_id"].clone();
    let mut audit = json!({"task":task,
        "changes":[{"task_id":task_id,"change_id":"C-01","status":if completed {if canonical {"finished"} else {"landed"}} else {"open"}}],
        "summary":{"total_changes":1,"open_changes":if completed {0} else {1},"verdict":decision},
        "verdict":{"code":decision,"status":decision}});
    audit["summary"][if canonical {
        "finished_changes"
    } else {
        "landed_changes"
    }] = json!(if completed { 1 } else { 0 });
    audit[if canonical { "finish" } else { "land" }] =
        if completed { receipt } else { Value::Null };
    audit
}

fn run(root: &Path, args: &[&str]) -> Output {
    let mut command = Command::new(cli_binary::selected(env!("CARGO_BIN_EXE_ait-cli")));
    command
        .current_dir(root)
        .args(args)
        .env("CODEX_HOME", native_home::path())
        .env_remove("AIT_REPO_ROOT");
    let output = command.output().unwrap();
    cli_binary::capture(&command, &output);
    output
}

fn initialize(root: &Path, remote: &Remote) {
    if workflow_repository::has_cli_override() {
        let output = run(root, &["init"]);
        assert!(output.status.success(), "{output:?}");
    } else {
        workflow_repository::initialize(root).unwrap();
    }
    let path = root.join(".ait/config.json");
    let mut config: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    config["repository_index"] = json!(7);
    config["default_remote"] = json!("origin");
    config["task_default_scope"] = json!("remote");
    config["remotes"] = json!({"origin":{"remote_id":1,"url":remote.url,
        "repo_name":config["repo_name"],"created_at":"2026-12-12T00:00:00Z"}});
    fs::write(path, serde_json::to_vec(&config).unwrap()).unwrap();
}

fn result(output: &Output) -> Value {
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["contract"], "ait-cli-result/v2", "{output:?}");
    result
}

#[test]
fn public_task_reads_negotiate_finish_independently_and_preserve_exact_receipt() {
    for (vcs, finish) in [(false, false), (true, false), (false, true), (true, true)] {
        let remote = Remote::new(vcs, json!(finish), false);
        let temp = tempfile::tempdir().unwrap();
        initialize(temp.path(), &remote);
        for args in [
            vec!["task", "show", "RT-1003", "--remote", "origin"],
            vec!["task", "list", "--all", "--remote", "origin"],
        ] {
            let output = run(temp.path(), &args);
            assert!(output.status.success(), "{output:?}");
            let result = result(&output);
            assert_eq!(result["outcome"], "ok", "{result}");
            let row = if args[1] == "show" {
                &result["data"]
            } else {
                &result["data"]["items"][0]
            };
            assert_eq!(row["status"], "completed");
            assert!(row.get("successful_land").is_none(), "{row}");
            let receipt = &row["successful_finish"];
            for (field, expected) in [
                ("submission_id", json!("RT-1003/L-01")),
                ("patchset_id", json!("RT-1003/P-02")),
                ("status", json!("succeeded")),
                ("target_branch", json!("feature/finish")),
                ("target_branch_index", json!(0)),
                ("finish_seq", json!(9)),
                ("result_commit_id", json!("CMT-000000000003")),
                ("pre_finish_target_commit_id", Value::Null),
                ("branch_action", Value::Null),
                ("result_json", json!("{\"land_seq\":9}")),
            ] {
                assert_eq!(receipt[field], expected, "{field}: {receipt}");
            }
            assert_eq!(
                receipt["result"]["selected_revision_commit_id"],
                "CMT-000000000002"
            );
            assert_eq!(receipt["result"]["branch_action"], "advanced");
            assert!(receipt["result"]["commit_action"].is_null());
        }
        let trace = remote.requests.lock().unwrap();
        assert_eq!(trace.len(), 4, "{trace:?}");
        assert!(trace.iter().all(|(method, _)| method == "GET"));
        assert_eq!(
            trace
                .iter()
                .filter(|(_, path)| path == "/v1/handshake")
                .count(),
            2
        );
        for (_, path) in trace.iter().filter(|(_, path)| path != "/v1/handshake") {
            assert_eq!(path.contains("?vocabulary=canonical"), finish, "{path}");
        }
    }
}

#[test]
fn public_task_read_rejects_malformed_capability_or_wrong_canonical_shape() {
    for (finish, wrong_shape) in [(json!("true"), false), (json!(true), true)] {
        let remote = Remote::new(true, finish, wrong_shape);
        let temp = tempfile::tempdir().unwrap();
        initialize(temp.path(), &remote);
        let output = run(
            temp.path(),
            &["task", "show", "RT-1003", "--remote", "origin"],
        );
        let result = result(&output);
        assert_eq!(result["outcome"], "error", "{result}");
        let trace = remote.requests.lock().unwrap();
        assert_eq!(trace.len(), if wrong_shape { 2 } else { 1 }, "{trace:?}");
        assert!(trace.iter().all(|(method, _)| method == "GET"));
        assert!(trace
            .iter()
            .all(|(_, path)| path == "/v1/handshake" || path.ends_with("?vocabulary=canonical")));
    }
}

#[test]
fn mounted_queue_summary_omits_change_inventory_in_both_vocabularies() {
    for (vcs, canonical) in [(false, false), (true, false), (false, true), (true, true)] {
        let remote = Remote::new(vcs, json!(canonical), false);
        let temp = tempfile::tempdir().unwrap();
        initialize(temp.path(), &remote);
        let output = run(temp.path(), &["queue", "summary", "--remote", "origin"]);
        let result = result(&output);
        assert!(output.status.success(), "{result}");
        assert_eq!(result["outcome"], "ok");
        let data = &result["data"];
        assert_eq!(data["remote"]["error"], Value::Null);
        assert_eq!(data["remote"]["task_queue"]["count"].as_u64(), Some(0));
        assert_eq!(data["remote"]["reviewer_inbox"]["count"].as_u64(), Some(0));
        assert_eq!(
            data["remote"]["task_queue"]["summary"]["ready_to_finish"].as_u64(),
            Some(0)
        );
        for value in [data, &data["remote"], &data["remote"]["task_queue"]] {
            assert!(value.get("change_inventory").is_none(), "{value}");
        }
        let trace = remote.requests.lock().unwrap();
        assert_eq!(trace.len(), 2, "{trace:?}");
        assert_eq!(trace[0], ("GET".into(), "/v1/handshake".into()));
        assert_eq!(trace[1].0, "GET");
        let (path, query) = trace[1].1.split_once('?').unwrap();
        assert_eq!(
            path,
            "/v1/native/repository-authorities/7/read/queue-summary"
        );
        let mut query = query.split('&').collect::<Vec<_>>();
        query.sort();
        assert_eq!(
            query,
            if canonical {
                vec!["status=active", "vocabulary=canonical"]
            } else {
                vec!["status=active"]
            }
        );
    }
}

#[test]
fn public_audit_reads_flat_changes_and_exact_receipt_in_both_vocabularies() {
    for canonical in [false, true] {
        let remote = Remote::new(true, json!(canonical), false);
        let temp = tempfile::tempdir().unwrap();
        initialize(temp.path(), &remote);
        for (task, completed) in [("RT-1003", true), ("RT-1004", false)] {
            let output = run(temp.path(), &["task", "audit", task, "--remote", "origin"]);
            assert!(output.status.success(), "{output:?}");
            let result = result(&output);
            assert_eq!(result["outcome"], "ok", "{result}");
            let data = &result["data"];
            assert_eq!(data["task"]["task_id"], task);
            assert_eq!(
                data["summary"]["finished_changes"].as_u64(),
                Some(if completed { 1 } else { 0 }),
                "{data}"
            );
            assert!(data["summary"].get("landed_changes").is_none());
            assert_eq!(data["changes"].as_array().unwrap().len(), 1);
            assert_eq!(
                data["changes"][0]["status"].as_str(),
                Some(if completed { "finished" } else { "open" })
            );
            let decision = if completed {
                "task_completed"
            } else {
                "ready_to_finish"
            };
            for value in [
                &data["summary"]["verdict"],
                &data["verdict"]["code"],
                &data["verdict"]["status"],
            ] {
                assert_eq!(value.as_str(), Some(decision), "{data}");
            }
            assert!(data.get("land").is_none(), "{data}");
            if completed {
                let receipt = data
                    .get("finish")
                    .filter(|receipt| receipt.is_object())
                    .unwrap();
                assert_eq!(receipt["submission_id"].as_str(), Some("RT-1003/L-01"));
                assert_eq!(receipt["target_branch_index"].as_u64(), Some(0));
                assert_eq!(receipt["finish_seq"].as_u64(), Some(9));
                assert_eq!(
                    receipt["result_commit_id"].as_str(),
                    Some("CMT-000000000003")
                );
                assert_eq!(
                    receipt["result"]["selected_revision_commit_id"].as_str(),
                    Some("CMT-000000000002")
                );
            } else {
                assert_eq!(data.get("finish"), Some(&Value::Null));
            }
        }
        let trace = remote.requests.lock().unwrap();
        assert!(trace.iter().all(|(method, _)| method == "GET"), "{trace:?}");
        let audits = trace
            .iter()
            .filter(|(_, path)| path.contains("/audit?"))
            .collect::<Vec<_>>();
        assert_eq!(audits.len(), 2, "{trace:?}");
        for (_, path) in audits {
            assert_eq!(path.contains("vocabulary=canonical"), canonical, "{path}");
            assert!(
                path.contains(if canonical {
                    "target_branch=main"
                } else {
                    "target_line=main"
                }),
                "{path}"
            );
        }
    }
}
