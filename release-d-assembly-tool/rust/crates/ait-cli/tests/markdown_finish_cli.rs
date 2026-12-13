//! Markdown excluded from code snapshots must survive finish and cleanup.
#[path = "support/cli_binary.rs"]
mod cli_binary;
#[path = "support/native_home.rs"]
mod native_home;
#[path = "support/cli_result.rs"]
mod result_reader;
#[path = "support/sprint_card.rs"]
mod sprint_card;
#[path = "support/workflow_repository.rs"]
mod workflow_repository;

use ait_core::json_support::{JsonCodec, JsonValue};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use tempfile::TempDir;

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
    JsonCodec::parse_slice_with_error_prefix(&output.stdout, "CLI JSON")
        .map(result_reader::data)
        .unwrap()
}

fn start(root: &Path, edit: &Path) -> JsonValue {
    let source = sprint_card::write(
        root,
        edit.file_name().unwrap().to_str().unwrap(),
        "Markdown preservation fixture",
    );
    json(
        root,
        &[
            "task",
            "start",
            "--from",
            &source,
            "--intent",
            "Preserve Markdown fixture",
            "--local",
            "--edit-root",
            edit.to_str().unwrap(),
        ],
    )
}

fn finish(edit: &Path, task: &str, message: Option<&str>) -> Output {
    let mut args = vec!["task", "finish", task, "--local"];
    if let Some(message) = message {
        args.extend(["--message", message]);
    }
    run(edit, &args)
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
        &[
            "config",
            "set",
            "--user-name",
            "Markdown Fixture",
            "--user-email",
            "markdown@example.invalid",
        ],
    );
    let seed = temp.path().canonicalize().unwrap().join("seed");
    let task = start(&root, &seed);
    fs::write(seed.join("base.txt"), "baseline\n").unwrap();
    fs::write(seed.join("legacy.markdown"), "original legacy bytes\n").unwrap();
    let output = finish(
        &seed,
        task["task_id"].as_str().unwrap(),
        Some("Fixture baseline"),
    );
    assert!(output.status.success(), "{}", text(&output));
    (temp, root)
}

fn assert_refused(output: &Output, path: &str) {
    assert!(!output.status.success(), "{}", text(output));
    let detail = text(output);
    assert!(detail.contains("uncollected Markdown"), "{detail}");
    assert!(detail.contains(path), "{detail}");
    assert!(detail.contains("ait plan sync"), "{detail}");
}

#[test]
fn finish_retains_markdown_only_and_uppercase_edits_without_a_receipt() {
    for path in ["draft.md", "draft.MD"] {
        let (temp, root) = initialized();
        let edit = temp.path().canonicalize().unwrap().join("draft");
        let task = start(&root, &edit);
        let task = task["task_id"].as_str().unwrap();
        fs::write(edit.join("feature.txt"), "reviewed code\n").unwrap();
        json(
            &edit,
            &["commit", task, "--message", "Fixture code candidate"],
        );
        let root_before = json(&root, &["status"])["head_commit_id"].clone();
        let candidate = json(&edit, &["status"])["head_commit_id"].clone();
        fs::write(edit.join(path), "uncollected author notes\n").unwrap();
        assert_refused(&finish(&edit, task, None), path);
        assert_eq!(
            fs::read_to_string(edit.join(path)).unwrap(),
            "uncollected author notes\n"
        );
        assert_eq!(json(&root, &["status"])["head_commit_id"], root_before);
        assert_eq!(json(&edit, &["status"])["head_commit_id"], candidate);
        let state = json(&edit, &["task", "show", task, "--local"]);
        assert_eq!(state["status"], "active");
        assert!(state["local_finish"].is_null());
        assert!(!root.join("feature.txt").exists());
    }
}

#[test]
fn mixed_finish_refuses_before_automatic_capture_and_can_retry_after_plan_sync() {
    let (temp, root) = initialized();
    let edit = temp.path().canonicalize().unwrap().join("mixed");
    let task = start(&root, &edit);
    let task = task["task_id"].as_str().unwrap();
    let head = json(&edit, &["status"])["head_commit_id"].clone();
    fs::write(edit.join("feature.txt"), "new code\n").unwrap();
    fs::write(edit.join("notes.md"), "# Collected notes\n").unwrap();
    assert_refused(
        &finish(&edit, task, Some("Fixture mixed changes")),
        "notes.md",
    );
    assert_eq!(json(&edit, &["status"])["head_commit_id"], head);
    assert_eq!(json(&root, &["status"])["head_commit_id"], head);
    assert_eq!(
        fs::read_to_string(edit.join("notes.md")).unwrap(),
        "# Collected notes\n"
    );
    assert_eq!(
        fs::read_to_string(edit.join("feature.txt")).unwrap(),
        "new code\n"
    );
    json(&edit, &["plan", "sync", "notes.md", "--local"]);
    let output = finish(&edit, task, Some("Fixture synced Markdown and code"));
    assert!(output.status.success(), "{}", text(&output));
    assert!(!edit.exists());
    assert_eq!(
        fs::read_to_string(root.join("feature.txt")).unwrap(),
        "new code\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("notes.md")).unwrap(),
        "# Collected notes\n"
    );
}

