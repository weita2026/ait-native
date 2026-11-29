#[test]
fn native_snapshot_json_ignores_the_retired_debug_environment() {
    let (_temp, worktree, _) = init_cli_local_draft_worktree_repo("https://example.test");
    let root = worktree.as_path();
    write_file(
        &root.join("src/lib.rs"),
        "pub fn example() -> &'static str { \"normal-json\" }\n",
    );
    let normal = json_output(
        root,
        &[
            "snapshot",
            "create",
            "--message",
            "normal Snapshot JSON",
            
        ],
    );

    write_file(
        &root.join("src/lib.rs"),
        "pub fn example() -> &'static str { \"debug-json\" }\n",
    );
    let retired = json_output_with_env(
        root,
        &[
            "snapshot",
            "create",
            "--message",
            "debug Snapshot JSON",
            
        ],
        &[(concat!("AIT_JSON_", "MODE"), "debug")],
    );

    assert_eq!(
        normal
            .as_object()
            .expect("normal Snapshot payload")
            .keys()
            .collect::<Vec<_>>(),
        retired
            .as_object()
            .expect("retired-environment Snapshot payload")
            .keys()
            .collect::<Vec<_>>()
    );
}

#[test]
fn native_git_friendly_aliases_preserve_snapshot_and_line_contracts() {
    let (_temp, worktree, _) = init_cli_local_draft_worktree_repo("https://example.test");
    let root = worktree.as_path();

    write_file(
        &root.join("src/lib.rs"),
        "pub fn example() -> &'static str { \"alias-commit\" }\n",
    );
    let alias_snapshot = json_output(root, &["commit", "-m", "Alias Snapshot", ]);
    let alias_snapshot_id = alias_snapshot["commit_id"]
        .as_str()
        .expect("commit alias Snapshot ID")
        .to_string();
    assert!(alias_snapshot_id.starts_with("CMT-"));
    assert_eq!(alias_snapshot["branch_name"], json!("feature/lt-0001"));
    assert_eq!(alias_snapshot["message"], json!("Alias Snapshot"));
    assert_eq!(
        local_line_head(root, "feature/lt-0001").as_deref(),
        Some(native_id(&alias_snapshot_id).as_str())
    );
    let alias_shown = json_output(root, &["snapshot", "show", &alias_snapshot_id, ]);
    assert_eq!(
        alias_shown["commit_id"],
        json!(public_id(&(alias_snapshot_id)))
    );
    assert_eq!(alias_shown["message"], json!("Alias Snapshot"));

    write_file(
        &root.join("src/lib.rs"),
        "pub fn example() -> &'static str { \"canonical-snapshot\" }\n",
    );
    let canonical_snapshot = json_output(
        root,
        &["snapshot", "create", "-m", "Canonical Snapshot", ],
    );
    let canonical_snapshot_id = canonical_snapshot["commit_id"]
        .as_str()
        .expect("canonical Snapshot ID")
        .to_string();
    assert_eq!(
        alias_snapshot
            .as_object()
            .expect("alias Snapshot payload")
            .keys()
            .collect::<BTreeSet<_>>(),
        canonical_snapshot
            .as_object()
            .expect("canonical Snapshot payload")
            .keys()
            .collect::<BTreeSet<_>>()
    );
    for field in ["branch_name", "task_id"] {
        assert_eq!(alias_snapshot[field], canonical_snapshot[field], "{field}");
    }
    assert_eq!(
        canonical_snapshot["parent_commit_id"],
        json!(public_id(&(alias_snapshot_id)))
    );

    let branch_created = json_output(root, &["branch", "create", "feature/alias", ]);
    let line_created = json_output(root, &["line", "create", "feature/canonical", ]);
    assert_eq!(
        branch_created
            .as_object()
            .expect("branch create payload")
            .keys()
            .collect::<BTreeSet<_>>(),
        line_created
            .as_object()
            .expect("line create payload")
            .keys()
            .collect::<BTreeSet<_>>()
    );
    for field in ["status", "head_commit_id"] {
        assert_eq!(branch_created[field], line_created[field], "{field}");
    }
    assert_eq!(
        branch_created["head_commit_id"],
        json!(public_id(&(canonical_snapshot_id)))
    );
    assert!(branch_created.get("current_branch").is_none());
    assert!(branch_created.get("switched").is_none());
    assert_eq!(
        json_output(root, &["status", ])["current_branch"],
        json!("feature/lt-0001")
    );

    assert_eq!(
        json_output(root, &["branch", "show", "feature/alias", ]),
        json_output(root, &["line", "show", "feature/alias", ])
    );
    assert_eq!(
        json_output(root, &["branch", "list", "--all", ])["items"].clone(),
        json_output(root, &["line", "list", "--all", ])["items"].clone()
    );

    let branch_text = command_output_with_env(root, &["branch", "show", "feature/alias"], &[]);
    let line_text = command_output_with_env(root, &["line", "show", "feature/alias"], &[]);
    assert!(branch_text.status.success());
    assert!(line_text.status.success());
    assert_eq!(branch_text.stdout, line_text.stdout);
    assert!(String::from_utf8_lossy(&branch_text.stdout).contains("feature/alias"));

    write_file(
        &root.join("src/lib.rs"),
        "pub fn example() -> &'static str { \"unsaved-workspace\" }\n",
    );
    let switched = json_output(root, &["branch", "switch", "feature/alias", ]);
    assert_eq!(switched["branch_name"], json!("feature/alias"));
    assert_eq!(
        json_output(root, &["status", ])["current_branch"],
        json!("feature/alias")
    );
    assert_eq!(
        fs::read_to_string(root.join("src/lib.rs")).unwrap(),
        "pub fn example() -> &'static str { \"unsaved-workspace\" }\n"
    );
}

#[cfg(feature = "perfetto-tracing")]
#[test]
fn native_snapshot_perfetto_trace_names_cover_stable_hot_phases() {
    let (_temp, worktree, _) = init_cli_local_draft_worktree_repo("https://example.test");
    let root = worktree.as_path();
    write_file(
        &root.join("src/lib.rs"),
        "pub fn example() -> &'static str { \"perfetto\" }\n",
    );
    let trace_path = root.join("snapshot.perfetto.json");
    let trace_text = trace_path.to_string_lossy().to_string();
    let _ = json_output_with_env(
        root,
        &[
            "snapshot",
            "create",
            "--message",
            "Perfetto Snapshot",
            
        ],
        &[("AIT_PERFETTO_TRACE", trace_text.as_str())],
    );
    let trace = parse_json_bytes(&fs::read(&trace_path).expect("Perfetto trace"));
    let names = trace["traceEvents"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|event| event["name"].as_str())
        .collect::<BTreeSet<_>>();
    for expected in [
        "ait.cli.snapshot_create.command",
        "ait.core.snapshot.repository_discovery",
        "ait.core.snapshot.workspace_scan",
        "ait.core.snapshot.hash_cache_read",
        "ait.core.snapshot.workspace_projection_hash",
        "ait.core.snapshot.tree_build",
        "ait.core.snapshot.blob_lookup",
        "ait.core.snapshot.blob_pack_write",
        "ait.core.snapshot.blob_delta_lookup",
        "ait.core.snapshot.blob_pack_assembly",
        "ait.core.snapshot.blob_pack_archive_write",
        "ait.core.snapshot.blob_pack_metadata_commit",
        "ait.core.snapshot.tree_pack_write",
        "ait.core.snapshot.tree_lookup",
        "ait.core.snapshot.tree_pack_assembly",
        "ait.core.snapshot.tree_pack_archive_write",
        "ait.core.snapshot.tree_pack_metadata_commit",
        "ait.core.snapshot.tree_pack_locator",
        "ait.core.snapshot.metadata_transaction",
        "ait.core.snapshot.hash_cache_write",
    ] {
        assert!(
            names.contains(expected),
            "missing Perfetto range {expected}"
        );
    }
}

