#[test]
fn policy_show_is_read_only_and_pending_guidance_requires_explicit_evaluation() {
    let (url, log, state, handle) = spawn_closeout_recovery_remote();
    let temp = init_repo(&url);
    {
        let mut state = state.lock().unwrap();
        state.policy_evaluated = false;
        state.unrecorded_policy = true;
    }
    let shown = raw_cli_json_output(
        temp.path(),
        &["policy", "show", "RT-1/P-01", "--remote", "origin"],
    );
    assert_eq!(shown["outcome"], "ok", "{shown}");
    assert_eq!(shown["data"]["decision"], "pending");
    assert!(shown["data"].get("policy_id").is_none());
    assert!(shown["data"].get("evaluated_at").is_none());
    assert!(!state.lock().unwrap().policy_evaluated);
    assert!(log
        .lock()
        .unwrap()
        .iter()
        .all(|request| request.method == "GET"));
    assert_eq!(
        shown["data"]["next_action"]["code"], "evaluate_policy",
        "{shown}"
    );
    assert_eq!(
        shown["data"]["next_action"]["command"],
        "ait policy eval RT-1/P-01 --remote origin"
    );
    let formatted = ait_cli::cli_result::cli_format_result(&shown).unwrap();
    assert!(
        formatted.contains("ait policy eval RT-1/P-01 --remote origin"),
        "{formatted}"
    );
    let evaluated = raw_cli_json_output(
        temp.path(),
        &["policy", "eval", "RT-1/P-01", "--remote", "origin"],
    );
    assert_eq!(evaluated["outcome"], "ok", "{evaluated}");
    assert_eq!(evaluated["data"]["decision"], "pass");
    assert_eq!(evaluated["data"]["patchset_id"], "RT-1/P-01");
    assert!(evaluated["data"]["policy_id"].as_str().is_some_and(|id| !id.is_empty()));
    assert!(state.lock().unwrap().policy_evaluated);
    let shown_after = raw_cli_json_output(
        temp.path(),
        &["policy", "show", "RT-1/P-01", "--remote", "origin"],
    );
    assert_eq!(shown_after["data"]["decision"], "pass");
    assert_eq!(shown_after["data"]["policy_id"], evaluated["data"]["policy_id"]);
    assert!(shown_after["data"].get("next_action").is_none());
    let requests = log.lock().unwrap();
    assert_eq!(
        requests
            .iter()
            .filter(|row| row.method == "POST" && row.url.ends_with(":evaluatePolicy"))
            .count(),
        1
    );
    let evaluation = requests.iter().find(|row| row.method == "POST" && row.url.ends_with(":evaluatePolicy")).unwrap();
    assert_eq!(evaluation.url, "/v1/native/repository-authorities/7/patchsets/RT-1%2FP-01:evaluatePolicy");
    assert!(!requests
        .iter()
        .any(|row| row.method == "POST" && row.url.ends_with("task-land")));
    drop(requests);
    handle.join().unwrap();
}

#[cfg(unix)]
#[test]
fn native_ready_uncertain_one_shot_retry_observes_the_same_queued_zero_attempt_job() {
    use std::os::unix::fs::PermissionsExt;
    let (url, log, state, handle) = spawn_closeout_recovery_remote();
    let temp = init_repo(&url);
    let root = temp.path();
    let config_path = root.join(".ait/config.json");
    let mut config = parse_json_file(&config_path);
    config["workflow_ready_poll_seconds"] = json!(1);
    write_file(&config_path, &encode_json(&config));
    let tools = TempDir::new().unwrap();
    let cli = tools.path().join("ait-cli");
    fs::hard_link(cli_binary::selected(env!("CARGO_BIN_EXE_ait-cli")), &cli).unwrap();
    let runner = tools.path().join("ait-runner");
    write_file(&runner, "#!/bin/sh\nprintf x >> \"$0.calls\"\nprintf '%s\\n' \"$@\"\nexit 17\n");
    fs::set_permissions(&runner, fs::Permissions::from_mode(0o700)).unwrap();
    let never_completed = tools.path().join("never-completed");
    state.lock().unwrap().runner_ci_result = Some((never_completed, false));
    let expected = tools.path().join("expected.json");
    write_file(&expected, &encode_json(&json!({
        "repository_index":7,"patchset_id":"RT-1/P-01",
        "base_snapshot_id":FIXTURE_BASE_SNAPSHOT_ID,"revision_snapshot_id":FIXTURE_BASE_SNAPSHOT_ID
    })));
    for retry in 0..3 {
        let output = Command::new(&cli)
            .current_dir(root)
            .env("CODEX_HOME", native_home::path())
            .env_remove("CODEX_THREAD_ID")
            .env_remove("CODEX_SESSION_ID")
            .args(["workflow", "ready", "RT-1", "--apply", "--remote", "origin",
                "--expected-identity", expected.to_str().unwrap(), "--run-ci-once"])
            .output().unwrap();
        assert!(output.status.success(), "{}", cli_error_text(&output));
        let envelope = parse_json_bytes(&output.stdout);
        assert_eq!(envelope["outcome"], "ok", "{envelope}");
        let data = &envelope["data"];
        assert_eq!(data["next_action"]["code"], "waiting_for_ci");
        assert_eq!(data["patchset_ci_status"]["overall_status"], "pending");
        assert_eq!(data["patchset_ci_status"]["suite_result_count"], 0);
        assert!(data.get("runner_hint").is_none());
        assert_eq!(data["patchset"]["patchset_id"], "RT-1/P-01");
        let once = &data["ci_runner_once"];
        assert_eq!(once["repository_index"], 7);
        assert_eq!(once["worker_job_index"], 11);
        assert_eq!(once["observed_job"]["state"], "queued");
        assert_eq!(once["observed_job"]["attempt_count"], 0);
        if retry == 0 {
            assert_eq!(once["exit_code"], 17, "{once}");
            assert!(once["stdout_tail"].as_str().unwrap().contains("run-job\n--server\n"));
        } else {
            assert_eq!(once["status"], "skipped", "{once}");
            assert_eq!(once["reason"], "one_shot_already_attempted");
        }
        assert_eq!(fs::read(tools.path().join("ait-runner.calls")).unwrap(), b"x");
    }
    assert!(!state.lock().unwrap().task_completed);
    assert_eq!(state.lock().unwrap().land_submit_mutations, 0);
    let requests = log.lock().unwrap();
    assert!(requests.iter().all(|request| request.method == "GET"));
    assert!(requests.iter().filter(|request| request.url.contains("/worker-jobs"))
        .all(|request| request.url.ends_with("/worker-jobs/11")));
    drop(requests);
    handle.join().unwrap();
}

