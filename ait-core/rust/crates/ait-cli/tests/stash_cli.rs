#[path = "support/cli_binary.rs"]
mod cli_binary;
#[path = "support/cli_result.rs"]
mod result_reader;
use ait_core::json_support::{JsonCodec, JsonValue};
use assert_cmd::prelude::*;
use predicates::prelude::*;
use std::fs;
use std::path::Path;
use std::process::Command;
use tempfile::TempDir;

fn ait_cli() -> Command {
    Command::new(cli_binary::selected(env!("CARGO_BIN_EXE_ait-cli")))
}

fn run_json(root: &Path, args: &[&str]) -> JsonValue {
    let mut command = ait_cli();
    command.current_dir(root).args(args);
    let output = command.output().unwrap();
    cli_binary::capture(&command, &output);
    assert!(
        output.status.success(),
        "{}",
        result_reader::messages(&output)
    );
    result_reader::result(&output);
    JsonCodec::parse_slice_with_error_prefix(&output.stdout, "Invalid stash CLI JSON")
        .map(result_reader::data)
        .unwrap()
}

fn init_authoring_worktree(root: &Path) -> std::path::PathBuf {
    run_json(root, &["init"]);
    run_json(root, &["config", "set", "--sprint", "off"]);
    let started = run_json(
        root,
        &[
            "task",
            "start",
            "--title",
            "fixture authoring",
            "--intent",
            "fixture authoring",
        ],
    );
    assert!(started.get("change").is_none_or(JsonValue::is_null));
    std::path::PathBuf::from(
        started["worktree"]["path"]
            .as_str()
            .expect("task start worktree path"),
    )
}

#[test]
fn native_stash_cli_preserves_the_complete_binary_db_lifecycle() {
    let temp = TempDir::new().unwrap();
    let root = temp.path();
    let worktree = init_authoring_worktree(root);
    let work = worktree.join("work.txt");
    fs::write(&work, "base\n").unwrap();

    let base = run_json(
        worktree.as_path(),
        &["commit", "LT-0001", "--message", "base"],
    );
    let base_commit_id = base["commit_id"].as_str().unwrap().to_string();

    ait_cli()
        .current_dir(&worktree)
        .args(["stash", "save"])
        .assert()
        .failure()
        .stdout(predicate::str::contains(
            "Workspace is already clean; stash save requires local changes to park.",
        ));

    fs::write(&work, "parked\n").unwrap();
    let saved = run_json(
        worktree.as_path(),
        &["stash", "save", "--message", "parked work"],
    );
    let stash_id = saved["stash_id"].as_str().unwrap().to_string();
    assert_eq!(saved["commit_kind"], "stash");
    assert_eq!(saved["workspace_cleared"], true);
    assert_eq!(saved["branch_head_commit_id_before"], base_commit_id);
    assert_eq!(saved["branch_head_commit_id_after"], base_commit_id);
    assert_eq!(fs::read_to_string(&work).unwrap(), "base\n");

    let listed = run_json(worktree.as_path(), &["stash", "list"])["items"].clone();
    assert_eq!(listed.as_array().unwrap().len(), 1);
    assert_eq!(listed[0]["stash_id"], stash_id);
    let shown = run_json(worktree.as_path(), &["stash", "show", &stash_id]);
    assert_eq!(shown["message"], "parked work");

    let applied = run_json(worktree.as_path(), &["stash", "apply", &stash_id]);
    assert_eq!(applied["applied"], true);
    assert_eq!(applied["dropped"], false);
    assert_eq!(fs::read_to_string(&work).unwrap(), "parked\n");
    assert_eq!(
        run_json(worktree.as_path(), &["stash", "list",])["items"]
            .clone()
            .as_array()
            .unwrap()
            .len(),
        1
    );

    ait_cli()
        .current_dir(&worktree)
        .args(["stash", "pop", &stash_id])
        .assert()
        .failure()
        .stdout(predicate::str::contains("--force"));
    let popped = run_json(worktree.as_path(), &["stash", "pop", &stash_id, "--force"]);
    assert_eq!(popped["applied"], true);
    assert_eq!(popped["dropped"], true);
    assert!(run_json(worktree.as_path(), &["stash", "list",])["items"]
        .clone()
        .as_array()
        .unwrap()
        .is_empty());

    let second = run_json(
        worktree.as_path(),
        &[
            "stash",
            "save",
            "--message",
            "drop only",
            "--keep-workspace",
        ],
    );
    let second_id = second["stash_id"].as_str().unwrap();
    assert_eq!(second["workspace_cleared"], false);
    assert_eq!(fs::read_to_string(&work).unwrap(), "parked\n");
    let dropped = run_json(worktree.as_path(), &["stash", "drop", second_id]);
    assert_eq!(dropped["dropped"], true);
    assert!(run_json(worktree.as_path(), &["stash", "list",])["items"]
        .clone()
        .as_array()
        .unwrap()
        .is_empty());
    assert_eq!(fs::read_to_string(&work).unwrap(), "parked\n");

    assert!(root.join(".ait/binary-db/stash.bin").exists());
}