#[test]
fn native_snapshot_and_remote_primitives_work_end_to_end() {
    let (base_url, log, state, handle) = spawn_fake_remote();
    let temp = init_repo(&base_url);
    let root = temp.path();
    bind_fixture_reviewers(root);
    let reviewer_env = [
        ("CODEX_THREAD_ID", "einstein-session"),
        ("CODEX_SESSION_ID", "einstein-session"),
    ];
    state.lock().unwrap().remote_head_snapshot_id = Some(FIXTURE_BASE_SNAPSHOT_ID.to_string());

    write_file(
        &root.join("src/lib.rs"),
        "pub fn example() -> &'static str { \"reviewable\" }\n",
    );
    let snapshot = seed_snapshot_payload(root, "reviewable snapshot");
    let snapshot_id = snapshot["snapshot_id"].as_str().unwrap().to_string();
    assert!(snapshot_id.starts_with("SNP-"));

    // Model the authority's immutable capture readback, not a local ownership
    // guess. Initial work belongs to the Task and creates no Change.
    let binding = ait_core::repository_pack_json::SnapshotCaptureBinding {
        repository_index: 7,
        snapshot_id: snapshot_id.clone(),
        owner: ait_core::workflow_binary_db::SnapshotWorkflowBinding {
            task_id: "RT-1".to_string(),
            change_id: String::new(),
            line_name: "main".to_string(),
        },
    }
    .to_value();
    state.lock().unwrap().durable_task = Some(DurableTaskFixture {
        capture: json!({"snapshot_id":snapshot_id,"line_name":"main","capture_binding":null}),
        ..Default::default()
    });
    let unbound = command_output_with_env(
        root,
        &[
            "patchset",
            "publish",
            "RT-1",
            "--summary",
            "Unbound history",
            
        ],
        &[],
    );
    assert!(!unbound.status.success());
    assert!(
        cli_error_text(&unbound).contains("Publication requires unique numeric capture ownership")
    );
    state.lock().unwrap().durable_task.as_mut().unwrap().capture["capture_binding"] = binding;

    let patchset = json_output(
        root,
        &[
            "patchset",
            "publish",
            "RT-1",
            "--summary",
            "Native Rust patchset",
            "--author-mode",
            "ai_only_experimental",
            
        ],
    );
    assert_eq!(
        patchset["patchset"]["patchset_id"].as_str(),
        Some("RT-1/P-02")
    );
    assert!(patchset["patchset"]["change_id"].is_null());
    let patchset_id = patchset["patchset"]["patchset_id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(
        patchset["revision_commit_id"].as_str(),
        Some(public_id(&(snapshot_id)).as_str())
    );
    assert_eq!(patchset["commit_sync"]["branch"].as_str(), Some("main"));
    assert_eq!(
        patchset["commit_sync"]["branch_updated"].as_bool(),
        Some(false)
    );
    assert_eq!(
        patchset["commit_sync"]["branch_update_skipped_reason"].as_str(),
        Some("current branch is the Change base branch")
    );
    assert_eq!(
        patchset["commit_sync"]["head_commit_id"].as_str(),
        Some(public_id(&(snapshot_id)).as_str())
    );

    let ci_status = json_output(root, &["patchset", "ci-status", &patchset_id, ]);
    assert_eq!(ci_status["tests_status"].as_str(), Some("pass"));

    let rerun = json_output(root, &["patchset", "rerun-ci", &patchset_id, ]);
    assert_eq!(rerun["queued"].as_bool(), Some(true));
    assert_eq!(rerun["trigger"].as_str(), Some("manual_rerun"));

    let approve = json_output_with_env(
        root,
        &[
            "review",
            "team",
            "approve",
            "RT-1",
            "--patchset",
            &patchset_id,
            
        ],
        &reviewer_env,
    );
    assert_eq!(approve["action"].as_str(), Some("approve"));

    let code_review = json_output_with_env(
        root,
        &[
            "review",
            "code",
            "submit",
            "RT-1",
            "--patchset",
            &patchset_id,
            "--message",
            "Reviewed files: src/lib.rs; Findings: none; Risks: low; Tests: cargo test; Recommendation: land",
            
        ],
        &reviewer_env,
    );
    assert_eq!(code_review["action"].as_str(), Some("code_review_summary"));

    assert_eq!(
        code_review["task_review"]["result"]["action"].as_str(),
        Some("task_approve")
    );

    let attestation = json_output(
        root,
        &["attest", "put", &patchset_id, "--tests", "pass", ],
    );
    assert_eq!(
        attestation["patchset_id"].as_str(),
        Some(patchset_id.as_str())
    );
    let attestation_show = json_output(root, &["attest", "show", &patchset_id, ]);
    assert_eq!(attestation_show["attestation_id"].as_str(), Some("AT-1"));

    let policy = json_output(root, &["policy", "eval", &patchset_id, ]);
    assert_eq!(policy["decision"].as_str(), Some("pass"));

    for (args, exact_patchset_expected) in [
        (&["patchset", "ci-status", patchset_id.as_str()][..], true),
        (&["attest", "show", patchset_id.as_str()][..], true),
        (&["policy", "show", patchset_id.as_str()][..], true),
        (&["review", "show", "RT-1"][..], false),
    ] {
        let output = command_output_with_env(root, args, &[]);
        assert!(
            output.status.success(),
            "{} failed:\n{}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr)
        );
        let result = cli_result_contract::output_data(&output);
        if exact_patchset_expected {
            assert_eq!(result["patchset_id"], patchset_id);
        }
        assert!(result["change_id"].is_null(), "{result}");
        assert!(!result.to_string().contains("RC-1"), "{result}");
    }

    let task_land = json_output(
        root,
        &["task", "finish", "RT-1", "--remote", "origin", ],
    );
    assert_eq!(
        task_land["apply_status"].as_str(),
        Some("done"),
        "{}",
        encode_json_pretty(&task_land)
    );
    assert_eq!(
        action_result(&task_land, "submit_land")["status"].as_str(),
        Some("succeeded")
    );
    assert_eq!(
        action_result(&task_land, "complete_task")["status"].as_str(),
        Some("completed")
    );

    handle.join().unwrap();
    let logged = log.lock().unwrap().clone();
    assert!(logged.iter().any(|row| row.method == "POST"
        && row.url == "/v1/native/repository-authorities/7/changes/RT-1/patchsets"));
    assert!(logged.iter().any(|row| {
        row.method == "GET"
            && row.url
                == "/v1/native/repository-authorities/7/read/patchsets/RT-1%2FP-02/ci-status?recent_limit=10"
    }));
    assert!(logged.iter().any(|row| {
        row.method == "POST"
            && row.url == "/v1/native/repository-authorities/7/patchsets/RT-1%2FP-02:runCi"
            && row.body == "{\"trigger\":\"manual_rerun\"}"
    }));
    assert!(logged.iter().any(|row| row.method == "PUT"
        && row.url == "/v1/native/repository-authorities/7/patchsets/RT-1%2FP-02/attestation"
        && row.body.contains("\"verification_state\":\"pass\"")));
    assert!(logged.iter().any(|row| row.method == "GET"
        && row.url == "/v1/native/repository-authorities/7/patchsets/RT-1%2FP-02/attestation"));
    assert!(logged.iter().any(|row| row.method == "POST"
        && row.url == "/v1/native/repository-authorities/7/changes/RT-1/reviews"
        && row.body.contains("\"action\":\"code_review_summary\"")));
    assert!(logged.iter().any(|row| {
        row.method == "POST"
            && row.url == "/v1/native/repository-authorities/7/task-land"
            && row.body.contains("\"contract\":\"task-land-atomic/v2\"")
    }));
    assert!(!logged.iter().any(|row| row.method == "POST"
        && row.url == "/v1/native/repository-authorities/7/tasks/RT-1:close"));
}

