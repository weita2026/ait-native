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
use std::path::Path;
use std::process::{Command, Output};

const SOURCE: &str = "docs/sprints/ownership.md#ownership/first";

fn command(root: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(cli_binary::selected(env!("CARGO_BIN_EXE_ait-cli")));
    command
        .current_dir(root)
        .args(args)
        .env("CODEX_HOME", native_home::path())
        .env_remove("AIT_REPO_ROOT");
    command
}

fn run(root: &Path, args: &[&str]) -> Output {
    let mut command = command(root, args);
    let output = command.output().unwrap();
    cli_binary::capture(&command, &output);
    output
}

fn data(root: &Path, args: &[&str]) -> Value {
    let output = run(root, args);
    assert!(
        output.status.success(),
        "{args:?}: {} {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let result = cli_result::result(&output);
    assert_eq!(result["outcome"], "ok", "{result}");
    result["data"].clone()
}

fn card(root: &Path, first: &str, suffix: &str) {
    fs::create_dir_all(root.join("docs/sprints")).unwrap();
    fs::write(root.join("docs/sprints/ownership.md"), format!(
        "# Ownership [plan-ref: ownership]\n\n- [{first}] First item. [ref: ownership/first]\n- [ ] Second item. [ref: ownership/second]\n{suffix}")).unwrap();
}

fn initialize(root: &Path) {
    fs::create_dir(root).unwrap();
    if workflow_repository::has_cli_override() {
        data(root, &["init"]);
    } else {
        workflow_repository::initialize(root).unwrap();
    }
    data(
        root,
        &[
            "config",
            "set",
            "--sprint",
            "on",
            "--agent-teams",
            "disabled",
            "--default-author-mode",
            "ai_only_experimental",
        ],
    );
    fs::write(root.join("code.txt"), "preserve source\n").unwrap();
    card(root, " ", "");
}

fn start_args<'a>(source: &'a str, edit: Option<&'a Path>) -> Vec<&'a str> {
    let mut args = vec![
        "task",
        "start",
        "--from",
        source,
        "--intent",
        "Verify exact local ownership",
        "--local",
    ];
    if let Some(edit) = edit {
        args.extend(["--edit-root", edit.to_str().unwrap()]);
    }
    args
}

fn task_rows(root: &Path) -> Value {
    data(root, &["task", "list", "--all", "--local"])["items"].clone()
}

fn assert_blocked(root: &Path, args: &[&str], expected: &str) {
    let output = run(root, args);
    assert!(
        !output.status.success(),
        "unexpected success: {}",
        String::from_utf8_lossy(&output.stdout)
    );
    let message = cli_result::messages(&output);
    assert!(message.contains(expected), "{message}");
}

#[test]
fn repeated_start_preserves_the_active_owner_and_inspect_across_plan_revisions() {
    for explicit in [false, true] {
        let temp = tempfile::tempdir().unwrap();
        let parent = temp.path().canonicalize().unwrap();
        let root = parent.join("repo");
        initialize(&root);
        let edit = parent.join("edit");
        let args = start_args(SOURCE, explicit.then_some(edit.as_path()));
        let started = data(&root, &args);
        let before = task_rows(&root);
        assert_eq!(before.as_array().unwrap().len(), 1);
        let worktree = Path::new(started["worktree"]["path"].as_str().unwrap());
        fs::write(worktree.join("unfinished.txt"), "unique active work\n").unwrap();
        assert_blocked(&root, &args, "linked_task_exists");
        assert_eq!(task_rows(&root), before);
        assert_eq!(
            fs::read(worktree.join("unfinished.txt")).unwrap(),
            b"unique active work\n"
        );
        let plan = started["plan_source"]["plan_id"].as_str().unwrap();
        let revision = started["plan_source"]["plan_revision_id"].as_str().unwrap();
        // A new revision of the same Plan does not release its original active owner.
        card(&root, " ", "\nUpdated explanatory prose.\n");
        data(
            &root,
            &["plan", "sync", "docs/sprints/ownership.md", "--local"],
        );
        for extra in [vec![], vec!["--revision", revision]] {
            let mut inspect_args = vec!["plan", "inspect", plan, "--local"];
            inspect_args.extend(extra);
            let inspected = data(&root, &inspect_args);
            let items = inspected["plan"]["items"].as_array().unwrap();
            let first = items
                .iter()
                .find(|item| item["plan_item_ref"] == "ownership/first")
                .unwrap();
            assert_eq!(first["taskable"], false);
            assert_eq!(first["taskable_blocker"], "linked_task_exists");
            assert_eq!(first["linked_tasks"][0]["task_id"], started["task_id"]);
        }
        // An existing explicit checkout also retains its original request-byte guard.
        assert_blocked(
            &root,
            &args,
            if explicit {
                "different Task-start request"
            } else {
                "linked_task_exists"
            },
        );
        let additional_edit = parent.join("additional");
        assert_blocked(
            &root,
            &start_args(SOURCE, Some(&additional_edit)),
            "linked_task_exists",
        );
        assert!(!additional_edit.exists());
        assert_eq!(task_rows(&root), before);
        let second_edit = parent.join("second");
        let second = data(
            &root,
            &start_args(
                "docs/sprints/ownership.md#ownership/second",
                Some(&second_edit),
            ),
        );
        assert_ne!(second["task_id"], started["task_id"]);
        assert_eq!(task_rows(&root).as_array().unwrap().len(), 2);
        fs::write(
            root.join("docs/sprints/other.md"),
            "# Other [plan-ref: other]\n\n- [ ] Independent Plan. [ref: ownership/first]\n",
        )
        .unwrap();
        let other_edit = parent.join("other-plan");
        let other = data(
            &root,
            &start_args("docs/sprints/other.md#ownership/first", Some(&other_edit)),
        );
        assert_ne!(
            other["plan_source"]["plan_id"],
            started["plan_source"]["plan_id"]
        );
        assert_eq!(task_rows(&root).as_array().unwrap().len(), 3);
    }
}

#[test]
fn concurrent_cli_starts_create_only_one_owner_with_default_or_explicit_roots() {
    for explicit in [false, true] {
        let temp = tempfile::tempdir().unwrap();
        let parent = temp.path().canonicalize().unwrap();
        let root = parent.join("repo");
        initialize(&root);
        let edit = parent.join("edit");
        let args = start_args(SOURCE, explicit.then_some(edit.as_path()));
        let mut first = command(&root, &args);
        let mut second = command(&root, &args);
        first
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        second
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        let a = first.spawn().unwrap();
        let b = second.spawn().unwrap();
        let outputs = [a.wait_with_output().unwrap(), b.wait_with_output().unwrap()];
        for (cmd, output) in [(&first, &outputs[0]), (&second, &outputs[1])] {
            cli_binary::capture(cmd, output);
            cli_result::result(output);
        }
        assert_eq!(
            outputs
                .iter()
                .filter(|output| output.status.success())
                .count(),
            1,
            "{:?}",
            outputs
                .iter()
                .map(|output| String::from_utf8_lossy(&output.stdout))
                .collect::<Vec<_>>()
        );
        assert_eq!(task_rows(&root).as_array().unwrap().len(), 1);
        let success = outputs
            .iter()
            .find(|output| output.status.success())
            .unwrap();
        let started = cli_result::output_data(success);
        assert!(Path::new(started["worktree"]["path"].as_str().unwrap())
            .join("code.txt")
            .is_file());
    }
}

#[test]
fn deliberately_reopened_terminal_item_allows_a_new_task_without_changing_its_receipt() {
    let temp = tempfile::tempdir().unwrap();
    let parent = temp.path().canonicalize().unwrap();
    let root = parent.join("repo");
    initialize(&root);
    let edit = parent.join("edit");
    let started = data(&root, &start_args(SOURCE, Some(&edit)));
    let task = started["task_id"].as_str().unwrap();
    let finished = data(&root, &["task", "finish", task, "--local"]);
    assert!(finished["auto_commit"].is_null());
    let original = data(&root, &["task", "show", task, "--local"]);
    assert_blocked(&root, &start_args(SOURCE, None), "already complete");
    card(&root, " ", "");
    let restarted = data(&root, &start_args(SOURCE, Some(&parent.join("reopened"))));
    assert_ne!(restarted["task_id"], started["task_id"]);
    assert_eq!(data(&root, &["task", "show", task, "--local"]), original);
    assert_eq!(task_rows(&root).as_array().unwrap().len(), 2);
}

#[test]
fn unrelated_unsynced_plan_drift_still_blocks_task_creation() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("repo");
    initialize(&root);
    fs::write(
        root.join("OTHER.md"),
        "# Other [plan-ref: other]\n\nOriginal.\n",
    )
    .unwrap();
    data(&root, &["plan", "sync", "OTHER.md", "--local"]);
    fs::write(
        root.join("OTHER.md"),
        "# Other [plan-ref: other]\n\nUnsynced.\n",
    )
    .unwrap();
    assert_blocked(&root, &start_args(SOURCE, None), "OTHER.md");
    assert_eq!(task_rows(&root).as_array().unwrap().len(), 0);
    data(&root, &["plan", "sync", "OTHER.md", "--local"]);
    data(
        &root,
        &start_args(
            SOURCE,
            Some(&temp.path().canonicalize().unwrap().join("edit")),
        ),
    );
}

#[test]
fn abandoned_owner_does_not_reserve_an_open_item() {
    let temp = tempfile::tempdir().unwrap();
    let parent = temp.path().canonicalize().unwrap();
    let root = parent.join("repo");
    initialize(&root);
    let started = data(&root, &start_args(SOURCE, None));
    let task = started["task_id"].as_str().unwrap();
    data(&root, &["task", "abandon", task, "--local"]);
    let original = data(&root, &["task", "show", task, "--local"]);
    let restarted = data(
        &root,
        &start_args(SOURCE, Some(&parent.join("replacement"))),
    );
    assert_ne!(restarted["task_id"], started["task_id"]);
    assert_eq!(data(&root, &["task", "show", task, "--local"]), original);
}