#[test]
fn native_stash_cli_rejects_cross_branch_restore_without_mutation() {
    let temp = TempDir::new().unwrap();
    let root = temp.path();
    let worktree = init_authoring_worktree(root);
    let work = worktree.join("work.txt");
    fs::write(&work, "base\n").unwrap();

    let base = run_json(
        worktree.as_path(),
        &["commit", "LT-0001", "--message", "base"],
    );
    let base_commit_id = base["commit_id"].as_str().unwrap().to_string();
    let task_branch = run_json(worktree.as_path(), &["status"])["current_branch"]
        .as_str()
        .unwrap()
        .to_string();

    fs::write(&work, "parked on main\n").unwrap();
    let saved = run_json(
        worktree.as_path(),
        &["stash", "save", "--message", "main WIP"],
    );
    let stash_id = saved["stash_id"].as_str().unwrap().to_string();

    run_json(
        worktree.as_path(),
        &["branch", "create", "feature/other", "--switch"],
    );
    fs::write(&work, "dirty on feature/other\n").unwrap();

    for (operation, force) in [
        ("apply", false),
        ("apply", true),
        ("pop", false),
        ("pop", true),
    ] {
        let mut args = vec!["stash", operation, stash_id.as_str()];
        if force {
            args.push("--force");
        }
        let output = ait_cli()
            .current_dir(&worktree)
            .args(&args)
            .assert()
            .code(1)
            .get_output()
            .clone();
        let error = result_reader::error_text(&output);
        assert!(
            error.contains(&format!("Cannot {operation} stash {stash_id}")),
            "{error}"
        );
        assert!(
            error.contains(&format!("saved from branch {task_branch}")),
            "{error}"
        );
        assert!(error.contains("current branch is feature/other"), "{error}");
        assert!(!error.contains("ait worktree restore"), "{error}");
        assert!(error.contains("--force only overwrites"), "{error}");

        assert_eq!(
            fs::read_to_string(&work).unwrap(),
            "dirty on feature/other\n"
        );
        let status = run_json(worktree.as_path(), &["status"]);
        assert_eq!(status["current_branch"], "feature/other");
        let current_branch = run_json(worktree.as_path(), &["branch", "show", "feature/other"]);
        assert_eq!(current_branch["head_commit_id"], base_commit_id);
        let source_branch = run_json(worktree.as_path(), &["branch", "show", &task_branch]);
        assert_eq!(source_branch["head_commit_id"], base_commit_id);
        let stashes = run_json(worktree.as_path(), &["stash", "list"])["items"].clone();
        assert_eq!(stashes.as_array().unwrap().len(), 1);
        assert_eq!(stashes[0]["stash_id"], stash_id);
    }
}

#[test]
fn native_stash_cli_help_and_missing_errors_are_self_owned() {
    ait_cli()
        .args(["stash", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("save"))
        .stdout(predicate::str::contains("list"))
        .stdout(predicate::str::contains("show"))
        .stdout(predicate::str::contains("apply"))
        .stdout(predicate::str::contains("pop"))
        .stdout(predicate::str::contains("drop"));

    let temp = TempDir::new().unwrap();
    run_json(temp.path(), &["init"]);
    ait_cli()
        .current_dir(temp.path())
        .args(["stash", "show", "STH-MISSING"])
        .assert()
        .failure()
        .stdout(predicate::str::contains("Unknown stash: STH-MISSING"));
}

#[test]
fn closed_task_stash_guides_selected_recovery_without_dropping_or_moving_heads() {
    let temp = TempDir::new().unwrap();
    let root = temp.path();
    let worktree = init_authoring_worktree(root);
    let file = worktree.join("work.txt");
    fs::write(&file, "base\n").unwrap();
    run_json(&worktree, &["commit", "LT-0001", "--message", "base"]);
    fs::write(&file, "parked\n").unwrap();
    let saved = run_json(&worktree, &["stash", "save"]);
    let id = saved["stash_id"].as_str().unwrap();
    let commit = saved["commit_id"].as_str().unwrap();
    let finish = run_json(&worktree, &["task", "finish", "LT-0001", "--local"]);
    assert_eq!(finish["bound_worktree_cleanup"]["status"], "removed");
    assert_eq!(finish["bound_branch_closeout"]["status"], "archived");
    assert!(!worktree.exists());

    let branches = run_json(root, &["branch", "list", "--all"]);
    let shown = run_json(root, &["stash", "show", id]);
    assert_eq!(shown["commit_id"], commit);
    assert_eq!(run_json(root, &["stash", "list"])["items"][0], shown);
    let restore = format!("ait worktree restore --commit {commit} --path <repo-relative-path>");
    for (op, force) in [("apply", false), ("pop", false), ("pop", true)] {
        let mut command = ait_cli();
        command.current_dir(root).args(["stash", op, id]);
        if force {
            command.arg("--force");
        }
        let rejected = command.assert().failure();
        let error = result_reader::error_text(rejected.get_output());
        for expected in [
            format!("ait stash {op}"),
            "requires a task-bound worktree".to_string(),
            format!("ait stash show {id}"),
            format!("{restore} --dry-run"),
            format!("`{restore}`"),
        ] {
            assert!(error.contains(&expected), "{error}");
        }
        assert!(!error.contains("Switch to branch"), "{error}");
    }
    let work = root.join("work.txt");
    let outside = root.join("outside.txt");
    fs::write(&outside, "untouched\n").unwrap();
    let args = [
        "worktree", "restore", "--commit", commit, "--path", "work.txt",
    ];
    let preview = run_json(root, &[&args[..], &["--dry-run"]].concat());
    assert_eq!(preview["applied"], false);
    assert_eq!(preview["plan"]["write_paths"][0], "work.txt");
    assert_eq!(fs::read(&work).unwrap(), b"base\n");
    assert_eq!(run_json(root, &args)["applied"], true);
    assert_eq!(fs::read(&work).unwrap(), b"parked\n");
    fs::write(&work, "local edit\n").unwrap();
    ait_cli().current_dir(root).args(args).assert().failure();
    assert_eq!(fs::read(&work).unwrap(), b"local edit\n");
    assert_eq!(fs::read(&outside).unwrap(), b"untouched\n");
    assert_eq!(run_json(root, &["branch", "list", "--all"]), branches);
    assert_eq!(run_json(root, &["stash", "show", id]), shown);
    assert!(!worktree.exists());
}