#[test]
fn native_snapshot_create_rejects_clean_workspace_without_advancing_head() {
    let (base_url, _log, _state, handle) = spawn_fake_remote();
    let (temp, worktree, _) = init_cli_local_draft_worktree_repo(&base_url);
    let root = worktree.as_path();

    let output = cargo_bin()
        .current_dir(root)
        .args([
            "snapshot",
            "create",
            "LT-0001",
            "--message",
            "message-only snapshot",
            
        ])
        .output()
        .unwrap();

    assert!(
        !output.status.success(),
        "stdout:\n{}\n\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let stderr = cli_error_text(&output);
    assert!(stderr.contains("workspace tree is unchanged from parent snapshot"));
    assert_eq!(
        local_line_head(root, "feature/lt-0001").as_deref(),
        Some(FIXTURE_BASE_SNAPSHOT_ID)
    );
    let snapshots = json_output(root, &["snapshot", "list", ])["items"].clone();
    assert_eq!(snapshots.as_array().unwrap().len(), 1);

    drop(temp);
    handle.join().unwrap();
}

#[test]
fn native_patchset_ci_status_human_output_surfaces_reset_notice() {
    let (base_url, _log, _state, handle) = spawn_fake_remote();
    let temp = init_repo(&base_url);
    let root = temp.path();

    let mut command = cargo_bin();
    let output = command
        .current_dir(root)
        .args(["patchset", "ci-status", "RT-1/P-03"])
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "stdout:\n{}\n\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        cli_result_contract::messages(&output)
    );
    let data = cli_result_contract::output_data(&output);
    assert_eq!(data["patchset_id"], "RT-1/P-03");
    assert!(data["change_id"].is_null());
    assert_eq!(data["recommended_action"], "rebase_patchset_to_latest_main");
    assert_eq!(
        data["status_notice"]["kind"],
        "patchset_ci_reset_after_land"
    );
    assert!(data["status_notice"]["message"]
        .as_str()
        .unwrap()
        .contains("from SNP-A to SNP-B"));

    drop(temp);
    handle.join().unwrap();
}

#[test]
fn native_task_land_closes_when_base_stale_submit_already_moved_target_to_revision() {
    let (base_url, log, state, handle) = spawn_fake_remote();
    let temp = init_repo(&base_url);
    let root = temp.path();
    write_file(
        &root.join("src/lib.rs"),
        "pub fn example() -> &'static str { \"already landed\" }\n",
    );
    let revision_snapshot_id = seed_snapshot(root, "already moved land revision");
    {
        let mut guard = state.lock().unwrap();
        guard.remote_head_snapshot_id = Some(FIXTURE_BASE_SNAPSHOT_ID.to_string());
        guard.selected_patchset_id = Some("RT-1/P-02".to_string());
        guard.selected_patchset_base_snapshot_id = Some(FIXTURE_BASE_SNAPSHOT_ID.to_string());
        guard.selected_patchset_revision_snapshot_id = Some(revision_snapshot_id.clone());
        guard.land_submit_base_stale_converged = true;
        guard.omit_landing_summary_after_base_stale_converged = true;
    }

    let task_land = json_output(
        root,
        &["task", "finish", "RT-1", "--remote", "origin", ],
    );

    assert_eq!(
        task_land["apply_status"].as_str(),
        Some("done"),
        "{}",
        encode_json_pretty(&task_land)
    );
    let land_result = action_result(&task_land, "submit_land");
    assert_eq!(land_result["status"].as_str(), Some("succeeded"));
    assert_eq!(
        land_result["result"]["landed_snapshot_id"].as_str(),
        Some(revision_snapshot_id.as_str())
    );
    assert_eq!(
        land_result["local_sync"]["landed_snapshot_id"].as_str(),
        Some(revision_snapshot_id.as_str())
    );
    assert!(task_land["change"].is_null());
    assert_eq!(
        task_land["task"]["successful_land"]["landed_snapshot_id"].as_str(),
        Some(native_id(&revision_snapshot_id).as_str())
    );
    assert_eq!(
        action_result(&task_land, "complete_task")["status"].as_str(),
        Some("completed")
    );
    {
        let guard = state.lock().unwrap();
        assert!(guard.land_submitted);
        assert!(guard.task_completed);
        assert_eq!(
            guard.remote_head_snapshot_id.as_deref(),
            Some(revision_snapshot_id.as_str())
        );
    }

    handle.join().unwrap();
    let logged = log.lock().unwrap().clone();
    assert!(logged.iter().any(|row| {
        row.method == "POST" && row.url == "/v1/native/repository-authorities/7/task-land"
    }));
    assert!(!logged.iter().any(|row| row.method == "POST"
        && row.url == "/v1/native/repository-authorities/7/tasks/RT-1:close"));
    assert!(!logged.iter().any(|row| {
        row.method == "POST"
            && row.url == "/v1/native/repository-authorities/7/changes/RC-1/patchsets"
    }));
}

#[test]
fn native_task_land_submits_when_target_line_already_points_at_revision() {
    let (base_url, log, state, handle) = spawn_fake_remote();
    let temp = init_repo(&base_url);
    let root = temp.path();
    write_file(
        &root.join("src/lib.rs"),
        "pub fn example() -> &'static str { \"already at revision\" }\n",
    );
    let revision_snapshot_id = seed_snapshot(root, "already at revision land");
    {
        let mut guard = state.lock().unwrap();
        guard.remote_head_snapshot_id = Some(revision_snapshot_id.clone());
        guard.selected_patchset_id = Some("RT-1/P-02".to_string());
        guard.selected_patchset_base_snapshot_id = Some(FIXTURE_BASE_SNAPSHOT_ID.to_string());
        guard.selected_patchset_revision_snapshot_id = Some(revision_snapshot_id.clone());
    }

    let task_land = json_output(
        root,
        &["task", "finish", "RT-1", "--remote", "origin", ],
    );

    assert_eq!(
        task_land["apply_status"].as_str(),
        Some("done"),
        "{}",
        encode_json_pretty(&task_land)
    );
    let land_result = action_result(&task_land, "submit_land");
    assert_eq!(land_result["status"].as_str(), Some("succeeded"));
    assert_eq!(
        land_result["result"]["landed_snapshot_id"].as_str(),
        Some(revision_snapshot_id.as_str())
    );
    assert!(task_land["change"].is_null());
    {
        let guard = state.lock().unwrap();
        assert!(guard.land_submitted);
        assert_eq!(
            guard.remote_head_snapshot_id.as_deref(),
            Some(revision_snapshot_id.as_str())
        );
    }

    handle.join().unwrap();
    let logged = log.lock().unwrap().clone();
    assert!(logged.iter().any(|row| {
        row.method == "POST" && row.url == "/v1/native/repository-authorities/7/task-land"
    }));
    assert!(!logged.iter().any(|row| {
        row.method == "POST"
            && row.url == "/v1/native/repository-authorities/7/changes/RC-1/patchsets"
    }));
}

