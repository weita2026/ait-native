#[test]
fn native_tag_namespace_stores_message_and_resolves_snapshot_refs() {
    let (temp, worktree, started) = init_cli_local_draft_worktree_repo("http://127.0.0.1:1");
    let repo_root = temp.path().canonicalize().unwrap();

    let created = json_output(
        &worktree,
        &[
            "tag",
            "create",
            "stable/baseline",
            "--message",
            "known good regression baseline",
        ],
    );
    assert_eq!(created["name"].as_str(), Some("stable/baseline"));
    assert_eq!(
        created["commit_id"].as_str(),
        Some(public_id(FIXTURE_BASE_SNAPSHOT_ID).as_str())
    );
    assert_eq!(
        created["message"].as_str(),
        Some("known good regression baseline")
    );
    assert_eq!(created["source_branch"].as_str(), Some("feature/lt-0001"));

    let tag_path = repo_root.join(".ait/binary-db/tag.bin");
    let tag_bytes = fs::read(&tag_path).unwrap();
    assert_eq!(tag_bytes.len(), 4 + 24);
    assert_eq!(tag_bytes[4], 0);
    let payload = fs::read(repo_root.join(".ait/binary-db/tag_payload.bin")).unwrap();
    assert!(payload
        .windows(b"stable/baseline".len())
        .any(|v| v == b"stable/baseline"));
    assert!(payload
        .windows(b"known good regression baseline".len())
        .any(|v| v == b"known good regression baseline"));
    assert!(!repo_root.join(".ait/refs/tags").exists());

    let shown = json_output(&worktree, &["tag", "show", "stable/baseline"]);
    assert_eq!(
        shown["commit_id"].as_str(),
        Some(public_id(FIXTURE_BASE_SNAPSHOT_ID).as_str())
    );

    let listed = json_output(&worktree, &["tag", "list"]);
    assert_eq!(listed["items"].as_array().unwrap().len(), 1);
    assert_eq!(listed["items"][0]["name"].as_str(), Some("stable/baseline"));

    let snapshot = json_output(&worktree, &["snapshot", "show", "stable/baseline"]);
    assert_eq!(
        snapshot["commit_id"].as_str(),
        Some(public_id(FIXTURE_BASE_SNAPSHOT_ID).as_str())
    );

    write_file(
        &worktree.join("src/lib.rs"),
        "pub fn worktree_version() -> &'static str { \"after baseline\" }\n",
    );
    let next = json_output(
        &worktree,
        &[
            "snapshot",
            "create",
            started["task_id"].as_str().unwrap(),
            "--message",
            "after baseline",
        ],
    );
    let next_snapshot_id = next["commit_id"].as_str().unwrap();
    let diff = json_output(
        &worktree,
        &["snapshot", "diff", "stable/baseline", next_snapshot_id],
    );
    assert_eq!(
        diff_paths(&diff, "modified").as_array().unwrap()[0].as_str(),
        Some("src/lib.rs")
    );

    let duplicate = cargo_bin()
        .current_dir(&worktree)
        .args([
            "tag",
            "create",
            "stable/baseline",
            "--message",
            "duplicate baseline",
        ])
        .output()
        .unwrap();
    assert!(
        !duplicate.status.success(),
        "stdout:\n{}\n\nstderr:\n{}",
        String::from_utf8_lossy(&duplicate.stdout),
        cli_result_contract::messages(&duplicate)
    );
    assert!(cli_result_contract::messages(&duplicate).contains("already exists"));

    let preserved = json_output(&worktree, &["tag", "show", "stable/baseline"]);
    assert_eq!(
        preserved["commit_id"].as_str(),
        Some(public_id(FIXTURE_BASE_SNAPSHOT_ID).as_str())
    );
    assert_eq!(
        preserved["message"].as_str(),
        Some("known good regression baseline")
    );

    let retired_force = cargo_bin()
        .current_dir(&worktree)
        .args([
            "tag",
            "create",
            "stable/baseline",
            "--snapshot",
            next_snapshot_id,
            "--message",
            "updated regression baseline",
            "--force",
        ])
        .output()
        .unwrap();
    assert!(!retired_force.status.success());
    assert!(cli_result_contract::messages(&retired_force).contains("unexpected argument '--force'"));

    let deleted = json_output(&worktree, &["tag", "delete", "stable/baseline"]);
    assert_eq!(deleted["deleted"].as_bool(), Some(true));
    assert_eq!(
        deleted["commit_id"].as_str(),
        Some(public_id(FIXTURE_BASE_SNAPSHOT_ID).as_str())
    );

    let missing = cargo_bin()
        .current_dir(&worktree)
        .args(["tag", "show", "stable/baseline"])
        .output()
        .unwrap();
    assert!(
        !missing.status.success(),
        "stdout:\n{}\n\nstderr:\n{}",
        String::from_utf8_lossy(&missing.stdout),
        cli_result_contract::messages(&missing)
    );
    assert!(cli_result_contract::messages(&missing).contains("Unknown tag"));

    let tombstone = fs::read(&tag_path).unwrap();
    assert_eq!(tombstone.len(), tag_bytes.len());
    assert_eq!(tombstone[4], 128);
    json_output(
        &worktree,
        &[
            "tag",
            "create",
            "stable/baseline",
            "--snapshot",
            FIXTURE_BASE_SNAPSHOT_ID,
            "--message",
            "recreated",
        ],
    );
    let recreated = fs::read(&tag_path).unwrap();
    assert_eq!(recreated.len(), tag_bytes.len());
    assert_eq!(recreated[4], 0);
}

#[test]
fn native_tag_create_requires_single_line_message_and_existing_snapshot() {
    let (base_url, _log, _state, handle) = spawn_fake_remote();
    let temp = init_repo(&base_url);
    let root = temp.path();

    let multiline = cargo_bin()
        .current_dir(root)
        .args([
            "tag",
            "create",
            "stable/bad-message",
            "--message",
            "line one\nline two",
            
        ])
        .output()
        .unwrap();
    assert!(
        !multiline.status.success(),
        "stdout:\n{}\n\nstderr:\n{}",
        String::from_utf8_lossy(&multiline.stdout),
        String::from_utf8_lossy(&multiline.stderr)
    );
    assert!(cli_error_text(&multiline).contains("message must be a single line"));

    let unknown_snapshot = cargo_bin()
        .current_dir(root)
        .args([
            "tag",
            "create",
            "stable/missing",
            "--snapshot",
            "SNP-000000000000",
            "--message",
            "missing snapshot baseline",
            
        ])
        .output()
        .unwrap();
    assert!(
        !unknown_snapshot.status.success(),
        "stdout:\n{}\n\nstderr:\n{}",
        String::from_utf8_lossy(&unknown_snapshot.stdout),
        String::from_utf8_lossy(&unknown_snapshot.stderr)
    );
    assert!(cli_error_text(&unknown_snapshot).contains("Unknown commit"));

    handle.join().unwrap();
}
