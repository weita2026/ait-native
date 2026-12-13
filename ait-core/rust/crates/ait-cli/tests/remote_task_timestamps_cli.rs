#[path = "support/cli_binary.rs"]
mod cli_binary;
#[path = "support/native_home.rs"]
mod native_home;
#[path = "support/native_http.rs"]
mod native_http;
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
    rows: Arc<Mutex<Vec<Value>>>,
    requests: Arc<Mutex<Vec<(String, String)>>>,
    stopped: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl Remote {
    fn new(rows: Vec<Value>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = Server::from_listener(listener, None).unwrap();
        let rows = Arc::new(Mutex::new(rows));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let stopped = Arc::new(AtomicBool::new(false));
        let (server_rows, server_requests, server_stopped) =
            (rows.clone(), requests.clone(), stopped.clone());
        let handle = thread::spawn(move || {
            while !server_stopped.load(Ordering::SeqCst) {
                let Some(request) =
                    native_http::recv_timeout(&server, Duration::from_millis(100)).unwrap()
                else {
                    continue;
                };
                let method = request.method().as_str().to_string();
                let path = request.url().to_string();
                server_requests
                    .lock()
                    .unwrap()
                    .push((method.clone(), path.clone()));
                let rows = server_rows.lock().unwrap();
                let payload =
                    if method == "GET" && path == "/v1/native/repository-authorities/7/tasks" {
                        Some(json!(*rows))
                    } else if method == "GET" {
                        path.strip_prefix("/v1/native/repository-authorities/7/tasks/")
                            .and_then(|id| rows.iter().find(|row| row["task_id"] == id).cloned())
                    } else {
                        None
                    };
                let (status, payload) = match payload {
                    Some(payload) => (200, payload),
                    None => (404, json!({"error":format!("Unexpected {method} {path}")})),
                };
                request
                    .respond(Response::from_string(payload.to_string()).with_status_code(status))
                    .unwrap();
            }
        });
        Self {
            url,
            rows,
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

fn result(output: &Output) -> Value {
    assert!(output.stdout.ends_with(b"\n"), "{output:?}");
    assert_eq!(
        output.stdout.iter().filter(|byte| **byte == b'\n').count(),
        1
    );
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["contract"], "ait-cli-result/v2");
    result
}

fn initialize(root: &Path, remote: &Remote) {
    if workflow_repository::has_cli_override() {
        let output = run(root, &["init"]);
        assert!(output.status.success(), "{output:?}");
    } else {
        workflow_repository::initialize(root).unwrap();
    }
    // This config belongs only to the disposable fixture; all reads use the CLI.
    let path = root.join(".ait/config.json");
    let mut config: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    config["repository_index"] = json!(7);
    config["default_remote"] = json!("origin");
    config["task_default_scope"] = json!("remote");
    config["remotes"] = json!({"origin":{
        "remote_id":1, "url":remote.url, "repo_name":config["repo_name"],
        "created_at":"2026-12-12T00:00:00Z"
    }});
    fs::write(path, serde_json::to_vec(&config).unwrap()).unwrap();
}

fn rows() -> Vec<Value> {
    // Controlled current-producer shapes, not reconstructed historical records.
    let rows = vec![
        json!({"task_id":"RT-1001", "title":"Current", "status":"active",
            "created_at":"2026-07-24T00:25:38+00:00", "updated_at":"2026-12-12T08:00:00Z", "successful_land":null}),
        json!({"task_id":"RT-1002", "title":"Unknown update time", "status":"active",
            "created_at":"2026-07-24T00:25:38+00:00", "updated_at":null, "successful_land":null}),
        json!({"task_id":"RT-1003", "title":"Accepted history", "status":"completed",
        "created_at":"2026-07-24T00:25:38+00:00", "updated_at":null,
        "successful_land":{
            "repository_index":7, "task_id":"RT-1003", "submission_id":"RT-1003/L-01",
            "patchset_id":"RT-1003/P-02", "change_id":null, "change_ref":null,
            "status":"succeeded", "mode":"direct", "target_line":"main", "target_line_index":0,
            "base_snapshot_id":"SNP-000000000001", "revision_snapshot_id":"SNP-000000000002",
            "landed_snapshot_id":"SNP-000000000002", "pre_land_target_snapshot_id":"SNP-000000000001",
            "created_at":"2026-07-25T00:00:00Z", "updated_at":"2026-07-25T00:01:00Z"
        }}),
        json!({"task_id":"RT-1004", "title":"Absent optional field", "status":"active",
            "created_at":"2026-07-24T00:25:38+00:00", "successful_land":null}),
    ];
    // Check the receipt through the actual typed contract before serving it.
    assert!(ait_core::land_json::LandJson::stateless()
        .task_successful_receipt(&rows[2], "RT-1003", Some(7))
        .unwrap()
        .is_some());
    rows
}

fn assert_task(actual: &Value, original: &Value) {
    assert!(actual.get("successful_land").is_none(), "{actual}");
    for field in ["task_id", "title", "status", "created_at"] {
        assert_eq!(actual[field], original[field], "{actual}");
    }
    assert_eq!(
        actual.get("updated_at"),
        original.get("updated_at"),
        "{actual}"
    );
    if original["successful_land"].is_object() {
        for field in [
            "task_id",
            "submission_id",
            "patchset_id",
            "status",
            "created_at",
            "updated_at",
        ] {
            assert_eq!(
                actual["successful_finish"][field],
                original["successful_land"][field]
            );
        }
    } else {
        assert!(actual["successful_finish"].is_null());
    }
}

#[test]
fn remote_task_list_and_show_preserve_known_unknown_and_absent_update_times() {
    let expected = rows();
    let remote = Remote::new(expected.clone());
    let temp = tempfile::tempdir().unwrap();
    initialize(temp.path(), &remote);
    for all in [false, true] {
        let mut args = vec!["task", "list", "--remote", "origin"];
        if all {
            args.push("--all");
        }
        let output = run(temp.path(), &args);
        let repeat = run(temp.path(), &args);
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        assert_eq!(repeat.status.code(), Some(0), "{repeat:?}");
        assert_eq!(output.stdout, repeat.stdout);
        let result = result(&output);
        assert_eq!(result["command"], "task.list");
        assert_eq!(result["outcome"], "ok");
        let data = &result["data"];
        assert_eq!(
            data["scope"],
            json!({"local":false, "remote_name":"origin", "all":all})
        );
        assert_eq!(data["selection"], if all { "all" } else { "open" });
        assert_eq!(data["inventory_total"], 4);
        assert_eq!(data["total"], if all { 4 } else { 3 });
        let items = data["items"].as_array().unwrap();
        assert_eq!(items.len(), if all { 4 } else { 3 });
        for row in expected
            .iter()
            .filter(|row| all || row["status"] == "active")
        {
            let actual = items
                .iter()
                .find(|item| item["task_id"] == row["task_id"])
                .unwrap();
            assert_task(actual, row);
        }
    }
    for row in &expected {
        let args = [
            "task",
            "show",
            row["task_id"].as_str().unwrap(),
            "--remote",
            "origin",
        ];
        let output = run(temp.path(), &args);
        let repeat = run(temp.path(), &args);
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        assert_eq!(repeat.status.code(), Some(0), "{repeat:?}");
        assert_eq!(output.stdout, repeat.stdout);
        let result = result(&output);
        assert_eq!(result["command"], "task.show");
        assert_eq!(result["outcome"], "ok");
        assert_task(&result["data"], row);
    }
    assert!(remote
        .requests
        .lock()
        .unwrap()
        .iter()
        .all(|(method, _)| method == "GET"));
}

#[test]
fn remote_task_list_and_show_reject_malformed_update_field_types() {
    let remote = Remote::new(rows());
    let temp = tempfile::tempdir().unwrap();
    initialize(temp.path(), &remote);
    for invalid in [json!(0), json!(1.5), json!(false), json!([]), json!({})] {
        remote.rows.lock().unwrap()[1]["updated_at"] = invalid.clone();
        for args in [
            vec!["task", "list", "--remote", "origin"],
            vec!["task", "list", "--remote", "origin", "--all"],
            vec!["task", "show", "RT-1002", "--remote", "origin"],
        ] {
            let output = run(temp.path(), &args);
            // The existing contract retains a successful native read's exit;
            // the projection must still reject the value as a structured error.
            assert_eq!(output.status.code(), Some(0), "{output:?}");
            let result = result(&output);
            assert_eq!(result["outcome"], "error");
            assert_eq!(result["error"]["code"], "RESULT_PROJECTION_FAILED");
            assert!(result["error"]["message"]
                .as_str()
                .unwrap()
                .contains("updated_at"));
            assert_eq!(result["data"]["native_outcome"], "ok");
            assert_eq!(result["data"]["native_exit_code"], 0);
            let native = &result["data"]["native_result"];
            let row = if args[1] == "show" {
                native
            } else {
                native["items"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|row| row["task_id"] == "RT-1002")
                    .unwrap()
            };
            assert_eq!(row["task_id"], "RT-1002");
            assert_eq!(row["updated_at"], invalid);
        }
    }
    assert!(remote
        .requests
        .lock()
        .unwrap()
        .iter()
        .all(|(method, _)| method == "GET"));
}
