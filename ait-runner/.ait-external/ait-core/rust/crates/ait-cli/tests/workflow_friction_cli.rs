//! End-to-end coverage for the workflow friction repairs: `hooks.post_finish`,
//! explicit sprint-bound Task start, Plan-backed Markdown materialization after a local
//! finish, and exact repair commands for deleted Plan-backed Markdown.

#[path = "support/cli_binary.rs"]
mod cli_binary;
#[path = "support/native_home.rs"]
mod native_home;
#[path = "support/cli_result.rs"]
mod result_reader;
#[path = "support/workflow_process.rs"]
mod workflow_process;
#[path = "support/workflow_repository.rs"]
mod workflow_repository;
use ait_core::json_support::{JsonCodec, JsonValue};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use tempfile::TempDir;

fn run(root: &Path, args: &[&str]) -> Output {
    let mut command = Command::new(cli_binary::selected(env!("CARGO_BIN_EXE_ait-cli")));
    command
        .env("CODEX_HOME", native_home::path())
        .current_dir(root)
        .args(args);
    let output = command.output().unwrap();
    cli_binary::capture(&command, &output);
    output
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

/// Symlink-free base for explicit edit roots (macOS `/var` -> `/private/var`).
fn scratch(temp: &TempDir) -> PathBuf {
    temp.path().canonicalize().unwrap()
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
        &["config", "set", "--user-name", "friction-regression"],
    );
    (temp, root)
}

fn write_task_card(root: &Path, title: &str, intent: &str) -> String {
    let card = "docs/sprints/lifecycle.md";
    fs::create_dir_all(root.join("docs/sprints")).unwrap();
    fs::write(root.join(card), format!("# {title} [plan-ref: lifecycle/root]\n\nScope: {intent}\n\n- [ ] {title} [ref: lifecycle/task]\n")).unwrap();
    format!("{card}#lifecycle/task")
}

fn start_task(root: &Path, edit_root: &Path, title: &str, intent: &str) -> (String, JsonValue) {
    let source = write_task_card(root, title, intent);
    let started = json(
        root,
        &[
            "task",
            "start",
            "--from",
            &source,
            "--local",
            "--intent",
            intent,
            "--edit-root",
            edit_root.to_str().unwrap(),
        ],
    );
    (started["task_id"].as_str().unwrap().to_string(), started)
}

fn finish_local(edit_root: &Path, task_id: &str, message: &str) -> Output {
    run(
        edit_root,
        &["task", "finish", task_id, "--message", message, "--local"],
    )
}

fn finished_payload(output: &Output) -> JsonValue {
    JsonCodec::parse_slice_with_error_prefix(&output.stdout, "Invalid finish JSON")
        .map(result_reader::data)
        .unwrap()
}

fn abandon_explicit_root(root: &Path, task_id: &str, edit_root: &Path) {
    let output = run(root, &["task", "abandon", task_id, "--local"]);
    assert!(!output.status.success(), "{}", text(&output));
    let rendered = text(&output);
    let partial: JsonValue = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(partial["outcome"], "partial");
    assert_eq!(
        partial["data"]["bound_worktree_cleanup"]["status"],
        "failed"
    );
    assert!(rendered.contains("supplied explicitly"), "{rendered}");
    assert!(edit_root.is_dir(), "explicit roots remain caller-owned");
    let shown = json(root, &["task", "show", task_id, "--local"]);
    assert_eq!(shown["status"], "abandoned");
}

#[test]
fn retired_task_quick_is_rejected_without_workspace_changes() {
    fn contents(root: &Path) -> std::collections::BTreeMap<PathBuf, Vec<u8>> {
        let mut files = std::collections::BTreeMap::new();
        for entry in fs::read_dir(root).unwrap() {
            let entry = entry.unwrap();
            let kind = entry.file_type().unwrap();
            if kind.is_dir() {
                files.insert(entry.path(), Vec::new());
                files.extend(contents(&entry.path()));
            } else if kind.is_symlink() {
                files.insert(
                    entry.path(),
                    fs::read_link(entry.path())
                        .unwrap()
                        .as_os_str()
                        .as_encoded_bytes()
                        .to_vec(),
                );
            } else {
                files.insert(entry.path(), fs::read(entry.path()).unwrap());
            }
        }
        files
    }
    for sprint in ["on", "off"] {
        let (temp, root) = initialized();
        json(&root, &["config", "set", "--sprint", sprint]);
        let help = json(&root, &["task", "--help"]);
        assert!(
            !help["children"]
                .as_array()
                .unwrap()
                .iter()
                .any(|child| child["name"] == "quick"),
            "{help}"
        );
        let before = contents(&root);
        let edit = scratch(&temp).join("never");
        let output = run(
            &root,
            &[
                "task",
                "quick",
                "--intent",
                "Retired",
                "--local",
                "--edit-root",
                edit.to_str().unwrap(),
            ],
        );
        assert!(!output.status.success());
        assert!(
            text(&output).contains("unrecognized subcommand 'quick'"),
            "{}",
            text(&output)
        );
        assert_eq!(
            contents(&root),
            before,
            "rejected commands must leave all repository files unchanged"
        );
        assert!(!edit.exists());
    }
}

#[test]
fn task_start_reuses_an_authored_card_after_explicit_worktree_removal() {
    let (temp, root) = initialized();
    let edit_root = scratch(&temp).join("first-authored-card");
    let title = "Reuse the authored sprint card";
    let (task_id, started) = start_task(&root, &edit_root, title, title);
    let card = started["plan_source"]["artifact_path"].as_str().unwrap();
    let original = fs::read(root.join(card)).unwrap();
    abandon_explicit_root(&root, &task_id, &edit_root);
    // Caller-owned roots require explicit removal before their Plan item is reused.
    json(
        &root,
        &[
            "worktree",
            "remove",
            started["worktree"]["name"].as_str().unwrap(),
            "--delete-path",
            "--yes",
        ],
    );
    let second_root = scratch(&temp).join("second-authored-card");
    let (_, restarted) = start_task(&root, &second_root, title, title);
    assert_eq!(restarted["plan_source"]["artifact_path"], card);
    assert_eq!(restarted["plan_source"]["plan_item_ref"], "lifecycle/task");
    assert_eq!(fs::read(root.join(card)).unwrap(), original);
    assert!(restarted.get("automatic_reconciliation").is_none());
}