#[cfg(unix)]
#[test]
fn native_ready_runner_diagnostics_preserve_failure_success_and_absent_output() {
    use std::os::unix::fs::PermissionsExt;
    for (passes, has_output) in [(false, true), (true, true), (false, false)] {
        let (url, log, state, handle) = spawn_closeout_recovery_remote();
        let temp = init_repo(&url);
        let root = temp.path();
        let tools = TempDir::new().unwrap();
        let cli = tools.path().join("ait-cli");
        fs::hard_link(cli_binary::selected(env!("CARGO_BIN_EXE_ait-cli")), &cli).unwrap();
        let marker = tools.path().join("runner-completed");
        let runner = tools.path().join("ait-runner");
        let output = if has_output {
            "printf '%s\\n' 'suite rust_core failed: assertion preserve_local_head'\nprintf '%s\\n' 'cargo test exited 101' >&2\n"
        } else {
            ""
        };
        write_file(
            &runner,
            &format!("#!/bin/sh\n{output}: > \"$AIT_TEST_RUNNER_MARKER\"\n"),
        );
        fs::set_permissions(&runner, fs::Permissions::from_mode(0o755)).unwrap();
        state.lock().unwrap().runner_ci_result = Some((marker.clone(), passes));
        let expected = tools.path().join("expected.json");
        write_file(
            &expected,
            &encode_json(&json!({
                "repository_index":7,"patchset_id":"RT-1/P-01",
                "base_snapshot_id":FIXTURE_BASE_SNAPSHOT_ID,
                "revision_snapshot_id":FIXTURE_BASE_SNAPSHOT_ID
            })),
        );
        let run = |phase: &str, once: bool| {
            let mut command = Command::new(&cli);
            command
                .current_dir(root)
                .env("CODEX_HOME", native_home::path())
                .env_remove("CODEX_THREAD_ID")
                .env_remove("CODEX_SESSION_ID")
                .env("AIT_TEST_RUNNER_MARKER", &marker)
                .args([
                    "workflow",
                    phase,
                    "RT-1",
                    "--apply",
                    "--remote",
                    "origin",
                    "--expected-identity",
                    expected.to_str().unwrap(),
                ]);
            if once {
                command.arg("--run-ci-once");
            }
            command.output().unwrap()
        };
        let ready = run("ready", true);
        let stderr = cli_error_text(&ready);
        assert!(
            marker.is_file(),
            "one-shot runner was not invoked: {stderr}"
        );
        if passes {
            assert!(ready.status.success(), "{stderr}");
            let payload = parse_cli_json_bytes(&ready.stdout);
            assert_eq!(payload["ci_runner_once"]["status"], "succeeded");
            assert_eq!(payload["patchset"]["patchset_id"], "RT-1/P-01");
            assert_eq!(payload["next_action"]["code"], "done");
        } else {
            assert_eq!(ready.status.code(), Some(1), "{stderr}");
            assert_eq!(parse_json_bytes(&ready.stdout)["outcome"], "error");
            ait_cli::cli_result::read_diagnostics(&ready.stderr).unwrap();
            assert!(stderr.starts_with("GUARDED_CI_FAILED:"), "{stderr}");
            assert!(
                stderr.contains("Captured one-shot runner diagnostics:"),
                "{stderr}"
            );
            assert_eq!(
                stderr.contains("assertion preserve_local_head"),
                has_output,
                "{stderr}"
            );
            assert_eq!(
                stderr.contains("cargo test exited 101"),
                has_output,
                "{stderr}"
            );
            assert!(!run("finish", false).status.success());
        }
        let state = state.lock().unwrap();
        assert!(!state.task_completed);
        assert_eq!(state.land_submit_mutations, 0);
        assert_eq!(state.task_close_mutations, 0);
        drop(state);
        assert!(!log.lock().unwrap().iter().any(|row| row.method == "POST"
            && (row.url.contains("rerun-ci") || row.url.ends_with("task-land"))));
        handle.join().unwrap();
    }
}

fn set_active_root_worktree(root: &Path, worktree_name: &str) {
    let config_path = root.join(".ait/config.json");
    let mut config = parse_json_file(&config_path);
    config["worktree_name"] = JsonValue::String(worktree_name.to_string());
    write_file(&config_path, &(encode_json_pretty(&config) + "\n"));
}

fn prepare_root_publication_candidate(root: &Path, message: &str) -> String {
    write_file(
        &root.join("src/lib.rs"),
        "pub fn example() -> &'static str { \"publication candidate\" }\n",
    );
    seed_snapshot(root, message)
}

#[test]
fn native_workflow_task_input_preserves_remote_scope_and_exact_patchset_publication() {
    for default_scope in ["remote", "local"] {
        let (base_url, log, state, handle) = spawn_fake_remote();
        let temp = init_repo(&base_url);
        let root = temp.path();
        if default_scope == "local" {
            let path = root.join(".ait/config.json");
            let mut config = parse_json_file(&path);
            config["workflow_default_scope"] = json!("local");
            config["task_default_scope"] = json!("local");
            write_file(&path, &encode_json_pretty(&config));
        }
        {
            let mut guard = state.lock().unwrap();
            guard.remote_head_snapshot_id = Some(FIXTURE_BASE_SNAPSHOT_ID.to_string());
            guard.force_no_selected_patchset = true;
            guard.change_rows_override = Some(Vec::new());
        }
        let worktree = register_matching_target_worktree(root);
        let revision =
            prepare_worktree_publication_candidate(&worktree, "Task publication checkpoint");
        use_captured_task_publication_fixture(&state, &revision);
        let preview_start = log.lock().unwrap().len();
        for phase in ["ready", "finish"] {
            let preview = cargo_bin()
                .current_dir(root)
                .args(["workflow", phase, "RT-1", "--remote", "origin"])
                .output()
                .unwrap();
            assert!(
                preview.status.success(),
                "{phase}: {}",
                String::from_utf8_lossy(&preview.stderr)
            );
            let text = String::from_utf8_lossy(&preview.stdout);
            assert!(text.contains("RT-1"), "{text}");
            assert!(!text.contains("RC-1"), "{text}");
        }
        assert!(log.lock().unwrap()[preview_start..]
            .iter()
            .all(|row| row.method == "GET"));
        let output = cargo_bin()
            .current_dir(root)
            .args([
                "workflow",
                "ready",
                "RT-1",
                "--remote",
                "origin",
                "--apply",
                "--summary",
                "Task publication",
                "--tests",
                "pass",
            ])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "stdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        handle.join().unwrap();
        let logged = log.lock().unwrap();
        let published = logged
            .iter()
            .filter(|row| {
                row.method == "POST"
                    && row.url == "/v1/native/repository-authorities/7/changes/RT-1/patchsets"
            })
            .collect::<Vec<_>>();
        assert_eq!(published.len(), 1);
        let body = parse_json(&published[0].body);
        assert_eq!(body["base_snapshot_id"], FIXTURE_BASE_SNAPSHOT_ID);
        assert_eq!(body["revision_snapshot_id"], revision);
        assert!(!logged
            .iter()
            .any(|row| row.method == "POST"
                && row.url == "/v1/native/repository-authorities/7/changes"));
    }
}

#[test]
fn native_workflow_task_input_keeps_exact_candidate_despite_sibling_changes() {
    let (base_url, log, state, handle) = spawn_fake_remote();
    let temp = init_repo(&base_url);
    let mut rows = (2..=31)
        .map(|n| json!({"task_id": format!("RT-{n}"), "change_id": "C-01", "status": "active"}))
        .collect::<Vec<_>>();
    rows.extend([
        json!({"task_id": "RT-1", "change_id": "C-01", "status": "landed"}),
        json!({"task_id": "RT-1", "change_id": "C-02", "status": "active"}),
        json!({"task_id": "RT-1", "change_id": "C-03", "status": "superseded"}),
        json!({"task_id": "RT-1", "change_id": "C-04", "status": "active"}),
    ]);
    {
        let mut state = state.lock().unwrap();
        state.change_rows_override = Some(rows);
        state.selected_patchset_id = Some("RT-1/P-01".into());
        state.selected_patchset_revision_snapshot_id = Some(FIXTURE_BASE_SNAPSHOT_ID.into());
    }
    let before = json_output(temp.path(), &["commit", "list", "--all"])["items"].clone();
    for phase in ["ready", "finish"] {
        let result = json_output(temp.path(), &["workflow", phase, "RT-1"]);
        assert_eq!(result["task"]["task_id"], "RT-1");
        assert_eq!(result["patchset"]["patchset_id"], "RT-1/P-01");
        assert!(result["change"].is_null());
    }
    assert_eq!(
        json_output(temp.path(), &["commit", "list", "--all",])["items"].clone(),
        before
    );
    handle.join().unwrap();
    assert!(log.lock().unwrap().iter().all(|row| row.method == "GET"));
}

#[test]
fn native_remote_task_snapshot_keeps_exact_binding_and_rejects_completed_task_before_capture() {
    let (base_url, log, state, handle) = spawn_fake_remote();
    let (temp, worktree) = init_worktree_repo(&base_url);
    state.lock().unwrap().change_rows_override = Some(Vec::new());
    let snapshot = json_output(
        &worktree,
        &["commit", "RT-1", "-m", "Remote Task checkpoint"],
    );
    assert_eq!(snapshot["task_id"], "RT-1");
    assert!(snapshot["change_id"].is_null());
    assert_eq!(snapshot["message"], "Remote Task checkpoint");
    let id = snapshot["commit_id"].as_str().unwrap();
    {
        let guard = state.lock().unwrap();
        let persisted = &guard.committed_snapshots[&native_id(id)]["capture_binding"];
        assert_eq!(persisted, &snapshot["capture_binding"]);
        assert_eq!(persisted["task_id"], "RT-1");
        assert!(persisted["change_ref"].is_null());
    }
    let before = json_output(temp.path(), &["commit", "list", "--all"])["items"].clone();
    let before_request_count = log.lock().unwrap().len();
    write_file(
        &worktree.join("src/lib.rs"),
        "pub fn remains_pending() {}\n",
    );
    state.lock().unwrap().task_completed = true;
    let rejected = command_output_with_env(
        &worktree,
        &["commit", "RT-1", "-m", "Completed Task cannot capture"],
        &[],
    );
    assert!(!rejected.status.success());
    assert!(cli_error_text(&rejected).contains("exact active Task"));
    assert_eq!(
        json_output(temp.path(), &["commit", "list", "--all",])["items"].clone(),
        before
    );
    handle.join().unwrap();
    let requests = log.lock().unwrap();
    assert!(requests[before_request_count..]
        .iter()
        .all(|row| row.method == "GET"));
    assert!(!requests.iter().any(
        |row| row.url == "/v1/native/repository-authorities/7/changes" && row.method == "POST"
    ));
}

