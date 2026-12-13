//! Public CLI observations against the private native package fixture.
//! Scripted execution states exercise presentation, not a real Worker timeout.
use super::*;
use std::io::{BufRead, BufReader};
use std::process::{Child, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread::{self, JoinHandle};
use std::time::Duration;

struct LiveReady {
    child: Option<Child>,
    events: Receiver<JsonValue>,
    stderr: Option<JoinHandle<Vec<u8>>>,
}

impl LiveReady {
    fn start(fixture: &Fixture, task: &str) -> Self {
        let mut child = command(
            &fixture.root,
            &[
                "workflow",
                "ready",
                task,
                "--apply",
                "--remote",
                "origin",
                "--summary",
                "Observe the isolated CI request",
            ],
        )
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
        let stream = child.stderr.take().unwrap();
        let (sender, events) = mpsc::channel();
        let stderr = thread::spawn(move || {
            let mut bytes = Vec::new();
            for line in BufReader::new(stream).split(b'\n') {
                let line = line.unwrap();
                bytes.extend_from_slice(&line);
                bytes.push(b'\n');
                let event: JsonValue = serde_json::from_slice(&line).unwrap();
                assert_eq!(event["contract"], "ait-cli-event/v1");
                if event["phase"] == "ci_wait" {
                    let _ = sender.send(event);
                }
            }
            bytes
        });
        Self {
            child: Some(child),
            events,
            stderr: Some(stderr),
        }
    }

    fn phase(&mut self, expected: &str) -> JsonValue {
        let event = self.events.recv_timeout(Duration::from_secs(20)).unwrap();
        assert_eq!(event["details"]["observed_phase"], expected, "{event}");
        assert!(self.child.as_mut().unwrap().try_wait().unwrap().is_none());
        event
    }

    fn finish(mut self) -> Output {
        let mut output = self.child.take().unwrap().wait_with_output().unwrap();
        output.stderr = self.stderr.take().unwrap().join().unwrap();
        output
    }
}

impl Drop for LiveReady {
    fn drop(&mut self) {
        if let Some(child) = self.child.as_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn source(fixture: &Fixture) -> String {
    let (task, edit) = fixture.start("ci-guidance");
    fs::write(edit.join("candidate.txt"), "Private CI guidance fixture\n").unwrap();
    fixture.finish_local(&task, &edit);
    task
}

fn execution(fixture: &Fixture, phase: &str) {
    let mut state = fixture.state.lock().unwrap();
    state.package_execution_override = Some(json!({
        "expected_identity":state.batches[0].identity,"ci_state":phase,
        "availability":"available","recoverable":phase != "failed","author_mode":MODE
    }));
}

fn compact_result(output: &Output) -> JsonValue {
    assert_eq!(output.stdout.iter().filter(|b| **b == b'\n').count(), 1);
    let result: JsonValue = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["contract"], "ait-cli-result/v2");
    result
}

#[cfg(unix)]
fn isolated_command(
    invocation: &std::process::Command,
    client: &std::path::Path,
) -> std::process::Command {
    let mut isolated = std::process::Command::new(client);
    isolated
        .current_dir(invocation.get_current_dir().unwrap())
        .args(invocation.get_args());
    for (key, value) in invocation.get_envs() {
        match value {
            Some(value) => {
                isolated.env(key, value);
            }
            None => {
                isolated.env_remove(key);
            }
        }
    }
    isolated.env("PATH", client.parent().unwrap());
    isolated
}

#[cfg(unix)]
#[test]
fn exact_one_shot_retains_its_job_across_uncertain_attempt_running_retry_and_failure() {
    use std::os::unix::fs::PermissionsExt;
    let fixture = Fixture::new();
    let task = source(&fixture);
    let config_path = fixture.root.join(".ait/config.json");
    let mut config: JsonValue = serde_json::from_slice(&fs::read(&config_path).unwrap()).unwrap();
    config["workflow_ready_poll_seconds"] = json!(1);
    fs::write(config_path, config.to_string()).unwrap();
    fixture.state.lock().unwrap().pending_execution_reads = usize::MAX;
    let bin_dir = fixture.scratch.join("exact-job-client");
    fs::create_dir(&bin_dir).unwrap();
    let client = bin_dir.join("ait");
    fs::copy(cli_binary::selected(env!("CARGO_BIN_EXE_ait-cli")), &client).unwrap();
    let invocation = command(
        &fixture.root,
        &[
            "workflow",
            "ready",
            &task,
            "--apply",
            "--remote",
            "origin",
            "--summary",
            "Exact Job fixture",
        ],
    );
    let output = isolated_command(&invocation, &client).output().unwrap();
    let initial = compact_result(&output);
    assert!(output.status.success(), "{initial}");
    assert_eq!(initial["outcome"], "blocked");
    assert!(initial["data"].get("ci_runner_once").is_none());
    assert!(!bin_dir.join("ait-runner").exists());
    let identity = initial["data"]["expected_identity"].clone();
    let pin = fixture.identity(&identity, "exact-job.identity.json");
    let runner = bin_dir.join("ait-runner");
    let job = json!({"repository_index":0,"worker_job_index":0,"job_kind":7,
        "job_type":"patchset.ci","state_kind":1,"state":"queued","attempt_count":0,
        "max_attempts":1,"retry_pending":false,"tombstoned":false,"patchset_index":null});
    fixture.state.lock().unwrap().job_override = Some(job.clone());
    let invocation = command(
        &fixture.root,
        &[
            "workflow",
            "ready",
            &task,
            "--apply",
            "--remote",
            "origin",
            "--expected-identity",
            pin.to_str().unwrap(),
            "--run-ci-once",
        ],
    );
    let request_start = fixture.state.lock().unwrap().requests.len();
    {
        let mut unavailable = job.clone();
        unavailable["max_attempts"] = json!(0);
        fixture.state.lock().unwrap().job_override = Some(unavailable);
    }
    let output = isolated_command(&invocation, &client).output().unwrap();
    let unavailable = compact_result(&output);
    assert_eq!(unavailable["outcome"], "blocked", "{unavailable}");
    assert_eq!(unavailable["data"]["ci_runner_once"]["status"], "skipped");
    assert!(!bin_dir.join("ait-runner.calls").exists());
    fixture.state.lock().unwrap().job_override = Some(job.clone());
    let output = isolated_command(&invocation, &client).output().unwrap();
    let missing = compact_result(&output);
    assert_eq!(
        missing["data"]["ci_runner_once"]["status"], "spawn_failed",
        "{missing}"
    );
    assert!(!bin_dir.join("ait-runner.calls").exists());
    // No executable was started. Installing the optional Runner still permits
    // the first actual fallback for this same selected Job.
    fs::write(
        &runner,
        "#!/bin/sh\nprintf x >> \"$0.calls\"\nprintf '%s\\n' \"$@\"\nexit 17\n",
    )
    .unwrap();
    fs::set_permissions(&runner, fs::Permissions::from_mode(0o700)).unwrap();
    let output = isolated_command(&invocation, &client).output().unwrap();
    let attempted = compact_result(&output);
    assert_eq!(attempted["outcome"], "blocked", "{attempted}");
    let once = &attempted["data"]["ci_runner_once"];
    assert_eq!(once["exit_code"], 17, "{once}");
    assert_eq!(once["worker_job_index"], 0);
    let argv = once["stdout_tail"]
        .as_str()
        .unwrap()
        .lines()
        .collect::<Vec<_>>();
    let server_url = ait_cli::runtime::RepoRuntime::discover_from_path(&fixture.root)
        .unwrap()
        .remote_row(Some("origin"))
        .unwrap()
        .url;
    assert_eq!(
        &argv[..7],
        [
            "run-job",
            "--server",
            server_url.as_str(),
            "--repository-index",
            "0",
            "--worker-job-index",
            "0"
        ]
    );
    assert_eq!(fs::read(bin_dir.join("ait-runner.calls")).unwrap(), b"x");
    // The Runner never claimed anything. Unchanged queued/0 readback cannot
    // authorize another launch on a same-identity retry in a fresh process.
    for _ in 0..2 {
        let output = isolated_command(&invocation, &client).output().unwrap();
        let retried = compact_result(&output);
        assert_eq!(retried["outcome"], "blocked", "{retried}");
        assert_eq!(retried["data"]["expected_identity"], identity);
        assert!(retried["data"].get("runner_hint").is_none());
        let once = &retried["data"]["ci_runner_once"];
        assert_eq!(once["status"], "skipped", "{once}");
        assert_eq!(once["reason"], "one_shot_already_attempted", "{once}");
        assert_eq!(once["observed_job"]["state"], "queued");
        assert_eq!(once["observed_job"]["attempt_count"], 0);
        assert_eq!(fs::read(bin_dir.join("ait-runner.calls")).unwrap(), b"x");
    }
    {
        let mut state = fixture.state.lock().unwrap();
        let mut running = job.clone();
        running["state"] = json!("running");
        running["state_kind"] = json!(2);
        running["attempt_count"] = json!(1);
        state.job_override = Some(running);
        state.package_execution_override = Some(
            json!({"expected_identity":state.batches[0].identity,
            "ci_state":"running","availability":"available","recoverable":true,"author_mode":MODE}),
        );
    }
    let output = isolated_command(&invocation, &client).output().unwrap();
    let resumed = compact_result(&output);
    assert_eq!(resumed["outcome"], "blocked", "{resumed}");
    assert!(resumed["data"].get("runner_hint").is_none(), "{resumed}");
    assert_eq!(resumed["data"]["ci_runner_once"]["status"], "skipped");
    assert_eq!(
        resumed["data"]["ci_runner_once"]["observed_job"]["state"],
        "running"
    );
    assert_eq!(resumed["data"]["expected_identity"], identity);
    {
        let mut state = fixture.state.lock().unwrap();
        let mut failed = job;
        failed["state"] = json!("failed");
        failed["state_kind"] = json!(4);
        failed["attempt_count"] = json!(1);
        state.job_override = Some(failed);
        state.package_execution_override = Some(
            json!({"expected_identity":state.batches[0].identity,
            "ci_state":"failed","availability":"available","recoverable":false,"author_mode":MODE}),
        );
    }
    let output = isolated_command(&invocation, &client).output().unwrap();
    let failed = compact_result(&output);
    assert_eq!(failed["outcome"], "blocked", "{failed}");
    assert_eq!(failed["data"]["next_action"]["code"], "ci_failed");
    assert_eq!(fs::read(bin_dir.join("ait-runner.calls")).unwrap(), b"x");
    let state = fixture.state.lock().unwrap();
    assert_eq!(state.batches.len(), 1);
    assert!(state.reprepare_requests.is_empty());
    assert!(state.finishes.is_empty());
    for (method, path) in &state.requests[request_start..] {
        if path.contains("/worker-jobs") {
            assert_eq!(method, "GET");
            assert!(path.ends_with("/worker-jobs/0"), "{path}");
        }
    }
}

#[test]
fn ci_wait_streams_before_final_result_and_preserves_the_selected_job() {
    for terminal in ["passed", "failed"] {
        let fixture = Fixture::new();
        let task = source(&fixture);
        fixture.state.lock().unwrap().pending_execution_reads = usize::MAX;
        let mut live = LiveReady::start(&fixture, &task);
        let queued = live.phase("queued");
        assert_eq!(queued["details"]["task_id"], task);
        assert_eq!(queued["details"]["worker_job_index"], 0);
        assert!(queued["details"].get("attempt_count").is_none());
        assert_eq!(
            queued["details"]["inspection_command"],
            "ait repo jobs --worker-job-index 0 --remote origin"
        );
        execution(&fixture, "running");
        let running = live.phase("running");
        assert_eq!(running["details"]["worker_job_index"], 0);
        assert!(running["details"]
            .get("execution_timeout_seconds")
            .is_none());
        execution(&fixture, terminal);
        let output = live.finish();
        let result = compact_result(&output);
        let data = &result["data"];
        assert_eq!(data["expected_identity"]["worker_job_index"], 0);
        assert_eq!(data["package_execution"]["ci_state"], terminal);
        assert_eq!(
            data["next_action"]["code"],
            if terminal == "passed" {
                "done"
            } else {
                "ci_failed"
            }
        );
        assert_eq!(
            result["outcome"],
            if terminal == "passed" {
                "ok"
            } else {
                "blocked"
            }
        );
        let state = fixture.state.lock().unwrap();
        assert_eq!(state.uploads.len(), 1);
        assert_eq!(state.batches.len(), 1);
        assert!(state.reprepare_requests.is_empty());
        assert!(state.finishes.is_empty());
    }
}

#[test]
fn client_wait_exhaustion_keeps_ci_pending_and_read_only_job_guidance() {
    let fixture = Fixture::new();
    let task = source(&fixture);
    let path = fixture.root.join(".ait/config.json");
    let mut config: JsonValue = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    // Exercise the reported three-minute silence through the existing learned
    // wait hint. This does not attribute the original report to that setting.
    config["workflow_ready_poll_seconds"] = json!(180);
    fs::write(path, config.to_string()).unwrap();
    fixture.state.lock().unwrap().pending_execution_reads = usize::MAX;
    let output = ready(&fixture, &task, None, None);
    let result = compact_result(&output);
    assert!(output.status.success(), "{result}");
    assert_eq!(result["outcome"], "blocked");
    assert_eq!(result["data"]["next_action"]["code"], "waiting_for_ci");
    assert_eq!(
        result["data"]["next_action"]["command"],
        "ait repo jobs --worker-job-index 0 --remote origin"
    );
    let events = String::from_utf8(output.stderr)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<JsonValue>(line).unwrap())
        .filter(|event| event["phase"] == "ci_wait")
        .collect::<Vec<_>>();
    assert!(events.len() >= 2);
    let exhausted = &events.last().unwrap()["details"];
    assert_eq!(exhausted["client_wait_exhausted"], true);
    assert_eq!(exhausted["client_wait_limit_seconds"], 180.0);
    assert_eq!(exhausted["observed_phase"], "queued");
    assert!(exhausted["client_elapsed_seconds"].as_u64().unwrap() >= 180);
    assert!(exhausted.get("execution_timeout_seconds").is_none());
    inspect_selected_job(&fixture);
}

fn inspect_selected_job(fixture: &Fixture) {
    let before = {
        let mut state = fixture.state.lock().unwrap();
        assert_eq!(state.batches.len(), 1);
        assert!(state.reprepare_requests.is_empty());
        state.job_override = Some(json!({"repository_index":0,"worker_job_index":0,
            "job_kind":7,"job_type":"patchset.ci","state_kind":1,"state":"queued",
            "diagnostic_status":"queued","retry_pending":false,"outcome_kind":0,
            "error_kind":0,"attempt_count":0,"max_attempts":1,"patchset_index":null,
            "snapshot_index":null,"available_at_s":0,"locked_at_s":0,"created_at_s":0,
            "updated_at_s":0,"tombstoned":false}));
        state.requests.len()
    };
    let inspected = run(
        &fixture.root,
        &[
            "repo",
            "jobs",
            "--worker-job-index",
            "0",
            "--remote",
            "origin",
        ],
    );
    assert!(
        inspected.status.success(),
        "{}",
        String::from_utf8_lossy(&inspected.stdout)
    );
    assert_eq!(
        compact_result(&inspected)["data"]["job"]["worker_job_index"],
        0
    );
    assert!(fixture.state.lock().unwrap().requests[before..]
        .iter()
        .all(|(method, _)| method == "GET"));
}

#[test]
fn unpublished_package_without_job_points_to_the_known_local_task() {
    let fixture = Fixture::new();
    let task = source(&fixture);
    let before = fixture.state.lock().unwrap().requests.len();
    let output = run(
        &fixture.root,
        &["workflow", "ready", &task, "--remote", "origin"],
    );
    let result = compact_result(&output);
    assert!(output.status.success(), "{result}");
    assert_eq!(
        result["data"]["next_action"]["command"],
        format!("ait task show {task} --local")
    );
    let state = fixture.state.lock().unwrap();
    assert!(state.batches.is_empty());
    assert!(state.requests[before..]
        .iter()
        .all(|(method, _)| method == "GET"));
    drop(state);
    let inspected = run(&fixture.root, &["task", "show", &task, "--local"]);
    assert!(inspected.status.success());
    assert_eq!(compact_result(&inspected)["data"]["task_id"], task);
}

#[test]
fn explicitly_requested_missing_runner_keeps_the_package_pending() {
    let fixture = Fixture::new();
    let task = source(&fixture);
    {
        let mut state = fixture.state.lock().unwrap();
        state.pending_execution_reads = usize::MAX;
        state.worker_jobs_override = Some(json!({"jobs":[{
            "repository_index":0,"worker_job_index":0,"state":"queued","attempt_count":0
        }]}));
        state.job_override = Some(json!({"repository_index":0,"worker_job_index":0,
            "job_kind":7,"job_type":"patchset.ci","state_kind":1,"state":"queued",
            "attempt_count":0,"max_attempts":1,"retry_pending":false,"tombstoned":false,
            "patchset_index":null}));
    }
    let bin_dir = fixture.scratch.join("client-only-bin");
    fs::create_dir(&bin_dir).unwrap();
    let selected = cli_binary::selected(env!("CARGO_BIN_EXE_ait-cli"));
    let client = bin_dir.join(selected.file_name().unwrap());
    fs::copy(selected, &client).unwrap();
    let invocation = command(
        &fixture.root,
        &[
            "workflow",
            "ready",
            &task,
            "--apply",
            "--remote",
            "origin",
            "--summary",
            "Observe missing optional local Runner",
            "--run-ci-once",
        ],
    );
    let mut isolated = std::process::Command::new(client);
    isolated
        .current_dir(&fixture.root)
        .args(invocation.get_args());
    for (key, value) in invocation.get_envs() {
        match value {
            Some(value) => {
                isolated.env(key, value);
            }
            None => {
                isolated.env_remove(key);
            }
        }
    }
    let output = isolated.env("PATH", &bin_dir).output().unwrap();
    let result = compact_result(&output);
    assert!(output.status.success(), "{result}");
    assert_eq!(result["outcome"], "blocked");
    assert_eq!(result["data"]["next_action"]["code"], "waiting_for_ci");
    assert_eq!(
        result["data"]["next_action"]["command"],
        "ait repo jobs --worker-job-index 0 --remote origin"
    );
    let once = &result["data"]["ci_runner_once"];
    assert_eq!(once["status"], "spawn_failed", "{result}");
    let detail = once["detail"].as_str().unwrap();
    for text in [
        "native Runner bundle",
        "PyPI does not include Runner",
        "submit/query client does not need to install Runner",
    ] {
        assert!(detail.contains(text), "{detail}");
    }
    let state = fixture.state.lock().unwrap();
    assert_eq!(state.batches.len(), 1);
    assert!(state.reprepare_requests.is_empty());
    drop(state);
    inspect_selected_job(&fixture);
}