#[cfg(unix)]
#[test]
fn abandon_removes_owned_roots_from_target_cwd_and_retries_without_workflow_mutation() {
    for from_target in [false, true] {
        for dirty in [false, true] {
            let (temp, root) = initialized();
            json(&root, &["config", "set", "--sprint", "off"]);
            let managed = scratch(&temp).join("managed");
            fs::create_dir(&managed).unwrap();
            let config_path = root.join(".ait/config.json");
            let mut config = JsonCodec::parse_slice_with_error_prefix(
                &fs::read(&config_path).unwrap(),
                "Invalid fixture config",
            )
            .unwrap();
            let mut worktree_config = JsonCodec::parse_slice_with_error_prefix(
                br#"{"ephemeral_root":""}"#,
                "Invalid fixture root",
            )
            .unwrap();
            worktree_config["ephemeral_root"] =
                JsonValue::String(managed.to_string_lossy().to_string());
            config["task_worktree"] = worktree_config;
            fs::write(config_path, config.to_string()).unwrap();
            fs::create_dir_all(root.join("docs")).unwrap();
            fs::write(root.join("docs/shared.txt"), "shared data\n").unwrap();
            let started = json(
                &root,
                &[
                    "task",
                    "start",
                    "--local",
                    "--title",
                    "Owned abandon",
                    "--intent",
                    "Verify owned cleanup",
                ],
            );
            let task = started["task_id"].as_str().unwrap();
            let edit_root = PathBuf::from(started["worktree"]["path"].as_str().unwrap());
            assert!(edit_root.starts_with(&managed), "{started}");
            let name = task.to_ascii_lowercase();
            let registry = root.join(".ait/worktrees").join(format!("{name}.json"));
            let alias = root.join(".ait-worktree-links").join(&name);
            assert!(registry.is_file());
            assert!(alias.is_symlink());
            if dirty {
                fs::write(
                    edit_root.join("uncaptured.txt"),
                    "discard on explicit abandon\n",
                )
                .unwrap();
            }
            let abandoned = json(
                if from_target { &edit_root } else { &root },
                &["task", "abandon", task, "--local"],
            );
            assert_eq!(abandoned["status"], "abandoned");
            assert_eq!(abandoned["bound_worktree_cleanup"]["status"], "removed");
            assert!(!edit_root.exists());
            assert!(!registry.exists());
            assert!(!alias.is_symlink());
            assert_eq!(
                fs::read_to_string(root.join("docs/shared.txt")).unwrap(),
                "shared data\n"
            );
            let before = json(&root, &["task", "show", task, "--local"]);
            let receipts = root.join(".ait/reconciliation/v1/receipts");
            let receipt_names = || {
                let mut names = fs::read_dir(&receipts)
                    .into_iter()
                    .flatten()
                    .map(|entry| entry.unwrap().file_name())
                    .collect::<Vec<_>>();
                names.sort();
                names
            };
            let before_receipts = receipt_names();
            let repeated = json(&root, &["task", "abandon", task, "--local"]);
            assert_eq!(repeated["already_abandoned"], true);
            assert_eq!(
                repeated["bound_worktree_cleanup"]["status"],
                "already_removed"
            );
            assert!(abandoned.get("automatic_reconciliation").is_none());
            assert!(repeated.get("automatic_reconciliation").is_none());
            assert_eq!(before_receipts, receipt_names());
            assert_eq!(before, json(&root, &["task", "show", task, "--local",]));
        }
    }
}

#[test]
fn dirty_and_clean_finish_close_the_bound_plan_once_and_preserve_siblings() {
    for dirty in [true, false] {
        let (temp, root) = initialized();
        let artifact = "docs/sprints/automatic-closeout.md";
        let original = "# Closeout [plan-ref: finish/root]\n\n- [ ] Finish [ref: finish/run]\n- [ ] Keep open [ref: finish/other]\n";
        fs::create_dir_all(root.join("docs/sprints")).unwrap();
        fs::write(root.join(artifact), original).unwrap();
        let edit_root = scratch(&temp).join("edit");
        let started = json(
            &root,
            &[
                "task",
                "start",
                "--from",
                "docs/sprints/automatic-closeout.md#finish/run",
                "--local",
                "--intent",
                "Verify native bound Plan finish",
                "--edit-root",
                edit_root.to_str().unwrap(),
            ],
        );
        let task = started["task_id"].as_str().unwrap();
        fs::write(edit_root.join("finished.txt"), "apply once\n").unwrap();
        let baseline =
            workflow_process::cli_json(&root, &["line", "show", "main"])["head_commit_id"].clone();
        let checkpoint = if !dirty {
            workflow_process::cli_json(
                &edit_root,
                &["snapshot", "create", task, "--message", "Clean candidate"],
            )["commit_id"]
                .clone()
        } else {
            baseline.clone()
        };
        let args = if dirty {
            vec![
                "task",
                "finish",
                task,
                "--local",
                "--message",
                "Dirty bound finish",
            ]
        } else {
            vec!["task", "finish", task, "--local"]
        };
        let finished = workflow_process::finish_from_edit(
            &workflow_process::FinishContext {
                task,
                root: &root,
                edit: &edit_root,
                baseline: &baseline,
                checkpoint: &checkpoint,
                dirty,
            },
            &args,
        );
        assert_eq!(finished["closeout_status"], "complete", "{finished}");
        assert!(finished.get("automatic_reconciliation").is_none());
        assert_eq!(finished["plan_checklist_closeout"]["status"], "synced");
        assert_eq!(
            fs::read_to_string(root.join(artifact)).unwrap(),
            original.replacen("- [ ] Finish", "- [x] Finish", 1)
        );
        assert_eq!(
            fs::read_to_string(root.join("finished.txt")).unwrap(),
            "apply once\n"
        );
        let plan_id = finished["plan_checklist_closeout"]["plan_id"]
            .as_str()
            .unwrap();
        let shown = json(&root, &["plan", "show", plan_id, "--local"]);
        assert_eq!(shown["head_revision"]["items"][0]["checkbox_state"], "done");
        assert_eq!(shown["head_revision"]["items"][1]["checkbox_state"], "open");
        let snapshots = json(&root, &["snapshot", "list", "--all"])["items"].clone();
        let retry = json(&root, &["task", "finish", task, "--local"]);
        assert_eq!(retry["execution_status"], "already_landed");
        assert!(retry.get("automatic_reconciliation").is_none());
        assert_eq!(
            retry["result_commit_id"].as_str(),
            finished["result_commit_id"].as_str()
        );
        assert_eq!(
            json(&root, &["snapshot", "list", "--all",])["items"].clone(),
            snapshots
        );
        assert!(!edit_root.exists());
    }
}

