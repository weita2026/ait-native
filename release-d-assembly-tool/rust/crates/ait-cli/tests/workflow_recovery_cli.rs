//! Native CLI regressions for candidate diagnostics and integrated Task recovery.
#[path = "support/cli_binary.rs"]
mod cli_binary;
#[path = "support/native_home.rs"]
mod native_home;
#[path = "support/cli_result.rs"]
mod result_reader;
#[path = "support/sprint_card.rs"]
mod sprint_card;
#[path = "support/workflow_process.rs"]
mod workflow_process;
#[path = "support/workflow_repository.rs"]
mod workflow_repository;

use ait_core::json_support::{JsonCodec, JsonValue};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use tempfile::TempDir;
use workflow_process::{finish_closeout, finish_guard_controls, finish_initial, FinishContext};

fn run(root: &Path, args: &[&str]) -> Output {
    Command::new(cli_binary::selected(env!("CARGO_BIN_EXE_ait-cli")))
        .env("CODEX_HOME", native_home::path())
        .current_dir(root)
        .args(args)
        .output()
        .unwrap()
}

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn json(root: &Path, args: &[&str]) -> JsonValue {
    let output = run(root, args);
    assert!(output.status.success(), "{args:?}\n{}", text(&output));
    JsonCodec::parse_slice_with_error_prefix(&output.stdout, "Invalid CLI JSON")
        .map(result_reader::data)
        .unwrap()
}

fn initialized() -> (TempDir, PathBuf) {
    let temp = TempDir::new().unwrap();
    let root = temp.path().canonicalize().unwrap().join("repo");
    fs::create_dir(&root).unwrap();
    if workflow_repository::has_cli_override() {
        json(&root, &["init"]);
    } else {
        workflow_repository::initialize(&root).unwrap();
    }
    json(
        &root,
        &["config", "set", "--user-name", "recovery-regression"],
    );
    let seed = temp.path().canonicalize().unwrap().join("seed");
    let task = start(&root, &seed, "Fixture baseline");
    fs::write(seed.join("shared.txt"), "base\n").unwrap();
    let accepted = finish(&seed, &task, Some("fixture baseline"));
    assert!(accepted.status.success(), "{}", text(&accepted));
    (temp, root)
}

fn start(root: &Path, edit: &Path, title: &str) -> String {
    let source = sprint_card::write(root, edit.file_name().unwrap().to_str().unwrap(), title);
    json(
        root,
        &[
            "task",
            "start",
            "--from",
            &source,
            "--local",
            "--intent",
            title,
            "--edit-root",
            edit.to_str().unwrap(),
        ],
    )["task_id"]
        .as_str()
        .unwrap()
        .to_string()
}

fn finish(edit: &Path, task: &str, message: Option<&str>) -> Output {
    let mut args = vec!["task", "finish", task, "--local"];
    if let Some(message) = message {
        args.extend(["--message", message]);
    }
    run(edit, &args)
}

#[test]
fn local_finish_diagnostic_identifies_candidate_and_heads_without_losing_edits() {
    let (temp, root) = initialized();
    let a = temp.path().canonicalize().unwrap().join("a");
    let b = temp.path().canonicalize().unwrap().join("b");
    let task_a = start(&root, &a, "Author A");
    let task_b = start(&root, &b, "Author B");
    fs::write(a.join("shared.txt"), "base\na\n").unwrap();
    let accepted = finish(&a, &task_a, Some("A change"));
    assert!(accepted.status.success(), "{}", text(&accepted));
    let accepted: JsonValue =
        JsonCodec::parse_slice_with_error_prefix(&accepted.stdout, "finish JSON")
            .map(result_reader::data)
            .unwrap();
    let target = accepted["result_commit_id"].as_str().unwrap();
    fs::write(b.join("shared.txt"), "base\nb\n").unwrap();
    let rejected = finish(&b, &task_b, Some("B change"));
    assert!(!rejected.status.success());
    let message = text(&rejected);
    assert!(
        message.contains("Candidate selection: new workspace commit"),
        "{message}"
    );
    assert!(message.contains("Current branch `feature/"), "{message}");
    assert!(
        message.contains(&format!("Target branch `main` head: {target}")),
        "{message}"
    );
    assert!(
        message.contains("ait worktree rebase --onto main"),
        "{message}"
    );
    assert_eq!(
        fs::read_to_string(b.join("shared.txt")).unwrap(),
        "base\nb\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("shared.txt")).unwrap(),
        "base\na\n"
    );
    println!("diagnostic after: {message}");
}

