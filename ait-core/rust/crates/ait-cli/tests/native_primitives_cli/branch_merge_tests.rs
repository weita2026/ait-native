use ait_core::local_commit::LocalCommitWriteStore;

fn prepare_divergent_text_lines(
    worktree: &Path,
    target_content: &str,
    source_content: &str,
) -> (String, String) {
    write_file(&worktree.join("src/lib.rs"), target_content);
    let target = checkpoint_bound_worktree_fixture(worktree, "target side");
    let target_snapshot_id = target["snapshot_id"].as_str().unwrap().to_string();

    let overlay = parse_json_file(worktree.join(".ait-worktree.json"));
    let fixture_repo_root = PathBuf::from(overlay["repo_root"].as_str().unwrap());
    let repo_root = fixture_repo_root.as_path();
    seed_binary_line(repo_root, "feature/source", FIXTURE_BASE_SNAPSHOT_ID);
    json_output(
        worktree,
        &[
            "worktree",
            "restore",
            "--commit",
            FIXTURE_BASE_SNAPSHOT_ID,
            "--force",
        ],
    );
    write_file(&worktree.join("src/lib.rs"), source_content);
    let repo = RepoRuntime::discover_from_path(worktree).expect("worktree runtime");
    let store = repo
        .local_snapshot_operation_store::<1>(worktree)
        .expect("snapshot operation store");
    let source = store
        .create_snapshot_with_parents(
            &repo.repo_name(),
            "feature/source",
            &[FIXTURE_BASE_SNAPSHOT_ID.to_string()],
            Some("source side"),
            true,
        )
        .expect("source snapshot");
    let source_snapshot_id = source["snapshot_id"].as_str().unwrap().to_string();
    json_output(
        worktree,
        &[
            "worktree",
            "restore",
            "--commit",
            &target_snapshot_id,
            "--force",
        ],
    );
    (target_snapshot_id, source_snapshot_id)
}

fn merge_worktree_metadata(worktree: &Path) -> JsonValue {
    let overlay = parse_json_file(worktree.join(".ait-worktree.json"));
    let root = PathBuf::from(overlay["repo_root"].as_str().unwrap());
    let name = overlay["worktree_name"].as_str().unwrap();
    parse_json_file(root.join(".ait/worktrees").join(format!("{name}.json")))
}

#[test]
fn native_line_merge_distinguishes_fast_forward_equal_and_already_contains() {
    let (base_url, _log, _state, handle) = spawn_fake_remote();
    let (temp, worktree, _) = init_cli_local_draft_worktree_repo(&base_url);
    let repo_root = temp.path();
    seed_binary_line(repo_root, "feature/source", FIXTURE_BASE_SNAPSHOT_ID);
    json_output(
        &worktree,
        &[
            "worktree",
            "restore",
            "--commit",
            FIXTURE_BASE_SNAPSHOT_ID,
            "--force",
        ],
    );
    write_file(&worktree.join("source-only.txt"), "source ahead\n");
    let repo = RepoRuntime::discover_from_path(&worktree).expect("worktree runtime");
    let source = repo
        .local_snapshot_operation_store::<1>(&worktree)
        .unwrap()
        .create_snapshot_with_parents(
            &repo.repo_name(),
            "feature/source",
            &[FIXTURE_BASE_SNAPSHOT_ID.to_string()],
            Some("source ahead"),
            true,
        )
        .expect("source snapshot");
    let source_snapshot_id = source["snapshot_id"].as_str().unwrap().to_string();
    json_output(
        &worktree,
        &[
            "worktree",
            "restore",
            "--commit",
            FIXTURE_BASE_SNAPSHOT_ID,
            "--force",
        ],
    );

    let fast_forward = json_output(&worktree, &["branch", "merge", "feature/source"]);
    assert_eq!(fast_forward["status"], json!("fast_forward"));
    assert_eq!(fast_forward["merge_commit_created"], json!(false));
    assert!(fast_forward["merge_commit_id"].is_null());
    assert_eq!(
        local_line_head(repo_root, "feature/lt-0001").as_deref(),
        Some(source_snapshot_id.as_str())
    );
    assert_eq!(
        fs::read_to_string(worktree.join("source-only.txt")).unwrap(),
        "source ahead\n"
    );

    let equal = json_output(&worktree, &["branch", "merge", "feature/source"]);
    assert_eq!(equal["status"], json!("already_equal"));
    assert_eq!(equal["merge_commit_created"], json!(false));

    write_file(&worktree.join("target-only.txt"), "target ahead\n");
    let target = checkpoint_bound_worktree_fixture(&worktree, "target ahead");
    let target_snapshot_id = target["snapshot_id"].as_str().unwrap().to_string();
    let already_contains = json_output(&worktree, &["branch", "merge", "feature/source"]);
    assert_eq!(already_contains["status"], json!("already_contains_source"));
    assert_eq!(already_contains["merge_commit_created"], json!(false));
    assert_eq!(
        local_line_head(repo_root, "feature/lt-0001").as_deref(),
        Some(target_snapshot_id.as_str())
    );

    handle.join().unwrap();
}