#[test]
fn native_task_land_submits_when_target_line_already_contains_revision() {
    let (base_url, log, state, handle) = spawn_fake_remote();
    let temp = init_repo(&base_url);
    let root = temp.path();
    write_file(
        &root.join("src/lib.rs"),
        "pub fn example() -> &'static str { \"selected revision\" }\n",
    );
    let selected_revision_snapshot_id = seed_snapshot(root, "selected revision");
    write_file(
        &root.join("src/lib.rs"),
        "pub fn example() -> &'static str { \"containing revision\" }\n",
    );
    let containing_snapshot_id = seed_snapshot(root, "containing revision");
    {
        let mut guard = state.lock().unwrap();
        guard.remote_head_snapshot_id = Some(containing_snapshot_id.clone());
        guard.selected_patchset_id = Some("RT-1/P-02".to_string());
        guard.selected_patchset_base_snapshot_id = Some(FIXTURE_BASE_SNAPSHOT_ID.to_string());
        guard.selected_patchset_revision_snapshot_id = Some(selected_revision_snapshot_id.clone());
    }

    let task_land = json_output(
        root,
        &["task", "finish", "RT-1", "--remote", "origin", ],
    );

    assert_eq!(
        task_land["apply_status"].as_str(),
        Some("done"),
        "{}",
        encode_json_pretty(&task_land)
    );
    assert_eq!(
        action_result(&task_land, "submit_land")["status"].as_str(),
        Some("succeeded")
    );
    {
        let guard = state.lock().unwrap();
        assert!(guard.land_submitted);
    }

    handle.join().unwrap();
    let logged = log.lock().unwrap().clone();
    assert!(logged.iter().any(|row| {
        row.method == "POST" && row.url == "/v1/native/repository-authorities/7/task-land"
    }));
    assert!(!logged.iter().any(|row| {
        row.method == "POST"
            && row.url == "/v1/native/repository-authorities/7/changes/RC-1/patchsets"
    }));
}

#[test]
fn native_snapshot_create_prefers_worktree_workspace_root() {
    let (base_url, _log, _state, handle) = spawn_fake_remote();
    let (temp, worktree, _) = init_cli_local_draft_worktree_repo(&base_url);
    write_file(
        &temp.path().join("src/lib.rs"),
        "pub fn repo_root_version() -> &'static str { \"root\" }\n",
    );
    write_file(
        &worktree.join("src/lib.rs"),
        "pub fn worktree_version() -> &'static str { \"worktree override\" }\n",
    );

    let snapshot = json_output(
        &worktree,
        &[
            "snapshot",
            "create",
            "--message",
            "worktree snapshot",
            
        ],
    );
    let snapshot_id = snapshot["commit_id"].as_str().unwrap();
    let size_bytes = snapshot_blob_size(&worktree, snapshot_id, "src/lib.rs");
    assert_eq!(
        size_bytes as usize,
        "pub fn worktree_version() -> &'static str { \"worktree override\" }\n".len()
    );
    let worktree_config: JsonValue = parse_json_file(worktree.join(".ait-worktree.json"));
    assert_eq!(
        worktree_config["materialized_snapshot_id"].as_str(),
        Some(native_id(snapshot_id).as_str())
    );
    handle.join().unwrap();
}

#[test]
fn native_snapshot_revert_and_replay_work_without_snapshot_files_view() {
    let (base_url, _log, _state, handle) = spawn_fake_remote();
    let temp = init_repo(&base_url);
    let root = temp.path();

    let base_snapshot_id = FIXTURE_BASE_SNAPSHOT_ID.to_string();
    write_file(
        &root.join("src/lib.rs"),
        "pub fn example() -> &'static str { \"changed\" }\n",
    );
    write_file(&root.join("notes.txt"), "hello from replay\n");
    let changed_snapshot_id = seed_snapshot(root, "changed snapshot");

    let revert = json_output(
        root,
        &["snapshot", "revert", &changed_snapshot_id, ],
    );
    assert_eq!(revert["affected_path_count"].as_u64(), Some(2));
    assert_eq!(
        fs::read_to_string(root.join("src/lib.rs")).unwrap(),
        "pub fn example() -> &'static str { \"ok\" }\n"
    );
    assert!(!root.join("notes.txt").exists());

    seed_binary_line(root, "main", &base_snapshot_id);
    let replay = json_output(
        root,
        &["snapshot", "replay", &changed_snapshot_id, ],
    );
    assert_eq!(replay["affected_path_count"].as_u64(), Some(2));
    assert_eq!(
        fs::read_to_string(root.join("src/lib.rs")).unwrap(),
        "pub fn example() -> &'static str { \"changed\" }\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("notes.txt")).unwrap(),
        "hello from replay\n"
    );

    handle.join().unwrap();
}

#[test]
fn native_worktree_cli_lists_registered_worktrees_from_repo_root() {
    let (base_url, _log, _state, handle) = spawn_fake_remote();
    let (temp, worktree) = init_worktree_repo(&base_url);
    let root = temp.path();

    let listed = json_output(root, &["worktree", "list", ])["items"].clone();
    let rows = listed.as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["name"].as_str(), Some("rt-1"));
    assert_eq!(
        rows[0]["path"].as_str(),
        Some(worktree.to_string_lossy().as_ref())
    );

    let shown = json_output(root, &["worktree", "show", "rt-1", ]);
    assert_eq!(shown["name"].as_str(), Some("rt-1"));
    assert_eq!(shown["bound_task_id"].as_str(), Some("RT-1"));
    assert_eq!(shown["bound_change_id"].as_str(), Some("RC-1"));
    assert_eq!(shown["current_branch"].as_str(), Some("feature/rt-1"));

    handle.join().unwrap();
}

#[test]
fn native_worktree_cli_path_surface_supports_open_alias() {
    let (base_url, _log, _state, handle) = spawn_fake_remote();
    let (_temp, worktree) = init_worktree_repo(&base_url);

    let path_payload = json_output(&worktree, &["worktree", "path", ]);
    assert_eq!(path_payload["name"].as_str(), Some("rt-1"));
    assert_eq!(
        path_payload["open_path"].as_str(),
        Some(worktree.to_string_lossy().as_ref())
    );

    let open_payload = json_output(&worktree, &["worktree", "open", ]);
    assert_eq!(open_payload["open_path"], path_payload["open_path"]);
    assert_eq!(open_payload["shell_command"], path_payload["shell_command"]);

    handle.join().unwrap();
}

#[test]
fn native_worktree_status_inspects_named_worktree_content() {
    let (base_url, _log, _state, handle) = spawn_fake_remote();
    let (_temp, worktree) = init_worktree_repo(&base_url);
    let repo_root = worktree.parent().unwrap().to_path_buf();

    let status = json_output(&repo_root, &["worktree", "status", "rt-1", ]);
    assert_eq!(status["is_worktree"].as_bool(), Some(true));
    assert_eq!(status["worktree_name"].as_str(), Some("rt-1"));
    assert_eq!(status["current_branch"].as_str(), Some("feature/rt-1"));
    assert!(status["changed_count"].as_u64().unwrap_or(0) > 0);

    handle.join().unwrap();
}

#[test]
fn native_worktree_restore_can_target_named_worktree_from_repo_root() {
    let (base_url, _log, _state, handle) = spawn_fake_remote();
    let (_temp, worktree) = init_worktree_repo(&base_url);
    let repo_root = worktree.parent().unwrap().to_path_buf();

    let restored = json_output(
        &repo_root,
        &["worktree", "restore", "rt-1", "--force", ],
    );
    assert_eq!(restored["worktree_name"].as_str(), Some("rt-1"));
    assert_eq!(restored["current_branch"].as_str(), Some("feature/rt-1"));
    assert_eq!(restored["applied"].as_bool(), Some(true));
    assert_eq!(
        fs::read_to_string(worktree.join("src/lib.rs")).unwrap(),
        "pub fn example() -> &'static str { \"ok\" }\n"
    );

    let status = json_output(&repo_root, &["worktree", "status", "rt-1", ]);
    assert_eq!(status["clean"].as_bool(), Some(true));
    assert_eq!(status["changed_count"].as_u64(), Some(0));

    handle.join().unwrap();
}