fn integrated_clean_rebase_fixture(
    include_b: bool,
) -> (TempDir, PathBuf, PathBuf, String, String, String) {
    let (temp, root) = initialized();
    let a = temp.path().canonicalize().unwrap().join("integrator");
    let b = temp.path().canonicalize().unwrap().join("author");
    let task_a = start(&root, &a, "Integrate accepted B change");
    let task_b = start(&root, &b, "Submit B change");
    fs::write(b.join("shared.txt"), "base\nb\n").unwrap();
    let submitted = json(&b, &["commit", &task_b, "--message", "B submitted change"]);
    let old = submitted["commit_id"].as_str().unwrap().to_string();
    let line_b = json(&b, &["status"])["current_branch"]
        .as_str()
        .unwrap()
        .to_string();
    fs::write(a.join("shared.txt"), "base\na\n").unwrap();
    json(&a, &["commit", &task_a, "--message", "A change"]);
    if include_b {
        let merged = json(
            &a,
            &["branch", "merge", &line_b, "--message", "Integrate B"],
        );
        assert_eq!(merged["status"].as_str(), Some("conflicted"), "{merged}");
        fs::write(a.join("shared.txt"), "base\na\nb\n").unwrap();
        json(
            &a,
            &[
                "branch",
                "merge",
                "--continue",
                "--message",
                "Preserve both authors",
            ],
        );
    }
    let accepted = finish(&a, &task_a, None);
    assert!(accepted.status.success(), "{}", text(&accepted));
    let accepted: JsonValue =
        JsonCodec::parse_slice_with_error_prefix(&accepted.stdout, "finish JSON")
            .map(result_reader::data)
            .unwrap();
    let target = accepted["result_commit_id"].as_str().unwrap().to_string();
    let conflict = run(&b, &["worktree", "rebase", "--onto", "main"]);
    assert_eq!(conflict.status.code(), Some(1), "{}", text(&conflict));
    let envelope: JsonValue =
        JsonCodec::parse_slice_with_error_prefix(&conflict.stdout, "rebase result").unwrap();
    assert_eq!(envelope["outcome"], "blocked");
    let rebased = &envelope["data"];
    let history = json(&b, &["commit", "list", "--all"]);
    let markers = fs::read(b.join("shared.txt")).unwrap();
    let rejected = run(&b, &["commit", &task_b, "--message", "Unresolved"]);
    assert_eq!(rejected.status.code(), Some(1), "{}", text(&rejected));
    assert!(text(&rejected).contains("conflicted rebase"));
    assert_eq!(fs::read(b.join("shared.txt")).unwrap(), markers);
    assert_eq!(json(&b, &["worktree", "show"])["head_commit_id"], old);
    assert_eq!(json(&b, &["commit", "list", "--all"]), history);
    if !include_b {
        let aborted = json(&b, &["worktree", "rebase", "--abort"]);
        assert_eq!(aborted["head_commit_id"], old);
        assert_eq!(aborted["rebase_state"], "idle");
        assert_eq!(fs::read(b.join("shared.txt")).unwrap(), b"base\nb\n");
        let retry = run(&b, &["worktree", "rebase", "--onto", "main"]);
        assert_eq!(retry.status.code(), Some(1), "{}", text(&retry));
    }
    assert_eq!(
        rebased["rebase"]["status"].as_str(),
        Some("conflicted"),
        "{rebased}"
    );
    json(
        &b,
        &[
            "worktree",
            "restore",
            "--commit",
            &target,
            "--path",
            "shared.txt",
            "--force",
        ],
    );
    let continued = json(&b, &["worktree", "rebase", "--continue"]);
    assert_eq!(continued["clean"], JsonValue::Bool(true), "{continued}");
    if include_b {
        let receipt = continued["head_commit_id"].as_str().unwrap();
        assert_ne!(
            receipt,
            target.as_str(),
            "integrated rebase must retain Task-owned lineage"
        );
        let snapshot = json(&b, &["commit", "show", receipt]);
        assert_eq!(
            snapshot["parent_commit_id"].as_str(),
            Some(target.as_str()),
            "{snapshot}"
        );
        let repeated_rebase = json(&b, &["worktree", "rebase", "--onto", "main"]);
        assert_eq!(
            repeated_rebase["head_commit_id"].as_str(),
            Some(receipt),
            "{repeated_rebase}"
        );
        let unchanged = run(
            &b,
            &[
                "commit",
                &task_b,
                "--message",
                "ordinary unchanged checkpoint",
            ],
        );
        assert!(!unchanged.status.success());
        assert!(
            text(&unchanged).contains("workspace tree is unchanged"),
            "{}",
            text(&unchanged)
        );
    } else {
        assert_eq!(continued["head_commit_id"].as_str(), Some(target.as_str()));
    }
    assert_eq!(continued["fork_commit_id"].as_str(), Some(target.as_str()));
    assert_eq!(
        fs::read_to_string(b.join("shared.txt")).unwrap(),
        if include_b {
            "base\na\nb\n"
        } else {
            "base\na\n"
        }
    );
    assert_eq!(
        fs::read(root.join("shared.txt")).unwrap(),
        fs::read(b.join("shared.txt")).unwrap()
    );
    (temp, root, b, task_b, old, target)
}

