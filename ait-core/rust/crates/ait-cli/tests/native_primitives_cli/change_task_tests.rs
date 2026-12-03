#[test]
fn native_patchset_namespace_supports_list_show_and_select() {
    let (base_url, log, state, handle) = spawn_fake_remote();
    let (_temp, worktree) = init_worktree_repo(&base_url);
    state.lock().unwrap().selected_patchset_id = Some("RT-1/P-01".into());

    let listed = json_output(&worktree, &["patchset", "list", "RT-1"]);
    let listed_rows = listed["items"].as_array().unwrap();
    assert_eq!(listed_rows[0]["patchset_id"].as_str(), Some("RT-1/P-01"));
    assert_eq!(listed_rows[0]["patchset_number"].as_i64(), Some(1));

    let shown = json_output(&worktree, &["patchset", "show", "RT-1/P-01"]);
    assert_eq!(shown["patchset_id"].as_str(), Some("RT-1/P-01"));
    assert!(shown["change_id"].is_null());
    assert_eq!(shown["summary"].as_str(), Some("Native Rust patchset"));

    let selected = json_output(&worktree, &["patchset", "select", "RT-1/P-01"]);
    assert!(selected["change_id"].is_null());
    assert_eq!(selected["current_patchset_id"].as_str(), Some("RT-1/P-01"));

    assert_eq!(selected["selection_changed"], false);
    assert_eq!(
        state.lock().unwrap().selected_patchset_id.as_deref(),
        Some("RT-1/P-01")
    );

    for args in [
        &["patchset", "list", "RT-1"][..],
        &["patchset", "show", "RT-1/P-01"][..],
        &["patchset", "select", "RT-1/P-01"][..],
    ] {
        let output = command_output_with_env(&worktree, args, &[]);
        assert!(
            output.status.success(),
            "{} failed:\n{}",
            args.join(" "),
            cli_result_contract::messages(&output)
        );
        let data = cli_result_contract::output_data(&output);
        let row = if args[1] == "list" {
            &data["items"][0]
        } else {
            &data
        };
        assert!(row["change_id"].is_null());
        assert!(row["change_ref"].is_null());
    }

    handle.join().unwrap();
    let logged = log.lock().unwrap().clone();
    assert!(logged.iter().any(|row| row.method == "GET"
        && row.url == "/v1/native/repository-authorities/7/changes/RT-1/patchsets"));
    assert!(logged.iter().any(|row| row.method == "GET"
        && row.url == "/v1/native/repository-authorities/7/patchsets/RT-1%2FP-01"));
    assert!(logged.iter().any(|row| row.method == "POST"
        && row.url == "/v1/native/repository-authorities/7/changes/RT-1:selectPatchset"
        && row.body.contains("\"patchset_id\":\"RT-1/P-01\"")));
}

#[test]
fn native_change_namespace_supports_local_and_remote_scopes() {
    let (base_url, log, state, handle) = spawn_fake_remote();
    let repo = init_repo(&base_url);
    let root = repo.path();
    state.lock().unwrap().remote_head_snapshot_id = Some(FIXTURE_BASE_SNAPSHOT_ID.to_string());

    let local_started = json_output(
        root,
        &[
            "task",
            "start",
            "--local",
            "--title",
            "Native local change",
            "--intent",
            "create local change for change namespace coverage",
            
        ],
    );
    assert_eq!(local_started["task_id"].as_str(), Some("LT-0001"));
    assert!(local_started["change"].is_null());
    let worktree = PathBuf::from(local_started["worktree"]["path"].as_str().unwrap());
    let revision = create_local_revision_fixture(
        &worktree,
        "LT-0001",
        "Revise captured local namespace candidate",
    );
    assert_eq!(revision["change_id"], "C-01");
    assert_eq!(revision["publication_state"], "local_draft");
    let local_show = json_output(root, &["change", "show", "C-01", "--local", ]);
    assert_eq!(local_show["change_id"].as_str(), Some("C-01"));
    assert_eq!(local_show["task_id"].as_str(), Some("LT-0001"));
    assert!(log.lock().unwrap().is_empty());

    let remote_show = json_output(
        root,
        &["change", "show", "RC-1", "--remote", "origin", ],
    );
    assert_eq!(remote_show["change_id"].as_str(), Some("RC-1"));

    let remote_closed = json_output(
        root,
        &["change", "close", "RC-1", "--remote", "origin", ],
    );
    assert_eq!(remote_closed["change_id"].as_str(), Some("RC-1"));
    assert_eq!(remote_closed["status"].as_str(), Some("archived"));

    handle.join().unwrap();
    let logged = log.lock().unwrap().clone();
    assert!(logged
        .iter()
        .any(|row| row.method == "GET"
            && row.url == "/v1/native/repository-authorities/7/changes/RC-1"));
    assert!(logged.iter().any(|row| row.method == "POST"
        && row.url == "/v1/native/repository-authorities/7/changes/RC-1:close"
        && row.body.contains("\"status\":\"archived\"")));
}

#[test]
fn native_change_namespace_supports_revert_and_replay() {
    let (base_url, _log, state, handle) = spawn_fake_remote();
    let (_repo, worktree) = init_worktree_repo(&base_url);
    use_published_revision_fixture(&worktree, &state);
    state.lock().unwrap().remote_head_snapshot_id = Some(FIXTURE_BASE_SNAPSHOT_ID.to_string());

    let snapshot = checkpoint_bound_worktree_fixture(&worktree, "change checkpoint");
    let snapshot_id = snapshot["snapshot_id"].as_str().unwrap().to_string();
    // Remote revision selection must come from its exact Patchset, even when
    // this workspace happens to be the source Task's worktree.
    state.lock().unwrap().selected_patchset_revision_snapshot_id = Some(snapshot_id.clone());

    let reverted = json_output(
        &worktree,
        &[
            "change",
            "revert",
            "RT-1/C-01",
            "--remote",
            "origin",
            
        ],
    );
    assert_eq!(reverted["change_id"].as_str(), Some("C-01"));
    assert_eq!(
        reverted["latest_change_commit_id"].as_str(),
        Some(public_id(&(snapshot_id)).as_str())
    );
    assert_eq!(
        reverted["fork_commit_id"].as_str(),
        Some(public_id(FIXTURE_BASE_SNAPSHOT_ID).as_str())
    );
    assert_eq!(reverted["applied"].as_bool(), Some(true));

    let replayed = json_output(
        &worktree,
        &[
            "change",
            "replay",
            "RT-1/C-01",
            "--onto",
            "feature/rt-1",
            "--remote",
            "origin",
            "--force",
            
        ],
    );
    assert_eq!(replayed["change_id"].as_str(), Some("C-01"));
    assert_eq!(
        replayed["latest_change_commit_id"].as_str(),
        Some(public_id(&(snapshot_id)).as_str())
    );
    assert_eq!(replayed["onto_branch"].as_str(), Some("feature/rt-1"));
    assert_eq!(replayed["applied"].as_bool(), Some(true));

    handle.join().unwrap();
}

#[test]
fn native_task_complete_local_cli_surface_is_removed() {
    let temp = init_repo("https://example.test");
    let root = temp.path();

    let output = cargo_bin()
        .current_dir(root)
        .args(["task", "complete", "RT-LOCAL", "--local", ])
        .output()
        .unwrap();

    assert!(!output.status.success());
    let stderr = cli_error_text(&output);
    assert!(stderr.contains("unrecognized subcommand 'complete'"));
}

#[test]
fn public_cli_result_drives_the_complete_local_task_loop() {
    let temp = init_repo("https://example.test");
    let root = temp.path();
    let started = raw_cli_json_output(
        root,
        &[
            "task",
            "start",
            "--local",
            "--title",
            "Public result loop",
            "--intent",
            "exercise the v2 local workflow",
            
        ],
    );
    assert_eq!(started["contract"], "ait-cli-result/v2");
    assert_eq!(started["command"], "task.start");
    assert_eq!(started["outcome"], "ok");
    assert_eq!(started["data"]["task_id"], "LT-0001");
    let edit_root = PathBuf::from(started["data"]["worktree"]["path"].as_str().unwrap());
    assert!(edit_root.is_dir());
    write_file(
        &edit_root.join("src/public_result.rs"),
        "pub fn public_result() -> bool { true }\n",
    );
    let commit = raw_cli_json_output(
        &edit_root,
        &[
            "commit",
            "LT-0001",
            "--message",
            "public result commit",
            
        ],
    );
    assert_eq!(commit["contract"], "ait-cli-result/v2");
    assert_eq!(commit["command"], "commit.create");
    assert_eq!(commit["outcome"], "ok");
    let commit_id = commit["data"]["commit_id"].as_str().unwrap();
    assert!(commit_id.starts_with("CMT-"));
    let finished = raw_cli_json_output(
        &edit_root,
        &["task", "finish", "LT-0001", "--local", ],
    );
    assert_eq!(finished["contract"], "ait-cli-result/v2");
    assert_eq!(finished["command"], "task.finish");
    assert_eq!(finished["outcome"], "ok");
    assert_eq!(finished["data"]["task_status"], "completed");
    assert_eq!(finished["data"]["result_commit_id"], public_id(commit_id));
    assert!(!edit_root.exists());
    let status = raw_cli_json_output(root, &["status", ]);
    let full = raw_cli_json_output(root, &["status",  ]);
    assert_eq!(status["contract"], "ait-cli-result/v2");
    assert_eq!(status["command"], "status");
    assert_eq!(status["data"]["current_branch"], "main");
    assert_eq!(status["data"]["workspace_dirty"], false);
    assert_eq!(
        status["data"]["head_commit_id"],
        full["data"]["head_commit_id"]
    );
    assert_eq!(
        status["data"]
            .as_object()
            .unwrap()
            .keys()
            .collect::<Vec<_>>(),
        full["data"].as_object().unwrap().keys().collect::<Vec<_>>()
    );
}

