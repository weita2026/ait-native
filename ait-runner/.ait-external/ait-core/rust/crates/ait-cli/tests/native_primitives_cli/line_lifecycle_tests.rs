fn init_plain_line_lifecycle_repo() -> TempDir {
    let temp = TempDir::new().expect("line lifecycle temp repo");
    write_file(
        &temp.path().join("src/lib.rs"),
        "pub fn line_lifecycle_fixture() -> &'static str { \"ready\" }\n",
    );
    json_output(temp.path(), &["init", ]);
    seed_snapshot_payload(temp.path(), "line lifecycle base");
    temp
}

fn failed_cli(root: &Path, args: &[&str]) -> String {
    let output = command_output_with_env(root, args, &[]);
    assert!(
        !output.status.success(),
        "command unexpectedly succeeded: {:?}\nstdout:\n{}",
        args,
        String::from_utf8_lossy(&output.stdout)
    );
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

#[test]
fn native_line_rename_preserves_identity_and_updates_default_current_pointers() {
    let temp = init_plain_line_lifecycle_repo();
    let root = temp.path();
    let before = json_output(root, &["line", "show", "main", ]);
    let line_id = before["branch_id"].as_str().expect("stable line id");
    let head = before["head_commit_id"].clone();

    let renamed = json_output(root, &["line", "rename", "main", "trunk", ]);
    assert_eq!(renamed["native_contract"], json!("line-lifecycle/v1"));
    assert_eq!(renamed["branch_id"], json!(line_id));
    assert_eq!(renamed["old_branch_name"], json!("main"));
    assert_eq!(renamed["new_branch_name"], json!("trunk"));
    assert_eq!(renamed["head_commit_id"], head);

    let after = json_output(root, &["line", "show", "trunk", ]);
    assert_eq!(after["branch_id"], json!(line_id));
    let config = parse_json_file(root.join(".ait/config.json"));
    assert_eq!(config["default_line"], json!("trunk"));
    assert_eq!(config["default_line_id"], json!(line_id));
    assert_eq!(config["current_line"], json!("trunk"));
    assert_eq!(config["current_line_id"], json!(line_id));
    assert!(failed_cli(root, &["line", "show", "main", ]).contains("Unknown branch"));
    assert!(!root.join(".ait/line-lifecycle-transaction.json").exists());
}

#[test]
fn native_line_rename_reconciles_bound_worktree_and_rejects_collisions() {
    let (base_url, _log, _state, handle) = spawn_fake_remote();
    let (temp, worktree) = init_worktree_repo(&base_url);
    let root = temp.path();
    let before = json_output(&worktree, &["line", "show", "feature/rt-1", ]);
    let line_id = before["branch_id"].as_str().unwrap().to_string();
    let active_change = failed_cli(&worktree, &["line", "rename", "main", "trunk", ]);
    assert!(
        active_change.contains("active Change(s)"),
        "{active_change}"
    );
    seed_binary_line(root, "occupied", FIXTURE_BASE_SNAPSHOT_ID);

    let collision = failed_cli(
        &worktree,
        &["line", "rename", "feature/rt-1", "occupied", ],
    );
    assert!(collision.contains("Branch already exists: occupied"));
    assert_eq!(
        json_output(&worktree, &["line", "show", "feature/rt-1", ])["branch_id"],
        json!(line_id)
    );

    let renamed = json_output(
        &worktree,
        &[
            "line",
            "rename",
            "feature/rt-1",
            "feature/renamed",
            
        ],
    );
    assert_eq!(renamed["branch_id"], json!(line_id));
    let marker = parse_json_file(worktree.join(".ait-worktree.json"));
    assert_eq!(marker["current_line"], json!("feature/renamed"));
    assert_eq!(marker["current_line_id"], json!(line_id));
    let registry = parse_json_file(root.join(".ait/worktrees/rt-1.json"));
    assert_eq!(registry["line_name"], json!("feature/renamed"));
    assert_eq!(registry["line_id"], json!(line_id));
    assert_eq!(
        json_output(&worktree, &["line", "show", "feature/renamed", ])["branch_id"],
        json!(line_id)
    );

    handle.join().unwrap();
}

#[test]
fn native_line_delete_tombstones_ref_preserves_snapshot_and_changes_identity_on_reuse() {
    let temp = init_plain_line_lifecycle_repo();
    let root = temp.path();
    let main = json_output(root, &["line", "show", "main", ]);
    let head = main["head_commit_id"].as_str().unwrap();
    let created = json_output(
        root,
        &[
            "line",
            "create",
            "topic/dead",
            "--from-snapshot",
            head,
            
        ],
    );
    let old_line_id = created["branch_id"].as_str().unwrap().to_string();

    let deleted = json_output(root, &["line", "delete", "topic/dead", "--yes", ]);
    assert_eq!(deleted["branch_id"], json!(old_line_id));
    assert_eq!(deleted["status"], json!("deleted"));
    assert_eq!(deleted["history_preserved"], json!(true));
    assert_eq!(deleted["tombstone"], json!(true));
    assert_eq!(deleted["commits_deleted"], json!(0));
    assert!(failed_cli(root, &["line", "show", "topic/dead", ]).contains("Unknown branch"));
    assert_eq!(
        json_output(root, &["snapshot", "show", head, ])["commit_id"],
        json!(head)
    );

    let recreated = json_output(
        root,
        &[
            "line",
            "create",
            "topic/dead",
            "--from-snapshot",
            head,
            
        ],
    );
    assert_ne!(recreated["branch_id"], json!(old_line_id));
    assert_eq!(recreated["head_commit_id"], json!(head));
}

#[test]
fn native_line_delete_rejects_default_current_protected_bound_and_unique_history() {
    let temp = init_plain_line_lifecycle_repo();
    let root = temp.path();
    assert!(
        failed_cli(root, &["line", "delete", "main", "--yes", ])
            .contains("Default branch main cannot be deleted")
    );

    let head = json_output(root, &["line", "show", "main", ])["head_commit_id"]
        .as_str()
        .unwrap()
        .to_string();
    json_output(
        root,
        &[
            "line",
            "create",
            "review/protected",
            "--from-snapshot",
            &head,
            
        ],
    );
    assert!(failed_cli(
        root,
        &["line", "delete", "review/protected", "--yes", ]
    )
    .contains("Protected review branch"));

    json_output(
        root,
        &[
            "line",
            "create",
            "topic/current",
            "--from-snapshot",
            &head,
            "--switch",
            
        ],
    );
    assert!(failed_cli(
        root,
        &["line", "delete", "topic/current", "--yes", ]
    )
    .contains("Current branch topic/current cannot be deleted"));
    json_output(root, &["line", "switch", "main", ]);

    json_output(
        root,
        &[
            "line",
            "create",
            "topic/bound",
            "--from-snapshot",
            &head,
            
        ],
    );
    let bound_worktree = root.join("bound-worktree");
    fs::create_dir_all(&bound_worktree).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(root.join(".ait"), bound_worktree.join(".ait")).unwrap();
    write_file(
        &bound_worktree.join(".ait-worktree.json"),
        &format!(
            "{{\n  \"current_line\": \"topic/bound\",\n  \"repo_root\": \"{}\",\n  \"workspace_root\": \"{}\",\n  \"worktree_name\": \"bound-worktree\"\n}}\n",
            root.display(),
            bound_worktree.display()
        ),
    );
    write_file(
        &root.join(".ait/worktrees/bound-worktree.json"),
        &format!(
            "{{\n  \"name\": \"bound-worktree\",\n  \"path\": \"{}\",\n  \"repo_root\": \"{}\",\n  \"line_name\": \"topic/bound\",\n  \"rebase_state\": \"idle\",\n  \"merge_state\": \"idle\",\n  \"created_at\": \"2026-07-19T00:00:00Z\",\n  \"auto_created_for_task\": false\n}}\n",
            bound_worktree.display(),
            root.display()
        ),
    );
    let bound = failed_cli(root, &["line", "delete", "topic/bound", "--yes", ]);
    assert!(bound.contains("still bound"), "{bound}");

    json_output(
        root,
        &[
            "line",
            "create",
            "topic/unique",
            "--from-snapshot",
            &head,
            "--switch",
            
        ],
    );
    write_file(&root.join("unique-only.txt"), "unique history\n");
    seed_snapshot_payload(root, "unique line history");
    json_output(root, &["line", "switch", "main", ]);
    let unique = failed_cli(root, &["line", "delete", "topic/unique", "--yes", ]);
    assert!(
        unique.contains("unique history that is not verified"),
        "{unique}"
    );
}

#[test]
fn native_line_cleanup_text_groups_protection_and_bounds_representative_rows() {
    let temp = init_repo("https://example.test");
    let root = temp.path();
    for index in 0..25 {
        let line_name = format!("topic/manual-{index:02}");
        json_output(root, &["line", "create", &line_name]);
    }

    let output = command_output_with_env(
        root,
        &["line", "cleanup", "--idle-for", "1m", "--include-protected"],
        &[],
    );
    assert!(output.status.success());
    let data = cli_result_contract::output_data(&output);
    assert_eq!(data["applied"], false);
    assert_eq!(data["candidate_count"], 0);
    assert!(data["protected_count"].as_u64().unwrap() >= 25);
    assert!(data["protected"]
        .as_array()
        .unwrap()
        .iter()
        .any(|line| line["protected_reason"] == "line lifecycle is manual_only"));
    let bounded = json_output(root, &["line", "cleanup", "--idle-for", "1m"]);
    assert_eq!(bounded["applied"], false);
    assert_eq!(bounded["candidate_count"], data["candidate_count"]);
    assert_eq!(bounded["protected_count"], data["protected_count"]);
}

#[test]
fn native_line_cleanup_previews_by_default_and_requires_yes_to_archive() {
    let temp = init_plain_line_lifecycle_repo();
    let root = temp.path();
    let head = json_output(root, &["line", "show", "main", ])["head_commit_id"]
        .as_str()
        .unwrap()
        .to_string();
    seed_binary_line(root, "wip/idle-a", &head);
    seed_binary_line(root, "wip/idle-b", &head);

    let preview = json_output(
        root,
        &[
            "line",
            "cleanup",
            "--idle-for",
            "7d",
            "--kind",
            "wip",
            "--limit",
            "1",
            "--include-protected",
            
        ],
    );
    assert_eq!(preview["mode"], json!("preview"));
    assert_eq!(preview["applied"], json!(false));
    assert_eq!(preview["idle_for"], json!("7d"));
    assert_eq!(preview["cleanup_kind"], json!("wip"));
    assert_eq!(preview["candidate_count"], json!(2));
    assert_eq!(preview["planned_count"], json!(1));
    assert_eq!(preview["archived_count"], json!(0));
    assert!(preview["protected_count"].as_u64().unwrap() >= 1);
    assert_eq!(
        json_output(root, &["line", "show", "wip/idle-a", ])["status"],
        json!("active")
    );

    let applied = json_output(
        root,
        &[
            "line",
            "cleanup",
            "--idle-for",
            "7d",
            "--kind",
            "wip",
            "--limit",
            "1",
            "--yes",
            
        ],
    );
    assert_eq!(applied["mode"], json!("applied"));
    assert_eq!(applied["applied"], json!(true));
    assert_eq!(applied["archived_count"], json!(1));
    assert_eq!(
        json_output(root, &["line", "show", "wip/idle-a", ])["status"],
        json!("archived")
    );
    assert_eq!(
        json_output(root, &["line", "show", "wip/idle-b", ])["status"],
        json!("active")
    );
}

#[test]
fn native_line_removed_options_fail_before_authority_mutation() {
    let temp = init_plain_line_lifecycle_repo();
    let root = temp.path();
    let before = json_output(root, &["line", "list", "--all", ])["items"].clone();

    for args in [
        vec!["line", "cleanup-candidates"],
        vec!["line", "cleanup", "--older-than", "7d"],
        vec!["line", "cleanup", "--dry-run"],
        vec!["line", "create", "topic/removed", "--restore"],
        vec!["line", "create", "topic/removed", "--force"],
        vec!["line", "merge", "main", "--into", "main"],
    ] {
        let error = failed_cli(root, &args);
        assert!(
            error.contains("unrecognized subcommand") || error.contains("unexpected argument"),
            "{args:?}: {error}"
        );
    }

    for args in [
        vec!["line", "cleanup", "--idle-for", "0d", ],
        vec!["line", "cleanup", "--idle-for=-1d", ],
        vec!["line", "cleanup", "--limit", "0", ],
    ] {
        let error = failed_cli(root, &args);
        assert!(error.contains("greater than zero"), "{args:?}: {error}");
    }
    let malformed = failed_cli(root, &["line", "cleanup", "--idle-for", "7天", ]);
    assert!(malformed.contains("must look like"), "{malformed}");
    let overflow = failed_cli(
        root,
        &[
            "line",
            "cleanup",
            "--idle-for",
            "9223372036854775807d",
            
        ],
    );
    assert!(overflow.contains("supported duration range"), "{overflow}");

    assert_eq!(
        json_output(root, &["line", "list", "--all", ])["items"].clone(),
        before
    );
}

#[test]
fn native_line_help_exposes_the_compact_creation_merge_and_cleanup_contract() {
    let temp = init_plain_line_lifecycle_repo();
    let root = temp.path();

    let help = |args: &[&str]| {
        let output = command_output_with_env(root, args, &[]);
        assert!(output.status.success(), "help failed for {args:?}");
        let result = cli_result_contract::result(&output);
        assert_eq!(result["command"], "help");
        result["data"].clone()
    };
    let branch = help(&["line", "--help"]);
    assert_eq!(branch["target_path"], json!(["branch"]));
    let children = branch["children"].as_array().unwrap();
    assert!(children.iter().any(|child| child["name"] == "cleanup"));
    assert!(!children.iter().any(|child| child["name"] == "cleanup-candidates"));
    for (command, required, forbidden) in [
        ("create", &["from-commit", "switch"][..], &["restore", "force"][..]),
        ("merge", &["continue", "abort"][..], &["into"][..]),
        ("cleanup", &["idle-for", "kind", "limit", "include-protected", "all", "yes"][..], &["older-than", "dry-run"][..]),
    ] {
        let data = help(&["line", command, "--help"]);
        assert_eq!(data["target_path"], json!(["branch", command]));
        let arguments = data["arguments"].as_array().unwrap();
        let has_option = |name: &str| arguments.iter().any(|arg| arg["long"] == name);
        for option in required {
            assert!(has_option(option), "missing {option}: {data}");
        }
        for option in forbidden.iter().chain(&["json", "full", "include-text"]) {
            assert!(!has_option(option), "unexpected {option}: {data}");
        }
    }
}