fn prepare_worktree_publication_candidate(worktree: &Path, message: &str) -> String {
    write_file(
        &worktree.join("src/lib.rs"),
        "pub fn example() -> &'static str { \"worktree publication candidate\" }\n",
    );
    checkpoint_bound_worktree_fixture(worktree, message)["snapshot_id"]
        .as_str()
        .unwrap()
        .to_string()
}

fn register_publication_bound_worktree(
    root: &Path,
    name: &str,
    line_name: &str,
    task_id: &str,
    change_id: &str,
    materialize: bool,
) -> PathBuf {
    let physical_root = root.canonicalize().unwrap();
    let root = physical_root.as_path();
    let config = parse_json_file(root.join(".ait/config.json"));
    let capture_url = config["remotes"]["origin"]["url"]
        .as_str()
        .unwrap()
        .trim_end_matches('/');
    let external_path = root.join(format!("{name}-external"));
    if materialize {
        fs::create_dir_all(external_path.join("src")).unwrap();
        link_fixture_authority(root, &external_path);
        write_file(
            &external_path.join(".ait-worktree.json"),
            &(encode_json_pretty(&json!({
                "current_line": line_name,
                "repo_root": root.display().to_string(),
                "workspace_root": external_path.display().to_string(),
                "worktree_name": name,
            })) + "\n"),
        );
        write_file(
            &external_path.join("src/lib.rs"),
            "pub fn example() -> &'static str { \"worktree baseline\" }\n",
        );
    }
    seed_binary_line(root, line_name, FIXTURE_BASE_SNAPSHOT_ID);
    write_file(
        &root.join(".ait/worktrees").join(format!("{name}.json")),
        &(encode_json_pretty(&json!({
            "name": name,
            "path": external_path.display().to_string(),
            "repo_root": root.display().to_string(),
            "line_name": line_name,
            "bound_task_id": task_id,
            "bound_change_id": (!change_id.is_empty()).then_some(change_id),
            "capture_remote_name":"origin","capture_remote_url":capture_url,"capture_repository_index":FIXTURE_REPOSITORY_INDEX,
            "auto_created_for_task": true,
            "fork_snapshot_id": FIXTURE_BASE_SNAPSHOT_ID,
            "forked_from_line": "main",
            "target_base_line": "main",
            "rebase_state": "idle",
            "rebase_conflict_paths": [],
            "created_at": "2026-06-08T00:00:00Z",
            "cleanup_policy": "after_remote_land",
        })) + "\n"),
    );
    external_path
}

fn use_captured_task_publication_fixture(state: &Arc<Mutex<FakeRemoteState>>, snapshot_id: &str) {
    let mut state = state.lock().unwrap();
    let capture = state
        .committed_snapshots
        .get(snapshot_id)
        .expect("actual durable capture request")
        .clone();
    assert_eq!(capture["capture_binding"]["task_id"], "RT-1");
    assert!(capture["capture_binding"]["change_ref"].is_null());
    state.durable_task = Some(DurableTaskFixture {
        capture,
        ..Default::default()
    });
}

fn register_unrelated_active_worktree(root: &Path) {
    register_publication_bound_worktree(
        root,
        "rt-other",
        "feature/rt-other",
        "RT-OTHER",
        "RC-OTHER",
        false,
    );
    set_active_root_worktree(root, "rt-other");
}

fn register_matching_target_worktree(root: &Path) -> PathBuf {
    register_publication_bound_worktree(root, "rt-1", "feature/rt-1", "RT-1", "", true)
}

#[test]
fn native_patchset_publish_rejects_unowned_root_candidate_with_unrelated_active_worktree() {
    let (base_url, log, state, handle) = spawn_fake_remote();
    let temp = init_repo(&base_url);
    let root = temp.path();
    state.lock().unwrap().remote_head_snapshot_id = Some(FIXTURE_BASE_SNAPSHOT_ID.to_string());
    prepare_root_publication_candidate(root, "unrelated direct publication pin");
    register_unrelated_active_worktree(root);

    let output = command_output_with_env(
        root,
        &[
            "patchset",
            "publish",
            "RT-1",
            "--summary",
            "Reject unowned root candidate",
        ],
        &[],
    );
    assert_eq!(output.status.code(), Some(1));
    assert!(
        cli_error_text(&output).contains("Publication requires unique numeric capture ownership")
    );
    handle.join().unwrap();
    assert!(log.lock().unwrap().iter().all(|row| row.method == "GET"));
}

#[test]
fn native_patchset_publish_from_root_routes_matching_not_active_unrelated_worktree() {
    let (base_url, log, state, handle) = spawn_fake_remote();
    let temp = init_repo(&base_url);
    let root = temp.path();
    state.lock().unwrap().remote_head_snapshot_id = Some(FIXTURE_BASE_SNAPSHOT_ID.to_string());
    state.lock().unwrap().change_rows_override = Some(Vec::new());
    let matching_worktree = register_matching_target_worktree(root);
    let revision_snapshot_id = prepare_worktree_publication_candidate(
        &matching_worktree,
        "matching direct publication pin",
    );
    use_captured_task_publication_fixture(&state, &revision_snapshot_id);
    register_unrelated_active_worktree(root);

    let patchset = json_output(
        root,
        &[
            "patchset",
            "publish",
            "RT-1",
            "--summary",
            "Require matching worktree",
        ],
    );

    assert_eq!(
        patchset["revision_commit_id"].as_str(),
        Some(public_id(&(revision_snapshot_id)).as_str())
    );
    handle.join().unwrap();
    let logged = log.lock().unwrap().clone();
    assert!(logged.iter().any(|row| {
        row.method == "POST"
            && row.url == "/v1/native/repository-authorities/7/changes/RT-1/patchsets"
    }));
}

#[test]
fn native_workflow_ready_rejects_unowned_root_candidate_with_unrelated_active_worktree() {
    let (base_url, log, state, handle) = spawn_fake_remote();
    let temp = init_repo(&base_url);
    let root = temp.path();
    {
        let mut guard = state.lock().unwrap();
        guard.remote_head_snapshot_id = Some(FIXTURE_BASE_SNAPSHOT_ID.to_string());
        guard.force_no_selected_patchset = true;
    }
    prepare_root_publication_candidate(root, "unrelated workflow publication pin");
    register_unrelated_active_worktree(root);

    let output = cargo_bin()
        .current_dir(root)
        .args([
            "workflow",
            "ready",
            "RT-1",
            "--apply",
            "--summary",
            "Ignore unrelated workflow worktree",
        ])
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(1));
    assert!(
        cli_error_text(&output).contains("Publication requires unique numeric capture ownership")
    );
    handle.join().unwrap();
    assert!(log.lock().unwrap().iter().all(|row| row.method == "GET"));
}

#[test]
fn native_workflow_ready_apply_from_root_routes_matching_not_active_unrelated_worktree() {
    let (base_url, log, state, handle) = spawn_fake_remote();
    let temp = init_repo(&base_url);
    let root = temp.path();
    {
        let mut guard = state.lock().unwrap();
        guard.remote_head_snapshot_id = Some(FIXTURE_BASE_SNAPSHOT_ID.to_string());
        guard.force_no_selected_patchset = true;
    }
    state.lock().unwrap().change_rows_override = Some(Vec::new());
    let matching_worktree = register_matching_target_worktree(root);
    let revision = prepare_worktree_publication_candidate(
        &matching_worktree,
        "matching workflow publication pin",
    );
    use_captured_task_publication_fixture(&state, &revision);
    register_unrelated_active_worktree(root);

    let output = cargo_bin()
        .current_dir(root)
        .args([
            "workflow",
            "ready",
            "RT-1",
            "--apply",
            "--summary",
            "Require matching workflow worktree",
            "--commit-message",
            "Reuse the exact recorded source",
            "--tests",
            "pass",
        ])
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "stdout:\n{}\n\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    handle.join().unwrap();
    let logged = log.lock().unwrap().clone();
    assert!(logged.iter().any(|row| {
        row.method == "POST"
            && row.url == "/v1/native/repository-authorities/7/changes/RT-1/patchsets"
    }));
}

