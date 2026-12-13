#![cfg(unix)]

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
use std::path::{Component, Path, PathBuf};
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
    (output.status.success(), cli_result::result(&output))
}

fn cli(root: &Path, args: &[&str]) -> Value {
    let (success, result) = attempt(root, args);
    assert!(success, "{args:?}: {result}");
    assert_eq!(result["outcome"], "ok", "{result}");
    result["data"].clone()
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
            "Literal filename regression",
            "--user-email",
            "literal@example.test",
        ],
    );
}

fn start(root: &Path, edit: &Path) -> (String, PathBuf) {
    let result = cli(
        root,
        &[
            "task",
            "start",
            "--local",
            "--title",
            "Preserve literal filenames",
            "--intent",
            "Verify exact workspace filename identity",
            "--edit-root",
            edit.to_str().unwrap(),
        ],
    );
    (
        result["task_id"].as_str().unwrap().to_string(),
        PathBuf::from(result["worktree"]["path"].as_str().unwrap()),
    )
}

fn finish(edit: &Path, task: &str, message: Option<&str>) -> String {
    let mut args = vec!["task", "finish", task, "--local"];
    if let Some(message) = message {
        args.extend(["--message", message]);
    }
    cli(edit, &args)["result_commit_id"]
        .as_str()
        .unwrap()
        .to_string()
}

fn assert_literal_bytes(root: &Path, entries: &[(&str, Vec<u8>)]) {
    for (name, bytes) in entries {
        let mut path = root.to_path_buf();
        for component in Path::new(name).components() {
            let Component::Normal(part) = component else {
                panic!("test filename is not relative: {name:?}");
            };
            assert!(
                fs::read_dir(&path)
                    .unwrap()
                    .any(|entry| { entry.unwrap().file_name().as_os_str() == part }),
                "host did not retain literal filename component {part:?} in {name:?}"
            );
            path.push(part);
        }
        assert_eq!(fs::read(path).unwrap(), *bytes, "bytes at {name:?}");
    }
}

#[test]
fn literal_filenames_survive_status_commit_diff_finish_and_successor() {
    for explicit in [false, true] {
        let temp = tempfile::tempdir().unwrap();
        let parent = temp.path().canonicalize().unwrap();
        let root = parent.join("repo");
        fs::create_dir(&root).unwrap();
        initialize(&root);
        let (task, edit) = start(&root, &parent.join("edit"));
        fs::write(edit.join("base"), b"ordinary control\n").unwrap();
        let baseline = cli(&edit, &["commit", &task, "--message", "Seed ordinary base"])
            ["commit_id"]
            .as_str()
            .unwrap()
            .to_string();
        let entries = [
            " leading",
            "trailing ",
            " ",
            "same",
            " same ",
            "nested/ / leaf ",
            " dir / child ",
        ]
        .into_iter()
        .enumerate()
        .map(|(index, name)| (name, vec![b'v', 0, index as u8, 255]))
        .collect::<Vec<_>>();
        for (name, bytes) in &entries {
            let path = edit.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, bytes).unwrap();
        }
        assert_literal_bytes(&edit, &entries);
        let status = cli(&edit, &["status"]);
        assert_eq!(status["workspace_dirty"], true, "{status}");
        let changed = status["workspace_changed_paths_sample"].as_array().unwrap();
        for (name, _) in &entries {
            assert!(
                changed.iter().any(|path| path.as_str() == Some(*name)),
                "missing {name:?}: {status}"
            );
        }
        let captured = explicit.then(|| {
            let result = cli(
                &edit,
                &["commit", &task, "--message", "Capture literal names"],
            );
            assert_eq!(cli(&edit, &["status"])["workspace_dirty"], false);
            result["commit_id"].as_str().unwrap().to_string()
        });
        let result = finish(&edit, &task, (!explicit).then_some("Finish literal names"));
        if let Some(captured) = captured {
            assert_eq!(result, captured);
        }
        let shown = cli(&root, &["commit", "show", &result, "--files"]);
        let diff = cli(&root, &["commit", "diff", &baseline, &result]);
        for (name, _) in &entries {
            for payload in [&shown, &diff] {
                assert_eq!(
                    payload["files"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .filter(|row| row["path"] == *name)
                        .count(),
                    1,
                    "literal filename {name:?}: {payload}"
                );
            }
        }
        assert_literal_bytes(&root, &entries);
        assert_eq!(fs::read(root.join("base")).unwrap(), b"ordinary control\n");
        let (_next, next_edit) = start(&root, &parent.join("successor"));
        assert_literal_bytes(&next_edit, &entries);
        for name in [" ", " same ", "nested/ / leaf "] {
            fs::write(next_edit.join(name), b"temporary edit\n").unwrap();
            let status = cli(&next_edit, &["status"]);
            assert_eq!(
                status["workspace_changed_paths_sample"],
                serde_json::json!([name])
            );
            cli(
                &next_edit,
                &[
                    "worktree", "restore", "--commit", &result, "--path", name, "--force",
                ],
            );
            assert_literal_bytes(&next_edit, &entries);
        }
    }
}