#[test]
fn native_worktree_restore_reads_target_snapshot_without_status_manifest_cache() {
    let (base_url, _log, _state, handle) = spawn_fake_remote();
    let (_temp, worktree) = init_worktree_repo(&base_url);
    let repo_root = worktree.parent().unwrap().to_path_buf();

    write_file(
        &repo_root.join("src/lib.rs"),
        "pub fn main_line_version() -> &'static str { \"target\" }\n",
    );
    let target_snapshot_id = seed_snapshot(&repo_root, "main line target");
    let target_manifest_dir = repo_root.join(".ait/workspace/status-manifests");
    assert!(!target_manifest_dir.exists());

    let restored = json_output(
        &repo_root,
        &[
            "worktree", "restore", "rt-1", "--line", "main", "--force", 
        ],
    );
    assert_eq!(restored["worktree_name"].as_str(), Some("rt-1"));
    assert_eq!(restored["current_branch"].as_str(), Some("main"));
    assert_eq!(
        restored["branch_head_commit_id"].as_str(),
        Some(public_id(&(target_snapshot_id)).as_str())
    );
    assert!(restored.get("status_manifest").is_none());
    assert!(!target_manifest_dir.exists());
    assert_eq!(
        fs::read_to_string(worktree.join("src/lib.rs")).unwrap(),
        "pub fn main_line_version() -> &'static str { \"target\" }\n"
    );

    let status = json_output(&repo_root, &["worktree", "status", "rt-1", ]);
    assert_eq!(
        status["baseline_commit_id"].as_str(),
        Some(public_id(&(target_snapshot_id)).as_str())
    );
    assert_eq!(status["clean"].as_bool(), Some(true));
    assert_eq!(status["changed_count"].as_u64(), Some(0));

    handle.join().unwrap();
}

#[test]
fn native_snapshot_namespace_supports_list_show_and_diff() {
    let (base_url, _log, _state, handle) = spawn_fake_remote();
    let (temp, worktree, _) = init_cli_local_draft_worktree_repo(&base_url);
    write_file(
        &temp.path().join("src/lib.rs"),
        "pub fn repo_root_version() -> &'static str { \"root\" }\n",
    );
    write_file(
        &worktree.join("src/lib.rs"),
        "pub fn worktree_version() -> &'static str { \"worktree override\" }\n",
    );

    let snapshot = json_output(
        &worktree,
        &["snapshot", "create", "--message", "worktree snapshot"],
    );
    let snapshot_id = snapshot["commit_id"].as_str().unwrap();

    let listed = json_output(&worktree, &["snapshot", "list"]);
    let listed_rows = listed["items"].as_array().unwrap();
    assert_eq!(listed_rows[0]["commit_id"].as_str(), Some(snapshot_id));

    let shown = json_output(&worktree, &["snapshot", "show", snapshot_id]);
    assert_eq!(shown["commit_id"].as_str(), Some(snapshot_id));
    let shown_paths = shown["files"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|row| row.get("path").and_then(JsonValue::as_str))
        .collect::<Vec<_>>();
    assert!(shown_paths.contains(&"src/lib.rs"));

    let diff = json_output(
        &worktree,
        &["snapshot", "diff", FIXTURE_BASE_SNAPSHOT_ID, snapshot_id],
    );
    assert_eq!(
        diff_paths(&diff, "modified").as_array().unwrap()[0].as_str(),
        Some("src/lib.rs")
    );
    assert_eq!(
        diff["files"].as_array().unwrap()[0]["change_kind"].as_str(),
        Some("modified")
    );

    let ancestry = json_output(
        &worktree,
        &["snapshot", "ancestry", snapshot_id, "--ancestors"],
    );
    assert_eq!(ancestry["native_contract"].as_str(), Some("snapshot-ancestry/v1"));
    assert_eq!(ancestry["direction"].as_str(), Some("ancestors"));
    assert_eq!(ancestry["includes_query_commit"].as_bool(), Some(false));
    assert!(ancestry["commits"]
        .as_array()
        .unwrap()
        .iter()
        .any(|row| row["commit_id"].as_str() == Some(public_id(FIXTURE_BASE_SNAPSHOT_ID).as_str())));

    let descendants = json_output(
        &worktree,
        &[
            "snapshot",
            "ancestry",
            FIXTURE_BASE_SNAPSHOT_ID,
            "--descendants",
        ],
    );
    assert_eq!(descendants["direction"].as_str(), Some("descendants"));
    assert!(descendants["commits"]
        .as_array()
        .unwrap()
        .iter()
        .any(|row| row["commit_id"].as_str() == Some(snapshot_id)));

    let is_ancestor = json_output(
        &worktree,
        &[
            "snapshot",
            "is-ancestor",
            FIXTURE_BASE_SNAPSHOT_ID,
            snapshot_id,
        ],
    );
    assert_eq!(
        is_ancestor["native_contract"].as_str(),
        Some("snapshot-is-ancestor/v1")
    );
    assert_eq!(is_ancestor["is_ancestor"].as_bool(), Some(true));
    assert_eq!(is_ancestor["distance"].as_u64(), Some(1));

    let false_ancestor = command_output_with_env(
        &worktree,
        &[
            "snapshot",
            "is-ancestor",
            snapshot_id,
            FIXTURE_BASE_SNAPSHOT_ID,
        ],
        &[],
    );
    assert_eq!(false_ancestor.status.code(), Some(1));
    assert_eq!(
        cli_result_contract::output_data(&false_ancestor)["is_ancestor"].as_bool(),
        Some(false)
    );

    let missing_ancestor = command_output_with_env(
        &worktree,
        &["snapshot", "is-ancestor", "SNP-DOES-NOT-EXIST", snapshot_id],
        &[],
    );
    assert_eq!(missing_ancestor.status.code(), Some(2));
    assert_eq!(
        cli_result_contract::result(&missing_ancestor)["error"]["code"],
        "NATIVE_OPERATION_FAILED"
    );

    let merge_base = json_output(
        &worktree,
        &[
            "snapshot",
            "merge-base",
            FIXTURE_BASE_SNAPSHOT_ID,
            snapshot_id,
            "--all",
        ],
    );
    assert_eq!(
        merge_base["native_contract"].as_str(),
        Some("snapshot-merge-base/v1")
    );
    assert_eq!(
        merge_base["merge_base_commit_ids"][0].as_str(),
        Some(public_id(FIXTURE_BASE_SNAPSHOT_ID).as_str())
    );

    handle.join().unwrap();
}

#[test]
fn native_snapshot_list_json_is_bounded_until_all_is_explicit() {
    let temp = init_repo("https://example.test");
    let root = temp.path();
    let mut latest_snapshot_id = String::new();
    for index in 0..25 {
        write_file(
            &root.join("src/lib.rs"),
            &format!("pub fn fixture() -> usize {{ {index} }}\n"),
        );
        latest_snapshot_id = seed_snapshot(root, &format!("snapshot list {index}"));
    }

    let text = command_output_with_env(root, &["snapshot", "list"], &[]);
    assert!(text.status.success());
    let text = cli_result_contract::output_data(&text);
    assert_eq!(text["items"][0]["commit_id"], public_id(&latest_snapshot_id));
    assert_eq!(text["shown"], 20);
    assert_eq!(text["total"], 26);
    assert_eq!(text["completeness"], "bounded");
    assert_eq!(
        text["next_action"]["command"],
        "ait commit list --all"
    );

    let bounded = json_output(root, &["snapshot", "list"]);
    let bounded = bounded["items"].as_array().unwrap();
    assert_eq!(bounded.len(), 20);
    assert_eq!(
        bounded[0]["commit_id"].as_str(),
        Some(public_id(&latest_snapshot_id).as_str())
    );

    let complete = json_output(root, &["snapshot", "list", "--all"]);
    assert_eq!(complete["items"].as_array().unwrap().len(), 26);
}