#[test]
fn native_patchset_publish_rejects_bound_worktree_retarget_requirement() {
    let (base_url, log, state, handle) = spawn_fake_remote();
    let (temp, worktree) = init_worktree_repo(&base_url);
    let root = temp.path();
    state.lock().unwrap().remote_head_snapshot_id = Some(FIXTURE_BASE_SNAPSHOT_ID.to_string());

    let snapshot = checkpoint_bound_worktree_fixture(&worktree, "retarget candidate");
    assert!(snapshot["snapshot_id"]
        .as_str()
        .unwrap()
        .starts_with("SNP-"));
    write_file(
        &root.join(".ait/worktrees/rt-1.json"),
        &encode_json_pretty(&json!({
            "name": "rt-1", "path": worktree, "repo_root": root,
            "line_name": "feature/rt-1", "bound_task_id": "RT-1", "bound_change_id": "RC-1",
            "auto_created_for_task": true, "fork_snapshot_id": "SNP-OLD",
            "forked_from_line": "main", "target_base_line": "main",
            "rebase_state": "idle", "rebase_conflict_paths": [],
        })),
    );

    let output = cargo_bin()
        .current_dir(&worktree)
        .args(["patchset", "publish", "RT-1", "--summary", "retarget check"])
        .output()
        .unwrap();
    assert!(
        !output.status.success(),
        "stdout:\n{}\n\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let stderr = cli_error_text(&output);
    assert!(stderr.contains(&format!(
        "Current worktree is still based on `SNP-OLD` while `main` moved to `{FIXTURE_BASE_SNAPSHOT_ID}`"
    )));
    assert!(stderr.contains("ait worktree rebase --onto main"));

    handle.join().unwrap();
    let logged = log.lock().unwrap().clone();
    assert!(!logged.iter().any(|row| row.method == "POST"
        && row.url == "/v1/native/repository-authorities/7/changes/RC-1/patchsets"));
}

#[test]
fn native_patchset_publish_uses_unchanged_remote_base_when_local_main_is_ahead() {
    let (base_url, log, state, handle) = spawn_fake_remote();
    let (temp, worktree) = init_worktree_repo(&base_url);
    let root = temp.path();
    state.lock().unwrap().remote_head_snapshot_id = Some(FIXTURE_BASE_SNAPSHOT_ID.to_string());

    {
        let mut state = state.lock().unwrap();
        state.change_rows_override = Some(Vec::new());
        state.force_no_selected_patchset = true;
    }
    let feature_snapshot = checkpoint_bound_worktree_fixture(&worktree, "direct remote candidate");
    let feature_snapshot_id = feature_snapshot["snapshot_id"]
        .as_str()
        .unwrap()
        .to_string();
    use_captured_task_publication_fixture(&state, &feature_snapshot_id);

    write_file(
        &root.join("src/lib.rs"),
        "pub fn repo_root_version() -> &'static str { \"local only\" }\n",
    );
    let local_main_snapshot_id = seed_snapshot(root, "advance local main only");
    assert_ne!(local_main_snapshot_id, feature_snapshot_id);

    let patchset = json_output(
        &worktree,
        &[
            "patchset",
            "publish",
            "RT-1",
            "--summary",
            "Keep direct Remote ancestry",
        ],
    );
    assert_eq!(
        patchset["base_commit_id"].as_str(),
        Some(public_id(FIXTURE_BASE_SNAPSHOT_ID).as_str())
    );
    assert_eq!(
        patchset["revision_commit_id"].as_str(),
        Some(public_id(&(feature_snapshot_id)).as_str())
    );

    handle.join().unwrap();
    let logged = log.lock().unwrap().clone();
    assert!(logged.iter().any(|row| row.method == "POST"
        && row.url == "/v1/native/repository-authorities/7/changes/RT-1/patchsets"));
}

#[test]
fn native_workflow_ready_retarget_uses_executing_worktree_not_root_binding() {
    let (base_url, _log, state, handle) = spawn_fake_remote();
    let (temp, worktree) = init_worktree_repo(&base_url);
    let root = temp.path();
    {
        let mut state = state.lock().unwrap();
        state.selected_patchset_id = Some("RT-1/P-01".into());
        state.selected_patchset_revision_snapshot_id = Some(FIXTURE_BASE_SNAPSHOT_ID.into());
    }

    write_file(
        &root.join("src/lib.rs"),
        "pub fn repo_root_version() -> &'static str { \"advanced\" }\n",
    );
    let advanced_main_snapshot_id = seed_snapshot(root, "advance main for retarget");
    state.lock().unwrap().remote_head_snapshot_id = Some(advanced_main_snapshot_id.clone());

    init_registered_worktree(
        root,
        "rt-other",
        "feature/rt-other",
        Some("RT-OTHER"),
        Some("RC-OTHER"),
        true,
        None,
    );
    let other_metadata_path = root.join(".ait/worktrees/rt-other.json");
    let mut other_metadata: JsonValue = parse_json_file(&other_metadata_path);
    other_metadata["fork_snapshot_id"] = JsonValue::String(advanced_main_snapshot_id.clone());
    write_file(
        &other_metadata_path,
        &(encode_json_pretty(&other_metadata) + "\n"),
    );

    let root_config_path = root.join(".ait/config.json");
    let mut root_config: JsonValue = parse_json_file(&root_config_path);
    root_config["worktree_name"] = JsonValue::String("rt-other".to_string());
    write_file(
        &root_config_path,
        &(encode_json_pretty(&root_config) + "\n"),
    );

    let repo = RepoRuntime::discover_from_path(&worktree).unwrap();
    let payload = workflow_ready_payload(&repo, "RT-1", None).unwrap();
    let retarget = &payload["worktree_retarget"];

    assert_eq!(
        retarget["line_name"].as_str(),
        Some("feature/rt-1"),
        "{}",
        encode_json_pretty(&payload)
    );
    assert_eq!(
        retarget["fork_snapshot_id"].as_str(),
        Some(FIXTURE_BASE_SNAPSHOT_ID)
    );
    assert_eq!(
        retarget["target_base_snapshot_id"].as_str(),
        Some(advanced_main_snapshot_id.as_str())
    );
    assert_eq!(retarget["needs_retarget"].as_bool(), Some(true));

    handle.join().unwrap();
}

#[test]
fn native_workflow_ready_uses_remote_base_when_only_local_main_advanced() {
    let (base_url, _log, state, handle) = spawn_fake_remote();
    let (temp, worktree) = init_worktree_repo(&base_url);
    let root = temp.path();
    {
        let mut state = state.lock().unwrap();
        state.selected_patchset_id = Some("RT-1/P-01".into());
        state.selected_patchset_revision_snapshot_id = Some(FIXTURE_BASE_SNAPSHOT_ID.into());
    }
    state.lock().unwrap().remote_head_snapshot_id = Some(FIXTURE_BASE_SNAPSHOT_ID.to_string());

    write_file(
        &root.join("src/lib.rs"),
        "pub fn repo_root_version() -> &'static str { \"local only\" }\n",
    );
    let advanced_local_main_snapshot_id = seed_snapshot(root, "advance local main only");

    let repo = RepoRuntime::discover_from_path(&worktree).unwrap();
    let payload = workflow_ready_payload(&repo, "RT-1", None).unwrap();
    let retarget = &payload["worktree_retarget"];

    assert_ne!(
        retarget["target_base_snapshot_id"].as_str(),
        Some(advanced_local_main_snapshot_id.as_str())
    );
    assert_eq!(
        retarget["target_base_snapshot_id"].as_str(),
        Some(FIXTURE_BASE_SNAPSHOT_ID)
    );
    assert_eq!(
        retarget["fork_snapshot_id"].as_str(),
        Some(FIXTURE_BASE_SNAPSHOT_ID)
    );
    assert_eq!(retarget["needs_retarget"].as_bool(), Some(false));

    handle.join().unwrap();
}

#[test]
fn native_workflow_ready_apply_uses_remote_base_when_only_local_main_advanced() {
    let (base_url, log, state, handle) = spawn_fake_remote();
    let (temp, worktree) = init_worktree_repo(&base_url);
    let root = temp.path();
    {
        let mut guard = state.lock().unwrap();
        guard.remote_head_snapshot_id = Some(FIXTURE_BASE_SNAPSHOT_ID.to_string());
        guard.force_no_selected_patchset = true;
    }
    {
        let mut state = state.lock().unwrap();
        state.change_rows_override = Some(Vec::new());
        state.force_no_selected_patchset = true;
    }
    let feature_snapshot =
        checkpoint_bound_worktree_fixture(&worktree, "remote workflow candidate");
    let feature_snapshot_id = feature_snapshot["snapshot_id"]
        .as_str()
        .expect("feature snapshot id")
        .to_string();
    use_captured_task_publication_fixture(&state, &feature_snapshot_id);

    write_file(
        &root.join("src/lib.rs"),
        "pub fn repo_root_version() -> &'static str { \"local only\" }\n",
    );
    let advanced_local_main_snapshot_id = seed_snapshot(root, "advance local main only");

    let output = cargo_bin()
        .current_dir(&worktree)
        .args([
            "workflow",
            "ready",
            "RT-1",
            "--apply",
            "--summary",
            "Use authoritative Remote base",
            "--tests",
            "pass",
        ])
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "stdout:\n{}\n\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        local_line_head(root, "main").as_deref(),
        Some(advanced_local_main_snapshot_id.as_str())
    );
    assert_eq!(
        local_line_head(&worktree, "feature/rt-1").as_deref(),
        Some(feature_snapshot_id.as_str())
    );

    handle.join().unwrap();
    let logged = log.lock().unwrap().clone();
    let published = logged
        .iter()
        .find(|row| {
            row.method == "POST"
                && row.url == "/v1/native/repository-authorities/7/changes/RT-1/patchsets"
        })
        .unwrap_or_else(|| panic!("missing Patchset publication: {logged:#?}"));
    let body = parse_json(&published.body);
    assert_eq!(
        body["base_snapshot_id"].as_str(),
        Some(FIXTURE_BASE_SNAPSHOT_ID)
    );
    assert_eq!(
        body["revision_snapshot_id"].as_str(),
        Some(feature_snapshot_id.as_str())
    );
}

