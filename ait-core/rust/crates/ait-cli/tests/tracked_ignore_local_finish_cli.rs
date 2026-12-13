#[path = "support/cli_binary.rs"]
mod cli_binary;
#[path = "support/cli_result.rs"]
mod cli_result;
#[path = "support/native_home.rs"]
mod native_home;
#[path = "support/workflow_repository.rs"]
mod workflow_repository;

use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn attempt(root: &Path, args: &[&str]) -> (bool, Value) {
    let mut command = Command::new(cli_binary::selected(env!("CARGO_BIN_EXE_ait-cli")));
    command
        .current_dir(root)
        .args(args)
        .env("CODEX_HOME", native_home::path())
        .env_remove("AIT_REPO_ROOT");
    let output = command.output().unwrap();
    cli_binary::capture(&command, &output);
    let result = cli_result::result(&output);
    (output.status.success(), result)
}

fn cli(root: &Path, args: &[&str]) -> Value {
    let (success, result) = attempt(root, args);
    assert!(success, "{args:?}: {result}");
    assert_eq!(result["outcome"], "ok", "{result}");
    result["data"].clone()
}

fn start(root: &Path, edit: &Path, title: &str) -> (String, PathBuf) {
    let result = cli(
        root,
        &[
            "task",
            "start",
            "--local",
            "--title",
            title,
            "--intent",
            "Verify tracked ignore preservation",
            "--edit-root",
            edit.to_str().unwrap(),
        ],
    );
    (
        result["task_id"].as_str().unwrap().into(),
        PathBuf::from(result["worktree"]["path"].as_str().unwrap()),
    )
}

fn initialize(root: &Path) {
    if workflow_repository::has_cli_override() {
        cli(root, &["init"]);
    } else {
        workflow_repository::initialize(root).unwrap();
    }
    cli(
        root,
        &[
            "config",
            "set",
            "--sprint",
            "off",
            "--agent-teams",
            "disabled",
            "--default-author-mode",
            "ai_only_experimental",
            "--task-review",
            "automatic",
            "--user-name",
            "Ignore regression",
            "--user-email",
            "ignore@example.test",
        ],
    );
}

fn exercise(rule: &str, tracked: &str, explicit_commit: bool) {
    let temp = tempfile::tempdir().unwrap();
    let parent = temp.path().canonicalize().unwrap();
    let root = parent.join("repo");
    fs::create_dir(&root).unwrap();
    initialize(&root);
    let (seed, seed_edit) = start(&root, &parent.join("seed"), "Seed tracked content");
    fs::create_dir_all(seed_edit.join(tracked).parent().unwrap()).unwrap();
    fs::write(seed_edit.join(tracked), "baseline tracked\n").unwrap();
    fs::write(seed_edit.join("unchanged.txt"), "unchanged tracked\n").unwrap();
    fs::write(
        seed_edit.join("delete.txt"),
        "deliberate deletion control\n",
    )
    .unwrap();
    fs::write(seed_edit.join(".aitignore"), "# baseline\n").unwrap();
    cli(
        &seed_edit,
        &[
            "task",
            "finish",
            &seed,
            "--local",
            "--message",
            "Seed baseline",
        ],
    );

    let (task, edit) = start(&root, &parent.join("change"), "Change ignore rules");
    let rules = format!("{rule}\nunchanged.txt\nnew-ignored.txt\nnew-ignored-dir/\n");
    fs::write(edit.join(".aitignore"), &rules).unwrap();
    fs::write(edit.join(tracked), "updated tracked\n").unwrap();
    fs::remove_file(edit.join("delete.txt")).unwrap();
    fs::write(edit.join("new-ignored.txt"), "new excluded content\n").unwrap();
    fs::create_dir(edit.join("new-ignored-dir")).unwrap();
    fs::write(edit.join("new-ignored-dir/file.txt"), "also excluded\n").unwrap();
    fs::write(edit.join("visible.txt"), "new visible content\n").unwrap();
    let status = cli(&edit, &["status"]);
    assert_eq!(status["workspace_dirty"], true, "{status}");
    assert!(
        status["workspace_changed_paths_sample"]
            .as_array()
            .unwrap()
            .iter()
            .any(|path| path == tracked),
        "tracked change missing from status: {status}"
    );
    let captured = explicit_commit.then(|| {
        cli(
            &edit,
            &["commit", &task, "--message", "Capture ignore change"],
        )
    });
    let finish = if explicit_commit {
        cli(&edit, &["task", "finish", &task, "--local"])
    } else {
        cli(
            &edit,
            &[
                "task",
                "finish",
                &task,
                "--local",
                "--message",
                "Finish ignore change",
            ],
        )
    };
    let commit = finish["result_commit_id"].as_str().unwrap();
    if let Some(captured) = captured {
        assert_eq!(captured["commit_id"], commit);
    }
    let shown = cli(&root, &["commit", "show", commit, "--files"]);
    let files = shown["files"].as_array().unwrap();
    for path in [tracked, "unchanged.txt", ".aitignore", "visible.txt"] {
        assert!(
            files.iter().any(|row| row["path"] == path),
            "missing {path}: {shown}"
        );
    }
    for path in ["delete.txt", "new-ignored.txt", "new-ignored-dir/file.txt"] {
        assert!(
            !files.iter().any(|row| row["path"] == path),
            "unexpected {path}: {shown}"
        );
        assert!(!root.join(path).exists(), "unexpected materialized {path}");
    }
    assert_eq!(
        fs::read_to_string(root.join(tracked)).unwrap(),
        "updated tracked\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("unchanged.txt")).unwrap(),
        "unchanged tracked\n"
    );
    assert_eq!(fs::read_to_string(root.join(".aitignore")).unwrap(), rules);
    assert_eq!(
        fs::read_to_string(root.join("visible.txt")).unwrap(),
        "new visible content\n"
    );
    assert!(
        !edit.exists(),
        "successful finish must clean the owned worktree"
    );

    let (_next, next_edit) = start(
        &root,
        &parent.join("next"),
        "Verify successor materialization",
    );
    assert_eq!(
        fs::read_to_string(next_edit.join(tracked)).unwrap(),
        "updated tracked\n"
    );
    assert_eq!(
        fs::read_to_string(next_edit.join(".aitignore")).unwrap(),
        rules
    );
}