#[test]
fn native_top_level_diff_reports_repo_root_dirty_text() {
    let (base_url, _log, _state, handle) = spawn_fake_remote();
    let temp = init_repo(&base_url);
    let root = temp.path();

    write_file(
        &root.join("src/lib.rs"),
        "pub fn example() -> &'static str { \"updated\" }\n",
    );

    let diff = json_output(root, &["diff"]);
    assert_eq!(diff["is_worktree"].as_bool(), Some(false));
    assert_eq!(
        diff["baseline_commit_id"].as_str(),
        Some(public_id(FIXTURE_BASE_SNAPSHOT_ID).as_str())
    );
    assert_eq!(
        diff_paths(&diff, "modified").as_array().unwrap()[0].as_str(),
        Some("src/lib.rs")
    );
    assert_eq!(
        diff["files"].as_array().unwrap()[0]["text"]["status"].as_str(),
        Some("available")
    );
    assert!(diff["files"].as_array().unwrap()[0]["text"]["diff"]
        .as_str()
        .unwrap()
        .contains("+pub fn example() -> &'static str { \"updated\" }"));

    let text = command_output_with_env(root, &["diff"], &[]);
    assert!(text.status.success());
    assert_eq!(cli_result_contract::output_data(&text)["files"], diff["files"]);
    let stat = command_output_with_env(root, &["diff", "--stat"], &[]);
    assert!(stat.status.success());
    let stat = cli_result_contract::output_data(&stat);
    assert_eq!(stat["files"], diff["files"]);
    assert_eq!(stat["summary"], diff["summary"]);

    handle.join().unwrap();
}

#[test]
fn native_top_level_diff_accepts_positional_path_filters() {
    let (base_url, _log, _state, handle) = spawn_fake_remote();
    let temp = init_repo(&base_url);
    let root = temp.path();

    write_file(
        &root.join("src/lib.rs"),
        "pub fn example() -> &'static str { \"updated\" }\n",
    );
    write_file(&root.join("src/new.rs"), "pub fn added() {}\n");

    let diff = json_output(root, &["diff", "src/lib.rs"]);
    assert_eq!(diff["path_filters"], json!(["src/lib.rs"]));
    assert_eq!(diff_paths(&diff, "changed_paths"), json!(["src/lib.rs"]));
    assert_eq!(
        diff["files"].as_array().unwrap()[0]["path"].as_str(),
        Some("src/lib.rs")
    );

    let combined = json_output(root, &["diff", "src/lib.rs", "src/new.rs"]);
    assert_eq!(
        combined["path_filters"],
        json!(["src/lib.rs", "src/new.rs"])
    );
    assert_eq!(
        diff_paths(&combined, "changed_paths"),
        json!(["src/lib.rs", "src/new.rs"])
    );

    handle.join().unwrap();
}