#[test]
fn rebased_task_freezes_an_unchanged_first_change_and_finishes_once() {
    let (temp, root) = initialized();
    let edit = temp.path().canonicalize().unwrap().join("revision");
    let sibling = temp.path().canonicalize().unwrap().join("sibling");
    let task = start(&root, &edit, "Reviewed revision");
    let sibling_task = start(&root, &sibling, "Independent target advance");
    fs::write(edit.join("reviewed.txt"), b"reviewed bytes\n").unwrap();
    let reviewed = json(&edit, &["commit", &task, "--message", "Reviewed work"]);
    let reviewed_id = reviewed["commit_id"].as_str().unwrap();
    let unchanged = run(
        &edit,
        &["commit", &task, "--message", "Ordinary empty commit"],
    );
    assert!(!unchanged.status.success());
    assert!(text(&unchanged).contains("workspace tree is unchanged"));
    fs::write(sibling.join("unrelated.txt"), b"independent work\n").unwrap();
    assert!(finish(&sibling, &sibling_task, Some("Advance target"))
        .status
        .success());
    let target_before_freeze = json(&root, &["status"])["head_commit_id"].clone();
    let create = [
        "change",
        "create",
        &task,
        "--title",
        "Rebase only",
        "--fork-commit",
        reviewed_id,
        "--local",
    ];
    let stale = run(&edit, &create);
    assert!(!stale.status.success());
    assert!(text(&stale).contains("worktree rebase"));
    json(&edit, &["worktree", "rebase", "--onto", "main"]);
    let rebased = json(&edit, &["status"])["head_commit_id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_ne!(rebased, reviewed_id);
    let foreign = run(
        &edit,
        &[
            "change",
            "create",
            &task,
            "--title",
            "Wrong owner",
            "--fork-commit",
            target_before_freeze.as_str().unwrap(),
            "--local",
        ],
    );
    assert!(!foreign.status.success());
    let change = json(&edit, &create);
    let reference = format!("{task}/{}", change["change_id"].as_str().unwrap());

    let unfrozen = finish(&edit, &task, None);
    assert!(
        !unfrozen.status.success(),
        "finish must require the Change's own candidate"
    );
    let ordinary = run(
        &edit,
        &["commit", &reference, "--message", "Ordinary empty commit"],
    );
    assert!(!ordinary.status.success());
    assert!(text(&ordinary).contains("workspace tree is unchanged"));

    fs::write(edit.join("reviewed.txt"), b"unexpected edit\n").unwrap();
    let dirty = run(&edit, &["worktree", "rebase", "--onto", "main"]);
    assert!(!dirty.status.success());
    assert_eq!(json(&edit, &["status"])["head_commit_id"], rebased);
    fs::write(edit.join("reviewed.txt"), b"reviewed bytes\n").unwrap();
    let preview_args = ["worktree", "rebase", "--onto", "main", "--dry-run"];
    let history_before = json(&root, &["commit", "list", "--all"]);
    let preview = json(&edit, &preview_args);
    assert_eq!(preview["rebase"]["action"], "freeze_change");
    assert_eq!(preview["rebase"]["change_ref"], reference);
    assert_eq!(preview["rebase"]["old_head_commit_id"], rebased);
    assert!(preview["rebase"]["new_head_commit_id"].is_null());
    assert_eq!(json(&edit, &["status"])["head_commit_id"], rebased);
    assert_eq!(json(&root, &["commit", "list", "--all"]), history_before);
    json(&edit, &["worktree", "rebase", "--onto", "main"]);
    let frozen = json(&edit, &["status"])["head_commit_id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_ne!(frozen, rebased);
    let before_tree = json(&root, &["commit", "show", &rebased]);
    let frozen_tree = json(&root, &["commit", "show", &frozen]);
    assert_eq!(frozen_tree["parent_commit_id"], rebased);
    assert_eq!(
        frozen_tree["root_tree_pack_id"],
        before_tree["root_tree_pack_id"]
    );
    assert_eq!(
        frozen_tree["root_entry_ordinal"],
        before_tree["root_entry_ordinal"]
    );
    assert_eq!(
        json(&root, &["status"])["head_commit_id"],
        target_before_freeze
    );
    assert_eq!(
        fs::read(edit.join("reviewed.txt")).unwrap(),
        b"reviewed bytes\n"
    );
    assert_eq!(
        fs::read(edit.join("unrelated.txt")).unwrap(),
        b"independent work\n"
    );
    json(&edit, &["worktree", "rebase", "--onto", "main"]);
    assert_eq!(json(&edit, &["status"])["head_commit_id"], frozen);
    let history_after = json(&root, &["commit", "list", "--all"]);
    let preview = json(&edit, &preview_args);
    assert_eq!(preview["rebase"]["action"], "noop");
    assert_eq!(preview["rebase"]["old_head_commit_id"], frozen);
    assert!(preview["rebase"]["change_ref"].is_null());
    assert_eq!(json(&edit, &["status"])["head_commit_id"], frozen);
    assert_eq!(json(&root, &["commit", "list", "--all"]), history_after);

    let finished = json(&edit, &["task", "finish", &task, "--local"]);
    assert_eq!(finished["result_commit_id"], frozen);
    assert!(!edit.exists());
    assert_eq!(
        fs::read(root.join("reviewed.txt")).unwrap(),
        b"reviewed bytes\n"
    );
    assert_eq!(
        fs::read(root.join("unrelated.txt")).unwrap(),
        b"independent work\n"
    );
    assert!(finish(&root, &task, None).status.success());
    assert_eq!(json(&root, &["status"])["head_commit_id"], frozen);
}

#[test]
fn aligned_rebase_does_not_freeze_a_different_reviewed_tree() {
    let (temp, root) = initialized();
    let tmp = temp.path().canonicalize().unwrap();
    let edit = tmp.join("revision");
    let sibling = tmp.join("sibling");
    let task = start(&root, &edit, "Reviewed revision");
    let sibling_task = start(&root, &sibling, "Independent target advance");
    fs::write(edit.join("reviewed.txt"), b"reviewed bytes\n").unwrap();
    let reviewed = json(&edit, &["commit", &task, "--message", "Reviewed work"]);
    fs::write(edit.join("reviewed.txt"), b"different bytes\n").unwrap();
    json(&edit, &["commit", &task, "--message", "Different work"]);
    fs::write(sibling.join("unrelated.txt"), b"independent work\n").unwrap();
    assert!(finish(&sibling, &sibling_task, Some("Advance target"))
        .status
        .success());
    json(&edit, &["worktree", "rebase", "--onto", "main"]);
    let rebased = json(&edit, &["status"])["head_commit_id"].clone();
    json(
        &edit,
        &[
            "change",
            "create",
            &task,
            "--title",
            "Old reviewed fork",
            "--fork-commit",
            reviewed["commit_id"].as_str().unwrap(),
            "--local",
        ],
    );
    json(&edit, &["worktree", "rebase", "--onto", "main"]);
    assert_eq!(json(&edit, &["status"])["head_commit_id"], rebased);
    assert_eq!(
        fs::read(edit.join("reviewed.txt")).unwrap(),
        b"different bytes\n"
    );
    assert!(!finish(&edit, &task, None).status.success());
}

#[test]
fn integrated_clean_rebase_finishes_once_without_reintegrating_or_losing_edits() {
    let (_temp, root, b, task, old, target) = integrated_clean_rebase_fixture(true);
    let receipt = json(&b, &["status"])["head_commit_id"]
        .as_str()
        .unwrap()
        .to_string();
    let finished = finish(&b, &task, None);
    assert!(finished.status.success(), "{}", text(&finished));
    let result: JsonValue =
        JsonCodec::parse_slice_with_error_prefix(&finished.stdout, "finish JSON")
            .map(result_reader::data)
            .unwrap();
    assert_eq!(
        result["result_commit_id"].as_str(),
        Some(receipt.as_str()),
        "{result}"
    );
    assert!(
        !b.exists(),
        "successful native finish must clean its worktree"
    );
    assert_eq!(
        json(&root, &["status",])["head_commit_id"].as_str(),
        Some(receipt.as_str())
    );
    assert_eq!(
        fs::read_to_string(root.join("shared.txt")).unwrap(),
        "base\na\nb\n"
    );
    assert_eq!(
        json(&root, &["task", "show", &task, "--local",])["status"].as_str(),
        Some("completed")
    );
    // Preserve the immutable submitted Snapshot and make repeated finish safe.
    json(&root, &["commit", "show", &old]);
    let repeated = finish(&root, &task, None);
    assert!(repeated.status.success(), "{}", text(&repeated));
    assert_eq!(
        json(&root, &["status",])["head_commit_id"].as_str(),
        Some(receipt.as_str())
    );
    println!("repair after: Task {task} completed at Task-owned {receipt}, parent={target}, unchanged integrated content; submitted {old} preserved; repeated finish leaves main unchanged");
}

#[test]
fn clean_rebase_refuses_closeout_when_target_does_not_include_submitted_change() {
    let (_temp, root, b, task, old, target) = integrated_clean_rebase_fixture(false);
    let rejected = finish(&b, &task, None);
    assert!(!rejected.status.success(), "{}", text(&rejected));
    let message = text(&rejected);
    assert!(
        message.contains(&format!("selected revision `{old}`")),
        "{message}"
    );
    assert!(
        message.contains("current branch already matches the target"),
        "{message}"
    );
    assert!(
        !message.contains("Run `ait worktree rebase --onto main`"),
        "{message}"
    );
    assert_eq!(
        json(&root, &["task", "show", &task, "--local",])["status"].as_str(),
        Some("active")
    );
    assert_eq!(
        json(&root, &["status",])["head_commit_id"].as_str(),
        Some(target.as_str())
    );
    json(&root, &["commit", "show", &old]);
}

#[test]
fn independent_authors_finish_after_rebase_with_all_changes_preserved() {
    let (temp, root) = initialized();
    let a = temp.path().canonicalize().unwrap().join("a");
    let b = temp.path().canonicalize().unwrap().join("b");
    let task_a = start(&root, &a, "Independent A");
    let task_b = start(&root, &b, "Independent B");
    fs::write(a.join("a.txt"), "A change\n").unwrap();
    let first = finish(&a, &task_a, Some("A change"));
    assert!(first.status.success(), "{}", text(&first));
    fs::write(b.join("b.txt"), "B change\n").unwrap();
    let stale = finish(&b, &task_b, Some("B change"));
    assert!(!stale.status.success(), "{}", text(&stale));
    let rebased = json(&b, &["worktree", "rebase", "--onto", "main"]);
    assert_eq!(rebased["clean"], JsonValue::Bool(true), "{rebased}");
    let second = finish(&b, &task_b, None);
    assert!(second.status.success(), "{}", text(&second));
    assert_eq!(
        fs::read_to_string(root.join("a.txt")).unwrap(),
        "A change\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("b.txt")).unwrap(),
        "B change\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("shared.txt")).unwrap(),
        "base\n"
    );
}

#[test]
fn native_lifecycle_preserves_content_history_and_cleanup_without_git() {
    use workflow_process::Fixture;
    if workflow_process::gitless_worker(
        "native_lifecycle_preserves_content_history_and_cleanup_without_git",
    ) {
        return;
    }
    let fixture = Fixture::new(true);
    let root = &fixture.root;
    let path = fixture.search_path.as_ref().unwrap();
    let unavailable = Command::new("git")
        .env("PATH", path)
        .current_dir(root)
        .output();
    assert_eq!(
        unavailable.unwrap_err().kind(),
        std::io::ErrorKind::NotFound
    );
    let assert_no_git = |path: &Path| {
        assert_eq!(
            fs::symlink_metadata(path.join(".git")).unwrap_err().kind(),
            std::io::ErrorKind::NotFound
        );
    };
    assert_no_git(root);
    let edit = fixture.edit("native-only");
    let started = fixture.json(
        root,
        &[
            "task",
            "start",
            "--from",
            &sprint_card::write(root, "native-only", "Git-free native lifecycle"),
            "--local",
            "--intent",
            "Verify native content and history",
            "--edit-root",
            edit.to_str().unwrap(),
        ],
    );
    let task = started["task_id"].as_str().unwrap();
    let card = started["plan_source"]["artifact_path"].as_str().unwrap();
    assert_no_git(&edit);
    fs::write(edit.join("native.txt"), "first checkpoint\n").unwrap();
    let checkpoint = fixture.json(&edit, &["commit", task, "--message", "first checkpoint"]);
    assert_eq!(checkpoint["task_id"], task);
    assert!(checkpoint["change_id"].is_null());
    fs::write(edit.join("native.txt"), "first checkpoint\nfinal change\n").unwrap();
    let diff = workflow_process::cli(&edit, &["diff"], Some(path));
    assert!(diff.status.success(), "{}", text(&diff));
    let diff = String::from_utf8_lossy(&diff.stdout);
    assert!(
        diff.contains("native.txt") && diff.contains("+final change"),
        "{diff}"
    );
    assert_no_git(root);
    assert_no_git(&edit);
    let baseline = fixture.json(root, &["branch", "show", "main"])["head_commit_id"].clone();
    let context = FinishContext {
        task,
        root,
        edit: &edit,
        baseline: &baseline,
        checkpoint: &checkpoint["commit_id"],
        dirty: true,
    };
    let (first, identity) = workflow_process::checked_cli_json(
        &edit,
        &[
            "task",
            "finish",
            task,
            "--local",
            "--message",
            "final change",
        ],
        Some(path),
        |output, value| finish_initial(&context, value, output.status.code(), cfg!(windows)),
    );
    finish_guard_controls(&context, &identity, &first);
    let windows_recovery = cfg!(windows) && first["closeout_status"] == "partial";
    let finished = finish_closeout(&context, first, &identity, Some(path));
    assert_eq!(
        fs::read_to_string(root.join("native.txt")).unwrap(),
        "first checkpoint\nfinal change\n"
    );
    assert!(!edit.exists());
    assert_no_git(root);
    assert_eq!(
        fixture.json(root, &["task", "show", task, "--local",])["status"],
        "completed"
    );
    assert!(fs::read_to_string(root.join(card))
        .unwrap()
        .contains("- [x]"));
    let blame = fixture.json(root, &["blame", "native.txt"]);
    let lines = blame["hunks"].as_array().unwrap();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0]["commit_id"], checkpoint["commit_id"]);
    assert_eq!(lines[1]["commit_id"], finished["result_commit_id"]);
    for line in lines {
        assert_eq!(line["task_id"], task);
    }
    fixture.json(
        root,
        &["commit", "show", checkpoint["commit_id"].as_str().unwrap()],
    );
    let receipts = fs::read(root.join(".ait/binary-db/land.bin")).unwrap();
    fixture.json(root, &["task", "finish", task, "--local"]);
    assert_eq!(
        fs::read(root.join(".ait/binary-db/land.bin")).unwrap(),
        receipts
    );
    assert_eq!(
        fixture.json(root, &["branch", "show", "main",])["head_commit_id"],
        finished["result_commit_id"]
    );
    if windows_recovery {
        eprintln!("Windows os32 root recovery completed with unchanged receipt and full cleanup");
    }
    workflow_process::gitless_worker_complete();
}