#[test]
fn recursive_glob_excludes_new_files_at_root_nested_and_deep_paths() {
    let temp = tempfile::tempdir().unwrap();
    let parent = temp.path().canonicalize().unwrap();
    let root = parent.join("repo");
    fs::create_dir(&root).unwrap();
    initialize(&root);
    let (task, edit) = start(&root, &parent.join("change"), "Check recursive ignores");
    fs::write(edit.join(".aitignore"), "**/temp\n").unwrap();
    for path in ["temp", "one/temp", "one/two/temp"] {
        fs::create_dir_all(edit.join(path).parent().unwrap()).unwrap();
        fs::write(edit.join(path), "new ignored\n").unwrap();
    }
    fs::write(edit.join("keep.txt"), "new visible\n").unwrap();
    let status = cli(&edit, &["status"]);
    assert_eq!(
        status["workspace_changed_paths_sample"],
        serde_json::json!([".aitignore", "keep.txt"])
    );
    let captured = cli(
        &edit,
        &["commit", &task, "--message", "Capture visible files"],
    );
    let commit = captured["commit_id"].as_str().unwrap();
    let shown = cli(&edit, &["commit", "show", commit, "--files"]);
    let files = shown["files"].as_array().unwrap();
    for path in ["temp", "one/temp", "one/two/temp"] {
        assert!(!files.iter().any(|row| row["path"] == path), "{shown}");
    }
    assert!(files.iter().any(|row| row["path"] == "keep.txt"), "{shown}");
    cli(&edit, &["task", "finish", &task, "--local"]);
    assert_eq!(
        fs::read_to_string(root.join("keep.txt")).unwrap(),
        "new visible\n"
    );
    assert!(!edit.exists());
}

#[test]
fn tracked_files_survive_new_recursive_ignore_rules_through_capture_and_finish() {
    for path in ["temp", "one/temp", "one/two/temp"] {
        exercise("**/temp", path, true);
    }
}

#[test]
fn tracked_file_survives_direct_ignore_before_and_after_explicit_commit() {
    for explicit in [false, true] {
        exercise("tracked.txt", "tracked.txt", explicit);
    }
}

#[test]
fn tracked_file_survives_containing_directory_ignore_before_and_after_explicit_commit() {
    for explicit in [false, true] {
        exercise("tracked-dir/", "tracked-dir/nested/kept.txt", explicit);
    }
}