#[test]
fn markdown_rename_retains_both_current_and_snapshot_content() {
    let (temp, root) = initialized();
    let edit = temp.path().canonicalize().unwrap().join("rename");
    let task = start(&root, &edit);
    let task = task["task_id"].as_str().unwrap();
    let head = json(&edit, &["status"])["head_commit_id"].clone();
    fs::rename(edit.join("legacy.markdown"), edit.join("legacy.md")).unwrap();
    fs::write(edit.join("legacy.md"), "renamed and edited bytes\n").unwrap();
    assert_refused(
        &finish(&edit, task, Some("Fixture Markdown rename")),
        "legacy.md",
    );
    assert_eq!(json(&edit, &["status"])["head_commit_id"], head);
    assert_eq!(
        fs::read_to_string(edit.join("legacy.md")).unwrap(),
        "renamed and edited bytes\n"
    );
    let delta = json(&edit, &["diff"]);
    assert!(
        delta["files"].as_array().unwrap().iter().any(|file| {
            file["path"] == "legacy.markdown"
                && file["text"]["diff"]
                    .as_str()
                    .unwrap_or("")
                    .contains("original legacy bytes")
        }),
        "{delta}"
    );
    assert_eq!(
        fs::read_to_string(root.join("legacy.markdown")).unwrap(),
        "original legacy bytes\n"
    );
}

#[test]
fn manual_removal_protects_uncollected_markdown_even_with_force() {
    let (temp, root) = initialized();
    let edit = temp.path().canonicalize().unwrap().join("manual");
    let task = start(&root, &edit);
    let name = task["worktree"]["name"].as_str().unwrap();
    fs::write(edit.join("private-notes.MD"), "retain manual notes\n").unwrap();
    for force in [false, true] {
        let mut args = vec!["worktree", "remove", name, "--delete-path", "--yes"];
        if force {
            args.push("--force");
        }
        assert_refused(&run(&root, &args), "private-notes.MD");
        assert_eq!(
            fs::read_to_string(edit.join("private-notes.MD")).unwrap(),
            "retain manual notes\n"
        );
        assert!(edit.join(".ait-worktree.json").exists());
    }
}

#[cfg(unix)]
fn non_round_tripping_markdown_names() -> Vec<PathBuf> {
    vec![
        PathBuf::from(r"notes\design.md"),
        PathBuf::from(r"notes\folder").join("design.MD"),
        PathBuf::from(r"notes\.").join("design.md"),
        PathBuf::from("notes\\").join("design.md"),
    ]
}

#[cfg(unix)]
fn assert_non_round_tripping_markdown_is_retained(remove: bool) {
    for relative in non_round_tripping_markdown_names() {
        let (temp, root) = initialized();
        let edit = temp.path().canonicalize().unwrap().join("physical-names");
        let started = start(&root, &edit);
        let task = started["task_id"].as_str().unwrap();
        let worktree = started["worktree"]["name"].as_str().unwrap();
        let head = json(&edit, &["status"])["head_commit_id"].clone();
        let path = edit.join(&relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, b"only handwritten draft\n").unwrap();
        if relative.parent() == Some(Path::new(r"notes\folder")) {
            // A different, legitimately synced portable path cannot prove
            // retention of the physical directory containing a backslash.
            let portable = relative.to_str().unwrap().replace('\\', "/");
            let alias = edit.join(&portable);
            fs::create_dir_all(alias.parent().unwrap()).unwrap();
            fs::write(&alias, b"# Separately synced alias\n").unwrap();
            json(&edit, &["plan", "sync", &portable, "--local"]);
        }
        fs::write(edit.join("feature.txt"), b"ordinary code\n").unwrap();
        let output = if remove {
            run(
                &root,
                &[
                    "worktree",
                    "remove",
                    worktree,
                    "--delete-path",
                    "--force",
                    "--yes",
                ],
            )
        } else {
            finish(&edit, task, Some("Fixture physical Markdown name"))
        };
        assert!(!output.status.success(), "{relative:?}: {}", text(&output));
        let envelope =
            JsonCodec::parse_slice_with_error_prefix(&output.stdout, "CLI JSON").unwrap();
        let message = envelope["error"]["message"].as_str().unwrap();
        assert!(message.contains(&format!("{relative:?}")), "{message}");
        assert!(message.contains("worktree is retained"), "{message}");
        assert_eq!(fs::read(&path).unwrap(), b"only handwritten draft\n");
        assert_eq!(
            fs::read(edit.join("feature.txt")).unwrap(),
            b"ordinary code\n"
        );
        assert!(edit.join(".ait-worktree.json").exists());
        assert!(!root.join(&relative).exists());
        assert!(!root.join("feature.txt").exists());
        assert_eq!(json(&edit, &["status"])["head_commit_id"], head);
        assert_eq!(json(&root, &["status"])["head_commit_id"], head);
    }
}