#[test]
fn task_start_binds_an_explicit_card_and_finishes_through_the_normal_path() {
    let (temp, root) = initialized();
    let edit_root = scratch(&temp).join("task-edit");
    let (task_id, started) = start_task(
        &root,
        &edit_root,
        "Refresh the release badge",
        "Point the README badge at the current release",
    );
    assert_eq!(
        started["plan_source"]["artifact_path"],
        "docs/sprints/lifecycle.md"
    );
    assert_eq!(started["plan_source"]["plan_item_ref"], "lifecycle/task");
    assert_eq!(started["worktree"]["path"].as_str(), edit_root.to_str());

    let compact = json(&root, &["task", "show", &task_id, "--local"]);
    assert_eq!(compact["title"].as_str(), Some("Refresh the release badge"));

    fs::write(edit_root.join("badge.txt"), "1.1.4\n").unwrap();
    let finished = finish_local(&edit_root, &task_id, "Refresh badge");
    assert!(finished.status.success(), "{}", text(&finished));
    let payload = finished_payload(&finished);
    assert_eq!(payload["task_status"].as_str(), Some("completed"));
    assert_eq!(
        payload["plan_checklist_closeout"]["status"].as_str(),
        Some("synced"),
        "{}",
        payload["plan_checklist_closeout"]
    );
    let card = fs::read_to_string(root.join("docs/sprints/lifecycle.md")).unwrap();
    assert!(card.contains("- [x] Refresh the release badge"), "{card}");
    assert_eq!(
        payload["post_finish_hooks"]["status"].as_str(),
        Some("skipped")
    );
    assert_eq!(
        payload["plan_markdown_materialization"]["status"].as_str(),
        Some("in_sync"),
        "{}",
        payload["plan_markdown_materialization"]
    );
}

#[cfg(unix)]
#[test]
fn post_finish_hooks_run_in_the_repository_root_after_a_local_finish() {
    let (temp, root) = initialized();
    let marker = scratch(&temp).join("hook-marker.txt");
    let hooks = format!(
        r#"[{{"run":["sh","-c","printf '%s|%s|%s' \"$AIT_TASK_ID\" \"$AIT_TARGET_LINE\" \"$(pwd)\" > {}"]}}]"#,
        marker.display()
    );
    let shown = json(&root, &["config", "set", "--post-finish-hooks", &hooks]);
    assert_eq!(shown["hooks"]["post_finish_count"], JsonValue::from(1u64));
    assert_eq!(
        shown["hooks"]["post_finish"][0]["on_failure"].as_str(),
        Some("warn")
    );
    let configured_again = json(&root, &["config", "set", "--post-finish-hooks", &hooks]);
    assert_eq!(configured_again["hooks"]["post_finish_count"], 1);
    assert_eq!(
        configured_again["hooks"]["post_finish"],
        shown["hooks"]["post_finish"]
    );

    let edit_root = scratch(&temp).join("hook-edit");
    let (task_id, _) = start_task(&root, &edit_root, "Exercise post finish hooks", "hooks");
    fs::write(edit_root.join("hooked.txt"), "yes\n").unwrap();
    let finished = finish_local(&edit_root, &task_id, "Hooked finish");
    assert!(finished.status.success(), "{}", text(&finished));
    let payload = finished_payload(&finished);
    assert_eq!(
        payload["post_finish_hooks"]["status"].as_str(),
        Some("complete"),
        "{}",
        payload["post_finish_hooks"]
    );
    assert_eq!(
        payload["post_finish_hooks"]["hooks"][0]["exit_code"],
        JsonValue::from(0i64)
    );
    let recorded = fs::read_to_string(&marker).unwrap();
    let parts = recorded.split('|').collect::<Vec<_>>();
    assert_eq!(parts[0], task_id);
    assert_eq!(parts[1], "main");
    assert_eq!(
        fs::canonicalize(parts[2]).unwrap(),
        fs::canonicalize(&root).unwrap(),
        "hooks must run in the canonical repository root"
    );

    // The compact contract also reports the hook outcome.
    let compact_output = run(&root, &["task", "finish", &task_id, "--local"]);
    let compact = finished_payload(&compact_output);
    assert_eq!(
        serde_json::from_slice::<JsonValue>(&compact_output.stdout).unwrap()["contract"],
        "ait-cli-result/v2"
    );
    assert_eq!(compact["task_status"], "completed");

    let cleared = json(&root, &["config", "unset", "post-finish-hooks"]);
    assert_eq!(cleared["hooks"]["post_finish_count"], JsonValue::from(0u64));
    assert_eq!(cleared["hooks"]["source"].as_str(), Some("unset"));
}

#[cfg(unix)]
#[test]
fn post_finish_hook_fail_policy_keeps_the_finish_but_changes_the_exit_code() {
    let (temp, root) = initialized();
    json(
        &root,
        &[
            "config",
            "set",
            "--post-finish-hooks",
            r#"[{"run":["sh","-c","echo hook exploded >&2; exit 9"],"on_failure":"fail"}]"#,
        ],
    );
    let edit_root = scratch(&temp).join("fail-edit");
    let (task_id, _) = start_task(&root, &edit_root, "Exercise failing hook", "fail hook");
    fs::write(edit_root.join("failing.txt"), "yes\n").unwrap();
    let finished = run(
        &edit_root,
        &[
            "task",
            "finish",
            &task_id,
            "--message",
            "Failing hook",
            "--local",
        ],
    );
    assert_eq!(
        finished.status.code(),
        Some(3),
        "{}",
        workflow_process::failure_output(&finished)
    );
    let result = result_reader::result(&finished);
    assert_eq!(result["outcome"], "partial");
    let payload = &result["data"];
    assert_eq!(payload["task_id"], task_id);
    assert_eq!(payload["task_status"], "completed");
    assert_eq!(payload["apply_status"], "done");
    assert_eq!(payload["target_branch"], "main");
    assert!(payload["result_commit_id"]
        .as_str()
        .unwrap()
        .starts_with("CMT-"));
    let hooks = &payload["post_finish_hooks"];
    assert_eq!(hooks["status"], "failed");
    assert_eq!(hooks["configured_count"], 1);
    assert_eq!(hooks["failed_count"], 1);
    let hook = &hooks["hooks"][0];
    assert_eq!(hook["on_failure"], "fail");
    assert_eq!(hook["exit_code"], 9);
    assert_eq!(
        hook["run"],
        serde_json::json!(["sh", "-c", "echo hook exploded >&2; exit 9"])
    );
    assert!(hook["stderr_tail"]
        .as_str()
        .unwrap()
        .contains("hook exploded"));
    let shown = json(&root, &["task", "show", &task_id, "--local"]);
    assert_eq!(shown["status"].as_str(), Some("completed"));
    assert!(!edit_root.exists(), "worktree cleanup must still happen");
}