#[test]
fn native_line_merge_creates_ordered_two_parent_snapshot_for_clean_divergence() {
    let (base_url, _log, _state, handle) = spawn_fake_remote();
    let (temp, worktree, _) = init_cli_local_draft_worktree_repo(&base_url);
    let repo_root = temp.path();

    write_file(
        &worktree.join("target-only.txt"),
        "content from the target side\n",
    );
    let target = checkpoint_bound_worktree_fixture(&worktree, "target side");
    let target_snapshot_id = target["snapshot_id"].as_str().unwrap().to_string();

    seed_binary_line(repo_root, "feature/source", FIXTURE_BASE_SNAPSHOT_ID);
    json_output(
        &worktree,
        &[
            "worktree",
            "restore",
            "--commit",
            FIXTURE_BASE_SNAPSHOT_ID,
            "--force",
        ],
    );
    write_file(
        &worktree.join("source-only.txt"),
        "content from the source side\n",
    );
    let repo = RepoRuntime::discover_from_path(&worktree).expect("worktree runtime");
    let store = repo
        .local_snapshot_operation_store::<1>(&worktree)
        .expect("snapshot operation store");
    let source = store
        .create_snapshot_with_parents(
            &repo.repo_name(),
            "feature/source",
            &[FIXTURE_BASE_SNAPSHOT_ID.to_string()],
            Some("source side"),
            true,
        )
        .expect("source snapshot");
    let source_snapshot_id = source["snapshot_id"].as_str().unwrap().to_string();
    json_output(
        &worktree,
        &[
            "worktree",
            "restore",
            "--commit",
            &target_snapshot_id,
            "--force",
        ],
    );

    let merged = json_output(
        &worktree,
        &[
            "branch",
            "merge",
            "feature/source",
            "--message",
            "clean two-parent merge",
        ],
    );
    assert_eq!(merged["status"].as_str(), Some("merged"));
    assert_eq!(
        merged["parent_commit_ids"],
        json!([
            public_id(&(target_snapshot_id)),
            public_id(&(source_snapshot_id))
        ])
    );
    let merge_snapshot_id = merged["merge_commit_id"]
        .as_str()
        .expect("merge snapshot id");
    assert_eq!(
        local_line_head(repo_root, "feature/lt-0001").as_deref(),
        Some(native_id(merge_snapshot_id).as_str())
    );

    let shown = json_output(&worktree, &["commit", "show", merge_snapshot_id]);
    assert_eq!(shown["parent_commit_ids"], merged["parent_commit_ids"]);
    let merged_repo = RepoRuntime::discover_from_path(&worktree).expect("merged runtime");
    let paths = merged_repo
        .local_snapshot_operation_store::<1>(&worktree)
        .unwrap()
        .snapshot_tree_file_rows(Some(native_id(merge_snapshot_id).as_str()))
        .unwrap()
        .into_iter()
        .map(|row| row.path)
        .collect::<BTreeSet<_>>();
    assert!(paths.contains("target-only.txt"));
    assert!(paths.contains("source-only.txt"));
    assert_eq!(
        merge_worktree_metadata(&worktree)["merge_state"],
        json!("idle")
    );

    handle.join().unwrap();
}