#[test]
fn explicit_task_edit_root_is_exactly_used_and_removed_after_finish() {
    let temp = init_repo("https://example.test");
    let root = temp.path();
    let explicit_parent = TempDir::new().unwrap();
    let explicit_root = explicit_parent
        .path()
        .canonicalize()
        .unwrap()
        .join("caller selected task root");
    fs::create_dir(&explicit_root).unwrap();

    let started = json_output(
        root,
        &[
            "task",
            "start",
            "--local",
            "--title",
            "Explicit edit root",
            "--intent",
            "use the exact caller-selected path without changing the default allocator",
            "--edit-root",
            explicit_root.to_str().unwrap(),
            
        ],
    );

    assert_eq!(started["worktree"]["root_source"], "explicit");
    assert_eq!(
        started["worktree"]["path"].as_str(),
        Some(explicit_root.to_string_lossy().as_ref())
    );
    assert!(explicit_root.is_dir());
    write_file(
        &explicit_root.join("src/explicit_edit_root.rs"),
        "pub fn explicit_edit_root() -> bool { true }\n",
    );

    let finished = json_output(
        &explicit_root,
        &[
            "task",
            "finish",
            "LT-0001",
            "--message",
            "Exercise explicit edit-root cleanup",
            "--local",
            
        ],
    );

    assert_eq!(finished["task_status"], "completed");
    assert!(!explicit_root.exists());
}