#[test]
fn native_top_level_diff_reports_worktree_dirty_paths_and_name_only() {
    let (base_url, _log, _state, handle) = spawn_fake_remote();
    let (_temp, worktree) = init_worktree_repo(&base_url);

    write_file(&worktree.join("src/new.rs"), "pub fn added() {}\n");

    let diff = json_output(&worktree, &["diff", "src"]);
    assert_eq!(diff["is_worktree"].as_bool(), Some(true));
    assert_eq!(diff["worktree_name"].as_str(), Some("rt-1"));
    assert_eq!(diff["baseline_branch_name"].as_str(), Some("feature/rt-1"));
    assert!(diff_paths(&diff, "changed_paths")
        .as_array()
        .unwrap()
        .iter()
        .any(|row| row.as_str() == Some("src/lib.rs")));
    assert!(diff_paths(&diff, "untracked")
        .as_array()
        .unwrap()
        .iter()
        .any(|row| row.as_str() == Some("src/new.rs")));

    let mut command = cargo_bin();
    let output = command
        .current_dir(&worktree)
        .args(["diff", "--name-only", "src/new.rs"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stdout:\n{}\n\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        cli_result_contract::messages(&output)
    );
    let selected = cli_result_contract::output_data(&output);
    assert_eq!(
        diff_paths(&selected, "changed_paths"),
        json!(["src/new.rs"])
    );
    assert_eq!(selected["files"][0]["workspace_status"], "untracked");
    assert_eq!(selected["files"][0]["text"]["status"], "available");

    handle.join().unwrap();
}

#[test]
fn native_snapshot_diff_works_without_snapshot_files_view() {
    let (base_url, _log, _state, handle) = spawn_fake_remote();
    let (temp, worktree, _) = init_cli_local_draft_worktree_repo(&base_url);
    write_file(
        &temp.path().join("src/lib.rs"),
        "pub fn repo_root_version() -> &'static str { \"root\" }\n",
    );
    write_file(
        &worktree.join("src/lib.rs"),
        "pub fn worktree_version() -> &'static str { \"worktree override\" }\n",
    );

    let snapshot = json_output(
        &worktree,
        &["snapshot", "create", "--message", "worktree snapshot"],
    );
    let snapshot_id = snapshot["commit_id"].as_str().unwrap();

    let diff = json_output(
        &worktree,
        &["snapshot", "diff", FIXTURE_BASE_SNAPSHOT_ID, snapshot_id],
    );
    assert_eq!(
        diff_paths(&diff, "modified").as_array().unwrap()[0].as_str(),
        Some("src/lib.rs")
    );
    assert_eq!(
        diff["files"].as_array().unwrap()[0]["change_kind"].as_str(),
        Some("modified")
    );

    handle.join().unwrap();
}

#[test]
fn native_snapshot_show_defaults_to_bounded_parent_change_evidence() {
    let temp = init_repo("https://example.test");
    let root = temp.path();
    for index in 0..25 {
        write_file(
            &root.join(format!("src/generated_{index:02}.rs")),
            &format!("pub const VALUE_{index}: usize = {index};\n"),
        );
    }
    let snapshot_id = seed_snapshot(root, "bounded snapshot evidence");

    let compact = command_output_with_env(root, &["snapshot", "show", &snapshot_id], &[]);
    assert!(compact.status.success());
    let compact = cli_result_contract::output_data(&compact);
    assert_eq!(compact["commit_id"], public_id(&snapshot_id));
    assert_eq!(compact["files"].as_array().unwrap().len(), 26);
    assert!(compact["files"]
        .as_array()
        .unwrap()
        .iter()
        .any(|file| file["path"] == "src/generated_24.rs"
            && file["blob_id"].is_string()
            && file["mode"].is_string()));
    let files = command_output_with_env(root, &["snapshot", "show", &snapshot_id, "--files"], &[]);
    assert!(files.status.success());
    assert_eq!(cli_result_contract::output_data(&files), compact);
}

#[test]
fn native_snapshot_ancestry_bounds_text_and_prints_exact_full_command() {
    let temp = init_repo("https://example.test");
    let root = temp.path();
    let mut latest = String::new();
    for index in 0..25 {
        write_file(
            &root.join("src/lib.rs"),
            &format!("pub fn fixture() -> usize {{ {index} }}\n"),
        );
        latest = seed_snapshot(root, &format!("ancestry {index}"));
    }

    let output = command_output_with_env(
        root,
        &[
            "snapshot",
            "ancestry",
            &latest,
            "--ancestors",
            "--max-depth",
            "100",
            "--limit",
            "100",
        ],
        &[],
    );
    assert!(output.status.success());
    let data = cli_result_contract::output_data(&output);
    assert_eq!(data["query_commit_id"], public_id(&latest));
    assert_eq!(data["max_depth"], 100);
    assert_eq!(data["limit"], 100);
    assert_eq!(data["truncated"], false);
    assert_eq!(data["result_count"], 25);
    assert_eq!(data["commits"].as_array().unwrap().len(), 25);
}

#[test]
fn native_blame_is_read_only_and_snapshot_restore_lines_is_preview_first() {
    let temp = init_repo("https://example.test");
    let root = temp.path();
    let source_text = "source one\nsource two\nsource three\nsource four";
    write_file(&root.join("src/lib.rs"), source_text);
    let source_snapshot_id = seed_snapshot(root, "line restore source");
    let initial_snapshot_count = json_output(root, &["snapshot", "list"])["items"]
        .as_array()
        .unwrap()
        .len();

    let dirty_text = "outside one dirty\nworkspace two\nworkspace three\noutside four dirty";
    write_file(&root.join("src/lib.rs"), dirty_text);
    let blame = json_output(
        root,
        &[
            "blame",
            "src/lib.rs",
            "--snapshot",
            &source_snapshot_id,
            "--line",
            "2",
        ],
    );
    assert_eq!(blame["resolved_commit_id"], public_id(&source_snapshot_id));
    assert_eq!(
        fs::read_to_string(root.join("src/lib.rs")).unwrap(),
        dirty_text
    );

    let preview = json_output(
        root,
        &[
            "snapshot",
            "restore-lines",
            &source_snapshot_id,
            "src/lib.rs",
            "--start",
            "2",
            "--end",
            "3",
        ],
    );
    assert_eq!(
        preview["native_contract"].as_str(),
        Some("ait.snapshot-restore-lines/v1")
    );
    assert_eq!(preview["mode"].as_str(), Some("preview"));
    assert_eq!(preview["selected_range"], json!({"start": 2, "end": 3}));
    assert_eq!(preview["selected_line_count"].as_u64(), Some(2));
    assert_eq!(preview["changed_line_count"].as_u64(), Some(2));
    assert_eq!(
        preview["would_overwrite_selected_local_edits"].as_bool(),
        Some(true)
    );
    assert_eq!(preview["unchanged_outside_selected_range"], true);
    assert_eq!(preview["creates_commit"], false);
    assert_eq!(preview["applied"], false);
    assert_eq!(
        fs::read_to_string(root.join("src/lib.rs")).unwrap(),
        dirty_text
    );

    let human = command_output_with_env(
        root,
        &[
            "snapshot",
            "restore-lines",
            &source_snapshot_id,
            "src/lib.rs",
            "--line",
            "2",
        ],
        &[],
    );
    assert!(human.status.success());
    let single_line = cli_result_contract::output_data(&human);
    assert_eq!(single_line["mode"], "preview");
    assert_eq!(single_line["selected_range"], json!({"start":2,"end":2}));
    assert_eq!(single_line["changed_line_count"], 1);
    assert_eq!(single_line["creates_commit"], false);
    assert_eq!(single_line["applied"], false);
    assert_eq!(
        fs::read_to_string(root.join("src/lib.rs")).unwrap(),
        dirty_text
    );

    let applied = json_output(
        root,
        &[
            "snapshot",
            "restore-lines",
            &source_snapshot_id,
            "src/lib.rs",
            "--start",
            "2",
            "--end",
            "3",
            "--yes",
        ],
    );
    assert_eq!(applied["mode"].as_str(), Some("applied"));
    assert_eq!(applied["applied"], true);
    assert_eq!(
        fs::read_to_string(root.join("src/lib.rs")).unwrap(),
        "outside one dirty\nsource two\nsource three\noutside four dirty"
    );
    assert_eq!(
        local_line_head(root, "main").as_deref(),
        Some(source_snapshot_id.as_str())
    );
    assert_eq!(
        json_output(root, &["snapshot", "list",])["items"]
            .as_array()
            .unwrap()
            .len(),
        initial_snapshot_count
    );
}

#[test]
fn native_snapshot_restore_lines_rejects_unsafe_paths_and_content() {
    let temp = init_repo("https://example.test");
    let root = temp.path();
    write_file(&root.join("src/lines.txt"), "one\ntwo\nthree\n");
    write_file(&root.join("docs/guide.md"), "# Guide\n");
    fs::write(root.join("src/binary.dat"), b"one\0two\n").unwrap();
    let source_snapshot_id = seed_snapshot(root, "unsafe restore fixtures");

    let original_lines = fs::read(root.join("src/lines.txt")).unwrap();
    for (args, expected) in [
        (
            vec![
                "snapshot",
                "restore-lines",
                "SNP-DOES-NOT-EXIST",
                "src/lines.txt",
                "--line",
                "1",
                "--yes",
            ],
            "Unknown commit",
        ),
        (
            vec![
                "snapshot",
                "restore-lines",
                &source_snapshot_id,
                "docs/guide.md",
                "--line",
                "1",
                "--yes",
            ],
            "planning-only Markdown file",
        ),
        (
            vec![
                "snapshot",
                "restore-lines",
                &source_snapshot_id,
                "src/binary.dat",
                "--line",
                "1",
                "--yes",
            ],
            "is binary",
        ),
        (
            vec![
                "snapshot",
                "restore-lines",
                &source_snapshot_id,
                "../outside.txt",
                "--line",
                "1",
                "--yes",
            ],
            "outside the current workspace root",
        ),
    ] {
        let output = command_output_with_env(root, &args, &[]);
        assert!(
            !output.status.success(),
            "unsafe restore parsed/applied: {args:?}"
        );
        let stderr = cli_error_text(&output);
        assert!(stderr.contains(expected), "{args:?}: {stderr}");
        assert_eq!(
            fs::read(root.join("src/lines.txt")).unwrap(),
            original_lines
        );
    }

    write_file(&root.join("src/lines.txt"), "one\n");
    let short = command_output_with_env(
        root,
        &[
            "snapshot",
            "restore-lines",
            &source_snapshot_id,
            "src/lines.txt",
            "--line",
            "2",
            "--yes",
        ],
        &[],
    );
    assert!(!short.status.success());
    assert!(cli_error_text(&short).contains("has only 1 lines"));
    assert_eq!(fs::read(root.join("src/lines.txt")).unwrap(), b"one\n");

    fs::write(root.join("src/lines.txt"), [0xff, b'\n']).unwrap();
    let non_utf8 = command_output_with_env(
        root,
        &[
            "snapshot",
            "restore-lines",
            &source_snapshot_id,
            "src/lines.txt",
            "--line",
            "1",
            "--yes",
        ],
        &[],
    );
    assert!(!non_utf8.status.success());
    assert!(cli_error_text(&non_utf8).contains("not valid UTF-8"));
    assert_eq!(fs::read(root.join("src/lines.txt")).unwrap(), [0xff, b'\n']);

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;

        fs::remove_file(root.join("src/lines.txt")).unwrap();
        symlink("binary.dat", root.join("src/lines.txt")).unwrap();
        let symlink_output = command_output_with_env(
            root,
            &[
                "snapshot",
                "restore-lines",
                &source_snapshot_id,
                "src/lines.txt",
                "--line",
                "1",
                "--yes",
            ],
            &[],
        );
        assert!(!symlink_output.status.success());
        assert!(cli_error_text(&symlink_output).contains("symbolic link"));
        assert!(fs::symlink_metadata(root.join("src/lines.txt"))
            .unwrap()
            .file_type()
            .is_symlink());
    }
}