#[test]
fn four_process_tasks_preserve_ownership_through_overlapping_finish_and_retry() {
    use workflow_process::{cli_json, reply_json, request, write_request, Fixture, Workers};
    if workflow_process::run_worker() {
        return;
    }
    let fixture = Fixture::new(false);
    let root = &fixture.root;
    let edits = (0..4)
        .map(|i| fixture.edit(&format!("author-{i}")))
        .collect::<Vec<_>>();
    let tasks = edits
        .iter()
        .enumerate()
        .map(|(i, edit)| {
            let title = format!("Independent author {i}");
            cli_json(
                root,
                &[
                    "task",
                    "start",
                    "--from",
                    &sprint_card::write(root, &format!("author-{i}"), &title),
                    "--local",
                    "--intent",
                    &title,
                    "--edit-root",
                    edit.to_str().unwrap(),
                ],
            )["task_id"]
                .as_str()
                .unwrap()
                .to_string()
        })
        .collect::<Vec<_>>();
    assert_eq!(
        tasks
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        4
    );
    let mut workers = Workers::spawn(
        "four_process_tasks_preserve_ownership_through_overlapping_finish_and_retry",
        4,
    );
    let files = (0..4)
        .map(|i| format!("author-{i}.txt"))
        .collect::<Vec<_>>();
    for (_, reply) in workers.together(
        (0..4)
            .map(|i| {
                (
                    i,
                    write_request(
                        &edits[i].join(&files[i]),
                        &format!("accepted author {i}\n"),
                        false,
                    ),
                )
            })
            .collect(),
    ) {
        assert_eq!(reply["ok"], true);
    }
    let mut checkpoints = vec![serde_json::Value::Null; 4];
    for (i, reply) in workers.together(
        (0..4)
            .map(|i| {
                (
                    i,
                    request(
                        &edits[i],
                        &["commit", &tasks[i], "--message", "author checkpoint"],
                    ),
                )
            })
            .collect(),
    ) {
        let checkpoint = reply_json(&reply);
        assert_eq!(checkpoint["task_id"], tasks[i]);
        checkpoints[i] = checkpoint["commit_id"].clone();
    }
    let baseline = cli_json(root, &["branch", "show", "main"])["head_commit_id"].clone();
    let attempts = workers.together(
        (0..4)
            .map(|i| {
                (
                    i,
                    request(&edits[i], &["task", "finish", &tasks[i], "--local"]),
                )
            })
            .collect(),
    );
    let mut applied = Vec::new();
    let mut pending = Vec::new();
    // All four acknowledged replies exist before classification or recovery.
    for (i, reply) in attempts {
        let context = FinishContext {
            task: &tasks[i],
            root,
            edit: &edits[i],
            baseline: &baseline,
            checkpoint: &checkpoints[i],
            dirty: false,
        };
        if let Some((value, identity)) = workflow_process::finish_reply(&context, &reply) {
            applied.push((i, value, identity));
        } else {
            assert_eq!(
                fs::read_to_string(edits[i].join(&files[i])).unwrap(),
                format!("accepted author {i}\n")
            );
            pending.push(i);
        }
    }
    assert_eq!(
        applied.len(),
        1,
        "one common-base candidate may advance main"
    );
    let (winner, value, identity) = applied.pop().unwrap();
    finish_closeout(
        &FinishContext {
            task: &tasks[winner],
            root,
            edit: &edits[winner],
            baseline: &baseline,
            checkpoint: &checkpoints[winner],
            dirty: false,
        },
        value,
        &identity,
        None,
    );
    let mut accepted = vec![winner];
    for i in pending {
        let rebased = reply_json(&workers.one(
            i,
            request(&edits[i], &["worktree", "rebase", "--onto", "main"]),
        ));
        assert_eq!(rebased["clean"], true, "{rebased}");
        let older = accepted[0];
        // Race a newly rebased different Task against a retry of an older receipt.
        let results = workers.together(vec![
            (
                i,
                request(&edits[i], &["task", "finish", &tasks[i], "--local"]),
            ),
            (
                older,
                request(root, &["task", "finish", &tasks[older], "--local"]),
            ),
        ]);
        let context = FinishContext {
            task: &tasks[i],
            root,
            edit: &edits[i],
            baseline: &rebased["rebase"]["new_base_commit_id"],
            checkpoint: &rebased["rebase"]["new_head_commit_id"],
            dirty: false,
        };
        let (value, identity) = workflow_process::finish_reply(&context, &results[0].1)
            .expect("rebased Task must apply");
        // This completed older receipt may validly observe a newer target.
        reply_json(&results[1].1);
        let newer = finish_closeout(&context, value, &identity, None);
        accepted.push(i);
        assert_eq!(
            cli_json(root, &["branch", "show", "main",])["head_commit_id"],
            newer["result_commit_id"]
        );
        for &owner in &accepted {
            assert_eq!(
                fs::read_to_string(root.join(&files[owner])).unwrap(),
                format!("accepted author {owner}\n")
            );
        }
    }
    let head = cli_json(root, &["branch", "show", "main"])["head_commit_id"].clone();
    let receipts = fs::read(root.join(".ait/binary-db/land.bin")).unwrap();
    for (_, reply) in workers.together(
        (0..4)
            .map(|i| (i, request(root, &["task", "finish", &tasks[i], "--local"])))
            .collect(),
    ) {
        reply_json(&reply);
    }
    assert_eq!(
        fs::read(root.join(".ait/binary-db/land.bin")).unwrap(),
        receipts
    );
    assert_eq!(
        cli_json(root, &["branch", "show", "main",])["head_commit_id"],
        head
    );
    for i in 0..4 {
        assert!(!edits[i].exists());
        assert_eq!(
            cli_json(root, &["task", "show", &tasks[i], "--local",])["status"],
            "completed"
        );
        assert_eq!(
            fs::read_to_string(root.join(&files[i])).unwrap(),
            format!("accepted author {i}\n")
        );
        let blame = cli_json(root, &["blame", &files[i]]);
        let lines = blame["hunks"].as_array().unwrap();
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0]["task_id"], tasks[i]);
    }
    workers.finish();
}
