//! Real CLI boundaries preserve native identity, effects and recovery phases.
#[path = "support/cli_binary.rs"]
mod cli_binary;
#[path = "support/native_home.rs"]
mod native_home;
#[path = "support/workflow_package_fixture.rs"]
mod package_fixture;
#[path = "support/cli_result.rs"]
mod result_reader;
#[path = "support/sprint_card.rs"]
mod sprint_card;
use ait_cli::init_surface::{init_repo, InitRequest};
use ait_core::json_support::{JsonCodec, JsonValue};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};
use tempfile::TempDir;

fn fixture() -> (TempDir, PathBuf) {
    let temp = TempDir::new().unwrap();
    let root = temp.path().canonicalize().unwrap().join("repo");
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("literal snapshot line.txt"),
        "baseline snapshot line\n",
    )
    .unwrap();
    init_repo(&InitRequest {
        root: root.clone(),
        name: Some("vocabulary-test".into()),
        default_line: "main".into(),
        policy_profile: "prototype".into(),
        default_author_mode: "ai_only_experimental".into(),
        default_model: None,
        repair_existing: false,
    })
    .unwrap();
    assert!(
        run(&root, &["config", "set", "--user-name", "vocabulary-test"])
            .status
            .success()
    );
    (temp, root)
}
fn run(root: &Path, args: &[&str]) -> Output {
    let mut command = Command::new(cli_binary::selected(env!("CARGO_BIN_EXE_ait-cli")));
    command
        .current_dir(root)
        .env("CODEX_HOME", native_home::path())
        .env_remove("CODEX_THREAD_ID")
        .env_remove("CODEX_SESSION_ID")
        .env_remove("CLAUDE_CODE_HOST_SESSION_ID")
        .env_remove("OPENCODE_SESSION_ID")
        .env_remove("OPENCODE")
        .env_remove("ANTIGRAVITY_CONVERSATION_ID")
        .env_remove("ANTIGRAVITY_AGENT")
        .env_remove("ANTIGRAVITY_LS_ADDRESS")
        .env_remove("ANTIGRAVITY_CSRF_TOKEN")
        .env_remove("ANTIGRAVITY_PROJECT_ID")
        .env_remove("ANTIGRAVITY_APP_DATA_DIR")
        .env_remove("ANTIGRAVITY_EXECUTABLE_DATA_DIR")
        .args(args);
    let output = command.output().unwrap();
    cli_binary::capture(&command, &output);
    output
}
fn result(root: &Path, args: &[&str], exit: i32) -> JsonValue {
    let output = run(root, args);
    result_reader::result(&output);
    assert_eq!(
        output.status.code(),
        Some(exit),
        "{args:?}\nstdout:{}\nstderr:{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let value =
        JsonCodec::parse_slice_with_error_prefix(&output.stdout, "single public result").unwrap();
    assert_eq!(value["contract"], "ait-cli-result/v2");
    value
}

#[test]
fn retired_vcs_options_are_rejected_at_every_entry_before_project_writes() {
    fn tree(root: &Path) -> std::collections::BTreeMap<PathBuf, (String, Vec<u8>)> {
        fn walk(
            root: &Path,
            path: &Path,
            rows: &mut std::collections::BTreeMap<PathBuf, (String, Vec<u8>)>,
        ) {
            for entry in fs::read_dir(path).unwrap() {
                let entry = entry.unwrap();
                let path = entry.path();
                let kind = entry.file_type().unwrap();
                let (label, bytes) = if kind.is_symlink() {
                    (
                        "link",
                        fs::read_link(&path)
                            .unwrap()
                            .to_string_lossy()
                            .as_bytes()
                            .to_vec(),
                    )
                } else if kind.is_dir() {
                    ("directory", Vec::new())
                } else {
                    assert!(kind.is_file());
                    ("file", fs::read(&path).unwrap())
                };
                rows.insert(
                    path.strip_prefix(root).unwrap().into(),
                    (label.into(), bytes),
                );
                if kind.is_dir() {
                    walk(root, &path, rows);
                }
            }
        }
        let mut rows = std::collections::BTreeMap::new();
        walk(root, root, &mut rows);
        rows
    }
    let (temp, root) = fixture();
    let edit = temp.path().canonicalize().unwrap().join("option-edit");
    let started = start(&root, &edit);
    let task = started["task_id"].as_str().unwrap();
    fs::write(edit.join("literal snapshot line.txt"), "option source\n").unwrap();
    let created = result(&edit, &["commit", task, "-m", "Exact option source"], 0);
    let commit = created["data"]["commit_id"].as_str().unwrap();
    let native = result_reader::native_id(commit);
    let forbidden_edit = temp.path().join("must-not-create");
    let cases = [
        (
            vec!["branch", "create", "retired-branch"],
            "--from-snapshot",
            native.as_str(),
        ),
        (
            vec!["blame", "literal snapshot line.txt"],
            "--snapshot",
            native.as_str(),
        ),
        (
            vec!["release", "adapter", "check", "--version", "1.2.3"],
            "--line",
            "main",
        ),
        (
            vec!["release", "adapter", "build", "--version", "1.2.3"],
            "--line",
            "main",
        ),
        (
            vec!["release", "candidate", "create", "--version", "1.2.3"],
            "--line",
            "main",
        ),
        (vec!["pull"], "--line", "main"),
        (vec!["push"], "--line", "main"),
        (
            vec![
                "task",
                "start",
                "--local",
                "--title",
                "Rejected",
                "--intent",
                "No writes",
                "--edit-root",
                forbidden_edit.to_str().unwrap(),
            ],
            "--target-line",
            "main",
        ),
        (
            vec!["change", "create", task, "--title", "Rejected", "--local"],
            "--base-line",
            "main",
        ),
        (
            vec!["change", "create", task, "--title", "Rejected", "--local"],
            "--fork-snapshot",
            native.as_str(),
        ),
        (
            vec!["tag", "create", "retired-tag", "--message", "No writes"],
            "--snapshot",
            native.as_str(),
        ),
        (vec!["worktree", "status"], "--snapshot", native.as_str()),
        (vec!["worktree", "status"], "--line", "main"),
        (
            vec!["worktree", "restore", "--dry-run"],
            "--snapshot",
            native.as_str(),
        ),
        (vec!["worktree", "restore", "--dry-run"], "--line", "main"),
        (vec!["worktree", "sync", "--dry-run"], "--line", "main"),
        (
            vec!["workflow", "ready", task, "--apply"],
            "--snapshot-message",
            "No writes",
        ),
    ];
    for (prefix, retired, value) in cases {
        for joined in [false, true] {
            let before = tree(temp.path());
            let mut argv = prefix.clone();
            let combined = format!("{retired}={value}");
            if joined {
                argv.push(&combined);
            } else {
                argv.extend([retired, value]);
            }
            let rejected = result(&edit, &argv, 2);
            assert_eq!(
                rejected["error"]["code"], "cli.invalid_usage",
                "{argv:?}: {rejected}"
            );
            assert_eq!(
                rejected["error"]["details"]["kind"], "unknown_option",
                "{argv:?}: {rejected}"
            );
            assert_eq!(
                rejected["data"]["operation_started"], false,
                "{argv:?}: {rejected}"
            );
            assert!(
                tree(temp.path()) == before,
                "{argv:?} wrote project or worktree state"
            );
        }
    }
    for (name, id) in [("from-public", commit), ("from-native", native.as_str())] {
        let branch = result(&edit, &["branch", "create", name, "--from-commit", id], 0);
        assert_eq!(branch["data"]["head_commit_id"], commit);
    }
    let blame = result(
        &edit,
        &[
            "blame",
            "literal snapshot line.txt",
            "--commit",
            &native,
            "--line",
            "1",
        ],
        0,
    );
    assert_eq!(blame["data"]["resolved_commit_id"], commit);
    let branch = ait_cli::runtime::RepoRuntime::discover_from_path(&edit)
        .unwrap()
        .current_line_name()
        .unwrap();
    for (selector, selected) in [("--commit", native.as_str()), ("--branch", branch.as_str())] {
        result(&edit, &["worktree", "status", selector, selected], 0);
        result(
            &edit,
            &["worktree", "restore", selector, selected, "--dry-run"],
            0,
        );
    }
    result(
        &edit,
        &["worktree", "sync", "--branch", &branch, "--dry-run"],
        0,
    );
    let revision = result(
        &edit,
        &[
            "change",
            "create",
            task,
            "--title",
            "Exact current options",
            "--base-branch",
            &branch,
            "--fork-commit",
            &native,
            "--local",
        ],
        0,
    );
    assert_eq!(revision["data"]["change_ref"], format!("{task}/C-01"));
}

#[test]
fn commit_inspection_selects_changes_and_retrieves_the_same_complete_tree() {
    let (temp, root) = fixture();
    let edit = temp.path().canonicalize().unwrap().join("inventory-edit");
    let started = start(&root, &edit);
    let task = started["task_id"].as_str().unwrap();
    for i in 0..40 {
        fs::write(edit.join(format!("retained-{i}.rs")), "fn retained() {}\n").unwrap();
    }
    result(
        &edit,
        &["commit", task, "-m", "Establish the retained tree"],
        0,
    );
    fs::write(edit.join("retained-0.rs"), "fn changed() {}\n").unwrap();
    let created = result(&edit, &["commit", task, "-m", "Change one file"], 0);
    let id = created["data"]["commit_id"].as_str().unwrap();
    assert!(created["data"].get("files").is_none());
    assert_eq!(created["data"]["capture_changes"]["shown"], 0);
    assert!(created["data"]["capture_changes"]["total"].is_null());
    let parent = created["data"]["parent_commit_id"].as_str().unwrap();
    assert_eq!(
        created["data"]["capture_changes"]["continuation"]["command"],
        format!("ait commit diff {parent} {id}")
    );
    let changes = result(&edit, &["commit", "diff", parent, id], 0);
    assert_eq!(changes["data"]["files"].as_array().unwrap().len(), 1);
    assert_eq!(changes["data"]["files"][0]["path"], "retained-0.rs");
    let summary = result(&edit, &["commit", "show", id], 0);
    let tree = result(&edit, &["commit", "show", id, "--files"], 0);
    let data = &summary["data"];
    assert!(data.get("files").is_none());
    assert_eq!(data["tree_inventory"]["shown"], 0);
    assert_eq!(
        data["tree_inventory"]["total"],
        tree["data"]["files"].as_array().unwrap().len()
    );
    assert_eq!(data["tree_inventory"]["completeness"], "bounded");
    assert_eq!(
        data["tree_inventory"]["continuation"]["command"],
        format!("ait commit show {id} --files")
    );
    assert_eq!(tree["data"]["tree_inventory"]["completeness"], "complete");
    assert_eq!(data["delta"], tree["data"]["delta"]);
    assert_eq!(data["delta"]["files"].as_array().unwrap().len(), 1);
    assert!(summary.to_string().len() < tree.to_string().len() / 2);
    let legacy = result_reader::native_id(id);
    assert_eq!(summary, result(&edit, &["commit", "show", &legacy], 0));
    let repo = ait_cli::runtime::RepoRuntime::discover_from_path(&edit).unwrap();
    let raw = ait_cli::binding_services::inspect_snapshot(&repo, &legacy, true).unwrap();
    assert_eq!(raw["payload"]["files"], tree["data"]["files"]);
    // The original root commit has no primary-parent delta to stand in for its tree.
    let initial = started["binding"]["base_commit_id"].as_str().unwrap();
    let initial = result(&edit, &["commit", "show", initial], 0);
    assert!(initial["data"]["delta"].is_null());
    assert!(initial["data"]["files"].is_array());
    assert_eq!(
        initial["data"]["tree_inventory"]["completeness"],
        "complete"
    );
}
fn start(root: &Path, edit: &Path) -> JsonValue {
    result(
        root,
        &[
            "task",
            "start",
            "--from",
            &sprint_card::write(
                root,
                edit.file_name().unwrap().to_str().unwrap(),
                "Verify public vocabulary",
            ),
            "--intent",
            "Verify public vocabulary",
            "--local",
            "--edit-root",
            edit.to_str().unwrap(),
        ],
        0,
    )["data"]
        .clone()
}

#[test]
fn commit_aliases_tags_and_literal_content_keep_one_native_identity() {
    let (temp, root) = fixture();
    let edit = temp.path().canonicalize().unwrap().join("edit");
    let started = start(&root, &edit);
    let task = started["task_id"].as_str().unwrap();
    fs::write(
        edit.join("literal snapshot line.txt"),
        "first snapshot line\n",
    )
    .unwrap();
    let first = result(
        &edit,
        &[
            "commit",
            task,
            "-m",
            "literal snapshot line SNP-0123456789AB",
        ],
        0,
    )["data"]["commit_id"]
        .as_str()
        .unwrap()
        .to_string();
    fs::write(
        edit.join("literal snapshot line.txt"),
        "second snapshot line\n",
    )
    .unwrap();
    let second = result(&edit, &["commit", task, "-m", "second"], 0)["data"]["commit_id"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(first.starts_with("CMT-") && second.starts_with("CMT-"));
    let old_first = first.replacen("CMT-", "SNP-", 1);
    let old_second = second.replacen("CMT-", "SNP-", 1);
    assert_eq!(
        result(&edit, &["commit", "show", &second], 0),
        result(&edit, &["commit", "show", &old_second], 0)
    );
    let diff = result(&edit, &["commit", "diff", &old_first, &second], 0);
    assert_eq!(
        diff["data"]["files"][0]["path"],
        "literal snapshot line.txt"
    );
    assert_eq!(diff["data"]["files"][0]["change_kind"], "modified");
    let history = result(&edit, &["commit", "list", "--all"], 0);
    assert_eq!(history["data"]["total"], 3);
    assert_eq!(
        history["data"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["commit_id"] == first)
            .unwrap()["message"],
        "literal snapshot line SNP-0123456789AB"
    );
    for name in [old_first.as_str(), first.as_str(), "CMT-invalid"] {
        let tag = result(
            &edit,
            &[
                "tag",
                "create",
                name,
                "--commit",
                &second,
                "--message",
                "literal tag name",
            ],
            0,
        );
        assert_eq!(tag["data"]["name"], name);
    }
    assert_eq!(
        result(&edit, &["commit", "show", &first], 0)["data"]["commit_id"],
        first
    );
    assert_eq!(
        result(&edit, &["commit", "show", &old_first], 0)["data"]["commit_id"],
        first
    );
    assert_eq!(
        result(&edit, &["commit", "show", "CMT-invalid"], 0)["data"]["commit_id"],
        second
    );
    assert_eq!(
        result(&edit, &["commit", "show", "CMT-malformed"], 1)["outcome"],
        "error"
    );
    let branch = result(
        &root,
        &[
            "branch",
            "create",
            "SNP-0123456789AB",
            "--from-commit",
            &first,
        ],
        0,
    );
    assert_eq!(branch["data"]["branch_name"], "SNP-0123456789AB");
    assert_eq!(branch["data"]["head_commit_id"], first);
    let missing = result(
        &root,
        &["branch", "switch", "literal snapshot line missing"],
        1,
    );
    assert_eq!(
        missing["error"]["message"],
        "Unknown branch: literal snapshot line missing"
    );
    let finish = result(&root, &["task", "finish", task, "--local"], 0);
    assert_eq!(finish["outcome"], "ok");
    assert_eq!(finish["data"]["result_commit_id"], second);
    assert_eq!(finish["data"]["local_finish"]["result_commit_id"], second);
    assert!(!edit.exists());
}

#[test]
fn task_finish_text_uses_public_commit_in_team_handoff_after_cleanup() {
    let (temp, root) = fixture();
    let edit = temp.path().canonicalize().unwrap().join("edit");
    let started = start(&root, &edit);
    let task = started["task_id"].as_str().unwrap();
    fs::write(edit.join("literal snapshot line.txt"), "changed\n").unwrap();
    let captured = result(&edit, &["commit", task, "-m", "literal snapshot line"], 0);
    let commit = captured["data"]["commit_id"].as_str().unwrap();

    // Enable the handoff on this isolated repo without starting any team sessions.
    let config_path = root.join(".ait/config.json");
    let mut config: JsonValue = serde_json::from_slice(&fs::read(&config_path).unwrap()).unwrap();
    config["agent_teams"] = JsonValue::Bool(true);
    fs::write(config_path, config.to_string()).unwrap();

    let output = run(&root, &["task", "finish", task, "--local"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    let completion = result_reader::result(&output);
    assert_eq!(completion["outcome"], "ok");
    let data = &completion["data"];
    assert_eq!(data["task_id"], task);
    assert_eq!(data["result_commit_id"], commit);
    assert_eq!(data["bound_worktree_cleanup"]["status"], "removed");
    assert_eq!(data["team_handoff"]["task_id"], task, "{completion}");
    assert_eq!(data["team_handoff"]["scope"], "local");
    assert_eq!(data["team_handoff"]["notification_sent"], false);
    assert!(!edit.exists());
}

#[test]
fn accepted_abandon_preserves_partial_cleanup_and_retries_only_closeout() {
    let (temp, root) = fixture();
    let edit = temp.path().canonicalize().unwrap().join("edit");
    let started = start(&root, &edit);
    let task = started["task_id"].as_str().unwrap();
    let first = result(&root, &["task", "abandon", task, "--local"], 1);
    assert_eq!(first["outcome"], "partial");
    assert_eq!(first["data"]["status"], "abandoned");
    assert_eq!(first["data"]["bound_worktree_cleanup"]["status"], "failed");
    assert_eq!(
        first["data"]["next_action"]["code"],
        "resume_task_abandon_cleanup"
    );
    assert!(edit.exists());
    let retry = result(&root, &["task", "abandon", task, "--local"], 1);
    assert_eq!(retry["outcome"], "partial");
    assert_eq!(retry["data"]["already_abandoned"], true);
    assert_eq!(retry["data"]["closed_at"], first["data"]["closed_at"]);
    let name = started["worktree"]["name"].as_str().unwrap();
    result(
        &root,
        &["worktree", "remove", name, "--delete-path", "--yes"],
        0,
    );
    let recovered = result(&root, &["task", "abandon", task, "--local"], 0);
    assert_eq!(recovered["outcome"], "ok");
    assert_eq!(recovered["data"]["already_abandoned"], true);
    assert!(!edit.exists());
}

#[test]
fn external_update_hydrates_either_exact_prefix_and_writes_a_native_lock() {
    use ait_core::external::lockfile::{ExternalLockCodec, TomlExternalLockCodec};

    for public_selector in [false, true] {
        let (temp, root) = fixture();
        let edit = temp.path().canonicalize().unwrap().join("edit");
        let started = start(&root, &edit);
        let task = started["task_id"].as_str().unwrap();
        let name = "literal snapshot line.txt";

        fs::write(edit.join(name), "old contents\n").unwrap();
        let old = result(&edit, &["commit", task, "-m", "Old pin"], 0);
        let old_public_id = old["data"]["commit_id"].as_str().unwrap();
        let old_native_id = old_public_id.replacen("CMT-", "SNP-", 1);
        fs::write(edit.join(name), "new contents\n").unwrap();
        let new = result(&edit, &["commit", task, "-m", "New pin"], 0);
        let new_public_id = new["data"]["commit_id"].as_str().unwrap();
        let new_native_id = new_public_id.replacen("CMT-", "SNP-", 1);
        result(&root, &["task", "finish", task, "--local"], 0);

        let manifest = root.join("ait-external.toml");
        let lock = root.join("ait-external.lock");
        fs::write(
            &manifest,
            format!(
                r#"[[external]]
name = "released-source"
repo_name = "vocabulary-test"
repository_index = 0
remote = "origin"
line = "main"
snapshot = "{old_native_id}"
materialize_to = ".ait-external/released-source"
license = "Apache-2.0"
"#
            ),
        )
        .unwrap();
        result(&root, &["external", "update", "--no-recursive"], 0);
        let materialized = root.join(".ait-external/released-source").join(name);
        assert_eq!(fs::read_to_string(&materialized).unwrap(), "old contents\n");
        let old_lock = fs::read(&lock).unwrap();
        assert_eq!(
            TomlExternalLockCodec
                .parse_lockfile(&old_lock)
                .unwrap()
                .nodes[0]
                .snapshot,
            old_native_id
        );

        let selector = if public_selector {
            new_public_id
        } else {
            &new_native_id
        };
        let update = result(
            &root,
            &[
                "external",
                "update",
                "released-source",
                "--to",
                selector,
                "--no-recursive",
            ],
            0,
        );
        assert_eq!(update["command"], "external.update");
        assert_eq!(
            update["data"]["changed_pins"][0]["previous_commit_id"],
            old_public_id
        );
        assert_eq!(
            update["data"]["changed_pins"][0]["new_commit_id"],
            new_public_id
        );
        assert_eq!(fs::read_to_string(&materialized).unwrap(), "new contents\n");
        let written = fs::read_to_string(&lock).unwrap();
        assert!(
            written.contains(&format!("commit = \"{new_public_id}\"")),
            "{written}"
        );
        assert!(written.contains("branch = \"main\""), "{written}");
        assert!(!written.contains(&new_native_id));
        assert!(!written.contains("snapshot ="));
        assert!(!written.contains("line ="));
        assert_eq!(
            TomlExternalLockCodec
                .parse_lockfile(written.as_bytes())
                .unwrap()
                .nodes[0]
                .snapshot,
            new_native_id
        );

        let text = run(
            &root,
            &[
                "external",
                "update",
                "released-source",
                "--to",
                new_public_id,
                "--no-recursive",
            ],
        );
        assert!(
            text.status.success(),
            "{}",
            String::from_utf8_lossy(&text.stderr)
        );
        assert!(String::from_utf8(text.stdout)
            .unwrap()
            .contains(new_public_id));
        assert_eq!(fs::read_to_string(&lock).unwrap(), written);
    }
}

#[test]
fn zero_cleanup_limits_reach_the_existing_domain_policy() {
    let (_temp, root) = fixture();
    let canonical = result(&root, &["branch", "cleanup", "--limit", "0"], 1);
    assert_ne!(canonical["error"]["code"], "INVALID_REQUEST");
    let preview = result(
        &root,
        &["worktree", "cleanup", "--dry-run", "--limit", "0"],
        0,
    );
    assert_eq!(preview["outcome"], "ok");
    assert_eq!(preview["data"]["planned_count"], 0);
}

#[test]
fn remote_accepted_retry_normalizes_both_pin_spellings_without_another_effect() {
    for public_first in [true, false] {
        let fixture = package_fixture::Fixture::new();
        let edit = fixture.scratch.join("prefix-retry");
        let started = result(
            &fixture.root,
            &[
                "task",
                "start",
                "--title",
                "Prefix retry",
                "--intent",
                "Keep one native identity",
                "--local",
                "--edit-root",
                edit.to_str().unwrap(),
            ],
            0,
        );
        let task = started["data"]["task_id"].as_str().unwrap();
        fs::write(edit.join("prefix.txt"), "same accepted source\n").unwrap();
        let local = result(
            &edit,
            &[
                "task",
                "finish",
                task,
                "--message",
                "Prefix candidate",
                "--local",
            ],
            0,
        );
        assert!(local["data"]["result_commit_id"]
            .as_str()
            .unwrap()
            .starts_with("CMT-"));
        let ready = result(
            &fixture.root,
            &[
                "workflow",
                "ready",
                task,
                "--apply",
                "--remote",
                "origin",
                "--author-mode",
                package_fixture::MODE,
                "--summary",
                "Publish the original prefix candidate",
            ],
            0,
        );
        assert_eq!(ready["data"]["next_action"]["code"], "done", "{ready}");
        let public = ready["data"]["expected_identity"].clone();
        assert!(public["base_commit_id"]
            .as_str()
            .unwrap()
            .starts_with("CMT-"));
        assert_eq!(public["worker_job_index"], 0);
        assert_eq!(public["target_branch"], "main");
        assert_eq!(public["target_branch_id"], "LNE-00000001");
        let native = fixture.state.lock().unwrap().batches[0].identity.clone();
        let mut native_process = native.clone();
        native_process["target_line"] = public["target_branch"].clone();
        native_process["target_line_id"] = public["target_branch_id"].clone();
        let public_path = fixture.identity(&public, "public.identity.json");
        let native_path = fixture.identity(&native_process, "native.identity.json");
        if public_first {
            for phase in ["ready", "finish"] {
                let preview = run(
                    &fixture.root,
                    &[
                        "workflow",
                        phase,
                        task,
                        "--remote",
                        "origin",
                        "--expected-identity",
                        public_path.to_str().unwrap(),
                    ],
                );
                assert!(
                    preview.status.success(),
                    "{}",
                    String::from_utf8_lossy(&preview.stdout)
                );
                let completion = result_reader::result(&preview);
                assert_eq!(completion["outcome"], "ok");
                assert_eq!(completion["data"]["expected_identity"], public);
                assert!(completion["data"]["expected_identity"]
                    .get("target_line")
                    .is_none());
            }
        }
        let paths = if public_first {
            [&public_path, &native_path]
        } else {
            [&native_path, &public_path]
        };
        fixture.state.lock().unwrap().incomplete_response = true;
        let finish = |pin: &Path, exit| {
            result(
                &fixture.root,
                &[
                    "workflow",
                    "finish",
                    task,
                    "--apply",
                    "--remote",
                    "origin",
                    "--expected-identity",
                    pin.to_str().unwrap(),
                    "--reviewer",
                    "Faraday",
                    "--review-message",
                    package_fixture::REVIEW,
                ],
                exit,
            )
        };
        let first = finish(paths[0], 1);
        assert_eq!(
            first["outcome"],
            "partial",
            "{}",
            ait_core::json_support::json!({
            "apply_status":first["data"]["apply_status"],"closeout_status":first["data"]["closeout_status"],
            "completion":first["data"]["completion"],"next_action":first["data"]["next_action"]})
        );
        assert!(first["data"]["expected_identity"].is_null(), "{first}");
        assert_eq!(first["data"]["package_identity_verified"], false);
        assert_eq!(
            result_reader::native_pin(&first["data"]["completion"]["expected_identity"]),
            native
        );
        let snapshots = fixture.snapshots();
        let task_before = fixture.task(task);
        let request_start = {
            let mut state = fixture.state.lock().unwrap();
            assert_eq!(state.batches.len(), 1);
            assert_eq!(state.finishes.len(), 1);
            assert_eq!(state.accepted_mutations, 1);
            state.archive_missing = true;
            state.requests.len()
        };
        let retry = finish(paths[1], 0);
        assert_eq!(retry["outcome"], "ok");
        assert_eq!(retry["data"]["expected_identity"], public);
        assert_eq!(
            result_reader::native_pin(&retry["data"]["completion"]["expected_identity"]),
            native
        );
        assert_eq!(fixture.snapshots(), snapshots);
        let task_after = fixture.task(task);
        for field in ["task_id", "status", "closed_at", "local_finish"] {
            assert_eq!(task_after[field], task_before[field]);
        }
        assert_eq!(task_after["published_task_id"], "RT-0001");
        let state = fixture.state.lock().unwrap();
        assert_eq!(state.batches.len(), 1);
        assert_eq!(state.finishes.len(), 2);
        assert_eq!(state.accepted_mutations, 1);
        assert_eq!(state.finishes[0], state.finishes[1]);
        // Admission may re-read/register the same authority, and explicit
        // closeout may replay the identical guarded request for its receipt.
        // The fixture counts the actual accepted mutation separately.
        assert!(
            state.requests[request_start..]
                .iter()
                .all(|(method, path)| method == "GET"
                    || (method == "POST"
                        && (path.ends_with("/task-land")
                            || path == "/v1/native/repository-authorities"))),
            "{:?}",
            state.requests[request_start..]
                .iter()
                .filter(|(method, _)| method != "GET")
                .collect::<Vec<_>>()
        );
    }
}