#[test]
fn native_removed_blame_options_fail_before_any_mutation() {
    let temp = init_repo("https://example.test");
    let root = temp.path();
    let workspace_before = fs::read(root.join("src/lib.rs")).unwrap();
    let head_before = local_line_head(root, "main");
    let snapshots_before = json_output(root, &["snapshot", "list", ])["items"].clone();

    for args in [
        vec!["blame", "src/lib.rs", "--restore"],
        vec!["blame", "src/lib.rs", "--dry-run"],
        vec!["blame", "src/lib.rs", "--parent", "SNP-PARENT"],
        vec!["blame", "src/lib.rs", "--repo", "fixture-ait"],
        vec!["blame", "src/lib.rs", "--change", "C-01"],
    ] {
        let output = command_output_with_env(root, &args, &[]);
        assert!(!output.status.success(), "removed option parsed: {args:?}");
        assert!(
            cli_error_text(&output).contains("unexpected argument"),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    let numeric_patchset =
        command_output_with_env(root, &["blame", "src/lib.rs", "--patchset", "7"], &[]);
    assert!(!numeric_patchset.status.success());
    assert!(cli_error_text(&numeric_patchset).contains("TASK_ID/P-##"));

    assert_eq!(fs::read(root.join("src/lib.rs")).unwrap(), workspace_before);
    assert_eq!(local_line_head(root, "main"), head_before);
    assert_eq!(
        json_output(root, &["snapshot", "list", ])["items"].clone(),
        snapshots_before
    );
}

#[test]
fn native_blame_resolves_one_exact_patchset_without_repo_or_change_options() {
    let (base_url, log, state, handle) = spawn_fake_remote();
    let temp = init_repo(&base_url);
    let root = temp.path();
    state.lock().unwrap().selected_patchset_revision_snapshot_id =
        Some(FIXTURE_BASE_SNAPSHOT_ID.to_string());
    let workspace_before = fs::read(root.join("src/lib.rs")).unwrap();

    let payload = json_output(
        root,
        &[
            "blame",
            "src/lib.rs",
            "--patchset",
            "RT-1/P-01",
            "--remote",
            "origin",
            "--line",
            "1",
        ],
    );
    assert_eq!(payload["target"]["kind"], "patchset");
    assert_eq!(payload["target"]["patchset_id"], "RT-1/P-01");
    assert_eq!(payload["target"]["task_id"], "RT-1");
    assert!(payload["target"]["change_id"].is_null());
    assert!(payload["target"]["change_ref"].is_null());
    assert_eq!(
        cli_result_contract::blame_hunk_at(&payload, 1)["task_id"],
        "RT-1"
    );
    assert!(cli_result_contract::blame_hunk_at(&payload, 1)["change_id"].is_null());
    assert_eq!(payload["resolved_commit_id"], public_id(FIXTURE_BASE_SNAPSHOT_ID));
    assert_eq!(fs::read(root.join("src/lib.rs")).unwrap(), workspace_before);

    let human = command_output_with_env(
        root,
        &[
            "blame",
            "src/lib.rs",
            "--patchset",
            "RT-1/P-01",
            "--remote",
            "origin",
            "--line",
            "1",
        ],
        &[],
    );
    assert!(human.status.success());
    let human = cli_result_contract::output_data(&human);
    assert_eq!(human["target"]["patchset_id"], "RT-1/P-01");
    assert_eq!(
        cli_result_contract::blame_hunk_at(&human, 1)["task_id"],
        "RT-1"
    );
    assert!(cli_result_contract::blame_hunk_at(&human, 1)["change_id"].is_null());

    handle.join().unwrap();
    let logged = log.lock().unwrap();
    assert!(logged.iter().any(|row| {
        row.method == "GET"
            && row.url == "/v1/native/repository-authorities/7/patchsets/RT-1%2FP-01"
    }));
    assert!(logged.iter().all(|row| row.method == "GET"));
    assert!(!logged.iter().any(|row| row.url.contains("change_ref=")));
    assert!(!logged.iter().any(|row| row.url.contains("/changes/")));
}

#[test]
fn native_current_line_blame_recovers_published_ownership_after_worktree_cleanup() {
    let (base_url, log, state, handle) = spawn_fake_remote();
    let (temp, worktree) = init_worktree_repo(&base_url);
    let root = temp.path();
    use_published_revision_fixture(&worktree, &state);
    let snapshot = checkpoint_bound_worktree_fixture(&worktree, "published checkpoint");
    let id = snapshot["snapshot_id"].as_str().unwrap();
    {
        let mut remote = state.lock().unwrap();
        remote.selected_patchset_revision_snapshot_id = Some(id.to_string());
    }
    seed_binary_line(root, "main", id);
    fs::copy(worktree.join("src/lib.rs"), root.join("src/lib.rs")).unwrap();
    fs::remove_file(root.join(".ait/worktrees/rt-1.json")).unwrap();
    fs::remove_dir_all(&worktree).unwrap();
    let payload = json_output(root, &["blame", "src/lib.rs"]);
    assert_eq!(payload["target"]["kind"], "current_line");
    assert_eq!(
        cli_result_contract::blame_hunk_at(&payload, 1)["task_id"],
        "RT-1"
    );
    assert_eq!(
        cli_result_contract::blame_hunk_at(&payload, 1)["change_id"],
        "C-01"
    );
    assert_eq!(
        cli_result_contract::blame_hunk_at(&payload, 1)["provenance_confidence"],
        "derived_from_patchset"
    );
    handle.join().unwrap();
    assert!(log
        .lock()
        .unwrap()
        .iter()
        .any(|row| row.url.ends_with("/changes/RT-1%2FC-01/patchsets")));
}

#[test]
fn native_blame_keeps_task_scope_from_a_current_format_patchset() {
    let (base_url, log, state, handle) = spawn_fake_remote();
    let temp = init_repo(&base_url);
    let root = temp.path();
    state.lock().unwrap().selected_patchset_revision_snapshot_id =
        Some(FIXTURE_BASE_SNAPSHOT_ID.to_string());
    let workspace_before = fs::read(root.join("src/lib.rs")).unwrap();

    let payload = json_output(
        root,
        &[
            "blame",
            "src/lib.rs",
            "--patchset",
            "RT-1/C-01/P-01",
            "--remote",
            "origin",
            "--line",
            "1",
        ],
    );
    assert_eq!(payload["target"]["kind"], "patchset");
    assert_eq!(payload["target"]["patchset_id"], "RT-1/C-01/P-01");
    assert_eq!(payload["target"]["task_id"], "RT-1");
    assert_eq!(payload["target"]["change_id"], "C-01");
    assert_eq!(payload["target"]["change_ref"], "RT-1/C-01");
    assert_eq!(
        cli_result_contract::blame_hunk_at(&payload, 1)["task_id"],
        "RT-1"
    );
    assert_eq!(
        cli_result_contract::blame_hunk_at(&payload, 1)["change_id"],
        "C-01"
    );
    assert_eq!(
        cli_result_contract::blame_hunk_at(&payload, 1)["patchset_id"],
        "RT-1/C-01/P-01"
    );
    assert_eq!(
        cli_result_contract::blame_hunk_at(&payload, 1)["provenance_confidence"],
        "derived_from_patchset"
    );
    assert_eq!(fs::read(root.join("src/lib.rs")).unwrap(), workspace_before);

    handle.join().unwrap();
    let logged = log.lock().unwrap();
    for url in [
        "/v1/native/repository-authorities/7/patchsets/RT-1%2FC-01%2FP-01",
        "/v1/native/repository-authorities/7/changes/RT-1%2FC-01",
        "/v1/native/repository-authorities/7/changes/RT-1%2FC-01/patchsets",
    ] {
        assert!(
            logged
                .iter()
                .any(|row| row.method == "GET" && row.url == url),
            "missing task-scoped request {url}: {logged:?}"
        );
    }
    assert!(!logged.iter().any(|row| {
        row.url == "/v1/native/repository-authorities/7/changes/C-01"
            || row.url == "/v1/native/repository-authorities/7/changes/C-01/patchsets"
    }));
}