#[test]
fn native_line_merge_conflict_preserves_heads_blocks_bypass_and_continues() {
    let (base_url, _log, _state, handle) = spawn_fake_remote();
    let (temp, worktree, _) = init_cli_local_draft_worktree_repo(&base_url);
    let repo_root = temp.path();
    let (target_snapshot_id, source_snapshot_id) = prepare_divergent_text_lines(
        &worktree,
        "pub fn side() -> &'static str { \"target\" }\n",
        "pub fn side() -> &'static str { \"source\" }\n",
    );

    let conflicted = json_output(&worktree, &["branch", "merge", "feature/source"]);
    assert_eq!(conflicted["status"].as_str(), Some("conflicted"));
    assert_eq!(conflicted["conflict_paths"], json!(["src/lib.rs"]));
    assert_eq!(conflicted["conflict_kinds"]["src/lib.rs"], json!("text"));
    assert_eq!(
        local_line_head(repo_root, "feature/lt-0001").as_deref(),
        Some(target_snapshot_id.as_str())
    );
    assert_eq!(
        local_line_head(repo_root, "feature/source").as_deref(),
        Some(source_snapshot_id.as_str())
    );
    let marker = fs::read_to_string(worktree.join("src/lib.rs")).unwrap();
    assert!(marker.contains("<<<<<<< AIT target:"));
    assert!(marker.contains(">>>>>>> AIT source:"));

    let metadata = parse_json_file(repo_root.join(".ait/worktrees/lt-0001.json"));
    assert_eq!(metadata["merge_state"], json!("conflicted"));
    assert_eq!(
        metadata["merge_target_snapshot_id"],
        json!(target_snapshot_id)
    );
    assert_eq!(
        metadata["merge_source_snapshot_id"],
        json!(source_snapshot_id)
    );
    assert_eq!(
        metadata["merge_pre_workspace_snapshot_id"],
        metadata["merge_target_snapshot_id"]
    );
    let shown_worktree = json_output(&worktree, &["worktree", "show"]);
    assert_eq!(shown_worktree["merge_state"], json!("conflicted"));
    assert_eq!(shown_worktree["merge_conflict_count"], json!(1));
    assert_eq!(
        shown_worktree["merge"]["target_branch"],
        json!("feature/lt-0001")
    );
    assert_eq!(
        shown_worktree["merge"]["source_branch"],
        json!("feature/source")
    );

    for args in [
        vec!["commit", "LT-0001", "--message", "bypass"],
        vec![
            "worktree",
            "restore",
            "--commit",
            FIXTURE_BASE_SNAPSHOT_ID,
            "--force",
        ],
        vec!["branch", "switch", "main"],
    ] {
        let output = command_output_with_env(&worktree, &args, &[]);
        assert!(!output.status.success(), "{args:?} unexpectedly succeeded");
        assert!(
            cli_error_text(&output).contains("active branch merge"),
            "stderr for {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    let unresolved = command_output_with_env(&worktree, &["branch", "merge", "--continue"], &[]);
    assert!(!unresolved.status.success());
    assert!(cli_error_text(&unresolved).contains("conflicts remain unresolved"));

    write_file(
        &worktree.join("src/lib.rs"),
        "pub fn side() -> &'static str { \"resolved\" }\n",
    );
    seed_binary_line(repo_root, "feature/source", FIXTURE_BASE_SNAPSHOT_ID);
    let moved_parent = command_output_with_env(&worktree, &["branch", "merge", "--continue"], &[]);
    assert!(!moved_parent.status.success());
    assert!(cli_error_text(&moved_parent).contains("feature/source moved"));
    assert_eq!(
        local_line_head(repo_root, "feature/lt-0001").as_deref(),
        Some(target_snapshot_id.as_str())
    );
    seed_binary_line(repo_root, "feature/source", &source_snapshot_id);
    let continued = json_output(
        &worktree,
        &[
            "branch",
            "merge",
            "--continue",
            "--message",
            "resolved merge",
        ],
    );
    assert_eq!(continued["status"].as_str(), Some("continued"));
    assert_eq!(
        continued["parent_commit_ids"],
        json!([
            public_id(&(target_snapshot_id)),
            public_id(&(source_snapshot_id))
        ])
    );
    assert_eq!(
        parse_json_file(repo_root.join(".ait/worktrees/lt-0001.json"))["merge_state"],
        json!("idle")
    );
    assert_eq!(
        fs::read_to_string(worktree.join("src/lib.rs")).unwrap(),
        "pub fn side() -> &'static str { \"resolved\" }\n"
    );

    handle.join().unwrap();
}

#[test]
fn native_line_merge_abort_restores_exact_target_workspace_without_moving_head() {
    let (base_url, _log, _state, handle) = spawn_fake_remote();
    let (temp, worktree, _) = init_cli_local_draft_worktree_repo(&base_url);
    let repo_root = temp.path();
    let target_content = "pub fn side() -> &'static str { \"target bytes\" }\n";
    let (target_snapshot_id, _source_snapshot_id) = prepare_divergent_text_lines(
        &worktree,
        target_content,
        "pub fn side() -> &'static str { \"source bytes\" }\n",
    );

    let conflicted = json_output(&worktree, &["branch", "merge", "feature/source"]);
    assert_eq!(conflicted["status"].as_str(), Some("conflicted"));
    write_file(&worktree.join("introduced-during-merge.txt"), "remove me\n");

    let aborted = json_output(&worktree, &["branch", "merge", "--abort"]);
    assert_eq!(aborted["status"].as_str(), Some("aborted"));
    assert_eq!(
        local_line_head(repo_root, "feature/lt-0001").as_deref(),
        Some(target_snapshot_id.as_str())
    );
    assert_eq!(
        fs::read_to_string(worktree.join("src/lib.rs")).unwrap(),
        target_content
    );
    assert!(!worktree.join("introduced-during-merge.txt").exists());
    let metadata = merge_worktree_metadata(&worktree);
    assert_eq!(metadata["merge_state"], json!("idle"));
    assert!(metadata.get("merge_target_snapshot_id").is_none());
    assert!(metadata.get("merge_plan").is_none());

    handle.join().unwrap();
}

#[test]
fn native_pull_local_ahead_imports_without_moving_the_line_or_workspace() {
    let remote_temp = init_repo("https://example.test");
    let remote_root = remote_temp.path();
    let remote_zstd = zstd_remote_import_fixture_from_repo(remote_root, FIXTURE_BASE_SNAPSHOT_ID);
    let (base_url, _log, handle) =
        spawn_remote_import_server("main", FIXTURE_BASE_SNAPSHOT_ID, remote_zstd);
    let temp = init_repo(&base_url);
    let root = temp.path();
    write_file(&root.join("local-only.txt"), "local ahead\n");
    let local_head = seed_snapshot(root, "local ahead");
    let workspace_before = fs::read(root.join("local-only.txt")).unwrap();

    let rejected_restore =
        command_output_with_env(root, &["pull", "--branch", "main", "--restore"], &[]);
    assert!(!rejected_restore.status.success());
    let stderr = cli_error_text(&rejected_restore);
    assert!(stderr.contains("local Branch main"), "{stderr}");
    assert!(
        stderr.contains("is ahead of remote origin/main"),
        "{stderr}"
    );
    assert!(
        stderr.contains("no Branch head or workspace was moved"),
        "{stderr}"
    );
    assert_eq!(
        local_line_head(root, "main").as_deref(),
        Some(local_head.as_str())
    );
    assert_eq!(
        fs::read(root.join("local-only.txt")).unwrap(),
        workspace_before
    );

    let pulled = json_output(root, &["pull", "--branch", "main"]);

    assert_eq!(pulled["relationship"], json!("local_ahead"));
    assert_eq!(pulled["action"], json!("imported_only"));
    assert_eq!(pulled["branch_head_updated"], json!(false));
    assert_eq!(pulled["workspace_restored"], json!(false));
    assert_eq!(
        local_line_head(root, "main").as_deref(),
        Some(local_head.as_str())
    );
    assert_eq!(
        fs::read(root.join("local-only.txt")).unwrap(),
        workspace_before
    );
    handle.join().unwrap();
}

#[test]
fn native_pull_invalid_workspace_option_combinations_exit_during_parsing() {
    let temp = TempDir::new().expect("parser fixture directory");
    for (args, expected) in [
        (vec!["pull", "--merge"], "--restore"),
        (vec!["pull", "--force"], "--restore"),
        (
            vec!["pull", "--merge", "--restore", "--force"],
            "cannot be used with",
        ),
    ] {
        let output = cargo_bin()
            .current_dir(temp.path())
            .args(&args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        let stderr = cli_error_text(&output);
        assert!(stderr.contains(expected), "{args:?}: {stderr}");
    }
}

#[test]
fn native_pull_remote_ahead_fast_forwards_then_equal_is_a_noop() {
    let remote_temp = init_repo("https://example.test");
    let remote_root = remote_temp.path();
    write_file(&remote_root.join("remote-only.txt"), "remote ahead\n");
    let remote_head = seed_snapshot(remote_root, "remote ahead");
    let remote_zstd = zstd_remote_import_fixture_from_repo(remote_root, &remote_head);
    let (base_url, _log, handle) = spawn_remote_import_server("main", &remote_head, remote_zstd);
    let temp = init_repo(&base_url);
    let root = temp.path();
    let workspace_before = fs::read(root.join("src/lib.rs")).unwrap();

    let fast_forward = json_output(root, &["pull", "--branch", "main"]);
    assert_eq!(fast_forward["relationship"], json!("remote_ahead"));
    assert_eq!(fast_forward["action"], json!("fast_forward"));
    assert_eq!(fast_forward["branch_head_updated"], json!(true));
    assert_eq!(
        local_line_head(root, "main").as_deref(),
        Some(remote_head.as_str())
    );
    assert_eq!(fs::read(root.join("src/lib.rs")).unwrap(), workspace_before);
    assert!(!root.join("remote-only.txt").exists());

    let equal = json_output(root, &["pull", "--branch", "main"]);
    assert_eq!(equal["relationship"], json!("equal"));
    assert_eq!(equal["action"], json!("none"));
    assert_eq!(equal["branch_head_updated"], json!(false));
    assert_eq!(equal["imported_commits"], json!(0));
    assert!(!root.join("remote-only.txt").exists());
    handle.join().unwrap();
}

fn check_divergent_pull(cwd: &Path, branch: &str, local: &str, remote: &str, matching: bool) {
    let output = command_output_with_env(cwd, &["pull", "--branch", branch], &[]);
    assert!(!output.status.success());
    let error = cli_error_text(&output);
    assert!(error.contains("have diverged"), "{error}");
    assert!(!error.contains("SNP-"), "{error}");
    assert!(!error.contains("worktree rebase"), "{error}");
    assert!(!error.contains("branch switch"), "{error}");
    let local = public_id(local);
    let remote = public_id(remote);
    assert!(
        error.contains(&format!("ait commit diff {local} {remote}")),
        "{error}"
    );
    json_output(cwd, &["commit", "diff", &local, &remote]);
    if matching {
        assert!(error.contains("RT-1 worktree"), "{error}");
        assert!(
            error.contains(&format!(
                "ait pull --remote origin --branch {branch} --merge --restore"
            )),
            "{error}"
        );
    } else {
        assert!(!error.contains("--merge"), "{error}");
        assert!(error.contains("ait worktree list"), "{error}");
        json_output(cwd, &["worktree", "list"]);
    }
}

#[test]
fn native_pull_divergence_at_root_and_unrelated_task_only_suggests_inspection() {
    let remote = init_repo("https://example.test");
    write_file(&remote.path().join("remote-only.txt"), "remote side\n");
    let remote_head = seed_snapshot(remote.path(), "remote divergent side");
    let packs = zstd_remote_import_fixture_from_repo(remote.path(), &remote_head);
    let (url, _, handle) = spawn_remote_import_server("main", &remote_head, packs);
    let (temp, checkout) = init_worktree_repo(&url);
    let root = temp.path();
    write_file(&root.join("local-only.txt"), "local side\n");
    let head = seed_snapshot(root, "local divergent side");
    let other_head = local_line_head(root, "feature/rt-1");
    let other_file = checkout.join("src/lib.rs");
    let original = fs::read(&other_file).unwrap();
    for cwd in [root, checkout.as_path()] {
        check_divergent_pull(cwd, "main", &head, &remote_head, false);
        let refused = command_output_with_env(
            cwd,
            &["pull", "--branch", "main", "--merge", "--restore"],
            &[],
        );
        assert!(!refused.status.success());
        let reason = cli_error_text(&refused);
        let expected = if cwd == root {
            "requires a managed worktree"
        } else {
            "is not the current branch feature/rt-1"
        };
        assert!(reason.contains(expected), "{reason}");
        assert_eq!(
            local_line_head(root, "main").as_deref(),
            Some(head.as_str())
        );
        assert_eq!(local_line_head(root, "feature/rt-1"), other_head);
        assert_eq!(
            fs::read(root.join("local-only.txt")).unwrap(),
            b"local side\n"
        );
        assert_eq!(fs::read(&other_file).unwrap(), original);
        assert!(!cwd.join("remote-only.txt").exists());
    }
    handle.join().unwrap();
}

#[test]
fn native_pull_merge_creates_ordered_two_parent_snapshot_for_divergence() {
    let remote_temp = init_repo("https://example.test");
    let remote_root = remote_temp.path();
    json_output(remote_root, &["branch", "create", "feature/rt-1"]);
    json_output(
        remote_root,
        &["branch", "switch", "feature/rt-1", "--restore"],
    );
    write_file(&remote_root.join("remote-only.txt"), "remote side\n");
    let remote_head = seed_snapshot(remote_root, "remote clean side");
    let remote_zstd = zstd_remote_import_fixture_from_repo(remote_root, &remote_head);
    let (base_url, _log, handle) =
        spawn_remote_import_server("feature/rt-1", &remote_head, remote_zstd);
    let (temp, worktree) = init_worktree_repo(&base_url);
    let repo_root = temp.path();
    json_output(
        &worktree,
        &[
            "worktree",
            "restore",
            "--commit",
            &public_id(FIXTURE_BASE_SNAPSHOT_ID),
            "--force",
        ],
    );
    write_file(&worktree.join("local-only.txt"), "local side\n");
    let target_head = checkpoint_bound_worktree_fixture(&worktree, "local clean side")
        ["snapshot_id"]
        .as_str()
        .unwrap()
        .to_string();

    check_divergent_pull(repo_root, "feature/rt-1", &target_head, &remote_head, false);
    check_divergent_pull(&worktree, "feature/rt-1", &target_head, &remote_head, true);
    assert_eq!(
        local_line_head(repo_root, "feature/rt-1").as_deref(),
        Some(target_head.as_str())
    );
    assert_eq!(
        fs::read(worktree.join("local-only.txt")).unwrap(),
        b"local side\n"
    );
    assert!(!worktree.join("remote-only.txt").exists());
    let imported = json_output(&worktree, &["commit", "show", &public_id(&remote_head)]);
    assert_eq!(imported["commit_id"], public_id(&remote_head));
    let merge = [
        "pull",
        "--remote",
        "origin",
        "--branch",
        "feature/rt-1",
        "--merge",
        "--restore",
    ];
    let dirty = worktree.join("local-only.txt");
    write_file(&dirty, "unsaved\n");
    let refused = command_output_with_env(&worktree, &merge, &[]);
    assert!(!refused.status.success());
    assert!(cli_error_text(&refused).contains("clean workspace"));
    assert_eq!(fs::read(&dirty).unwrap(), b"unsaved\n");
    assert_eq!(
        local_line_head(repo_root, "feature/rt-1").unwrap(),
        target_head
    );
    write_file(&dirty, "local side\n");
    let pulled = json_output(&worktree, &merge);

    assert_eq!(pulled["relationship"], json!("divergent"));
    assert_eq!(pulled["action"], json!("merged"));
    assert_eq!(pulled["status"], json!("merged"));
    assert_eq!(
        pulled["parent_commit_ids"],
        json!([public_id(&(target_head)), public_id(&(remote_head))])
    );
    let merge_head = pulled["merge_commit_id"].as_str().unwrap();
    assert_eq!(
        local_line_head(repo_root, "feature/rt-1").as_deref(),
        Some(native_id(merge_head).as_str())
    );
    assert!(worktree.join("local-only.txt").exists());
    assert!(worktree.join("remote-only.txt").exists());
    handle.join().unwrap();
}

#[test]
fn native_pull_merge_conflict_is_resumable_without_a_synthetic_source_line() {
    let remote_temp = init_repo("https://example.test");
    let remote_root = remote_temp.path();
    json_output(remote_root, &["branch", "create", "feature/rt-1"]);
    json_output(
        remote_root,
        &["branch", "switch", "feature/rt-1", "--restore"],
    );
    write_file(
        &remote_root.join("src/lib.rs"),
        "pub fn side() -> &'static str { \"remote\" }\n",
    );
    let remote_head = seed_snapshot(remote_root, "remote conflicting side");
    let remote_zstd = zstd_remote_import_fixture_from_repo(remote_root, &remote_head);
    let (base_url, _log, handle) =
        spawn_remote_import_server("feature/rt-1", &remote_head, remote_zstd);
    let (temp, worktree) = init_worktree_repo(&base_url);
    let repo_root = temp.path();
    json_output(
        &worktree,
        &[
            "worktree",
            "restore",
            "--commit",
            FIXTURE_BASE_SNAPSHOT_ID,
            "--force",
        ],
    );
    write_file(
        &worktree.join("src/lib.rs"),
        "pub fn side() -> &'static str { \"local\" }\n",
    );
    let target_head = checkpoint_bound_worktree_fixture(&worktree, "local conflicting side")
        ["snapshot_id"]
        .as_str()
        .unwrap()
        .to_string();

    let pulled = json_output(
        &worktree,
        &["pull", "--branch", "feature/rt-1", "--merge", "--restore"],
    );
    assert_eq!(pulled["action"], json!("merge_conflicted"));
    assert_eq!(pulled["status"], json!("conflicted"));
    assert_eq!(
        local_line_head(repo_root, "feature/rt-1").as_deref(),
        Some(target_head.as_str())
    );
    let metadata = merge_worktree_metadata(&worktree);
    assert_eq!(metadata["merge_source_line"], json!("origin/feature/rt-1"));
    assert!(metadata.get("merge_source_verification_line").is_none());
    assert!(local_line_head(repo_root, "remote/origin/feature/rt-1").is_none());

    write_file(
        &worktree.join("src/lib.rs"),
        "pub fn side() -> &'static str { \"resolved\" }\n",
    );
    let continued = json_output(&worktree, &["branch", "merge", "--continue"]);
    assert_eq!(continued["status"], json!("continued"));
    assert_eq!(
        continued["parent_commit_ids"],
        json!([public_id(&(target_head)), public_id(&(remote_head))])
    );
    handle.join().unwrap();
}