#[test]
fn native_worktree_rebase_recovers_stale_registry_fork_from_bound_change() {
    let (base_url, _log, _state, handle) = spawn_fake_remote();
    let (temp, worktree) = init_worktree_repo(&base_url);
    let root = temp.path();

    let feature_snapshot_id = seed_snapshot(&worktree, "feature work before retarget");
    write_file(
        &root.join("src/lib.rs"),
        "pub fn repo_root_version() -> &'static str { \"advanced\" }\n",
    );
    let advanced_main_snapshot_id = seed_snapshot(root, "advance main for retarget");

    let metadata_path = root.join(".ait/worktrees/rt-1.json");
    let mut metadata: JsonValue = parse_json_file(&metadata_path);
    metadata["fork_snapshot_id"] = JsonValue::String(advanced_main_snapshot_id.clone());
    metadata["last_retargeted_at"] = JsonValue::String("2026-07-15T00:00:00Z".to_string());
    write_file(&metadata_path, &(encode_json_pretty(&metadata) + "\n"));

    let payload = json_output(&worktree, &["worktree", "rebase", "--dry-run"]);
    let rebase = &payload["rebase"];
    assert_eq!(
        rebase["old_base_commit_id"].as_str(),
        Some(public_id(FIXTURE_BASE_SNAPSHOT_ID).as_str())
    );
    assert_eq!(
        rebase["old_head_commit_id"].as_str(),
        Some(public_id(&feature_snapshot_id).as_str())
    );
    assert_eq!(
        rebase["new_base_commit_id"].as_str(),
        Some(public_id(&advanced_main_snapshot_id).as_str())
    );

    handle.join().unwrap();
}

#[test]
fn native_worktree_rebase_recovers_stale_registry_fork_without_local_change_row() {
    let (base_url, _log, _state, handle) = spawn_fake_remote();
    let (temp, worktree) = init_worktree_repo(&base_url);
    let root = temp.path();

    let feature_snapshot_id = seed_snapshot(&worktree, "feature work before remote-only retarget");
    write_file(
        &root.join("src/lib.rs"),
        "pub fn repo_root_version() -> &'static str { \"advanced remote only\" }\n",
    );
    let advanced_main_snapshot_id = seed_snapshot(root, "advance main for remote-only retarget");

    let metadata_path = root.join(".ait/worktrees/rt-1.json");
    let mut metadata: JsonValue = parse_json_file(&metadata_path);
    metadata["bound_change_id"] = JsonValue::String("RC-REMOTE-ONLY".to_string());
    metadata["fork_snapshot_id"] = JsonValue::String(advanced_main_snapshot_id.clone());
    write_file(&metadata_path, &(encode_json_pretty(&metadata) + "\n"));

    let payload = json_output(&worktree, &["worktree", "rebase", "--dry-run"]);
    let rebase = &payload["rebase"];
    assert_eq!(
        rebase["old_base_commit_id"].as_str(),
        Some(public_id(FIXTURE_BASE_SNAPSHOT_ID).as_str())
    );
    assert_eq!(
        rebase["old_head_commit_id"].as_str(),
        Some(public_id(&feature_snapshot_id).as_str())
    );
    assert_eq!(
        rebase["new_base_commit_id"].as_str(),
        Some(public_id(&advanced_main_snapshot_id).as_str())
    );

    handle.join().unwrap();
}

#[test]
fn native_task_capture_uses_one_zstd_plan_and_publication_reuses_acknowledged_suffix() {
    let (base_url, log, state, handle) = spawn_fake_remote();
    let temp = init_repo(&base_url);
    {
        let mut guard = state.lock().unwrap();
        guard.remote_head_snapshot_id = Some(FIXTURE_BASE_SNAPSHOT_ID.to_string());
        guard.change_rows_override = Some(Vec::new());
        guard.force_no_selected_patchset = true;
    }
    let worktree = register_matching_target_worktree(temp.path());
    let snapshot_id = prepare_worktree_publication_candidate(&worktree, "Task suffix capture");
    use_captured_task_publication_fixture(&state, &snapshot_id);
    let capture_end = log.lock().unwrap().len();

    let patchset = json_output(
        &worktree,
        &[
            "patchset",
            "publish",
            "RT-1",
            "--summary",
            "Reuse captured suffix",
        ],
    );
    assert_eq!(patchset["revision_commit_id"], public_id(&(snapshot_id)));
    assert_eq!(
        patchset["base_commit_id"],
        public_id(FIXTURE_BASE_SNAPSHOT_ID)
    );
    assert!(patchset["change_id"].is_null());
    assert_eq!(patchset["commit_sync"]["checked_commits"], 1);
    assert_eq!(patchset["commit_sync"]["uploaded_commits"], 0);
    assert_eq!(patchset["commit_sync"]["skipped_commits"], 1);
    assert_eq!(
        patchset["commit_sync"]["sync_scope"],
        "snapshot_content_only"
    );
    assert_eq!(patchset["commit_sync"]["branch_updated"], false);

    handle.join().unwrap();
    let logged = log.lock().unwrap();
    let captures = &logged[..capture_end];
    let plans = captures
        .iter()
        .filter(|row| {
            row.method == "POST"
                && row.url == "/v1/native/repository-authorities/7/remote-sync/zstd-bulk/plan"
        })
        .collect::<Vec<_>>();
    assert_eq!(plans.len(), 1);
    let plan = parse_json(&plans[0].body);
    assert_eq!(
        plan["snapshot_ids"],
        json!([FIXTURE_BASE_SNAPSHOT_ID, snapshot_id])
    );
    for kind in ["object-packs/", "tree-packs/"] {
        assert!(captures.iter().any(|row| row.method == "PUT"
            && row.url.starts_with(&format!(
                "/v1/native/repository-authorities/7/remote-sync/zstd-bulk/{kind}"
            ))));
    }
    let commits = captures
        .iter()
        .filter(|row| {
            row.method == "POST"
                && row.url == "/v1/native/repository-authorities/7/remote-sync/zstd-bulk/commit"
        })
        .collect::<Vec<_>>();
    assert_eq!(commits.len(), 1);
    let commit = parse_json(&commits[0].body);
    assert_eq!(commit["snapshots"].as_array().unwrap().len(), 1);
    assert_eq!(commit["snapshots"][0]["snapshot_id"], snapshot_id);
    assert_eq!(commit["capture_binding"]["task_id"], "RT-1");
    assert_eq!(commit["capture_binding"]["snapshot_id"], snapshot_id);
    assert!(commit["capture_binding"]["change_ref"].is_null());
    assert!(!logged.iter().any(|row| row.method == "PUT"
        && row
            .url
            .starts_with("/v1/native/repository-authorities/7/snapshots/")));
    let publication = &logged[capture_end..];
    assert!(!publication
        .iter()
        .any(|row| row.url.contains("/zstd-bulk/")));
    assert!(publication.iter().any(|row| row.method == "POST"
        && row.url == "/v1/native/repository-authorities/7/snapshots:exists"));
    assert_eq!(
        publication
            .iter()
            .filter(|row| row.method == "POST"
                && row.url == "/v1/native/repository-authorities/7/changes/RT-1/patchsets")
            .count(),
        1
    );
}