#[test]
fn explicit_task_edit_root_rejects_unsafe_inputs_before_task_creation() {
    let temp = init_repo("https://example.test");
    let root = temp.path();

    for (path, expected_error) in [
        ("relative/task-root".to_string(), "absolute path"),
        (
            root.canonicalize()
                .unwrap()
                .join("nested-task-root")
                .to_string_lossy()
                .to_string(),
            "canonical repository",
        ),
    ] {
        let output = command_output_with_env(
            root,
            &[
                "task",
                "start",
                "--local",
                "--title",
                "Rejected explicit root",
                "--intent",
                "prove unsafe paths do not create Tasks",
                "--edit-root",
                &path,
                
            ],
            &[],
        );
        assert!(!output.status.success());
        let stderr = cli_error_text(&output);
        assert!(stderr.contains(expected_error), "{stderr}");
        assert!(
            json_output(root, &["task", "list", "--all", "--local", ])["items"]
                .clone()
                .as_array()
                .unwrap()
                .is_empty()
        );
    }

    let outside = TempDir::new().unwrap();
    let occupied_root = outside.path().canonicalize().unwrap().join("occupied");
    fs::create_dir(&occupied_root).unwrap();
    let sentinel = occupied_root.join("preserve.txt");
    fs::write(&sentinel, "user-owned\n").unwrap();
    let output = command_output_with_env(
        root,
        &[
            "task",
            "start",
            "--local",
            "--title",
            "Occupied explicit root",
            "--intent",
            "preserve unrelated caller content",
            "--edit-root",
            occupied_root.to_str().unwrap(),
            
        ],
        &[],
    );
    assert!(!output.status.success());
    assert!(cli_error_text(&output).contains("absent or empty"));
    assert_eq!(fs::read_to_string(sentinel).unwrap(), "user-owned\n");
    assert!(
        json_output(root, &["task", "list", "--all", "--local", ])["items"]
            .clone()
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn explicit_task_edit_root_registration_conflict_does_not_create_another_task() {
    let temp = init_repo("https://example.test");
    let root = temp.path();
    let outside = TempDir::new().unwrap();
    let explicit_root = outside
        .path()
        .canonicalize()
        .unwrap()
        .join("registered-root");
    let started = json_output(
        root,
        &[
            "task",
            "start",
            "--local",
            "--title",
            "First explicit root owner",
            "--intent",
            "claim the explicit root once",
            "--edit-root",
            explicit_root.to_str().unwrap(),
            
        ],
    );
    assert_eq!(started["worktree"]["root_source"], "explicit");

    let conflict = command_output_with_env(
        root,
        &[
            "task",
            "start",
            "--local",
            "--title",
            "Second explicit root owner",
            "--intent",
            "prove the existing registration wins",
            "--edit-root",
            explicit_root.to_str().unwrap(),
            
        ],
        &[],
    );
    assert!(!conflict.status.success());
    assert!(cli_error_text(&conflict).contains("already registered"));
    assert_eq!(
        json_output(root, &["task", "list", "--all", "--local", ])["items"]
            .clone()
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert!(explicit_root.join(".ait-worktree.json").is_file());
    write_file(
        &explicit_root.join("src/registration_owner.rs"),
        "pub fn registration_owner() -> bool { true }\n",
    );

    let finished = json_output(
        &explicit_root,
        &[
            "task",
            "finish",
            "LT-0001",
            "--message",
            "Finish the original explicit-root owner",
            "--local",
            
        ],
    );
    assert_eq!(finished["task_status"], "completed");
    assert!(!explicit_root.exists());
}

#[cfg(unix)]
#[test]
fn explicit_task_edit_root_rejects_symlink_components_without_following_them() {
    use std::os::unix::fs::symlink;

    let temp = init_repo("https://example.test");
    let root = temp.path();
    let outside = TempDir::new().unwrap();
    let outside = outside.path().canonicalize().unwrap();
    let real_parent = outside.join("real-parent");
    let linked_parent = outside.join("linked-parent");
    fs::create_dir(&real_parent).unwrap();
    symlink(&real_parent, &linked_parent).unwrap();
    let requested = linked_parent.join("task-root");

    let output = command_output_with_env(
        root,
        &[
            "task",
            "start",
            "--local",
            "--title",
            "Symlink explicit root",
            "--intent",
            "reject symbolic-link components",
            "--edit-root",
            requested.to_str().unwrap(),
            
        ],
        &[],
    );

    assert!(!output.status.success());
    assert!(cli_error_text(&output).contains("symbolic-link"));
    assert!(!real_parent.join("task-root").exists());
    assert!(
        json_output(root, &["task", "list", "--all", "--local", ])["items"]
            .clone()
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn task_finish_creates_one_final_snapshot_for_dirty_local_work_and_reuses_it_on_retry() {
    let temp = init_repo("http://127.0.0.1:1");
    let root = temp.path();
    let started = json_output(
        root,
        &[
            "task",
            "start",
            "--local",
            "--title",
            "Integrated final Snapshot",
            "--intent",
            "prove Task finish creates exactly one final Snapshot",
            
        ],
    );
    let edit_root = PathBuf::from(started["worktree"]["path"].as_str().unwrap());
    write_file(
        &edit_root.join("src/task_finish_snapshot.rs"),
        "pub fn task_finish_snapshot() -> bool { true }\n",
    );

    let before_count = json_output(&edit_root, &["snapshot", "list", ])["items"]
        .clone()
        .as_array()
        .unwrap()
        .len();
    let finished = json_output(
        &edit_root,
        &[
            "task",
            "finish",
            "LT-0001",
            "--message",
            "Create the final Snapshot in Task finish",
            "--local",
            
            
        ],
    );
    let created_snapshot_id = finished["auto_commit"]["commit_id"]
        .as_str()
        .expect("dirty Task finish must expose its created Snapshot")
        .to_string();
    assert_eq!(
        finished["auto_commit"]["message"].as_str(),
        Some("Create the final Snapshot in Task finish")
    );
    assert_eq!(
        finished["result_commit_id"].as_str(),
        Some(public_id(&(created_snapshot_id)).as_str())
    );
    assert!(!edit_root.exists());

    let after_count = json_output(root, &["snapshot", "list", ])["items"]
        .clone()
        .as_array()
        .unwrap()
        .len();
    assert_eq!(after_count, before_count + 1);

    let retried = json_output(
        root,
        &["task", "finish", "LT-0001", "--local",  ],
    );
    assert_eq!(retried["execution_status"].as_str(), Some("already_landed"));
    assert_eq!(
        retried["result_commit_id"].as_str(),
        Some(public_id(&(created_snapshot_id)).as_str())
    );
    let retry_count = json_output(root, &["snapshot", "list", ])["items"]
        .clone()
        .as_array()
        .unwrap()
        .len();
    assert_eq!(retry_count, after_count);
}

#[test]
fn task_finish_rejects_snapshot_message_before_remote_contact() {
    let temp = init_repo("http://127.0.0.1:1");
    let output = cargo_bin()
        .current_dir(temp.path())
        .args([
            "task",
            "finish",
            "RT-1",
            "--message",
            "must stay local",
            "--remote",
            "origin",
            
        ])
        .output()
        .unwrap();

    assert!(!output.status.success());
    assert!(cli_error_text(&output).contains(
        "`--message` is available only for local `ait task finish`; remote finish consumes an already-ready selected Patchset."
    ));
}

#[test]
fn task_finish_retry_after_post_snapshot_failure_does_not_duplicate_snapshot() {
    let temp = init_repo("http://127.0.0.1:1");
    let root = temp.path();
    let base_snapshot_id = local_line_head(root, "main").expect("initialized main head");
    let original = fs::read_to_string(root.join("src/lib.rs")).unwrap();
    write_file(
        &root.join("src/lib.rs"),
        "pub fn example() -> &'static str { \"divergent target\" }\n",
    );
    let divergent_target_snapshot_id = seed_snapshot(root, "Divergent target Snapshot");
    write_file(&root.join("src/lib.rs"), &original);
    seed_binary_line(root, "main", &base_snapshot_id);
    assert_eq!(
        json_output(root, &["status", ])["workspace_status"].as_str(),
        Some("clean")
    );

    let started = json_output(
        root,
        &[
            "task",
            "start",
            "--local",
            "--title",
            "Post-Snapshot retry",
            "--intent",
            "prove retry reuses the final Snapshot after a later failure",
            
        ],
    );
    let worktree = PathBuf::from(started["worktree"]["path"].as_str().unwrap());
    write_file(
        &worktree.join("src/task_finish_retry.rs"),
        "pub fn task_finish_retry() -> bool { true }\n",
    );
    let before_count = json_output(&worktree, &["snapshot", "list", ])["items"]
        .clone()
        .as_array()
        .unwrap()
        .len();

    seed_binary_line(root, "main", &divergent_target_snapshot_id);
    let first = cargo_bin()
        .current_dir(&worktree)
        .args([
            "task",
            "finish",
            "LT-0001",
            "--message",
            "Snapshot before injected Line failure",
            "--local",
            
            
        ])
        .output()
        .unwrap();
    assert!(!first.status.success());
    assert!(
        cli_error_text(&first)
            .contains("Finish candidate does not preserve the expected target history"),
        "{}",
        String::from_utf8_lossy(&first.stderr)
    );

    let after_first_count = json_output(&worktree, &["snapshot", "list", ])["items"]
        .clone()
        .as_array()
        .unwrap()
        .len();
    assert_eq!(after_first_count, before_count + 1);
    let created = json_output(&worktree, &["snapshot", "list", ])["items"]
        .clone()
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["message"].as_str() == Some("Snapshot before injected Line failure"))
        .count();
    assert_eq!(created, 1);

    let second = cargo_bin()
        .current_dir(&worktree)
        .args([
            "task",
            "finish",
            "LT-0001",
            "--message",
            "Snapshot before injected Line failure",
            "--local",
            
            
        ])
        .output()
        .unwrap();
    assert!(!second.status.success());
    assert!(cli_error_text(&second)
        .contains("Finish candidate does not preserve the expected target history"));
    let after_retry_count = json_output(&worktree, &["snapshot", "list", ])["items"]
        .clone()
        .as_array()
        .unwrap()
        .len();
    assert_eq!(after_retry_count, after_first_count);
}

#[test]
fn native_first_task_start_captures_the_existing_workspace_as_its_base() {
    let temp = TempDir::new().unwrap();
    let root = temp.path();
    write_file(
        &root.join("src/tasks.mjs"),
        "export const tasks = ['existing'];\n",
    );
    initialize_repo(&InitRequest {
        root: root.to_path_buf(),
        name: Some("fresh-example".to_string()),
        default_line: "main".to_string(),
        policy_profile: "prototype".to_string(),
        default_author_mode: "ai_with_human_review".to_string(),
        default_model: None,
        repair_existing: false,
    })
    .unwrap();
    write_file(
        &root.join(".ait/config.json"),
        r#"{
  "repo_name": "fresh-example",
  "default_line": "main",
  "workflow_default_scope": "local",
  "task_default_scope": "local",
  "sprint": "off",
  "plan_task_binding": {"mode": "off"},
  "user_name": "Fixture User"
}"#,
    );
    let before = json_output(root, &["line", "show", "main", ]);
    assert!(before["head_commit_id"].is_null());

    let payload = json_output(
        root,
        &[
            "task",
            "start",
            "--local",
            "--title",
            "First governed edit",
            "--intent",
            "preserve the existing project",
            
        ],
    );
    let worktree = PathBuf::from(payload["worktree"]["path"].as_str().unwrap());
    assert_eq!(
        fs::read_to_string(worktree.join("src/tasks.mjs")).unwrap(),
        "export const tasks = ['existing'];\n"
    );
    let main = json_output(root, &["line", "show", "main", ]);
    assert_eq!(
        payload["worktree"]["head_commit_id"],
        main["head_commit_id"]
    );
    assert!(payload["change"].is_null());
    assert_eq!(
        payload["worktree"]["fork_commit_id"],
        main["head_commit_id"]
    );
    let baseline_id = main["head_commit_id"].as_str().unwrap();
    let baseline = json_output(root, &["snapshot", "show", baseline_id, ]);
    assert_eq!(baseline["message"], "Initialize Task base");
    assert!(baseline["file_count"].as_i64().unwrap() >= 1);
}

#[test]
fn native_task_start_local_scope_creates_authoritative_rows_and_worktree() {
    let temp = init_repo("https://example.test");
    let root = temp.path();
    write_file(
        &root.join(".ait/config.json"),
        r#"{
  "repo_name": "fixture-ait",
  "default_line": "main",
  "default_remote": "origin",
  "workflow_default_scope": "local",
  "task_default_scope": "local",
  "sprint": "off",
  "plan_task_binding": {"mode": "off"},
  "user_name": "Fixture User",
  "user_email": "fixture@example.com"
}"#,
    );

    let payload = json_output(
        root,
        &[
            "task",
            "start",
            "--local",
            "--title",
            "Bootstrap local workflow",
            "--intent",
            "create the initial Task, then explicit revisions",
            
        ],
    );

    assert_eq!(payload["task_id"].as_str(), Some("LT-0001"));
    assert_eq!(payload["publication_state"].as_str(), Some("local_draft"));
    assert!(payload["change"].is_null());
    assert_eq!(
        json_output(root, &["change", "list", "--local", ])["items"].clone(),
        json!([])
    );
    assert_eq!(payload["worktree"]["exists"].as_bool(), Some(true));
    assert!(root.join(".ait/worktrees/lt-0001.json").exists());
    assert!(payload["worktree"]["cargo_target_dir"].is_null());
    assert!(payload["worktree"]["cargo_build_dir"].is_null());
    assert!(!payload["worktree"]["shell_command"]
        .as_str()
        .unwrap()
        .contains("CARGO_"));
    let worktree_path = PathBuf::from(payload["worktree"]["path"].as_str().unwrap());
    assert!(!root.join(".ait/cargo-build").exists());
    assert!(!root.join(".ait/cargo-target").exists());
    assert!(!worktree_path.join(".cargo/config.toml").exists());

    let task = json_output(root, &["task", "show", "LT-0001", "--local", ]);
    assert_eq!(task["task_id"].as_str(), Some("LT-0001"));
    assert_eq!(task["status"].as_str(), Some("active"));
    let revision =
        create_local_revision_fixture(&worktree_path, "LT-0001", "Revise first Task candidate");
    assert_eq!(revision["change_ref"], "LT-0001/C-01");
    let change = json_output(root, &["change", "show", "C-01", "--local", ]);
    assert_eq!(change["change_id"].as_str(), Some("C-01"));
    assert_eq!(change["status"].as_str(), Some("draft"));

    let second = json_output(
        root,
        &[
            "task",
            "start",
            "--local",
            "--title",
            "Second local workflow",
            "--intent",
            "prove Change ordinals are Task-local",
            
        ],
    );
    assert_eq!(second["task_id"].as_str(), Some("LT-0002"));
    assert!(second["change"].is_null());
    let second_worktree = PathBuf::from(second["worktree"]["path"].as_str().unwrap());
    let second_revision =
        create_local_revision_fixture(&second_worktree, "LT-0002", "Revise second Task candidate");
    assert_eq!(second_revision["change_id"], "C-01");
    assert_eq!(second_revision["change_ref"], "LT-0002/C-01");

    let ambiguous = cargo_bin()
        .current_dir(root)
        .args(["change", "show", "C-01", "--local", ])
        .output()
        .unwrap();
    assert!(!ambiguous.status.success());
    assert!(cli_error_text(&ambiguous)
        .contains("Task context is required to resolve ambiguous Change ID C-01"));

    let contextual = json_output(
        root,
        &["change", "show", "LT-0002/C-01", "--local", ],
    );
    assert_eq!(contextual["change_id"].as_str(), Some("C-01"));
    assert_eq!(contextual["change_ref"].as_str(), Some("LT-0002/C-01"));

    let audit = json_output(root, &["task", "audit", "LT-0002", ]);
    assert_eq!(audit["task"]["task_id"].as_str(), Some("LT-0002"));
    assert_eq!(audit["audit_source"]["mode"].as_str(), Some("local"));
    assert_eq!(
        audit["audit_source"]["remote_task_missing"].as_bool(),
        Some(false)
    );
    assert_eq!(audit["workflow"]["state"].as_str(), Some("task_working"));
    assert_eq!(
        audit["changes"][0]["change"]["change_ref"].as_str(),
        Some("LT-0002/C-01")
    );
    assert_eq!(
        audit["changes"][0]["target_state"].as_str(),
        Some("local_change_not_landed")
    );
}

#[test]
fn native_task_start_enforces_sprint_specific_public_forms() {
    let temp = init_repo("https://example.test");
    let root = temp.path();

    let source_while_off = cargo_bin()
        .current_dir(root)
        .args([
            "task",
            "start",
            "--from",
            "docs/sprints/card.md#card/item",
            "--intent",
            "Reject Plan source while sprint mode is off",
            "--local",
        ])
        .output()
        .unwrap();
    assert!(!source_while_off.status.success());
    assert!(cli_error_text(&source_while_off)
        .contains("`ait task start --from` is unavailable while sprint mode is off"));

    write_file(
        &root.join(".ait/config.json"),
        r#"{
  "repo_name": "fixture-ait",
  "default_line": "main",
  "workflow_default_scope": "local",
  "task_default_scope": "local",
  "change_default_scope": "local",
  "sprint": "on",
  "plan_task_binding": {"mode": "required"}
}"#,
    );
    let manual_while_on = cargo_bin()
        .current_dir(root)
        .args([
            "task",
            "start",
            "--title",
            "Unbound sprint task",
            "--intent",
            "Reject manual title while sprint mode is on",
            "--local",
        ])
        .output()
        .unwrap();
    assert!(!manual_while_on.status.success());
    let stderr = cli_error_text(&manual_while_on);
    assert!(stderr.contains("`ait task start --title` is unavailable while sprint mode is on"));
    assert!(stderr.contains("task start --from <markdown-path>#<item-ref>"));

    let tasks = json_output(root, &["task", "list", "--local", ])["items"].clone();
    assert_eq!(tasks.as_array().map(Vec::len), Some(0));
}

#[test]
fn native_task_start_from_emits_one_json_document_and_compact_text_output() {
    let temp = init_repo("https://example.test");
    let root = temp.path();
    write_file(
        &root.join(".ait/config.json"),
        r#"{
  "repo_name": "fixture-ait",
  "default_line": "main",
  "workflow_default_scope": "local",
  "task_default_scope": "local",
  "sprint": "on",
  "plan_task_binding": {"mode": "required"},
  "user_name": "Fixture User",
  "user_email": "fixture@example.com"
}"#,
    );
    write_file(
        &root.join("docs/sprints/source-start.md"),
        r#"# Source Start [plan-ref: source-start]

- [ ] Add JSON Plan-derived start. [ref: source-start/json]
- [ ] Add human Plan-derived start. [ref: source-start/human]
- [ ] Add compact Agent Plan-derived start. [ref: source-start/compact]
"#,
    );

    let payload = json_output(
        root,
        &[
            "task",
            "start",
            "--from",
            "docs/sprints/source-start.md#source-start/json",
            "--intent",
            "Prove JSON output remains one valid document",
            "--local",
        ],
    );
    assert_eq!(payload["title"], "Add JSON Plan-derived start");
    assert_eq!(payload["title_source"], "plan_item");
    assert_eq!(payload["plan_source"]["scope"], "local");
    assert_eq!(payload["plan_source"]["plan_item_ref"], "source-start/json");
    assert_eq!(payload["cd_command"], payload["worktree"]["cd_command"]);

    let output = cargo_bin()
        .current_dir(root)
        .args([
            "task",
            "start",
            "--from",
            "docs/sprints/source-start.md#source-start/human",
            "--intent",
            "Prove non-TTY output stays compact without a verbosity option",
            "--local",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stdout:\n{}\n\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        cli_result_contract::messages(&output)
    );
    let human_source = cli_result_contract::output_data(&output);
    assert_eq!(human_source["title"], "Add human Plan-derived start");
    assert!(human_source["task_id"].as_str().unwrap().starts_with("LT-"));
    assert!(human_source["next_action"]["command"]
        .as_str()
        .unwrap()
        .starts_with("cd "));

    let compact_output = cargo_bin()
        .current_dir(root)
        .args([
            "task",
            "start",
            "--from",
            "docs/sprints/source-start.md#source-start/compact",
            "--intent",
            "Prove default Agent output contains only decision facts",
            "--local",
        ])
        .output()
        .unwrap();
    assert!(compact_output.status.success());
    let compact = cli_result_contract::output_data(&compact_output);
    assert_eq!(compact["title"], "Add compact Agent Plan-derived start");
    assert!(compact["task_id"].as_str().unwrap().starts_with("LT-"));
    assert!(compact["next_action"]["command"]
        .as_str()
        .unwrap()
        .starts_with("cd "));
    assert!(!compact.get("change_ref").is_some_and(JsonValue::is_string));

    let tasks = json_output(root, &["task", "list", "--local"]);
    let compact_task_id = tasks["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|task| task["title"] == "Add compact Agent Plan-derived start")
        .and_then(|task| task["task_id"].as_str())
        .unwrap();
    let audit = cargo_bin()
        .current_dir(root)
        .args(["task", "audit", compact_task_id])
        .output()
        .unwrap();
    assert!(audit.status.success());
    let audit_json = cli_result_contract::output_data(&audit);
    assert_eq!(audit_json["task"]["task_id"], compact_task_id);
    assert_eq!(audit_json["target"]["branch_name"], "main");
    assert_eq!(audit_json["changes"], json!([]));

    let shown = cargo_bin()
        .current_dir(root)
        .args(["task", "show", compact_task_id, "--local"])
        .output()
        .unwrap();
    assert!(shown.status.success());
    let shown = cli_result_contract::output_data(&shown);
    assert_eq!(shown["task_id"], compact_task_id);
    assert_eq!(shown["plan_item_ref"], "source-start/compact");
}

#[test]
fn native_remote_task_start_from_uses_one_atomic_mutation_and_no_legacy_posts() {
    let remote_temp = init_repo("https://example.test");
    let remote_root = remote_temp.path();
    write_file(
        &remote_root.join("src/lib.rs"),
        "pub fn example() -> &'static str { \"atomic remote base\" }\n",
    );
    let remote_snapshot_id = seed_snapshot(remote_root, "atomic remote base");
    let remote_zstd = zstd_remote_import_fixture_from_repo(remote_root, &remote_snapshot_id);
    let (base_url, log, state, handle) = spawn_fake_remote();
    let temp = init_repo(&base_url);
    let root = temp.path();
    let explicit_parent = TempDir::new().unwrap();
    let explicit_root = explicit_parent
        .path()
        .canonicalize()
        .unwrap()
        .join("atomic-remote-task-root");
    let local_head_before = local_line_head(root, "main");
    {
        let mut guard = state.lock().unwrap();
        guard.remote_head_snapshot_id = Some(remote_snapshot_id.clone());
        guard.zstd_import_fixture = Some(remote_zstd);
    }
    let config_path = root.join(".ait/config.json");
    let config = fs::read_to_string(&config_path)
        .unwrap()
        .replace(r#""sprint": "off""#, r#""sprint": "on""#)
        .replace(
            r#""plan_task_binding": {"mode": "off"}"#,
            r#""plan_task_binding": {"mode": "required"}"#,
        );
    write_file(&config_path, &config);
    write_file(
        &root.join("docs/sprints/atomic-start.md"),
        r#"# Atomic Start [plan-ref: atomic-start]

- [ ] Start the remote Task atomically. [ref: atomic-start/implement]
"#,
    );

    let payload = json_output(
        root,
        &[
            "task",
            "start",
            "--remote",
            "origin",
            "--from",
            "docs/sprints/atomic-start.md#atomic-start/implement",
            "--intent",
            "Publish the Plan head and create the initial Task in one mutation",
            "--edit-root",
            explicit_root.to_str().unwrap(),
            
        ],
    );

    assert_eq!(payload["task_id"], "RT-ATOMIC");
    assert_eq!(payload["worktree"]["root_source"], "explicit");
    assert_eq!(
        payload["worktree"]["path"].as_str(),
        Some(explicit_root.to_string_lossy().as_ref())
    );
    assert!(payload["change"].is_null());
    assert_eq!(
        payload["worktree"]["fork_commit_id"].as_str(),
        Some(public_id(&(remote_snapshot_id)).as_str()),
    );
    assert_eq!(local_line_head(root, "main"), local_head_before);
    let worktree = PathBuf::from(payload["worktree"]["open_path"].as_str().unwrap());
    assert_eq!(
        fs::read_to_string(worktree.join("src/lib.rs")).unwrap(),
        "pub fn example() -> &'static str { \"atomic remote base\" }\n",
    );
    assert_eq!(
        payload["plan_source"]["transport_contract"],
        "task-start-atomic/v2"
    );
    assert!(payload.get("phase_timings_ms").is_none());

    let replay = json_output(
        root,
        &[
            "task",
            "start",
            "--remote",
            "origin",
            "--from",
            "docs/sprints/atomic-start.md#atomic-start/implement",
            "--intent",
            "Publish the Plan head and create the initial Task in one mutation",
            "--edit-root",
            explicit_root.to_str().unwrap(),
            
        ],
    );
    assert_eq!(replay["task_id"], payload["task_id"]);
    assert!(replay["change"].is_null());
    assert_eq!(
        replay["worktree"]["open_path"],
        payload["worktree"]["open_path"]
    );
    assert_eq!(replay["worktree_reused"], true);

    let different_parent = TempDir::new().unwrap();
    let different_root = different_parent
        .path()
        .canonicalize()
        .unwrap()
        .join("different-atomic-remote-root");
    let mismatched_path = command_output_with_env(
        root,
        &[
            "task",
            "start",
            "--remote",
            "origin",
            "--from",
            "docs/sprints/atomic-start.md#atomic-start/implement",
            "--intent",
            "Publish the Plan head and create the initial Task in one mutation",
            "--edit-root",
            different_root.to_str().unwrap(),
            
        ],
        &[],
    );
    assert!(!mismatched_path.status.success());
    assert!(cli_error_text(&mismatched_path).contains("already bound to explicit edit root"));
    assert!(!different_root.exists());

    handle.join().unwrap();
    let logged = log.lock().unwrap().clone();
    assert_zstd_snapshot_download_logged(&logged, &remote_snapshot_id);
    let atomic = logged
        .iter()
        .filter(|row| {
            row.method == "POST" && row.url == "/v1/native/repository-authorities/7/task-start"
        })
        .collect::<Vec<_>>();
    assert_eq!(atomic.len(), 2);
    let atomic_body: JsonValue = parse_json(&atomic[0].body);
    assert_eq!(atomic_body["contract"], "task-start-atomic/v2");
    assert_eq!(atomic_body["plan"]["action"], "create");
    assert!(atomic_body["task"].get("plan_id").is_none());
    assert!(atomic_body["change"].is_null());
    let replay_body: JsonValue = parse_json(&atomic[1].body);
    assert_eq!(replay_body["plan"]["action"], "existing");
    assert!(!logged.iter().any(|row| {
        row.method == "POST" && row.url == "/v1/native/repository-authorities/7/tasks"
    }));
    assert!(!logged.iter().any(|row| {
        row.method == "POST" && row.url == "/v1/native/repository-authorities/7/changes"
    }));
    let commit_index = logged
        .iter()
        .position(|row| {
            row.method == "POST"
                && row.url == "/v1/native/repository-authorities/7/remote-sync/zstd-bulk/commit"
        })
        .unwrap();
    let atomic_index = logged
        .iter()
        .position(|row| {
            row.method == "POST" && row.url == "/v1/native/repository-authorities/7/task-start"
        })
        .unwrap();
    assert!(commit_index < atomic_index);
}

#[test]
fn native_remote_task_start_from_seeds_local_main_before_atomic_task_change() {
    let (base_url, log, state, handle) = spawn_fake_remote();
    let temp = init_repo(&base_url);
    let root = temp.path();
    let local_head_before = local_line_head(root, "main");
    let config_path = root.join(".ait/config.json");
    let config = fs::read_to_string(&config_path)
        .unwrap()
        .replace(r#""sprint": "off""#, r#""sprint": "on""#)
        .replace(
            r#""plan_task_binding": {"mode": "off"}"#,
            r#""plan_task_binding": {"mode": "required"}"#,
        );
    write_file(&config_path, &config);
    write_file(
        &root.join("docs/sprints/atomic-empty-start.md"),
        r#"# Atomic Local Seed Start [plan-ref: atomic-empty-start]

- [ ] Start the first remote Task from the existing local main. [ref: atomic-empty-start/implement]
"#,
    );

    let payload = json_output(
        root,
        &[
            "task",
            "start",
            "--remote",
            "origin",
            "--from",
            "docs/sprints/atomic-empty-start.md#atomic-empty-start/implement",
            "--intent",
            "Seed the null remote Line from local main before atomic initial Task creation",
            
        ],
    );

    let seed_snapshot_id = payload["worktree"]["fork_commit_id"]
        .as_str()
        .expect("atomic Task worktree must fork from the local seed");
    assert_eq!(payload["task_id"], "RT-ATOMIC");
    assert!(payload["change"].is_null());
    assert_eq!(
        Some(native_id(seed_snapshot_id).as_str()),
        local_head_before.as_deref()
    );
    assert_eq!(
        payload["worktree"]["fork_commit_id"].as_str(),
        Some(public_id(seed_snapshot_id).as_str())
    );
    assert_eq!(
        payload["worktree"]["head_commit_id"].as_str(),
        Some(public_id(seed_snapshot_id).as_str())
    );
    assert_eq!(local_line_head(root, "main"), local_head_before);
    assert_eq!(
        state.lock().unwrap().remote_head_snapshot_id.as_deref(),
        Some(native_id(seed_snapshot_id).as_str())
    );
    let worktree = PathBuf::from(payload["worktree"]["open_path"].as_str().unwrap());
    assert_eq!(
        fs::read_to_string(worktree.join("src/lib.rs")).unwrap(),
        "pub fn example() -> &'static str { \"ok\" }\n"
    );

    handle.join().unwrap();
    let logged = log.lock().unwrap().clone();
    let commit_index = logged
        .iter()
        .position(|row| {
            row.method == "POST"
                && row.url == "/v1/native/repository-authorities/7/remote-sync/zstd-bulk/commit"
        })
        .expect("expected local-seed zstd commit");
    let atomic_index = logged
        .iter()
        .position(|row| {
            row.method == "POST" && row.url == "/v1/native/repository-authorities/7/task-start"
        })
        .expect("expected atomic Task start");
    assert!(commit_index < atomic_index);
    let commit = parse_json(&logged[commit_index].body);
    assert_eq!(
        commit["line_update"]["head_snapshot_id"].as_str(),
        Some(native_id(seed_snapshot_id).as_str())
    );
    assert!(commit["line_update"]["expected_head_snapshot_id"].is_null());
    assert_eq!(
        commit["snapshots"][0]["snapshot_id"].as_str(),
        Some(native_id(seed_snapshot_id).as_str())
    );
    assert!(commit["snapshots"][0]["file_count"].as_i64().unwrap() > 0);
    assert_eq!(commit["snapshots"][0]["parent_snapshot_ids"], json!([]));
    assert!(!logged.iter().any(|row| {
        row.method == "POST" && row.url == "/v1/native/repository-authorities/7/tasks"
    }));
    assert!(!logged.iter().any(|row| {
        row.method == "POST" && row.url == "/v1/native/repository-authorities/7/changes"
    }));
}

#[test]
fn native_remote_task_start_attaches_task_change_only_to_final_plan_revision() {
    let (base_url, log, state, handle) = spawn_fake_remote();
    let temp = init_repo(&base_url);
    let root = temp.path();
    state.lock().unwrap().remote_head_snapshot_id = Some(FIXTURE_BASE_SNAPSHOT_ID.to_string());
    let config_path = root.join(".ait/config.json");
    let config = fs::read_to_string(&config_path)
        .unwrap()
        .replace(r#""sprint": "off""#, r#""sprint": "on""#)
        .replace(
            r#""plan_task_binding": {"mode": "off"}"#,
            r#""plan_task_binding": {"mode": "required"}"#,
        );
    write_file(&config_path, &config);
    let card_path = root.join("docs/sprints/atomic-revise.md");
    write_file(
        &card_path,
        r#"# Atomic Revise [plan-ref: atomic-revise]

- [ ] Start from the final revised Plan head. [ref: atomic-revise/implement]
"#,
    );
    let initial_sync = json_output(
        root,
        &[
            "plan",
            "sync",
            "docs/sprints/atomic-revise.md",
            "--remote",
            "origin",
            
        ],
    );
    assert_eq!(initial_sync["status"], "ok");
    write_file(
        &card_path,
        r#"# Atomic Revise [plan-ref: atomic-revise]

- [ ] Start from the final revised Plan head. [ref: atomic-revise/implement]
  - Verify the composite mutation owns this new head.
"#,
    );

    let payload = json_output(
        root,
        &[
            "task",
            "start",
            "--remote",
            "origin",
            "--from",
            "docs/sprints/atomic-revise.md#atomic-revise/implement",
            "--intent",
            "Attach workflow lineage only after the final Plan pack is committed",
            
        ],
    );
    assert_eq!(payload["plan_source"]["plan_id"], "PR-42");
    assert_eq!(
        payload["plan_source"]["plan_revision_id"],
        "plan-revision:43"
    );

    handle.join().unwrap();
    let logged = log.lock().unwrap().clone();
    let atomic = logged
        .iter()
        .find(|row| {
            row.method == "POST" && row.url == "/v1/native/repository-authorities/7/task-start"
        })
        .unwrap();
    let body: JsonValue = parse_json(&atomic.body);
    assert_eq!(body["plan"]["action"], "revise");
    assert_eq!(body["plan"]["plan_id"], "PR-42");
    assert_eq!(
        body["plan"]["expected_head_revision_id"],
        "plan-revision:42"
    );
    assert!(!logged.iter().any(|row| {
        row.method == "POST" && row.url == "/v1/native/repository-authorities/7/tasks"
    }));
    assert!(!logged.iter().any(|row| {
        row.method == "POST" && row.url == "/v1/native/repository-authorities/7/changes"
    }));
}

#[test]
fn native_remote_task_start_atomic_failure_never_falls_back_to_legacy_posts() {
    let (base_url, log, state, handle) = spawn_fake_remote();
    let temp = init_repo(&base_url);
    let root = temp.path();
    {
        let mut guard = state.lock().unwrap();
        guard.remote_head_snapshot_id = Some(FIXTURE_BASE_SNAPSHOT_ID.to_string());
        guard.fail_atomic_task_start = true;
    }
    let config_path = root.join(".ait/config.json");
    let config = fs::read_to_string(&config_path)
        .unwrap()
        .replace(r#""sprint": "off""#, r#""sprint": "on""#)
        .replace(
            r#""plan_task_binding": {"mode": "off"}"#,
            r#""plan_task_binding": {"mode": "required"}"#,
        );
    write_file(&config_path, &config);
    write_file(
        &root.join("docs/sprints/atomic-failure.md"),
        r#"# Atomic Failure [plan-ref: atomic-failure]

- [ ] Fail without partial workflow lineage. [ref: atomic-failure/implement]
"#,
    );

    let output = cargo_bin()
        .current_dir(root)
        .args([
            "task",
            "start",
            "--remote",
            "origin",
            "--from",
            "docs/sprints/atomic-failure.md#atomic-failure/implement",
            "--intent",
            "Prove transport failure does not use legacy mutation endpoints",
            
        ])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = cli_error_text(&output);
    assert!(stderr.contains("injected atomic task-start transaction failure"));
    assert!(stderr.contains("exact-replay safe"));

    handle.join().unwrap();
    let logged = log.lock().unwrap().clone();
    assert_eq!(
        logged
            .iter()
            .filter(|row| {
                row.method == "POST" && row.url == "/v1/native/repository-authorities/7/task-start"
            })
            .count(),
        1
    );
    assert!(!logged.iter().any(|row| {
        row.method == "POST" && row.url == "/v1/native/repository-authorities/7/tasks"
    }));
    assert!(!logged.iter().any(|row| {
        row.method == "POST" && row.url == "/v1/native/repository-authorities/7/changes"
    }));
    assert!(fs::read_dir(root.join(".ait/worktrees"))
        .map(|mut entries| entries.next().is_none())
        .unwrap_or(true));
}

#[test]
fn native_task_start_uses_remote_task_payload_contract() {
    let (base_url, log, state, handle) = spawn_fake_remote();
    let temp = init_repo(&base_url);
    let root = temp.path();
    state.lock().unwrap().remote_head_snapshot_id = Some(FIXTURE_BASE_SNAPSHOT_ID.to_string());

    let payload = json_output(
        root,
        &[
            "task",
            "start",
            "--remote",
            "origin",
            "--title",
            "Bootstrap remote workflow",
            "--intent",
            "create remote task without task tracking payload",
            
        ],
    );

    assert_eq!(payload["task_id"].as_str(), Some("RT-REMOTE"));
    assert!(payload.get("tracking").is_none());
    let mut payload_keys = payload
        .as_object()
        .expect("task start payload")
        .keys()
        .cloned()
        .collect::<Vec<_>>();
    payload_keys.sort();
    assert_eq!(
        payload_keys,
        vec![
            "automatic_reconciliation",
            "intent",
            "next_action",
            "plan_backed_markdown",
            "published_task_id",
            "repo_name",
            "task_id",
            "title",
            "worktree",
        ]
    );
    let reconciliation = &payload["automatic_reconciliation"];
    assert_eq!(reconciliation["status"], json!("completed"));
    assert_eq!(reconciliation["automatic"], json!(true));
    assert!(reconciliation.get("automatic_trigger").is_none());
    let missing_registration = reconciliation["findings"]
        .as_array()
        .expect("retained reconciliation findings")
        .iter()
        .find(|finding| finding["code"] == "worktree.registration_missing")
        .expect("the existing remote Task still needs manual worktree recovery");
    assert_eq!(missing_registration["identities"]["task_id"], json!("RT-1"));
    assert_eq!(missing_registration["disposition"], json!("manual_resolution"));
    assert_eq!(
        missing_registration["recommended_action"]["automatic"],
        json!(false)
    );
    assert_eq!(reconciliation["actions"], json!([]));
    assert_eq!(
        payload["automatic_reconciliation"]["safe_only"],
        json!(true)
    );

    handle.join().unwrap();
    let logged = log.lock().unwrap().clone();
    let task_create = logged
        .iter()
        .find(|row| row.method == "POST" && row.url == "/v1/native/repository-authorities/7/tasks")
        .unwrap();
    let body: JsonValue = parse_json(&task_create.body);
    assert!(body.get("tracking").is_none());
}

#[test]
fn native_task_start_local_scope_bootstraps_main_seed() {
    let temp = init_repo("https://example.test");
    let root = temp.path();
    let ephemeral_root = root.join("ephemeral-root");
    let _ephemeral_cleanup = WritableTreeOnDrop::new(ephemeral_root.clone());
    write_file(
        &root.join(".ait/config.json"),
        &format!(
            r#"{{
  "repo_name": "fixture-ait",
  "default_line": "main",
  "default_remote": "origin",
  "workflow_default_scope": "local",
  "task_default_scope": "local",
  "change_default_scope": "local",
  "sprint": "off",
  "plan_task_binding": {{"mode": "off"}},
  "task_worktree": {{
    "ephemeral_root": "{}"
  }}
}}"#,
            ephemeral_root.display()
        ),
    );

    let payload = json_output(
        root,
        &[
            "task",
            "start",
            "--local",
            "--title",
            "Bootstrap main seed",
            "--intent",
            "exercise fresh main-seed bootstrap",
            
        ],
    );

    assert_eq!(payload["task_id"].as_str(), Some("LT-0001"));
    assert_eq!(
        payload["worktree"]["main_seed"]["status"].as_str(),
        Some("refreshed")
    );
    assert_eq!(
        payload["worktree"]["main_seed"]["seed_commit_id"].as_str(),
        Some(public_id(FIXTURE_BASE_SNAPSHOT_ID).as_str())
    );
    assert!(ephemeral_root.exists());
}

#[test]
fn native_task_start_ignores_disjoint_server_seed_root() {
    let temp = init_repo("https://example.test");
    let root = temp.path();
    let client_runtime_root = root.join("client-runtime");
    let server_runtime_root = root.join("separate-server-runtime");
    let server_seed = server_runtime_root
        .join("main-seeds")
        .join("fixture-ait")
        .join("main-seed");
    write_file(
        &root.join(".ait/config.json"),
        &format!(
            r#"{{
  "repo_name": "fixture-ait",
  "default_line": "main",
  "default_remote": "origin",
  "workflow_default_scope": "local",
  "task_default_scope": "local",
  "change_default_scope": "local",
  "sprint": "off",
  "plan_task_binding": {{"mode": "off"}},
  "task_worktree": {{
    "ephemeral_root": "{}"
  }}
}}"#,
            client_runtime_root.display()
        ),
    );
    write_file(
        &root.join(".cargo/config.toml"),
        "# AIT source policy: canonical Cargo settings; task worktrees receive a managed projection.\n[build]\ntarget-dir = \".ait/cargo-target\"\nbuild-dir = \".ait/cargo-build/canonical\"\n\n[alias]\nmanaged-test = [\"test\", \"--profile\", \"ait-ci\"]\n",
    );
    let server_seed_snapshot_id = seed_snapshot(root, "server seed source Cargo policy");
    fs::create_dir_all(server_seed.join("src")).unwrap();
    fs::copy(root.join("src/lib.rs"), server_seed.join("src/lib.rs")).unwrap();
    write_file(
        &server_seed.join("server-only-marker.txt"),
        "must never cross the host boundary\n",
    );
    let server_runtime_root_text = server_runtime_root.to_string_lossy().to_string();

    let payload = json_output_with_env(
        root,
        &[
            "task",
            "start",
            "--local",
            "--title",
            "Ignore server land seed",
            "--intent",
            "prove the CLI refreshes only its own local seed",
            
        ],
        &[("AIT_NATIVE_SERVER_CI_RAM_ROOT", &server_runtime_root_text)],
    );

    assert_eq!(
        payload["worktree"]["main_seed"]["status"].as_str(),
        Some("refreshed")
    );
    let client_seed = PathBuf::from(payload["worktree"]["main_seed"]["path"].as_str().unwrap());
    let _seed_cleanup = WritableTreeOnDrop::new(client_seed.clone());
    let canonical_client_seed = client_seed.canonicalize().unwrap();
    let canonical_client_runtime_root = client_runtime_root.canonicalize().unwrap();
    assert_eq!(
        payload["worktree"]["main_seed"]["path"].as_str(),
        Some(canonical_client_seed.to_string_lossy().as_ref())
    );
    assert!(canonical_client_seed.starts_with(&canonical_client_runtime_root));
    assert!(canonical_client_seed.ends_with("fixture-ait/.ait-internal/main-seed"));
    assert_ne!(
        payload["worktree"]["main_seed"]["path"].as_str(),
        Some(server_seed.to_string_lossy().as_ref())
    );
    assert_eq!(
        payload["worktree"]["main_seed"]["seed_commit_id"].as_str(),
        Some(public_id(&(server_seed_snapshot_id)).as_str())
    );
    assert!(payload.get("phase_timings_ms").is_none());
    let worktree = PathBuf::from(payload["worktree"]["open_path"].as_str().unwrap());
    let projected_cargo_config = fs::read_to_string(worktree.join(".cargo/config.toml")).unwrap();
    assert!(projected_cargo_config
        .starts_with("# Managed by ait: workspace-isolated final artifacts and intermediates."));
    assert!(projected_cargo_config
        .contains("[alias]\nmanaged-test = [\"test\", \"--profile\", \"ait-ci\"]\n"));
    assert!(payload["worktree"]["cargo_target_dir"].is_string());
    assert!(payload["worktree"]["cargo_build_dir"].is_string());
    let cargo_target_dir = payload["worktree"]["cargo_target_dir"]
        .as_str()
        .expect("Task Cargo target dir");
    let cargo_build_dir = payload["worktree"]["cargo_build_dir"]
        .as_str()
        .expect("Task Cargo build dir");
    assert!(cargo_target_dir.contains("/cargo-target/task-workspaces/"));
    assert!(cargo_build_dir.contains("/cargo-build/task-workspaces/"));
    assert_ne!(cargo_target_dir, cargo_build_dir);
    assert!(projected_cargo_config.contains(&format!("target-dir = \"{cargo_target_dir}\"")));
    assert!(projected_cargo_config.contains(&format!("build-dir = \"{cargo_build_dir}\"")));
    assert!(payload["worktree"]["shell_command"]
        .as_str()
        .unwrap()
        .contains("CARGO_TARGET_DIR"));
    let status = json_output(&worktree, &["status", ]);
    assert_eq!(status["workspace_status"].as_str(), Some("clean"));
    assert!(
        client_seed.is_dir(),
        "task start must materialize the CLI-owned seed"
    );
    assert!(
        !client_seed.join("server-only-marker.txt").exists(),
        "the CLI must never copy content from the server-owned seed path"
    );
}

#[test]
fn native_task_start_uses_remote_base_when_local_line_is_ahead() {
    let (base_url, log, state, handle) = spawn_fake_remote();
    let temp = init_repo(&base_url);
    let root = temp.path();
    state.lock().unwrap().remote_head_snapshot_id = Some(FIXTURE_BASE_SNAPSHOT_ID.to_string());
    write_file(
        &root.join("src/lib.rs"),
        "pub fn example() -> &'static str { \"local ahead\" }\n",
    );
    let local_snapshot_id = seed_snapshot(root, "local ahead");

    let payload = json_output(
        root,
        &[
            "task",
            "start",
            "--remote",
            "origin",
            "--title",
            "Use authoritative remote base",
            "--intent",
            "start shared work without pushing the local-only head",
            
        ],
    );

    assert_eq!(payload["task_id"].as_str(), Some("RT-REMOTE"));
    assert_eq!(
        payload["worktree"]["fork_commit_id"].as_str(),
        Some(public_id(FIXTURE_BASE_SNAPSHOT_ID).as_str())
    );
    assert_eq!(
        local_line_head(root, "main").as_deref(),
        Some(local_snapshot_id.as_str()),
        "Remote Task start must not move the local Line"
    );
    let worktree = PathBuf::from(payload["worktree"]["open_path"].as_str().unwrap());
    assert_eq!(
        fs::read_to_string(worktree.join("src/lib.rs")).unwrap(),
        "pub fn example() -> &'static str { \"ok\" }\n",
        "the worktree must materialize the Remote head, not the local-only head"
    );

    handle.join().unwrap();
    let logged = log.lock().unwrap().clone();
    assert!(logged
        .iter()
        .any(|row| row.method == "GET"
            && row.url == "/v1/native/repository-authorities/7/lines/main"));
    assert!(logged
        .iter()
        .any(|row| row.method == "POST" && row.url == "/v1/native/repository-authorities/7/tasks"));
    assert!(payload["change"].is_null());
    assert!(!logged.iter().any(
        |row| row.method == "POST" && row.url == "/v1/native/repository-authorities/7/changes"
    ));
}

#[test]
fn native_task_start_uses_remote_base_when_remote_line_is_ahead() {
    let remote_temp = init_repo("https://example.test");
    let remote_root = remote_temp.path();
    write_file(
        &remote_root.join("src/lib.rs"),
        "pub fn example() -> &'static str { \"remote ahead\" }\n",
    );
    let remote_snapshot_id = seed_snapshot(remote_root, "remote ahead");
    let remote_zstd = zstd_remote_import_fixture_from_repo(remote_root, &remote_snapshot_id);
    let (base_url, log, state, handle) = spawn_fake_remote();
    {
        let mut guard = state.lock().unwrap();
        guard.remote_head_snapshot_id = Some(remote_snapshot_id.clone());
        guard.zstd_import_fixture = Some(remote_zstd);
    }
    let temp = init_repo(&base_url);
    let root = temp.path();
    let local_head_before = local_line_head(root, "main");

    let payload = json_output(
        root,
        &[
            "task",
            "start",
            "--remote",
            "origin",
            "--title",
            "Use imported remote base",
            "--intent",
            "start shared work from the imported Remote head",
            
        ],
    );

    assert_eq!(payload["task_id"].as_str(), Some("RT-REMOTE"));
    assert_eq!(
        payload["worktree"]["fork_commit_id"].as_str(),
        Some(public_id(&(remote_snapshot_id)).as_str())
    );
    assert_eq!(
        local_line_head(root, "main").as_deref(),
        local_head_before.as_deref(),
        "Remote Task start must not fast-forward the local Line"
    );
    let worktree = PathBuf::from(payload["worktree"]["open_path"].as_str().unwrap());
    assert_eq!(
        fs::read_to_string(worktree.join("src/lib.rs")).unwrap(),
        "pub fn example() -> &'static str { \"remote ahead\" }\n",
        "the worktree must materialize the imported Remote head"
    );

    handle.join().unwrap();
    let logged = log.lock().unwrap().clone();
    assert_zstd_snapshot_download_logged(&logged, &remote_snapshot_id);
    assert!(logged
        .iter()
        .any(|row| row.method == "GET"
            && row.url == "/v1/native/repository-authorities/7/lines/main"));
    assert!(logged
        .iter()
        .any(|row| row.method == "POST" && row.url == "/v1/native/repository-authorities/7/tasks"));
    assert!(payload["change"].is_null());
    assert!(!logged.iter().any(
        |row| row.method == "POST" && row.url == "/v1/native/repository-authorities/7/changes"
    ));
}

#[test]
fn native_task_start_seeds_a_null_remote_base_from_local_main() {
    let (base_url, log, _state, handle) = spawn_fake_remote();
    let temp = init_repo(&base_url);
    let root = temp.path();
    let local_head_before = local_line_head(root, "main");

    let payload = json_output(
        root,
        &[
            "task",
            "start",
            "--remote",
            "origin",
            "--title",
            "Use existing local main",
            "--intent",
            "prevent a fresh Remote Line from creating independent ancestry",
            
        ],
    );

    let seed_snapshot_id = payload["worktree"]["fork_commit_id"]
        .as_str()
        .expect("remote Task worktree must fork from the local seed");
    assert_eq!(
        Some(native_id(seed_snapshot_id).as_str()),
        local_head_before.as_deref()
    );
    assert_eq!(
        payload["worktree"]["fork_commit_id"].as_str(),
        Some(public_id(seed_snapshot_id).as_str())
    );
    assert_eq!(
        payload["worktree"]["head_commit_id"].as_str(),
        Some(public_id(seed_snapshot_id).as_str())
    );
    assert_eq!(
        local_line_head(root, "main"),
        local_head_before,
        "local-main seeding must preserve the local Line",
    );
    let worktree = PathBuf::from(payload["worktree"]["open_path"].as_str().unwrap());
    assert_eq!(
        fs::read_to_string(worktree.join("src/lib.rs")).unwrap(),
        "pub fn example() -> &'static str { \"ok\" }\n",
        "the Remote Task must materialize the existing local main",
    );

    handle.join().unwrap();
    let logged = log.lock().unwrap().clone();
    let zstd_commit_index = logged
        .iter()
        .position(|row| {
            row.method == "POST"
                && row.url == "/v1/native/repository-authorities/7/remote-sync/zstd-bulk/commit"
        })
        .expect("expected atomic local-seed zstd commit");
    let task_create_index = logged
        .iter()
        .position(|row| {
            row.method == "POST" && row.url == "/v1/native/repository-authorities/7/tasks"
        })
        .expect("expected Task create");
    assert!(zstd_commit_index < task_create_index);
    let zstd_commit = parse_json(&logged[zstd_commit_index].body);
    assert_eq!(
        zstd_commit["line_update"]["line_name"].as_str(),
        Some("main")
    );
    assert_eq!(
        zstd_commit["line_update"]["head_snapshot_id"].as_str(),
        Some(native_id(seed_snapshot_id).as_str())
    );
    assert!(zstd_commit["line_update"]["expected_head_snapshot_id"].is_null());
    let committed_seed = zstd_commit["snapshots"]
        .as_array()
        .and_then(|rows| rows.first())
        .expect("local seed Snapshot commit row");
    assert_eq!(
        committed_seed["snapshot_id"].as_str(),
        Some(native_id(seed_snapshot_id).as_str())
    );
    assert!(committed_seed["file_count"].as_i64().unwrap() > 0);
    assert!(committed_seed["total_bytes"].as_i64().unwrap() > 0);
    assert_eq!(committed_seed["parent_snapshot_ids"], json!([]));
    assert!(payload["change"].is_null());
    assert!(!logged.iter().any(
        |row| row.method == "POST" && row.url == "/v1/native/repository-authorities/7/changes"
    ));
}

#[test]
fn native_task_start_from_existing_worktree_performs_zero_remote_mutations() {
    let (base_url, log, _state, handle) = spawn_fake_remote();
    let temp = init_repo(&base_url);
    let root = temp.path();
    let worktree = init_registered_worktree(
        root,
        "rt-existing",
        "feature/rt-existing",
        Some("RT-EXISTING"),
        Some("RT-EXISTING/C-01"),
        true,
        Some("after_remote_land"),
    );

    let output = cargo_bin()
        .current_dir(&worktree)
        .args([
            "task",
            "start",
            "--title",
            "Must not mutate",
            "--intent",
            "Reject before remote task create",
            
        ])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = cli_error_text(&output);
    assert!(stderr.contains("`ait task start` cannot run inside existing worktree"));
    assert!(stderr.contains(root.to_string_lossy().as_ref()));

    let _ = json_output(root, &["task", "list", ])["items"].clone();
    handle.join().unwrap();
    let logged = log.lock().unwrap().clone();
    assert!(!logged.iter().any(|row| {
        row.method == "POST" && row.url == "/v1/native/repository-authorities/7/tasks"
    }));
    assert!(!logged.iter().any(|row| {
        row.method == "POST" && row.url == "/v1/native/repository-authorities/7/changes"
    }));
}

#[test]
fn native_change_create_recovers_existing_remote_task_with_contextual_id() {
    let (base_url, log, state, handle) = spawn_fake_remote();
    let (temp, worktree) = init_worktree_repo(&base_url);
    let root = temp.path();
    {
        let mut state = state.lock().unwrap();
        state.selected_patchset_id = Some("RT-1/P-01".into());
        state.selected_patchset_revision_snapshot_id = Some(FIXTURE_BASE_SNAPSHOT_ID.into());
        state.change_rows_override = Some(Vec::new());
    }
    json_output(
        &worktree,
        &[
            "worktree",
            "restore",
            "--snapshot",
            FIXTURE_BASE_SNAPSHOT_ID,
            "--force",
            
        ],
    );
    write_file(
        &worktree.join("src/lib.rs"),
        "pub fn reviewed_correction() {}\n",
    );
    let reviewed = seed_snapshot(&worktree, "reviewed remote correction");
    state.lock().unwrap().selected_patchset_revision_snapshot_id = Some(reviewed.clone());
    write_file(
        &root.join("src/lib.rs"),
        "pub fn unrelated_local_main() {}\n",
    );
    let local_head = seed_snapshot(root, "unrelated local main advance");
    assert_ne!(local_head, FIXTURE_BASE_SNAPSHOT_ID);
    let metadata_path = root.join(".ait/worktrees/rt-1.json");
    let metadata_before = fs::read(&metadata_path).unwrap();
    state.lock().unwrap().remote_head_snapshot_id = Some(FIXTURE_BASE_SNAPSHOT_ID.to_string());

    let created = json_output(
        &worktree,
        &[
            "change",
            "create",
            "RT-1",
            "--remote",
            "origin",
            "--title",
            "Revise the exact remote candidate",
            "--base-line",
            "main",
            "--fork-snapshot",
            &reviewed,
            
        ],
    );
    assert_eq!(created["change_id"], json!("C-01"));
    assert_eq!(created["change_ref"], json!("RT-1/C-01"));
    assert_eq!(created["task_id"], json!("RT-1"));
    assert_eq!(created["base_branch"], json!("main"));
    assert_eq!(created["fork_commit_id"], json!(public_id(&(reviewed))));
    assert_eq!(local_line_head(root, "main"), Some(local_head));
    assert_eq!(local_line_head(root, "feature/rt-1"), Some(reviewed));
    assert_eq!(fs::read(metadata_path).unwrap(), metadata_before);
    assert_eq!(
        state.lock().unwrap().remote_head_snapshot_id.as_deref(),
        Some(FIXTURE_BASE_SNAPSHOT_ID)
    );
    assert!(state.lock().unwrap().committed_snapshots.is_empty());

    handle.join().unwrap();
    let logged = log.lock().unwrap().clone();
    assert!(logged.iter().any(|row| {
        row.method == "GET" && row.url == "/v1/native/repository-authorities/7/lines/main"
    }));
    assert!(logged.iter().any(|row| {
        row.method == "POST" && row.url == "/v1/native/repository-authorities/7/changes"
    }));
    assert!(!logged.iter().any(|row| {
        row.method == "POST" && row.url == "/v1/native/repository-authorities/7/tasks"
    }));
}

#[test]
fn native_change_create_rejects_remote_target_and_identity_errors_before_mutation() {
    let (base_url, log, state, handle) = spawn_fake_remote();
    let (temp, worktree) = init_worktree_repo(&base_url);
    let root = temp.path();
    json_output(
        &worktree,
        &[
            "worktree",
            "restore",
            "--snapshot",
            FIXTURE_BASE_SNAPSHOT_ID,
            "--force",
            
        ],
    );
    {
        let mut remote = state.lock().unwrap();
        remote.selected_patchset_id = Some("RT-1/P-01".into());
        remote.selected_patchset_revision_snapshot_id = Some(FIXTURE_BASE_SNAPSHOT_ID.into());
        remote.remote_head_snapshot_id = Some(FIXTURE_BASE_SNAPSHOT_ID.into());
        remote.change_rows_override = Some(Vec::new());
    }
    let config_path = root.join(".ait/config.json");
    let config = fs::read(&config_path).unwrap();
    let metadata_path = root.join(".ait/worktrees/rt-1.json");
    let metadata = fs::read(&metadata_path).unwrap();
    let local_head = local_line_head(root, "main");
    let worktree_head = local_line_head(root, "feature/rt-1");
    for case in 0..12 {
        let mut args = vec![
            "change",
            "create",
            "RT-1",
            "--remote",
            "origin",
            "--title",
            "Must not create",
            "--fork-snapshot",
            FIXTURE_BASE_SNAPSHOT_ID,
            
        ];
        {
            let mut remote = state.lock().unwrap();
            remote.remote_head_snapshot_id = Some(FIXTURE_BASE_SNAPSHOT_ID.into());
            remote.remote_line_override = None;
            remote.fail_line_read = false;
            match case {
                0 => remote.remote_head_snapshot_id = Some("SNP-REMOTE-ADVANCED".into()),
                1 => remote.remote_head_snapshot_id = None,
                2 => {
                    remote.remote_line_override =
                        Some(json!({"line_name":"main","head_snapshot_id":42}))
                }
                3 => {
                    remote.remote_line_override = Some(
                        json!({"repo_name":"foreign","line_name":"main","head_snapshot_id":FIXTURE_BASE_SNAPSHOT_ID}),
                    )
                }
                4 => {
                    remote.remote_line_override = Some(
                        json!({"repo_name":"fixture-ait","line_name":"foreign","head_snapshot_id":FIXTURE_BASE_SNAPSHOT_ID}),
                    )
                }
                5 => remote.fail_line_read = true,
                6 => args[4] = "missing-remote",
                7 => args[2] = "RT-OTHER",
                8 => args[8] = "SNP-FOREIGN-FORK",
                9 => {
                    let mut changed = parse_json_file(&config_path);
                    changed["remotes"]["origin"]["url"] = json!("http://127.0.0.1:1");
                    write_file(&config_path, &encode_json_pretty(&changed));
                }
                10 => {
                    let mut changed = parse_json_file(&config_path);
                    changed["repository_index"] = json!(8);
                    write_file(&config_path, &encode_json_pretty(&changed));
                }
                _ => {
                    remote.remote_line_override = Some(
                        json!({"line_name":"main","head_snapshot_id":format!(" {FIXTURE_BASE_SNAPSHOT_ID} ")}),
                    )
                }
            }
        }
        let output = command_output_with_env(&worktree, &args, &[]);
        assert!(
            !output.status.success(),
            "case {case}: {}",
            String::from_utf8_lossy(&output.stdout)
        );
        let expected = match case {
            0 => "still based",
            1 | 2 => "head_snapshot_id",
            3 | 4 => "Remote target Line authority",
            5 => "503",
            6 => "missing-remote",
            7 => "bound to Task",
            8 => "Explicit fork Snapshot differs",
            9 | 10 => "pinned capture authority",
            _ => "Malformed Remote target Line head",
        };
        let stderr = cli_error_text(&output);
        assert!(stderr.contains(expected), "case {case}: {stderr}");
        assert!(
            !log.lock()
                .unwrap()
                .iter()
                .any(|request| request.method == "POST" && request.url.ends_with("/changes")),
            "case {case}"
        );
        assert_eq!(fs::read(&metadata_path).unwrap(), metadata, "case {case}");
        fs::write(&config_path, &config).unwrap();
        assert_eq!(local_line_head(root, "main"), local_head, "case {case}");
        assert_eq!(
            local_line_head(root, "feature/rt-1"),
            worktree_head,
            "case {case}"
        );
    }
    handle.join().unwrap();
}

#[test]
fn native_local_change_create_keeps_local_retarget_guard_without_remote_reads() {
    let (base_url, log, _state, handle) = spawn_fake_remote();
    let (temp, worktree, _started) = init_cli_local_draft_worktree_repo(&base_url);
    let root = temp.path();
    write_file(
        &worktree.join("src/lib.rs"),
        "pub fn reviewed_local_revision() {}\n",
    );
    let reviewed = json_output(
        &worktree,
        &[
            "snapshot",
            "create",
            "LT-0001",
            "--message",
            "reviewed local revision",
            
        ],
    );
    write_file(
        &root.join("src/lib.rs"),
        "pub fn advanced_local_main() {}\n",
    );
    let local_head = seed_snapshot(root, "local target advance");
    let output = command_output_with_env(
        &worktree,
        &[
            "change",
            "create",
            "LT-0001",
            "--local",
            "--title",
            "Stale local revision",
            "--fork-snapshot",
            reviewed["commit_id"].as_str().unwrap(),
            
        ],
        &[],
    );
    assert!(!output.status.success());
    let stderr = cli_error_text(&output);
    assert!(stderr.contains("still based"), "{stderr}");
    assert_eq!(local_line_head(root, "main"), Some(local_head));
    let changes = json_output(root, &["change", "list", "--local", ])["items"].clone();
    assert!(changes.as_array().unwrap().is_empty());
    assert!(log.lock().unwrap().is_empty());
    handle.join().unwrap();
}

#[test]
fn native_task_namespace_reads_local_and_remote_scopes() {
    let (base_url, log, _state, handle) = spawn_fake_remote();
    let temp = init_repo(&base_url);
    let root = temp.path();
    let local_started = json_output(
        root,
        &[
            "task",
            "start",
            "--local",
            "--title",
            "Local namespace task",
            "--intent",
            "verify local task reads",
            
        ],
    );
    assert_eq!(local_started["task_id"].as_str(), Some("LT-0001"));
    let local_listed = json_output(root, &["task", "list", "--local", ])["items"].clone();
    assert_eq!(local_listed.as_array().unwrap().len(), 1);
    assert_eq!(local_listed[0]["task_id"].as_str(), Some("LT-0001"));
    let local_shown = json_output(root, &["task", "show", "LT-0001", "--local", ]);
    assert_eq!(local_shown["task_id"].as_str(), Some("LT-0001"));
    assert_eq!(
        local_shown["publication_state"].as_str(),
        Some("local_draft")
    );
    assert!(log.lock().unwrap().is_empty());

    let abandoned = json_output(root, &["task", "abandon", "LT-0001", "--local", ]);
    assert_eq!(abandoned["status"].as_str(), Some("abandoned"));
    let bounded_local = json_output(root, &["task", "list", "--local", ])["items"].clone();
    assert!(bounded_local.as_array().unwrap().is_empty());
    let all_local =
        json_output(root, &["task", "list", "--local", "--all", ])["items"].clone();
    assert_eq!(all_local.as_array().unwrap().len(), 1);
    assert_eq!(all_local[0]["task_id"].as_str(), Some("LT-0001"));
    assert_eq!(all_local[0]["status"].as_str(), Some("abandoned"));
    let bounded_text = cargo_bin()
        .current_dir(root)
        .args(["task", "list", "--local"])
        .output()
        .unwrap();
    assert!(bounded_text.status.success());
    assert!(!String::from_utf8_lossy(&bounded_text.stdout).contains("LT-0001"));
    let all_text = cargo_bin()
        .current_dir(root)
        .args(["task", "list", "--local", "--all"])
        .output()
        .unwrap();
    assert!(all_text.status.success());
    assert!(String::from_utf8_lossy(&all_text.stdout).contains("LT-0001"));
    assert!(log.lock().unwrap().is_empty());

    let remote_listed =
        json_output(root, &["task", "list", "--remote", "origin", ])["items"].clone();
    assert!(remote_listed
        .as_array()
        .unwrap()
        .iter()
        .all(|row| row.get("tracking").is_none()));
    let mut remote_listed_keys = remote_listed[0]
        .as_object()
        .expect("remote task row")
        .keys()
        .cloned()
        .collect::<Vec<_>>();
    remote_listed_keys.sort();
    assert_eq!(
        remote_listed_keys,
        vec!["publication_state", "status", "task_id", "title"]
    );

    let remote_shown = json_output(
        root,
        &["task", "show", "RT-1", "--remote", "origin", ],
    );
    assert_eq!(remote_shown["task_id"].as_str(), Some("RT-1"));
    assert!(remote_shown.get("tracking").is_none());
    let remote_show_keys = remote_shown
        .as_object()
        .expect("remote task")
        .keys()
        .cloned()
        .collect::<Vec<_>>();
    assert_eq!(
        remote_show_keys,
        vec![
            "current_patchset_id",
            "status",
            "successful_land",
            "task_id"
        ]
    );

    handle.join().unwrap();
    let logged = log.lock().unwrap().clone();
    assert!(logged.iter().all(|row| row.method == "GET"));
}