#[test]
fn tracked_ignore_file_can_exclude_itself_before_and_after_explicit_commit() {
    for explicit in [false, true] {
        exercise(".aitignore\ntracked.txt", "tracked.txt", explicit);
    }
}

fn finish(edit: &Path, task: &str, message: &str) -> String {
    cli(
        edit,
        &["task", "finish", task, "--local", "--message", message],
    )["result_commit_id"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[test]
fn restore_rejects_ignored_directory_destinations_before_any_writes_and_can_retry() {
    let temp = tempfile::tempdir().unwrap();
    let parent = temp.path().canonicalize().unwrap();
    let root = parent.join("repo");
    fs::create_dir(&root).unwrap();
    initialize(&root);
    let (task, edit) = start(&root, &parent.join("seed"), "Seed restore target");
    fs::write(edit.join("a.txt"), "old\n").unwrap();
    fs::write(edit.join("z.txt"), "tracked\n").unwrap();
    fs::write(edit.join(".aitignore"), "# seed\n").unwrap();
    finish(&edit, &task, "Seed files");
    let (task, edit) = start(&root, &parent.join("ignore"), "Ignore tracked target");
    fs::write(edit.join(".aitignore"), "z.txt\n").unwrap();
    let target = finish(&edit, &task, "Ignore target");
    let (task, edit) = start(&root, &parent.join("delete"), "Remove tracked target");
    fs::write(edit.join("a.txt"), "new\n").unwrap();
    fs::remove_file(edit.join("z.txt")).unwrap();
    finish(&edit, &task, "Remove target");
    let (_task, edit) = start(&root, &parent.join("restore"), "Check directory conflict");
    fs::create_dir(edit.join("z.txt")).unwrap();
    fs::write(edit.join("z.txt/draft"), "local draft\n").unwrap();
    let preview = cli(
        &edit,
        &["worktree", "restore", "--commit", &target, "--dry-run"],
    );
    assert_eq!(fs::read(edit.join("a.txt")).unwrap(), b"new\n");
    assert_eq!(
        fs::read(edit.join("z.txt/draft")).unwrap(),
        b"local draft\n"
    );
    for force in [false, true] {
        let mut args = vec!["worktree", "restore", "--commit", &target];
        if force {
            args.push("--force");
        }
        let (success, rejection) = attempt(&edit, &args);
        assert!(!success, "{rejection}");
        assert!(rejection.to_string().contains("z.txt"), "{rejection}");
        assert_eq!(fs::read(edit.join("a.txt")).unwrap(), b"new\n");
        assert_eq!(
            fs::read(edit.join("z.txt/draft")).unwrap(),
            b"local draft\n"
        );
    }
    assert_eq!(preview["would_overwrite_workspace_changes"], true);
    assert_eq!(preview["dirty_target_paths"], serde_json::json!(["z.txt"]));
    assert_eq!(preview["applied"], false);
    fs::remove_file(edit.join("z.txt/draft")).unwrap();
    fs::remove_dir(edit.join("z.txt")).unwrap();
    let retry = cli(&edit, &["worktree", "restore", "--commit", &target]);
    assert_eq!(retry["applied"], true);
    assert_eq!(fs::read(edit.join("a.txt")).unwrap(), b"old\n");
    assert_eq!(fs::read(edit.join("z.txt")).unwrap(), b"tracked\n");
}

#[test]
fn restore_keeps_planned_file_directory_transitions() {
    let temp = tempfile::tempdir().unwrap();
    let parent = temp.path().canonicalize().unwrap();
    let root = parent.join("repo");
    fs::create_dir(&root).unwrap();
    initialize(&root);
    let (task, edit) = start(
        &root,
        &parent.join("restore"),
        "Restore planned transitions",
    );
    fs::write(edit.join("node"), "file bytes\n").unwrap();
    let file_target = cli(&edit, &["commit", &task, "--message", "Seed file"])["commit_id"]
        .as_str()
        .unwrap()
        .to_owned();
    fs::remove_file(edit.join("node")).unwrap();
    fs::create_dir(edit.join("node")).unwrap();
    fs::write(edit.join("node/child"), "child bytes\n").unwrap();
    let directory_target = cli(&edit, &["commit", &task, "--message", "Seed directory"])
        ["commit_id"]
        .as_str()
        .unwrap()
        .to_owned();
    for target in [&file_target, &directory_target] {
        let preview = cli(
            &edit,
            &["worktree", "restore", "--commit", target, "--dry-run"],
        );
        assert_eq!(preview["would_overwrite_workspace_changes"], false);
        let restored = cli(&edit, &["worktree", "restore", "--commit", target]);
        assert_eq!(restored["applied"], true);
        if target == &file_target {
            assert_eq!(fs::read(edit.join("node")).unwrap(), b"file bytes\n");
        } else {
            assert_eq!(fs::read(edit.join("node/child")).unwrap(), b"child bytes\n");
        }
        cli(
            &edit,
            &["commit", &task, "--message", "Capture restored state"],
        );
    }
}

#[cfg(unix)]
#[test]
fn restore_distinguishes_physical_names_from_planned_removal_paths() {
    #[cfg(target_os = "linux")]
    use std::ffi::OsStr;
    #[cfg(target_os = "linux")]
    use std::os::unix::ffi::OsStrExt;

    for (tracked_relative, draft_relative) in [
        ("dir/kept", PathBuf::from(r"dir\kept")),
        // macOS rejects non-UTF-8 names; exercise them on Linux.
        #[cfg(target_os = "linux")]
        (
            "dir/kept\u{fffd}",
            PathBuf::from("dir").join(OsStr::from_bytes(b"kept\xff")),
        ),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let parent = temp.path().canonicalize().unwrap();
        let root = parent.join("repo");
        fs::create_dir(&root).unwrap();
        initialize(&root);
        let (task, edit) = start(&root, &parent.join("restore"), "Restore physical names");
        let first = edit.join("a.txt");
        let destination = edit.join("z.txt");
        let tracked = destination.join(tracked_relative);
        let draft = destination.join(draft_relative);
        fs::write(&first, b"old\n").unwrap();
        fs::write(&destination, b"target\n").unwrap();
        fs::write(edit.join(".aitignore"), "# seed\n").unwrap();
        let target = cli(&edit, &["commit", &task, "--message", "Seed file target"])["commit_id"]
            .as_str()
            .unwrap()
            .to_owned();
        fs::write(&first, b"new\n").unwrap();
        fs::remove_file(&destination).unwrap();
        fs::create_dir_all(tracked.parent().unwrap()).unwrap();
        fs::write(&tracked, b"tracked\0descendant\xff").unwrap();
        cli(&edit, &["commit", &task, "--message", "Seed tracked child"]);
        fs::write(edit.join(".aitignore"), "z.txt/\n").unwrap();
        cli(&edit, &["commit", &task, "--message", "Ignore directory"]);
        fs::write(&draft, b"local\0draft\xfe").unwrap();
        let assert_preserved = || {
            assert_eq!(fs::read(&first).unwrap(), b"new\n");
            assert_eq!(fs::read(&tracked).unwrap(), b"tracked\0descendant\xff");
            assert_eq!(fs::read(&draft).unwrap(), b"local\0draft\xfe");
        };
        let preview = cli(
            &edit,
            &["worktree", "restore", "--commit", &target, "--dry-run"],
        );
        assert_preserved();
        for force in [false, true] {
            let mut args = vec!["worktree", "restore", "--commit", &target];
            if force {
                args.push("--force");
            }
            let (success, rejection) = attempt(&edit, &args);
            assert!(!success, "{rejection}");
            assert!(rejection.to_string().contains("z.txt"), "{rejection}");
            assert_preserved();
        }
        assert_eq!(preview["would_overwrite_workspace_changes"], true);
        assert_eq!(preview["dirty_target_paths"], serde_json::json!(["z.txt"]));
        assert_eq!(
            preview["plan"]["remove_paths"],
            serde_json::json!([format!("z.txt/{tracked_relative}")])
        );
        fs::rename(&draft, parent.join("retained-draft")).unwrap();
        let retry = cli(&edit, &["worktree", "restore", "--commit", &target]);
        assert_eq!(retry["applied"], true);
        assert_eq!(fs::read(&first).unwrap(), b"old\n");
        assert_eq!(fs::read(&destination).unwrap(), b"target\n");
        assert_eq!(
            fs::read(parent.join("retained-draft")).unwrap(),
            b"local\0draft\xfe"
        );
    }
}