#[test]
fn blame_preserves_literal_names_and_each_files_history() {
    let temp = tempfile::tempdir().unwrap();
    let parent = temp.path().canonicalize().unwrap();
    let root = parent.join("repo");
    fs::create_dir(&root).unwrap();
    initialize(&root);
    let (task, edit) = start(&root, &parent.join("edit"));
    let original = [
        ("same", b"ordinary first\nordinary second\n".to_vec()),
        (" same ", b"spaced first\nspaced second\n".to_vec()),
        (" ", b"blank filename\n".to_vec()),
    ];
    for (name, bytes) in &original {
        fs::write(edit.join(name), bytes).unwrap();
    }
    assert_literal_bytes(&edit, &original);
    let baseline = cli(
        &edit,
        &["commit", &task, "--message", "Seed blame histories"],
    )["commit_id"]
        .as_str()
        .unwrap()
        .to_string();
    let mut current = original.clone();
    current[1].1 = b"spaced first\nspaced changed\nspaced added\n".to_vec();
    fs::write(edit.join(" same "), &current[1].1).unwrap();
    let updated = cli(
        &edit,
        &[
            "commit",
            &task,
            "--message",
            "Update only the spaced filename",
        ],
    )["commit_id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(finish(&edit, &task, None), updated);
    let (_next, successor) = start(&root, &parent.join("successor"));
    for query_root in [&root, &successor] {
        assert_literal_bytes(query_root, &current);
        for (index, (name, _)) in current.iter().enumerate() {
            let blame = cli(query_root, &["blame", name]);
            assert_eq!(blame["path"], *name, "{blame}");
            assert_eq!(blame["resolved_commit_id"], updated, "{blame}");
            let line_count = [2, 3, 1][index];
            assert_eq!(blame["range"]["end"], line_count, "{blame}");
            for line in 1..=line_count {
                let hunk = cli_result::blame_hunk_at(&blame, line as usize);
                assert_eq!(hunk["path"], *name, "{blame}");
                let owner = if index == 1 && line > 1 {
                    &updated
                } else {
                    &baseline
                };
                assert_eq!(hunk["commit_id"], *owner, "{blame}");
            }
            let historical = cli(query_root, &["blame", name, "--commit", &baseline]);
            assert_eq!(historical["path"], *name, "{historical}");
            assert_eq!(historical["resolved_commit_id"], baseline, "{historical}");
            assert_eq!(historical["range"]["end"], [2, 2, 1][index]);
            for hunk in historical["hunks"].as_array().unwrap() {
                assert_eq!(hunk["path"], *name, "{historical}");
                assert_eq!(hunk["commit_id"], baseline, "{historical}");
            }
        }
        let absolute = query_root.join(" same ");
        assert_eq!(
            cli(query_root, &["blame", absolute.to_str().unwrap()])["path"],
            " same "
        );
        for (path, diagnostic) in [
            ("", "Path is required"),
            (".", "Choose one file path"),
            ("../outside", "outside the current workspace root"),
        ] {
            let (success, refusal) = attempt(query_root, &["blame", path]);
            assert!(!success, "{path:?}: {refusal}");
            assert!(refusal.to_string().contains(diagnostic), "{refusal}");
        }
        assert_literal_bytes(query_root, &current);
        assert_eq!(cli(query_root, &["status"])["workspace_dirty"], false);
    }
}

#[test]
fn canonical_whitespace_filename_conflict_preserves_bytes_before_finish() {
    let temp = tempfile::tempdir().unwrap();
    let parent = temp.path().canonicalize().unwrap();
    let root = parent.join("repo");
    fs::create_dir(&root).unwrap();
    initialize(&root);
    let (seed, edit) = start(&root, &parent.join("seed"));
    for name in ["a.txt", " "] {
        fs::write(edit.join(name), b"baseline\n").unwrap();
    }
    finish(&edit, &seed, Some("Seed literal baseline"));
    let (task, edit) = start(&root, &parent.join("change"));
    for name in ["a.txt", " "] {
        fs::write(edit.join(name), b"candidate\n").unwrap();
    }
    let candidate = cli(
        &edit,
        &["commit", &task, "--message", "Capture literal update"],
    )["commit_id"]
        .as_str()
        .unwrap()
        .to_string();
    fs::write(root.join(" "), b"local canonical bytes\n").unwrap();
    let (success, rejection) = attempt(&edit, &["task", "finish", &task, "--local"]);
    assert!(!success, "{rejection}");
    assert_eq!(fs::read(root.join("a.txt")).unwrap(), b"baseline\n");
    assert_eq!(
        fs::read(root.join(" ")).unwrap(),
        b"local canonical bytes\n"
    );
    for name in ["a.txt", " "] {
        assert_eq!(fs::read(edit.join(name)).unwrap(), b"candidate\n");
    }
    fs::write(root.join(" "), b"baseline\n").unwrap();
    assert_eq!(finish(&edit, &task, None), candidate);
    for name in ["a.txt", " "] {
        assert_eq!(fs::read(root.join(name)).unwrap(), b"candidate\n");
    }
}

#[test]
fn unrepresentable_native_filename_refuses_before_commit_or_finish() {
    let temp = tempfile::tempdir().unwrap();
    let parent = temp.path().canonicalize().unwrap();
    let root = parent.join("repo");
    fs::create_dir(&root).unwrap();
    initialize(&root);
    let (task, edit) = start(&root, &parent.join("edit"));
    let name = r"literal\backslash";
    fs::write(edit.join(name), b"unsupported name bytes\n").unwrap();
    fs::write(edit.join("a.txt"), b"ordinary bytes\n").unwrap();
    for args in [
        vec![
            "commit",
            &task,
            "--message",
            "Reject unrepresentable filename",
        ],
        vec![
            "task",
            "finish",
            &task,
            "--local",
            "--message",
            "Reject before finish",
        ],
    ] {
        let (success, rejection) = attempt(&edit, &args);
        assert!(!success, "{rejection}");
        let message = rejection["error"]["message"].as_str().unwrap();
        assert!(message.contains("filename"), "{message}");
        let reported_path = format!("{:?}", edit.join(name));
        assert!(
            message.contains(&reported_path)
                || message.contains(&reported_path.escape_debug().to_string()),
            "missing exact path {reported_path} in {message}"
        );
        assert_eq!(
            fs::read(edit.join(name)).unwrap(),
            b"unsupported name bytes\n"
        );
        assert_eq!(fs::read(edit.join("a.txt")).unwrap(), b"ordinary bytes\n");
        assert!(!root.join(name).exists());
        assert!(!root.join("literal/backslash").exists());
        assert!(!root.join("a.txt").exists());
    }
}

#[test]
fn rebase_preserves_distinct_literal_names_when_main_advances() {
    let temp = tempfile::tempdir().unwrap();
    let parent = temp.path().canonicalize().unwrap();
    let root = parent.join("repo");
    fs::create_dir(&root).unwrap();
    initialize(&root);
    let (seed, edit) = start(&root, &parent.join("seed"));
    for name in ["same", " same ", " "] {
        fs::write(edit.join(name), b"baseline\n").unwrap();
    }
    finish(&edit, &seed, Some("Seed distinct names"));
    let (task, edit) = start(&root, &parent.join("feature"));
    fs::write(edit.join(" same "), b"feature spaced\n").unwrap();
    fs::write(edit.join(" "), b"feature blank\n").unwrap();
    cli(
        &edit,
        &["commit", &task, "--message", "Capture literal changes"],
    );
    let (upstream, upstream_edit) = start(&root, &parent.join("upstream"));
    fs::write(upstream_edit.join("advance"), b"upstream\n").unwrap();
    finish(
        &upstream_edit,
        &upstream,
        Some("Advance main independently"),
    );
    cli(&edit, &["worktree", "rebase", "--onto", "main"]);
    let entries = [
        ("same", b"baseline\n".to_vec()),
        (" same ", b"feature spaced\n".to_vec()),
        (" ", b"feature blank\n".to_vec()),
        ("advance", b"upstream\n".to_vec()),
    ];
    assert_literal_bytes(&edit, &entries);
    finish(&edit, &task, None);
    assert_literal_bytes(&root, &entries);
}