#[cfg(unix)]
#[test]
fn non_round_tripping_markdown_names_block_mixed_finish() {
    assert_non_round_tripping_markdown_is_retained(false);
}

#[cfg(unix)]
#[test]
fn non_round_tripping_markdown_names_block_worktree_removal() {
    assert_non_round_tripping_markdown_is_retained(true);
}

#[test]
fn already_missing_worktree_removal_keeps_recovery_available() {
    let (temp, root) = initialized();
    let edit = temp.path().canonicalize().unwrap().join("removed");
    let task = start(&root, &edit);
    let name = task["worktree"]["name"].as_str().unwrap();
    fs::remove_dir_all(&edit).unwrap();
    let result = json(
        &root,
        &[
            "worktree",
            "remove",
            name,
            "--delete-path",
            "--force",
            "--yes",
        ],
    );
    assert_eq!(result["removed_count"], 1);
    assert!(root.join("docs/roles/1_Developer.md").is_file());
}

#[test]
fn code_finish_preserves_unrelated_root_drafts_and_shared_docs() {
    let (temp, root) = initialized();
    fs::write(root.join("root-draft.md"), "preexisting root draft\n").unwrap();
    fs::write(
        root.join("docs/shared-draft.md"),
        "preexisting shared draft\n",
    )
    .unwrap();
    let edit = temp.path().canonicalize().unwrap().join("code-only");
    let task = start(&root, &edit);
    fs::write(edit.join("feature.txt"), "ordinary code\n").unwrap();
    let output = finish(
        &edit,
        task["task_id"].as_str().unwrap(),
        Some("Fixture code only"),
    );
    assert!(output.status.success(), "{}", text(&output));
    assert!(!edit.exists());
    assert_eq!(
        fs::read_to_string(root.join("root-draft.md")).unwrap(),
        "preexisting root draft\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("docs/shared-draft.md")).unwrap(),
        "preexisting shared draft\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("feature.txt")).unwrap(),
        "ordinary code\n"
    );
}

#[test]
fn plan_synced_uppercase_markdown_is_retained_after_normal_finish() {
    let (temp, root) = initialized();
    let edit = temp.path().canonicalize().unwrap().join("synced");
    let task = start(&root, &edit);
    let task = task["task_id"].as_str().unwrap();
    fs::write(edit.join("feature.txt"), "reviewed code\n").unwrap();
    json(
        &edit,
        &["commit", task, "--message", "Fixture code candidate"],
    );
    fs::write(edit.join("notes.MD"), "# Synced author notes\n").unwrap();
    json(&edit, &["plan", "sync", "notes.MD", "--local"]);
    let output = finish(&edit, task, None);
    assert!(output.status.success(), "{}", text(&output));
    assert!(!edit.exists());
    assert_eq!(
        fs::read_to_string(root.join("notes.MD")).unwrap(),
        "# Synced author notes\n"
    );
}

#[cfg(unix)]
#[test]
fn a_root_link_back_to_the_worktree_does_not_prove_retention() {
    let (temp, root) = initialized();
    let edit = temp.path().canonicalize().unwrap().join("linked");
    let task = start(&root, &edit);
    let name = task["worktree"]["name"].as_str().unwrap();
    fs::write(edit.join("draft.md"), "only physical authored copy\n").unwrap();
    std::os::unix::fs::symlink(edit.join("draft.md"), root.join("draft.md")).unwrap();
    let output = run(
        &root,
        &["worktree", "remove", name, "--delete-path", "--yes"],
    );
    assert_refused(&output, "draft.md");
    assert_eq!(
        fs::read_to_string(root.join("draft.md")).unwrap(),
        "only physical authored copy\n"
    );
}

#[test]
fn an_independent_root_copy_retains_identical_unsynced_markdown() {
    let (temp, root) = initialized();
    fs::write(root.join("root-draft.md"), "retained root draft\n").unwrap();
    let edit = temp.path().canonicalize().unwrap().join("root-copy");
    let task = start(&root, &edit);
    fs::write(edit.join("root-draft.md"), "retained root draft\n").unwrap();
    fs::write(edit.join("feature.txt"), "ordinary code\n").unwrap();
    let output = finish(
        &edit,
        task["task_id"].as_str().unwrap(),
        Some("Fixture retained Markdown"),
    );
    assert!(output.status.success(), "{}", text(&output));
    assert!(!edit.exists());
    assert_eq!(
        fs::read_to_string(root.join("root-draft.md")).unwrap(),
        "retained root draft\n"
    );
}