#[test]
fn native_push_uploads_missing_content_and_initializes_remote_branch() {
    let (base_url, log, state, handle) = spawn_fake_remote();
    let temp = init_repo(&base_url);
    let root = temp.path();
    state.lock().unwrap().remote_head_snapshot_id = Some(FIXTURE_BASE_SNAPSHOT_ID.to_string());

    write_file(
        &root.join("src/lib.rs"),
        "pub fn example() -> &'static str { \"pushed\" }\n",
    );
    let snapshot_id = seed_snapshot(root, "push suffix snapshot");
    seed_binary_line(root, "feature/rt-1", &snapshot_id);
    let pushed = json_output(root, &["push", "--branch", "feature/rt-1"]);
    assert_eq!(pushed["remote"].as_str(), Some("origin"));
    assert_eq!(pushed["repo_name"].as_str(), Some("fixture-ait"));
    assert_eq!(pushed["branch"].as_str(), Some("feature/rt-1"));
    assert_eq!(pushed["checked_commits"].as_i64(), Some(2));
    assert_eq!(pushed["uploaded_commits"].as_i64(), Some(1));
    assert_eq!(pushed["skipped_commits"].as_i64(), Some(1));
    assert_eq!(
        pushed["head_commit_id"].as_str(),
        Some(public_id(&(snapshot_id)).as_str())
    );
    assert_eq!(pushed["sync_scope"].as_str(), Some("full_chain"));
    assert_eq!(pushed["sync_reason"].as_str(), Some("no_remote_head"));
    assert!(pushed["bounded_by_commit_id"].is_null());

    handle.join().unwrap();
    let logged = log.lock().unwrap().clone();
    assert!(logged
        .iter()
        .any(|row| row.method == "GET" && row.url == "/v1/native/repository-authorities/7"));
    let exists_request = logged
        .iter()
        .find(|row| {
            row.method == "POST"
                && row.url == "/v1/native/repository-authorities/7/snapshots:exists"
        })
        .expect("expected snapshots:exists request");
    let exists_payload: JsonValue = parse_json(&exists_request.body);
    let snapshot_ids = exists_payload["snapshot_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_str().unwrap().to_string())
        .collect::<Vec<_>>();
    assert_eq!(snapshot_ids, vec![snapshot_id.clone()]);
    assert_eq!(
        logged
            .iter()
            .filter(|row| {
                row.method == "POST"
                    && row.url
                        == "/v1/native/repository-authorities/7/snapshots:exists"
            })
            .count(),
        1,
        "zstd planning must reuse its own presence result instead of issuing a second existence round trip"
    );

    assert!(logged.iter().any(|row| row.method == "POST"
        && row.url == "/v1/native/repository-authorities/7/remote-sync/zstd-bulk/plan"));
    assert!(logged.iter().any(|row| row.method == "PUT"
        && row.url.starts_with(
            "/v1/native/repository-authorities/7/remote-sync/zstd-bulk/object-packs/"
        )));
    assert!(logged.iter().any(|row| row.method == "PUT"
        && row
            .url
            .starts_with("/v1/native/repository-authorities/7/remote-sync/zstd-bulk/tree-packs/")));
    let commit_request = logged
        .iter()
        .find(|row| {
            row.method == "POST"
                && row.url == "/v1/native/repository-authorities/7/remote-sync/zstd-bulk/commit"
        })
        .expect("expected zstd bulk commit");
    let commit_payload: JsonValue = parse_json(&commit_request.body);
    assert_eq!(commit_payload["line_update"]["line_name"], "feature/rt-1");
    assert!(commit_payload["snapshots"]
        .as_array()
        .expect("zstd commit snapshots")
        .iter()
        .any(|snapshot| snapshot["snapshot_id"].as_str() == Some(snapshot_id.as_str())));
    assert_eq!(
        commit_payload["line_update"]["head_snapshot_id"].as_str(),
        Some(snapshot_id.as_str())
    );
    assert!(commit_payload["line_update"]["expected_head_snapshot_id"].is_null());
    assert!(!logged.iter().any(|row| {
        row.method == "PUT"
            && row
                .url
                .starts_with("/v1/native/repository-authorities/7/snapshots/")
    }));
    assert!(!logged.iter().any(|row| {
        row.method == "PUT" && row.url == "/v1/native/repository-authorities/7/lines/main"
    }));
    assert_eq!(
        state.lock().unwrap().remote_head_snapshot_id.as_deref(),
        Some(snapshot_id.as_str())
    );
}

#[cfg(feature = "perfetto-tracing")]
#[test]
fn native_push_perfetto_trace_names_cover_frontier_pack_pipeline_and_commit() {
    let (base_url, _log, state, handle) = spawn_fake_remote();
    let temp = init_repo(&base_url);
    let root = temp.path();
    state.lock().unwrap().remote_head_snapshot_id = Some(FIXTURE_BASE_SNAPSHOT_ID.to_string());
    write_file(
        &root.join("src/lib.rs"),
        "pub fn example() -> &'static str { \"push-perfetto\" }\n",
    );
    let snapshot_id = seed_snapshot(root, "push Perfetto");
    seed_binary_line(root, "feature/rt-1", &snapshot_id);
    let trace_path = root.join(".ait-runtime/push.perfetto.json");
    fs::create_dir_all(trace_path.parent().unwrap()).unwrap();
    let trace_text = trace_path.to_string_lossy().to_string();
    let _ = json_output_with_env(
        root,
        &["push", "--branch", "feature/rt-1"],
        &[("AIT_PERFETTO_TRACE", trace_text.as_str())],
    );
    handle.join().unwrap();
    let trace = parse_json_bytes(&fs::read(&trace_path).expect("push Perfetto trace"));
    let names = trace["traceEvents"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|event| event["name"].as_str())
        .collect::<BTreeSet<_>>();
    for expected in [
        "ait.remote_sync.push",
        "ait.remote_sync.push.remote_line_read",
        "ait.remote_sync.push.have_want_frontier",
        "ait.remote_sync.push.head_existence_read",
        "ait.remote_sync.push.zstd_bulk",
        "ait.remote_sync.push.pack_assembly",
        "ait.remote_sync.push.plan_http",
        "ait.remote_sync.push.pack_prepare.object",
        "ait.remote_sync.push.pack_prepare.tree",
        "ait.remote_sync.push.pack_upload_pipeline",
        "ait.remote_sync.push.commit_assembly",
        "ait.remote_sync.push.commit_http",
    ] {
        assert!(
            names.contains(expected),
            "missing Perfetto range {expected}"
        );
    }
}

#[test]
fn native_push_skips_snapshot_check_when_remote_head_matches_local_head() {
    let (base_url, log, state, handle) = spawn_fake_remote();
    let temp = init_repo(&base_url);
    let root = temp.path();
    state.lock().unwrap().remote_head_snapshot_id = Some(FIXTURE_BASE_SNAPSHOT_ID.to_string());

    let pushed = json_output(root, &["push", "--branch", "main"]);
    assert_eq!(pushed["remote"].as_str(), Some("origin"));
    assert_eq!(pushed["repo_name"].as_str(), Some("fixture-ait"));
    assert_eq!(pushed["branch"].as_str(), Some("main"));
    assert_eq!(pushed["checked_commits"].as_i64(), Some(0));
    assert_eq!(pushed["uploaded_commits"].as_i64(), Some(0));
    assert_eq!(pushed["skipped_commits"].as_i64(), Some(0));
    assert_eq!(
        pushed["head_commit_id"].as_str(),
        Some(public_id(FIXTURE_BASE_SNAPSHOT_ID).as_str())
    );
    assert_eq!(pushed["sync_scope"].as_str(), Some("bounded_suffix"));
    assert_eq!(
        pushed["sync_reason"].as_str(),
        Some("remote_head_matches_local_head")
    );
    assert_eq!(
        pushed["bounded_by_commit_id"].as_str(),
        Some(public_id(FIXTURE_BASE_SNAPSHOT_ID).as_str())
    );

    handle.join().unwrap();
    let logged = log.lock().unwrap().clone();
    assert!(!logged.iter().any(|row| {
        row.method == "POST" && row.url == "/v1/native/repository-authorities/7/snapshots:exists"
    }));
    assert!(!logged.iter().any(|row| {
        row.method == "PUT"
            && row
                .url
                .starts_with("/v1/native/repository-authorities/7/snapshots/")
    }));
    assert!(!logged.iter().any(|row| {
        row.method == "PUT" && row.url == "/v1/native/repository-authorities/7/lines/main"
    }));
    assert!(!logged.iter().any(|row| {
        row.method == "POST"
            && row.url == "/v1/native/repository-authorities/7/remote-sync/zstd-bulk/plan"
    }));
}

#[test]
fn native_push_creates_feature_line_from_present_head_without_zstd_commit() {
    let (base_url, log, state, handle) = spawn_fake_remote();
    let temp = init_repo(&base_url);
    let root = temp.path();
    state.lock().unwrap().remote_head_snapshot_id = Some(FIXTURE_BASE_SNAPSHOT_ID.to_string());

    let created = json_output(
        root,
        &[
            "branch",
            "create",
            "feature/rt-1",
            "--from-commit",
            FIXTURE_BASE_SNAPSHOT_ID,
        ],
    );
    assert_eq!(created["branch_name"].as_str(), Some("feature/rt-1"));
    assert_eq!(
        created["head_commit_id"].as_str(),
        Some(public_id(FIXTURE_BASE_SNAPSHOT_ID).as_str())
    );

    let pushed = json_output(root, &["push", "--branch", "feature/rt-1"]);
    assert_eq!(pushed["remote"].as_str(), Some("origin"));
    assert_eq!(pushed["repo_name"].as_str(), Some("fixture-ait"));
    assert_eq!(pushed["branch"].as_str(), Some("feature/rt-1"));
    assert_eq!(pushed["checked_commits"].as_i64(), Some(1));
    assert_eq!(pushed["uploaded_commits"].as_i64(), Some(0));
    assert_eq!(pushed["skipped_commits"].as_i64(), Some(1));
    assert_eq!(pushed["pushed_commits"].as_i64(), Some(0));
    assert_eq!(pushed["sync_scope"].as_str(), Some("line_only"));
    assert_eq!(
        pushed["sync_reason"].as_str(),
        Some("remote_line_missing_head_snapshot_present")
    );
    assert_eq!(
        pushed["head_commit_id"].as_str(),
        Some(public_id(FIXTURE_BASE_SNAPSHOT_ID).as_str())
    );
    assert_eq!(
        pushed["remote_branch"]["head_snapshot_id"].as_str(),
        Some(FIXTURE_BASE_SNAPSHOT_ID)
    );

    handle.join().unwrap();
    let logged = log.lock().unwrap().clone();
    let exists_request = logged
        .iter()
        .find(|row| {
            row.method == "POST"
                && row.url == "/v1/native/repository-authorities/7/snapshots:exists"
        })
        .expect("expected head snapshot existence check");
    let exists_payload: JsonValue = parse_json(&exists_request.body);
    let snapshot_ids = exists_payload["snapshot_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_str().unwrap().to_string())
        .collect::<Vec<_>>();
    assert_eq!(snapshot_ids, vec![FIXTURE_BASE_SNAPSHOT_ID.to_string()]);
    assert!(logged.iter().any(|row| {
        row.method == "PUT" && row.url == "/v1/native/repository-authorities/7/lines/feature%2Frt-1"
    }));
    assert!(!logged.iter().any(|row| {
        row.url
            .starts_with("/v1/native/repository-authorities/7/remote-sync/zstd-bulk/")
    }));
}

#[test]
fn native_push_branch_checks_exact_head_before_gating_dag_upload() {
    use ait_core::local_commit::CommitAuthoringOptions;

    let (base_url, log, state, handle) = spawn_fake_remote();
    let temp = init_repo(&base_url);
    let root = temp.path();
    let repo = RepoRuntime::discover_from_path(root).unwrap();
    let store = repo.local_content_maintenance_store::<1>().unwrap();
    let snapshot = |file: &str, parents: &[String]| {
        write_file(&root.join(file), file);
        store
            .create_snapshot_content_with_workflow_binding(
                "fixture-ait",
                "main",
                parents,
                Some(file),
                false,
                CommitAuthoringOptions::default(),
                None,
            )
            .unwrap()["snapshot_id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let base = [FIXTURE_BASE_SNAPSHOT_ID.to_string()];
    let left = snapshot("left.txt", &base);
    let right = snapshot("right.txt", &base);
    let merge = snapshot("merge.txt", &[left, right]);
    let head = snapshot("head.txt", std::slice::from_ref(&merge));
    let branch = "feature/rt-1";
    seed_binary_line(root, branch, &head);
    {
        let mut state = state.lock().unwrap();
        state.omit_snapshot_dag = true;
        state.remote_head_snapshot_id = Some(FIXTURE_BASE_SNAPSHOT_ID.to_string());
    }
    let args = ["push", "--branch", branch];
    let blocked = command_output_with_env(root, &args, &[]);
    assert!(!blocked.status.success());
    let error = cli_error_text(&blocked);
    assert!(error.contains("remote_sync.snapshot_dag.v2"), "{error}");
    assert!(error.contains(&public_id(&merge)), "{error}");
    let examined = {
        let logged = log.lock().unwrap();
        assert!(logged.iter().all(|row| row.method == "GET"
            || (row.method == "POST" && row.url.ends_with("/snapshots:exists"))));
        logged.len()
    };

    state.lock().unwrap().remote_head_snapshot_id = Some(head.clone());
    let pushed = json_output(root, &args);
    assert_eq!(pushed["sync_scope"], "line_only");
    assert_eq!(pushed["head_commit_id"], public_id(&head));
    assert_eq!(pushed["uploaded_commits"], 0);
    handle.join().unwrap();
    let logged = log.lock().unwrap();
    let tail = &logged[examined..];
    let writes = tail
        .iter()
        .filter(|row| row.method != "GET")
        .collect::<Vec<_>>();
    let [exists, update] = writes.as_slice() else {
        panic!("expected an exact head check followed by the Line update");
    };
    assert_eq!(exists.method, "POST");
    assert!(exists.url.ends_with("/snapshots:exists"));
    assert_eq!(parse_json(&exists.body)["snapshot_ids"], json!([head]));
    assert_eq!(update.method, "PUT");
    assert!(update.url.ends_with("/lines/feature%2Frt-1"));
    assert_eq!(parse_json(&update.body)["head_snapshot_id"], head);
}

#[test]
fn native_push_refuses_to_advance_initialized_branch_with_present_content() {
    let (base_url, log, state, handle) = spawn_fake_remote();
    let temp = init_repo(&base_url);
    let root = temp.path();

    write_file(
        &root.join("src/lib.rs"),
        "pub fn example() -> &'static str { \"present remote head\" }\n",
    );
    let feature_snapshot_id = seed_snapshot(root, "feature present remote head");
    {
        let mut guard = state.lock().unwrap();
        guard.remote_head_snapshot_id = Some(feature_snapshot_id.clone());
        guard.selected_patchset_revision_snapshot_id = Some(FIXTURE_BASE_SNAPSHOT_ID.to_string());
    }

    let created = json_output(
        root,
        &[
            "branch",
            "create",
            "feature/rt-1",
            "--from-commit",
            &feature_snapshot_id,
        ],
    );
    assert_eq!(created["branch_name"].as_str(), Some("feature/rt-1"));
    assert_eq!(
        created["head_commit_id"].as_str(),
        Some(public_id(&(feature_snapshot_id)).as_str())
    );

    let blocked = command_output_with_env(root, &["push", "--branch", "feature/rt-1"], &[]);
    assert!(!blocked.status.success());
    assert!(cli_error_text(&blocked).contains("advance initialized remote"));
    handle.join().unwrap();
    assert!(log.lock().unwrap().iter().all(|row| row.method == "GET"));
    assert_eq!(
        state
            .lock()
            .unwrap()
            .selected_patchset_revision_snapshot_id
            .as_deref(),
        Some(FIXTURE_BASE_SNAPSHOT_ID)
    );
}

#[test]
fn native_review_team_approve_recovers_change_lookup_via_repo_listing() {
    let (base_url, log, state, handle) = spawn_fake_remote();
    {
        let mut state = state.lock().unwrap();
        state.fail_current_change_read = true;
        state.selected_patchset_id = Some("RT-1/C-01/P-01".into());
        state.change_rows_override = Some(vec![
            json!({"task_id":"RT-1","change_id":"C-01","change_ref":"RT-1/C-01","status":"active","base_line":"main"}),
        ]);
    }
    let temp = init_repo(&base_url);
    let root = temp.path();

    let approve = json_output(
        root,
        &[
            "review",
            "team",
            "approve",
            "RT-1/C-01",
            "--patchset",
            "RT-1/C-01/P-01",
        ],
    );

    assert_eq!(approve["action"].as_str(), Some("approve"));
    assert_eq!(approve["change_id"].as_str(), Some("C-01"));
    handle.join().unwrap();
    let requests = log.lock().unwrap();
    assert!(requests.iter().any(|row| row.method == "GET"
        && row.url == "/v1/native/repository-authorities/7/changes/RT-1%2FC-01"));
    assert!(
        requests
            .iter()
            .any(|row| row.method == "GET"
                && row.url == "/v1/native/repository-authorities/7/changes")
    );
}

#[test]
fn native_review_namespace_supports_distinct_code_task_team_and_template_lanes() {
    let (base_url, log, state, handle) = spawn_fake_remote();
    let temp = init_repo(&base_url);
    let root = temp.path();
    state.lock().unwrap().selected_patchset_id = Some("RT-1/P-01".into());

    let request = json_output(
        root,
        &[
            "review",
            "team",
            "request",
            "RT-1",
            "--group",
            "core",
            "--patchset",
            "RT-1/P-01",
        ],
    );
    assert_eq!(request["status"].as_str(), Some("requested"));
    assert_eq!(request["requested_groups"][0].as_str(), Some("core"));

    let comment = json_output(
        root,
        &[
            "review",
            "task",
            "comment",
            "RT-1",
            "--patchset",
            "RT-1/P-01",
            "--message",
            "looks fine",
        ],
    );
    assert_eq!(comment["package_review"], false);
    assert_eq!(comment["payload"]["action"].as_str(), Some("task_comment"));

    for (lane, decision, action) in [
        ("team", "request-changes", "request_changes"),
        ("team", "comment", "comment"),
        ("team", "defer", "defer"),
        ("task", "request-changes", "task_request_changes"),
        ("task", "defer", "task_defer"),
    ] {
        let result = json_output(
            root,
            &[
                "review",
                lane,
                decision,
                "RT-1",
                "--patchset",
                "RT-1/P-01",
                "--message",
                "Isolated public output decision fixture",
            ],
        );
        let recorded_action = if lane == "task" {
            &result["payload"]["action"]
        } else {
            &result["action"]
        };
        assert_eq!(recorded_action.as_str(), Some(action));
    }

    let code_review = json_output(
        root,
        &[
            "review",
            "code",
            "submit",
            "RT-1",
            "--reviewer", "Einstein",
            "--patchset",
            "RT-1/P-01",
            "--message",
            "Reviewed files: src/lib.rs; Findings: none after inspection; Risks: low; Tests: cargo test; Recommendation: pass",

        ],
    );
    assert_eq!(code_review["action"].as_str(), Some("code_review_summary"));
    assert_eq!(code_review["reviewer"].as_str(), Some("Einstein"));
    assert_eq!(code_review["reviewer_kind"].as_str(), Some("bot"));
    assert_eq!(
        code_review["task_review"]["mode"].as_str(),
        Some("automatic")
    );
    assert_eq!(
        code_review["task_review"]["reviewer"].as_str(),
        Some("Einstein")
    );
    assert_eq!(
        code_review["task_review"]["policy_refresh"]["decision"].as_str(),
        Some("pending")
    );

    let show = json_output(root, &["review", "show", "RT-1"]);
    assert_eq!(show["current_patchset_id"].as_str(), Some("RT-1/P-01"));
    assert_eq!(show["approvals"].as_i64(), Some(1));
    assert_eq!(
        show["review_requests"],
        json!([{"patchset_id": "RT-1/P-01", "reviewer_group": "core"}])
    );
    assert!(show.get("reviews").is_none());

    let show_with_retired_environment = json_output_with_env(
        root,
        &["review", "show", "RT-1"],
        &[(concat!("AIT_JSON_", "MODE"), "debug")],
    );
    assert_eq!(show_with_retired_environment, show);
    assert!(show_with_retired_environment.get("reviews").is_none());

    let template = json_output(root, &["review", "code", "template", "--style", "numbered"]);
    assert_eq!(template["style"].as_str(), Some("numbered"));
    assert!(template["template"]
        .as_str()
        .unwrap()
        .starts_with("1. Reviewed files"));

    handle.join().unwrap();
    let logged = log.lock().unwrap().clone();
    assert!(logged.iter().any(|row| row.method == "POST"
        && row.url == "/v1/native/repository-authorities/7/changes/RT-1:requestReview"));
    assert!(logged.iter().any(|row| row.method == "POST"
        && row.url == "/v1/native/repository-authorities/7/changes/RT-1/reviews"));
    let recorded_reviews = logged
        .iter()
        .filter(|row| {
            row.method == "POST"
                && row.url == "/v1/native/repository-authorities/7/changes/RT-1/reviews"
        })
        .map(|row| parse_json(&row.body))
        .collect::<Vec<_>>();
    assert!(recorded_reviews.iter().any(|review| {
        review["action"] == json!("code_review_summary")
            && review["reviewer"] == json!("Einstein")
            && review["reviewer_kind"] == json!("bot")
    }));
    assert!(recorded_reviews.iter().any(|review| {
        review["action"] == json!("task_approve")
            && review["reviewer"] == json!("Einstein")
            && review["reviewer_kind"] == json!("bot")
            && review["comment"]
                == json!("Automatic Task approval authorized by repository `task_review=automatic` policy.")
    }));
    assert!(logged.iter().any(|row| row.method == "GET"
        && row.url == "/v1/native/repository-authorities/7/changes/RT-1/reviews"));
}

#[test]
fn native_policy_namespace_supports_show_and_waive() {
    let (base_url, log, _state, handle) = spawn_fake_remote();
    let temp = init_repo(&base_url);
    let root = temp.path();

    let show = json_output(root, &["policy", "show", "RP-1"]);
    assert_eq!(show["decision"].as_str(), Some("pass"));
    assert_eq!(
        show["checks"],
        json!([{"name": "require_tests", "status": "pass"}])
    );
    assert!(show.get("input_fingerprint").is_none());

    let show_with_retired_environment = json_output_with_env(
        root,
        &["policy", "show", "RP-1"],
        &[(concat!("AIT_JSON_", "MODE"), "debug")],
    );
    assert_eq!(show_with_retired_environment, show);
    assert!(show_with_retired_environment
        .get("input_fingerprint")
        .is_none());

    let waive = json_output(
        root,
        &[
            "policy",
            "waive",
            "RP-1",
            "--rule",
            "require_tests",
            "--reason",
            "compatibility",
        ],
    );
    assert_eq!(waive["waiver_id"].as_str(), Some("WV-1"));
    assert_eq!(waive["rule_name"].as_str(), Some("require_tests"));

    handle.join().unwrap();
    let logged = log.lock().unwrap().clone();
    assert!(logged.iter().any(|row| row.method == "GET"
        && row.url == "/v1/native/repository-authorities/7/patchsets/RP-1/policy"));
    assert!(logged.iter().any(|row| row.method == "POST"
        && row.url == "/v1/native/repository-authorities/7/patchsets/RP-1/waivers"));
}

#[test]
fn native_land_namespace_is_removed_from_cli_surface() {
    let temp = init_repo("https://example.test");
    let root = temp.path();

    let output = cargo_bin()
        .current_dir(root)
        .args(["land", "show", "LAND-1"])
        .output()
        .unwrap();

    assert!(!output.status.success());
    let stderr = cli_error_text(&output);
    assert!(stderr.contains("unrecognized subcommand 'land'"));
}