#[test]
fn invalid_post_finish_hooks_are_rejected_at_config_time() {
    let (_temp, root) = initialized();
    for (value, expected) in [
        (r#"{"run":["x"]}"#, "must be a JSON array"),
        (r#"[{"run":[]}]"#, "non-empty argv array"),
        (
            r#"[{"run":["x"],"on_failure":"retry"}]"#,
            "`warn` or `fail`",
        ),
        ("not json", "--post-finish-hooks"),
    ] {
        let output = run(&root, &["config", "set", "--post-finish-hooks", value]);
        assert!(!output.status.success(), "{value}");
        let rendered = text(&output);
        assert!(rendered.contains(expected), "{value}: {rendered}");
    }
    let shown = json(&root, &["config", "show"]);
    assert_eq!(shown["hooks"]["post_finish_count"], JsonValue::from(0u64));
}

#[test]
fn local_finish_materializes_plan_markdown_synced_from_the_worktree() {
    let (temp, root) = initialized();
    fs::create_dir_all(root.join("notes")).unwrap();
    let notes = root.join("notes/guide.md");
    fs::write(
        &notes,
        "# Operator notes [plan-ref: notes/root]\n\nFirst version.\n\n- [ ] Keep the notes current [ref: notes/root/keep]\n",
    )
    .unwrap();
    json(&root, &["plan", "sync", "notes/guide.md", "--local"]);

    let edit_root = scratch(&temp).join("notes-edit");
    let (task_id, _) = start_task(&root, &edit_root, "Update operator notes", "notes");
    fs::write(edit_root.join("src.rs"), "fn notes() {}\n").unwrap();
    let edited = "# Operator notes [plan-ref: notes/root]\n\nSecond version written in the worktree.\n\n- [ ] Keep the notes current [ref: notes/root/keep]\n";
    fs::create_dir_all(edit_root.join("notes")).unwrap();
    fs::write(edit_root.join("notes/guide.md"), edited).unwrap();
    json(&edit_root, &["plan", "sync", "notes/guide.md", "--local"]);
    assert!(
        fs::read_to_string(&notes)
            .unwrap()
            .contains("First version."),
        "the canonical root copy is untouched before finish"
    );

    let finished = finish_local(&edit_root, &task_id, "Update notes");
    assert!(finished.status.success(), "{}", text(&finished));
    let payload = finished_payload(&finished);
    let materialization = &payload["plan_markdown_materialization"];
    assert_eq!(
        materialization["status"].as_str(),
        Some("complete"),
        "{materialization}"
    );
    assert_eq!(
        materialization["materialized"][0]["artifact_path"].as_str(),
        Some("notes/guide.md")
    );
    assert_eq!(
        materialization["materialized"][0]["previous_state"].as_str(),
        Some("earlier_revision")
    );
    assert_eq!(fs::read_to_string(&notes).unwrap(), edited);
    assert!(!edit_root.exists());

    let rendered = run(&root, &["task", "finish", &task_id, "--local"]);
    assert!(rendered.status.success(), "{}", text(&rendered));
}

#[test]
fn local_finish_reports_root_markdown_drift_instead_of_overwriting_it() {
    let (temp, root) = initialized();
    fs::create_dir_all(root.join("notes")).unwrap();
    let notes = root.join("notes/guarded.md");
    fs::write(
        &notes,
        "# Guarded notes [plan-ref: guarded/root]\n\nSynced body.\n\n- [ ] Guard the notes [ref: guarded/root/guard]\n",
    )
    .unwrap();
    json(&root, &["plan", "sync", "notes/guarded.md", "--local"]);
    let edit_root = scratch(&temp).join("guarded-edit");
    let (task_id, _) = start_task(&root, &edit_root, "Guard root drift", "guard");
    fs::write(edit_root.join("src.rs"), "fn guard() {}\n").unwrap();
    fs::create_dir_all(edit_root.join("notes")).unwrap();
    fs::write(
        edit_root.join("notes/guarded.md"),
        "# Guarded notes [plan-ref: guarded/root]\n\nWorktree body.\n\n- [ ] Guard the notes [ref: guarded/root/guard]\n",
    )
    .unwrap();
    json(&edit_root, &["plan", "sync", "notes/guarded.md", "--local"]);
    // Meanwhile someone edits the root copy without syncing it.
    let root_edit = "# Guarded notes [plan-ref: guarded/root]\n\nUnsynced root edit.\n\n- [ ] Guard the notes [ref: guarded/root/guard]\n";
    fs::write(&notes, root_edit).unwrap();

    let finished = finish_local(&edit_root, &task_id, "Guarded finish");
    assert!(finished.status.success(), "{}", text(&finished));
    let payload = finished_payload(&finished);
    let materialization = &payload["plan_markdown_materialization"];
    assert_eq!(
        materialization["status"].as_str(),
        Some("partial"),
        "{materialization}"
    );
    assert_eq!(
        materialization["drift"][0]["artifact_path"].as_str(),
        Some("notes/guarded.md")
    );
    assert_eq!(
        materialization["drift"][0]["command"].as_str(),
        Some("ait plan sync notes/guarded.md --local")
    );
    assert_eq!(
        fs::read_to_string(&notes).unwrap(),
        root_edit,
        "unsynced root drift is never overwritten"
    );
}

#[test]
fn deleted_plan_backed_markdown_reports_the_exact_prune_command() {
    let (temp, root) = initialized();
    fs::create_dir_all(root.join("docs")).unwrap();
    fs::write(
        root.join("docs/retired.md"),
        "# Retired notes [plan-ref: retired/root]\n\nGone soon.\n\n- [ ] Retire the notes [ref: retired/root/retire]\n",
    )
    .unwrap();
    json(&root, &["plan", "sync", "docs/retired.md", "--local"]);
    fs::remove_file(root.join("docs/retired.md")).unwrap();

    let plain_sync = run(&root, &["plan", "sync", "docs/retired.md", "--local"]);
    assert!(!plain_sync.status.success());
    let rendered = text(&plain_sync);
    assert!(
        rendered.contains("ait plan sync docs/retired.md --prune --local"),
        "{rendered}"
    );

    let blocked = run(
        &root,
        &[
            "task",
            "start",
            "--from",
            &write_task_card(&root, "Blocked admission", "Blocked by deleted markdown"),
            "--local",
            "--intent",
            "Blocked by deleted markdown",
            "--edit-root",
            scratch(&temp).join("blocked").to_str().unwrap(),
        ],
    );
    assert!(!blocked.status.success());
    let rendered = text(&blocked);
    assert!(rendered.contains("authored Markdown drift"), "{rendered}");
    assert!(
        rendered.contains("`ait plan sync docs/retired.md --prune --local` (file was deleted)"),
        "{rendered}"
    );
    assert!(
        rendered.contains("Planning-only paths: docs/retired.md"),
        "{rendered}"
    );

    json(
        &root,
        &["plan", "sync", "docs/retired.md", "--prune", "--local"],
    );
    let edit_root = scratch(&temp).join("unblocked");
    let (task_id, _) = start_task(&root, &edit_root, "Unblocked after prune", "prune");
    abandon_explicit_root(&root, &task_id, &edit_root);
}

#[test]
fn modified_plan_backed_markdown_reports_a_plain_sync_command() {
    let (temp, root) = initialized();
    fs::create_dir_all(root.join("docs")).unwrap();
    let path = root.join("docs/edited.md");
    fs::write(
        &path,
        "# Edited notes [plan-ref: edited/root]\n\nOriginal.\n\n- [ ] Edit the notes [ref: edited/root/edit]\n",
    )
    .unwrap();
    json(&root, &["plan", "sync", "docs/edited.md", "--local"]);
    fs::write(
        &path,
        "# Edited notes [plan-ref: edited/root]\n\nChanged.\n\n- [ ] Edit the notes [ref: edited/root/edit]\n",
    )
    .unwrap();
    let blocked = run(
        &root,
        &[
            "task",
            "start",
            "--from",
            &write_task_card(&root, "Blocked admission", "Blocked by edited markdown"),
            "--local",
            "--intent",
            "Blocked by edited markdown",
            "--edit-root",
            scratch(&temp).join("blocked").to_str().unwrap(),
        ],
    );
    assert!(!blocked.status.success());
    let rendered = text(&blocked);
    assert!(
        rendered.contains("`ait plan sync docs/edited.md --local`"),
        "{rendered}"
    );
    assert!(!rendered.contains("--prune"), "{rendered}");
}

#[test]
fn plan_sync_from_a_worktree_accepts_the_shared_docs_link() {
    let (temp, root) = initialized();
    let edit_root = scratch(&temp).join("docs-sync-edit");
    let (task_id, started) = start_task(&root, &edit_root, "Sync docs from worktree", "docs sync");
    let card = started["plan_source"]["artifact_path"]
        .as_str()
        .unwrap()
        .to_string();
    let card_in_worktree = edit_root.join(&card);
    assert!(
        card_in_worktree.exists(),
        "the shared docs link exposes the card"
    );
    let mut markdown = fs::read_to_string(&card_in_worktree).unwrap();
    markdown.push_str("\nExtra note written from the worktree.\n");
    fs::write(&card_in_worktree, &markdown).unwrap();
    let synced = json(&edit_root, &["plan", "sync", &card, "--local"]);
    assert_eq!(synced["status"].as_str(), Some("ok"), "{synced}");
    assert_eq!(
        synced["results"][0]["action"].as_str(),
        Some("updated"),
        "{synced}"
    );
    assert_eq!(fs::read_to_string(root.join(&card)).unwrap(), markdown);
    fs::write(edit_root.join("code.rs"), "fn docs_sync() {}\n").unwrap();
    let finished = finish_local(&edit_root, &task_id, "Docs synced from worktree");
    assert!(finished.status.success(), "{}", text(&finished));
    let payload = finished_payload(&finished);
    assert_eq!(
        payload["plan_checklist_closeout"]["status"].as_str(),
        Some("synced"),
        "{}",
        payload["plan_checklist_closeout"]
    );
}

#[test]
fn concurrent_plan_items_reject_contention_and_preserve_shared_docs_closeout() {
    use workflow_process::{cli_json, reply_json, request, write_request, Fixture, Workers};
    if workflow_process::run_worker() {
        return;
    }
    let fixture = Fixture::new(false);
    let root = &fixture.root;
    let card = "docs/sprints/concurrent.md";
    let initial = "# Concurrent Plan [plan-ref: concurrent/root]\n\nKeep the other author's notes.\n\n- [ ] First item [ref: concurrent/first]\n- [ ] Second item [ref: concurrent/second]\n- [ ] Future item [ref: concurrent/future]\n";
    fs::create_dir_all(root.join("docs/sprints")).unwrap();
    fs::write(root.join(card), initial).unwrap();
    let edits = (0..3)
        .map(|i| fixture.edit(&format!("plan-author-{i}")))
        .collect::<Vec<_>>();
    let refs = ["concurrent/first", "concurrent/first", "concurrent/second"];
    let mut workers = Workers::spawn(
        "concurrent_plan_items_reject_contention_and_preserve_shared_docs_closeout",
        3,
    );
    let starts = workers.together(
        (0..3)
            .map(|i| {
                (
                    i,
                    request(
                        root,
                        &[
                            "task",
                            "start",
                            "--local",
                            "--from",
                            &format!("{card}#{}", refs[i]),
                            "--intent",
                            "Verify independent Plan item ownership",
                            "--edit-root",
                            edits[i].to_str().unwrap(),
                        ],
                    ),
                )
            })
            .collect(),
    );
    let winners = starts
        .iter()
        .filter(|(_, reply)| reply["ok"] == true)
        .map(|(i, reply)| (*i, reply_json(reply)))
        .collect::<Vec<_>>();
    assert_eq!(winners.len(), 2, "{starts:?}");
    assert!(
        winners.iter().any(|(i, _)| *i == 2),
        "different Plan items must coexist"
    );
    let loser = starts
        .iter()
        .find(|(_, reply)| reply["ok"] == false)
        .unwrap();
    assert!(loser.0 < 2);
    let rejected = result_reader::reply_error(&loser.1);
    let owner = winners.iter().find(|(i, _)| *i < 2).unwrap().0;
    assert!(
        (rejected.contains("concurrent/first") && rejected.contains("linked_task_exists"))
            || (rejected.contains("already bound to explicit edit root")
                && rejected.contains(edits[owner].to_str().unwrap())
                && rejected.contains(edits[loser.0].to_str().unwrap())),
        "{rejected}"
    );
    assert!(
        !edits[loser.0].exists(),
        "conflicting start must not create another worktree"
    );
    let tasks = winners
        .iter()
        .map(|(i, payload)| (*i, payload["task_id"].as_str().unwrap().to_string()))
        .collect::<Vec<_>>();
    assert_ne!(tasks[0].1, tasks[1].1);
    let plan = winners[0].1["plan_source"]["plan_id"].as_str().unwrap();
    assert_eq!(winners[1].1["plan_source"]["plan_id"], plan);
    for (_, reply) in workers.together(
        tasks
            .iter()
            .map(|(i, _)| {
                (
                    *i,
                    write_request(
                        &edits[*i].join(format!("item-{i}.txt")),
                        &format!("accepted item {i}\n"),
                        false,
                    ),
                )
            })
            .collect(),
    ) {
        assert_eq!(reply["ok"], true);
    }
    let notes = tasks
        .iter()
        .map(|(i, _)| format!("\nNote from worker {i}.\n"))
        .collect::<Vec<_>>();
    for (_, reply) in workers.together(
        tasks
            .iter()
            .enumerate()
            .map(|(n, (i, _))| (*i, write_request(&edits[*i].join(card), &notes[n], true)))
            .collect(),
    ) {
        assert_eq!(reply["ok"], true);
    }
    let shared = fs::read_to_string(root.join(card)).unwrap();
    assert!(
        shared == format!("{initial}{}{}", notes[0], notes[1])
            || shared == format!("{initial}{}{}", notes[1], notes[0])
    );
    for (i, _) in &tasks {
        assert_eq!(fs::read_to_string(edits[*i].join(card)).unwrap(), shared);
    }
    let synced = reply_json(&workers.one(
        tasks[0].0,
        request(&edits[tasks[0].0], &["plan", "sync", card, "--local"]),
    ));
    assert_eq!(synced["results"][0]["plan_id"], plan);
    let mut checkpoints = std::collections::BTreeMap::new();
    for (i, reply) in workers.together(
        tasks
            .iter()
            .map(|(i, task)| {
                (
                    *i,
                    request(
                        &edits[*i],
                        &[
                            "snapshot",
                            "create",
                            task,
                            "--message",
                            "Plan author checkpoint",
                        ],
                    ),
                )
            })
            .collect(),
    ) {
        let expected_task = &tasks.iter().find(|(worker, _)| *worker == i).unwrap().1;
        let checkpoint = reply_json(&reply);
        assert_eq!(checkpoint["task_id"], expected_task.as_str());
        checkpoints.insert(i, checkpoint["commit_id"].clone());
    }
    let baseline = cli_json(root, &["line", "show", "main"])["head_commit_id"].clone();
    let finishes = workers.together(
        tasks
            .iter()
            .map(|(i, task)| {
                (
                    *i,
                    request(&edits[*i], &["task", "finish", task, "--local"]),
                )
            })
            .collect(),
    );
    let mut applied = Vec::new();
    let mut pending = Vec::new();
    for (i, reply) in finishes {
        let task = &tasks.iter().find(|(worker, _)| *worker == i).unwrap().1;
        let context = workflow_process::FinishContext {
            task,
            root,
            edit: &edits[i],
            baseline: &baseline,
            checkpoint: &checkpoints[&i],
            dirty: false,
        };
        if let Some((value, identity)) = workflow_process::finish_reply(&context, &reply) {
            applied.push((i, value, identity));
        } else {
            pending.push(i);
        }
    }
    assert_eq!(applied.len(), 1, "one common-base Plan item may apply");
    let (first, value, identity) = applied.pop().unwrap();
    let task = &tasks.iter().find(|(worker, _)| *worker == first).unwrap().1;
    workflow_process::finish_closeout(
        &workflow_process::FinishContext {
            task,
            root,
            edit: &edits[first],
            baseline: &baseline,
            checkpoint: &checkpoints[&first],
            dirty: false,
        },
        value,
        &identity,
        None,
    );
    let first_line = if refs[first] == "concurrent/first" {
        "- [ ] First item"
    } else {
        "- [ ] Second item"
    };
    let first_closed = shared.replacen(first_line, &first_line.replace("[ ]", "[x]"), 1);
    assert_eq!(fs::read_to_string(root.join(card)).unwrap(), first_closed);
    for i in pending {
        let rebased = reply_json(&workers.one(
            i,
            request(&edits[i], &["worktree", "rebase", "--onto", "main"]),
        ));
        assert_eq!(rebased["clean"], true);
        let task = &tasks.iter().find(|(worker, _)| *worker == i).unwrap().1;
        let reply = workers.one(i, request(&edits[i], &["task", "finish", task, "--local"]));
        let context = workflow_process::FinishContext {
            task,
            root,
            edit: &edits[i],
            baseline: &rebased["rebase"]["new_base_commit_id"],
            checkpoint: &rebased["rebase"]["new_head_commit_id"],
            dirty: false,
        };
        let (value, identity) =
            workflow_process::finish_reply(&context, &reply).expect("rebased Plan item must apply");
        workflow_process::finish_closeout(&context, value, &identity, None);
    }
    let expected = shared
        .replace("- [ ] First item", "- [x] First item")
        .replace("- [ ] Second item", "- [x] Second item");
    assert_eq!(fs::read_to_string(root.join(card)).unwrap(), expected);
    let shown = cli_json(root, &["plan", "show", plan, "--local"]);
    assert_eq!(shown["head_revision"]["items"][0]["checkbox_state"], "done");
    assert_eq!(shown["head_revision"]["items"][1]["checkbox_state"], "done");
    assert_eq!(shown["head_revision"]["items"][2]["checkbox_state"], "open");
    let closed_retry = workers.one(
        loser.0,
        request(
            root,
            &[
                "task",
                "start",
                "--local",
                "--from",
                &format!("{card}#concurrent/first"),
                "--intent",
                "Reject stale completed work",
                "--edit-root",
                edits[loser.0].to_str().unwrap(),
            ],
        ),
    );
    assert_eq!(closed_retry["ok"], false);
    assert!(
        result_reader::reply_error(&closed_retry).contains("already complete"),
        "{closed_retry}"
    );
    assert!(!edits[loser.0].exists());
    let receipts = fs::read(root.join(".ait/binary-db/land.bin")).unwrap();
    let head = cli_json(root, &["line", "show", "main"])["head_commit_id"].clone();
    for (_, reply) in workers.together(
        tasks
            .iter()
            .map(|(i, task)| (*i, request(root, &["task", "finish", task, "--local"])))
            .collect(),
    ) {
        reply_json(&reply);
    }
    assert_eq!(
        fs::read(root.join(".ait/binary-db/land.bin")).unwrap(),
        receipts
    );
    assert_eq!(
        cli_json(root, &["line", "show", "main",])["head_commit_id"],
        head
    );
    assert_eq!(fs::read_to_string(root.join(card)).unwrap(), expected);
    for (i, task) in &tasks {
        assert!(!edits[*i].exists());
        assert_eq!(
            cli_json(root, &["task", "show", task, "--local",])["status"],
            "completed"
        );
        assert_eq!(
            fs::read_to_string(root.join(format!("item-{i}.txt"))).unwrap(),
            format!("accepted item {i}\n")
        );
    }
    workers.finish();
}

#[test]
fn task_start_names_plan_backed_markdown_and_plan_list_reports_head_match() {
    let (temp, root) = initialized();
    fs::create_dir_all(root.join("notes")).unwrap();
    fs::write(
        root.join("notes/tracked.md"),
        "# Tracked notes [plan-ref: tracked/root]\n\nBody.\n\n- [ ] Track [ref: tracked/root/track]\n",
    )
    .unwrap();
    json(&root, &["plan", "sync", "notes/tracked.md", "--local"]);
    let edit_root = scratch(&temp).join("plan-backed-edit");
    let output = run(
        &root,
        &[
            "task",
            "start",
            "--from",
            &write_task_card(
                &root,
                "Disclose plan-backed markdown at start",
                "Disclose plan-backed markdown at start",
            ),
            "--local",
            "--intent",
            "Disclose plan-backed markdown at start",
            "--edit-root",
            edit_root.to_str().unwrap(),
        ],
    );
    assert!(output.status.success(), "{}", text(&output));
    let payload = result_reader::output_data(&output);
    let markdown = &payload["plan_backed_markdown"];
    assert!(markdown["shared_links"]
        .as_array()
        .unwrap()
        .contains(&serde_json::json!("docs")));
    assert_eq!(
        markdown["sync_command_template"],
        "ait plan sync <path> --local"
    );
    assert_eq!(
        payload["plan_source"]["artifact_path"],
        "docs/sprints/lifecycle.md"
    );
    let task_id = payload["task_id"].as_str().unwrap().to_string();
    let started = json(&root, &["task", "show", &task_id, "--local"]);
    assert_eq!(started["task_id"].as_str(), Some(task_id.as_str()));

    let plans = json(&root, &["plan", "list", "--local"]);
    let tracked = plans["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["head_artifact_path"].as_str() == Some("notes/tracked.md"))
        .expect("tracked plan row");
    assert_eq!(
        tracked["head_artifact_matches_workspace"],
        JsonValue::Bool(true)
    );
    assert_eq!(tracked["head_match"].as_str(), Some("yes"));
    assert!(tracked["workspace_artifact_blob_id"]
        .as_str()
        .unwrap()
        .starts_with("BLB-"));
    fs::write(root.join("notes/tracked.md"), "# Tracked notes [plan-ref: tracked/root]\n\nEdited.\n\n- [ ] Track [ref: tracked/root/track]\n").unwrap();
    let plans = json(&root, &["plan", "list", "--local"]);
    let tracked = plans["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["head_artifact_path"].as_str() == Some("notes/tracked.md"))
        .unwrap();
    assert_eq!(tracked["head_match"].as_str(), Some("no"));
    let listed = run(&root, &["plan", "list", "--local"]);
    assert!(listed.status.success(), "{}", text(&listed));
    let listed = result_reader::output_data(&listed);
    let tracked = listed["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["head_artifact_path"] == "notes/tracked.md")
        .expect("tracked plan row");
    assert_eq!(tracked["head_match"], "no");
    json(&root, &["plan", "sync", "notes/tracked.md", "--local"]);
    abandon_explicit_root(&root, &task_id, &edit_root);
}

#[test]
fn full_flag_keeps_the_current_result_contract_and_complete_facts() {
    let (temp, root) = initialized();
    let edit = scratch(&temp).join("full-result-edit");
    let (task, _) = start_task(&root, &edit, "Full result", "Verify complete current JSON");
    fs::write(edit.join("evidence.txt"), "snapshot line\n").unwrap();
    let commit = json(
        &edit,
        &["commit", &task, "--message", "literal snapshot line"],
    );
    let id = commit["commit_id"].as_str().unwrap();
    let current = run(&edit, &["status"]);
    let full = run(&edit, &["status"]);
    assert!(current.status.success() && full.status.success());
    let current_value: JsonValue = serde_json::from_slice(&current.stdout).unwrap();
    let envelope: JsonValue = serde_json::from_slice(&full.stdout).unwrap();
    assert_eq!(envelope["contract"], "ait-cli-result/v2");
    assert_eq!(envelope["command"], "status");
    assert_eq!(
        envelope["data"]["head_commit_id"],
        current_value["data"]["head_commit_id"]
    );
    assert_eq!(
        json(&edit, &["commit", "show", id,])["message"],
        "literal snapshot line"
    );
    let finished = run(&edit, &["task", "finish", &task, "--local"]);
    assert!(finished.status.success(), "{}", text(&finished));
    let finished = finished_payload(&finished);
    assert_eq!(finished["result_commit_id"], id);
    assert_eq!(finished["local_finish"]["result_commit_id"], id);
}

#[test]
fn line_show_remote_is_read_only_and_reports_unreachable_remotes() {
    let (_temp, root) = initialized();
    let output = run(&root, &["line", "show", "main", "--remote", "origin"]);
    assert!(!output.status.success(), "{}", text(&output));
    let local = json(&root, &["line", "show", "main"]);
    assert_eq!(local["branch_name"].as_str(), Some("main"));
    assert!(local.get("remote").is_none());
}

#[test]
fn finish_sync_plan_markdown_syncs_reachable_drift_and_reports_it() {
    let (temp, root) = initialized();
    fs::create_dir_all(root.join("notes")).unwrap();
    fs::write(
        root.join("notes/presync.md"),
        "# Presync notes [plan-ref: presync/root]\n\nFirst.\n\n- [ ] Keep [ref: presync/root/keep]\n",
    )
    .unwrap();
    json(&root, &["plan", "sync", "notes/presync.md", "--local"]);
    let edit_root = scratch(&temp).join("presync-edit");
    let (task_id, started) = start_task(&root, &edit_root, "Presync plan markdown", "presync");
    let card = started["plan_source"]["artifact_path"]
        .as_str()
        .unwrap()
        .to_string();
    fs::write(edit_root.join("code.rs"), "fn presync() {}\n").unwrap();
    // Regular Plan-backed file edited in the worktree, plus the shared docs card.
    fs::create_dir_all(edit_root.join("notes")).unwrap();
    let edited_notes = "# Presync notes [plan-ref: presync/root]\n\nSecond, from the worktree.\n\n- [ ] Keep [ref: presync/root/keep]\n";
    fs::write(edit_root.join("notes/presync.md"), edited_notes).unwrap();
    let mut card_markdown = fs::read_to_string(edit_root.join(&card)).unwrap();
    card_markdown.push_str("\nNote added from the worktree.\n");
    fs::write(edit_root.join(&card), &card_markdown).unwrap();

    let refused = run(
        &edit_root,
        &[
            "task",
            "finish",
            &task_id,
            "--message",
            "no flag",
            "--local",
        ],
    );
    assert!(!refused.status.success());
    assert!(
        text(&refused).contains("authored Markdown drift"),
        "{}",
        text(&refused)
    );

    let remote_refused = run(
        &edit_root,
        &[
            "task",
            "finish",
            &task_id,
            "--remote",
            "origin",
            "--sync-plan-markdown",
        ],
    );
    assert!(
        !remote_refused.status.success(),
        "{}",
        text(&remote_refused)
    );

    let finished = run(
        &edit_root,
        &[
            "task",
            "finish",
            &task_id,
            "--message",
            "presync",
            "--local",
            "--sync-plan-markdown",
        ],
    );
    assert!(finished.status.success(), "{}", text(&finished));
    let payload = finished_payload(&finished);
    let presync = &payload["plan_markdown_presync"];
    assert_eq!(presync["status"].as_str(), Some("synced"), "{presync}");
    assert_eq!(presync["count"], JsonValue::from(2u64), "{presync}");
    let synced = presync["synced"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["artifact_path"].as_str().unwrap().to_string())
        .collect::<Vec<_>>();
    assert!(synced.contains(&card), "{synced:?}");
    assert!(
        synced.contains(&"notes/presync.md".to_string()),
        "{synced:?}"
    );
    assert_eq!(payload["task_status"].as_str(), Some("completed"));
    assert_eq!(
        fs::read_to_string(root.join("notes/presync.md")).unwrap(),
        edited_notes
    );
    assert!(fs::read_to_string(root.join(&card))
        .unwrap()
        .contains("Note added from the worktree."));
}

#[test]
fn finish_closes_nested_checkboxes_under_the_bound_item_only() {
    let (temp, root) = initialized();
    fs::create_dir_all(root.join("docs/sprints")).unwrap();
    let card = "docs/sprints/nested.md";
    fs::write(
        root.join(card),
        "# Nested card [plan-ref: nested/root]\n\nScope: nested steps.\n\n- [ ] Ship nested work [ref: nested/ship]\n  - [ ] step one\n  - [ ] step two\n- [ ] Unrelated follow-up [ref: nested/later]\n",
    )
    .unwrap();
    let edit_root = scratch(&temp).join("nested-edit");
    let started = json(
        &root,
        &[
            "task",
            "start",
            "--local",
            "--from",
            "docs/sprints/nested.md#nested/ship",
            "--intent",
            "Exercise nested checkbox closeout",
            "--edit-root",
            edit_root.to_str().unwrap(),
        ],
    );
    let task_id = started["task_id"].as_str().unwrap().to_string();
    fs::write(edit_root.join("nested.rs"), "fn nested() {}\n").unwrap();
    let finished = finish_local(&edit_root, &task_id, "Nested closeout");
    assert!(finished.status.success(), "{}", text(&finished));
    let payload = finished_payload(&finished);
    assert_eq!(
        payload["plan_checklist_closeout"]["status"].as_str(),
        Some("synced"),
        "{}",
        payload["plan_checklist_closeout"]
    );
    assert_eq!(
        payload["plan_checklist_closeout"]["nested_closed_count"],
        JsonValue::from(2u64)
    );
    let markdown = fs::read_to_string(root.join(card)).unwrap();
    assert!(
        markdown.contains(
            "- [x] Ship nested work [ref: nested/ship]\n  - [x] step one\n  - [x] step two\n"
        ),
        "{markdown}"
    );
    assert!(
        markdown.contains("- [ ] Unrelated follow-up [ref: nested/later]"),
        "{markdown}"
    );
}

#[cfg(unix)]
#[test]
fn tracked_pre_finish_hooks_gate_local_finish() {
    let (temp, root) = initialized();
    fs::write(
        root.join(".ait-hooks.json"),
        r#"{"pre_finish": [{"run": ["sh", "-c", "test -f gate-ok.txt || { echo gate missing >&2; exit 4; }"]}]}"#,
    )
    .unwrap();
    let shown = json(&root, &["config", "show"]);
    assert_eq!(
        shown["hooks"]["pre_finish_count"],
        JsonValue::from(1u64),
        "{}",
        shown["hooks"]
    );
    assert_eq!(
        shown["hooks"]["pre_finish"][0]["on_failure"].as_str(),
        Some("fail")
    );

    let edit_root = scratch(&temp).join("gate-edit");
    let (task_id, _) = start_task(&root, &edit_root, "Exercise pre finish gate", "gate");
    assert!(
        edit_root.join(".ait-hooks.json").is_file(),
        "the tracked hooks file travels into the worktree"
    );
    fs::write(edit_root.join("code.rs"), "fn gated() {}\n").unwrap();

    let refused = run(
        &edit_root,
        &["task", "finish", &task_id, "--message", "gated", "--local"],
    );
    assert!(!refused.status.success());
    let rendered = text(&refused);
    assert!(rendered.contains("a pre-finish hook from"), "{rendered}");
    assert!(rendered.contains("exit 4"), "{rendered}");
    assert!(rendered.contains("hook output: gate missing"), "{rendered}");
    assert!(
        rendered.contains(&format!("`ait task finish {task_id} --local`")),
        "{rendered}"
    );
    let shown = json(&root, &["task", "show", &task_id, "--local"]);
    assert_eq!(
        shown["status"].as_str(),
        Some("active"),
        "nothing may be applied when the gate fails"
    );

    fs::write(edit_root.join("gate-ok.txt"), "ok\n").unwrap();
    let finished = finish_local(&edit_root, &task_id, "gated");
    assert!(finished.status.success(), "{}", text(&finished));
    let payload = finished_payload(&finished);
    assert_eq!(
        payload["pre_finish_hooks"]["status"].as_str(),
        Some("complete"),
        "{}",
        payload["pre_finish_hooks"]
    );
    assert_eq!(
        payload["pre_finish_hooks"]["phase"].as_str(),
        Some("pre_finish")
    );
    assert_eq!(payload["task_status"].as_str(), Some("completed"));
}

#[test]
fn queue_summary_reports_stale_task_count() {
    let (_temp, root) = initialized();
    let summary = json(&root, &["queue", "summary"]);
    assert_eq!(
        summary["summary"]["stale_task_count"],
        JsonValue::from(0u64)
    );
    assert_eq!(
        summary["local"]["summary"]["stale_task_days"],
        JsonValue::from(30i64)
    );
    let rendered = run(&root, &["queue", "summary"]);
    assert!(rendered.status.success(), "{}", text(&rendered));
    let result = result_reader::result(&rendered);
    assert_eq!(result["command"], "queue.summary");
    assert_eq!(result["data"]["summary"]["stale_task_count"], 0);
}
