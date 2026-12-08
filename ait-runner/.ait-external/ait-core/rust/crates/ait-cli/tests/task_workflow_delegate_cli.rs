#[path = "support/cli_result.rs"]
mod result_reader;
use assert_cmd::Command;
use predicates::prelude::*;
use std::fs;
use std::path::Path;
use tempfile::TempDir;

fn successful_data(repo: &TempDir, args: &[&str]) -> serde_json::Value {
    let output = Command::cargo_bin("ait-cli")
        .unwrap()
        .current_dir(repo.path())
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    let completion = result_reader::result(&output);
    assert_eq!(completion["outcome"], "ok");
    completion["data"].clone()
}

fn help_argument<'a>(help: &'a serde_json::Value, long: &str) -> Option<&'a serde_json::Value> {
    help["arguments"]
        .as_array()
        .unwrap()
        .iter()
        .find(|argument| argument["long"] == long)
}

fn write_file(path: &Path, content: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
}

fn make_repo() -> TempDir {
    let temp = TempDir::new().unwrap();
    let root = temp.path();
    fs::create_dir_all(root.join(".ait")).unwrap();
    write_file(&root.join(".ait/config.json"), r#"{"repo_name":"ait"}"#);
    temp
}

#[test]
fn task_namespace_unknown_subcommand_fails_closed() {
    let repo = make_repo();

    let mut cmd = Command::cargo_bin("ait-cli").unwrap();
    cmd.current_dir(repo.path())
        .args(["task", "unknown-subcommand", "--title", "Demo"]);
    cmd.assert().failure().stdout(predicate::str::contains(
        "unrecognized subcommand 'unknown-subcommand'",
    ));
}

#[test]
fn workflow_ready_help_is_consumed_by_clap_without_delegate() {
    let repo = make_repo();
    let help = successful_data(&repo, &["workflow", "ready", "--help"]);
    assert_eq!(
        help["target_path"],
        serde_json::json!(["workflow", "ready"])
    );
    assert!(help.to_string().contains("preparation requires --apply"));
    assert!(help["arguments"]
        .as_array()
        .unwrap()
        .iter()
        .any(|argument| argument["value_names"] == serde_json::json!(["TASK_ID"])));
    for name in [
        "commit-message",
        "author-mode",
        "remote",
        "expected-identity",
    ] {
        assert!(help_argument(&help, name).is_some(), "{name}: {help}");
    }
    assert!(help_argument(&help, "json").is_none());
}

#[test]
fn workflow_json_flags_parse_and_mistyped_values_fail_before_runtime() {
    let repo = make_repo();
    for subcommand in ["ready", "finish"] {
        successful_data(&repo, &["workflow", subcommand, "RCC-1", "--help"]);
        for option in ["--json", "--json=true"] {
            let output = Command::cargo_bin("ait-cli")
                .unwrap()
                .current_dir(repo.path())
                .args(["workflow", subcommand, "RCC-1", option])
                .output()
                .unwrap();
            assert_eq!(output.status.code(), Some(2));
            let completion = result_reader::result(&output);
            assert_eq!(completion["error"]["code"], "cli.removed_output_option");
            assert_eq!(completion["data"]["operation_started"], false);
            assert_eq!(
                completion["error"]["details"]["corrected_invocation"],
                serde_json::json!(["ait", "workflow", subcommand, "RCC-1"])
            );
        }
    }
}

#[test]
fn workflow_finish_help_replaces_land_without_top_level_land_or_task_complete() {
    let repo = make_repo();
    for namespace in ["workflow", "task"] {
        let help = successful_data(&repo, &[namespace, "--help"]);
        let children = help["children"].as_array().unwrap();
        assert!(
            children.iter().any(|child| child["name"] == "finish"),
            "{help}"
        );
        for removed in ["land", "land-local", "complete"] {
            assert!(
                !children.iter().any(|child| child["name"] == removed),
                "{help}"
            );
        }
    }
    for args in [
        &["workflow", "land", "RCC-1"][..],
        &["workflow", "land-local", "--help"][..],
        &["land", "--help"][..],
    ] {
        let output = Command::cargo_bin("ait-cli")
            .unwrap()
            .current_dir(repo.path())
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        let completion = result_reader::result(&output);
        assert_eq!(completion["error"]["code"], "cli.invalid_usage");
        assert!(completion["error"]["message"]
            .as_str()
            .unwrap()
            .contains("unrecognized subcommand"));
    }
    let help = successful_data(&repo, &["workflow", "finish", "--help"]);
    assert!(help
        .to_string()
        .contains("Task's current candidate, then safely finish the ready work"));
    for name in [
        "apply",
        "review-message",
        "remote",
        "reviewer",
        "expected-identity",
    ] {
        assert!(help_argument(&help, name).is_some(), "{name}: {help}");
    }
    assert_eq!(
        help_argument(&help, "reviewer").unwrap()["value_names"],
        serde_json::json!(["REVIEWER"])
    );
    for name in [
        "commit-message",
        "summary",
        "tests",
        "lint",
        "security",
        "license",
        "author-mode",
        "model",
        "target",
        "mode",
        "local",
        "all-completed-local",
        "json",
    ] {
        assert!(help_argument(&help, name).is_none(), "{name}: {help}");
    }
}

#[test]
fn task_finish_and_plan_sync_help_publish_the_same_scope_contract() {
    let repo = make_repo();

    let mut task_finish = Command::cargo_bin("ait-cli").unwrap();
    task_finish
        .current_dir(repo.path())
        .args(["task", "finish", "--help"]);
    task_finish
        .assert()
        .success()
        .stdout(predicate::str::contains("Finish locally by default"))
        .stdout(predicate::str::contains(
            "Dirty local work requires --message",
        ))
        .stdout(predicate::str::contains(
            "Remote finish consumes an already-ready selected Patchset",
        ))
        .stdout(predicate::str::contains(
            "Final Task cleanup removes the bound worktree",
        ));

    let mut plan_sync = Command::cargo_bin("ait-cli").unwrap();
    plan_sync
        .current_dir(repo.path())
        .args(["plan", "sync", "--help"]);
    plan_sync
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "Plan sync never creates a commit or advances a branch",
        ))
        .stdout(predicate::str::contains("local Plan revision history"))
        .stdout(predicate::str::contains("--remote explicitly publishes"));
}

#[test]
fn workflow_guide_is_native_and_not_delegated() {
    let repo = make_repo();
    let guide = successful_data(&repo, &["workflow", "guide", "finish"]);
    assert_eq!(guide["topic"], "finish");
    let summary = guide["summary"].as_str().unwrap();
    assert!(summary.contains("workflow ready") && summary.contains("workflow finish"));
    let commands = guide["commands"].as_array().unwrap();
    let finish = commands
        .iter()
        .find(|row| row["label"] == "Workflow finish apply")
        .unwrap();
    assert_eq!(finish["command"], "ait workflow finish <task-id> --apply");
    assert!(finish["detail"]
        .as_str()
        .unwrap()
        .contains("record any required Task approval"));
    let direct = commands
        .iter()
        .find(|row| row["label"] == "Task finish direct")
        .unwrap();
    for text in [
        "remote finish consumes an already-ready selected Patchset",
        "It creates no Review evidence",
        "Plan closeout follows the configured scope",
    ] {
        assert!(direct["detail"].as_str().unwrap().contains(text));
    }
}

fn assert_unknown_subcommand_fails_closed(repo: &TempDir, args: &[&str], expected_error: &str) {
    let mut cmd = Command::cargo_bin("ait-cli").unwrap();
    cmd.current_dir(repo.path()).args(args);
    let output = cmd.output().unwrap();
    assert!(!output.status.success());
    let observed = result_reader::error_text(&output);
    assert!(
        observed.contains(expected_error),
        "{args:?}: expected {expected_error:?}; got {observed}"
    );
}

#[test]
fn unsupported_snapshot_subcommand_fails_closed() {
    let repo = make_repo();
    assert_unknown_subcommand_fails_closed(
        &repo,
        &["snapshot", "legacy-export", "SNP-1"],
        "cannot be used with",
    );
}

#[test]
fn unsupported_change_subcommand_fails_closed() {
    let repo = make_repo();
    assert_unknown_subcommand_fails_closed(
        &repo,
        &["change", "legacy-export", "RC-1"],
        "unrecognized subcommand 'legacy-export'",
    );
}

#[test]
fn standalone_change_create_help_is_native_and_not_delegated() {
    let repo = make_repo();
    let help = successful_data(&repo, &["change", "create", "--help"]);
    assert_eq!(help["target_path"], serde_json::json!(["change", "create"]));
    assert_eq!(
        help_argument(&help, "title").unwrap()["value_names"],
        serde_json::json!(["TITLE"])
    );
    assert_eq!(
        help_argument(&help, "base-branch").unwrap()["value_names"],
        serde_json::json!(["BRANCH"])
    );
    assert!(help
        .to_string()
        .contains("local revisions default to the current Task branch"));
}

#[test]
fn unsupported_patchset_subcommand_fails_closed() {
    let repo = make_repo();
    assert_unknown_subcommand_fails_closed(
        &repo,
        &["patchset", "legacy-export", "--change", "RC-1"],
        "unrecognized subcommand 'legacy-export'",
    );
}

#[test]
fn unsupported_review_subcommand_fails_closed() {
    let repo = make_repo();
    assert_unknown_subcommand_fails_closed(
        &repo,
        &["review", "legacy-export", "RC-1711"],
        "unrecognized subcommand 'legacy-export'",
    );
}

#[test]
fn unsupported_policy_subcommand_fails_closed() {
    let repo = make_repo();
    assert_unknown_subcommand_fails_closed(
        &repo,
        &["policy", "legacy-export", "RP-1"],
        "unrecognized subcommand 'legacy-export'",
    );
}

#[test]
fn removed_top_level_land_namespace_fails_closed() {
    let repo = make_repo();
    assert_unknown_subcommand_fails_closed(
        &repo,
        &["land", "legacy-export", "LAND-1"],
        "unrecognized subcommand 'land'",
    );
}

#[test]
fn unsupported_queue_subcommand_fails_closed() {
    let repo = make_repo();
    assert_unknown_subcommand_fails_closed(
        &repo,
        &["queue", "legacy-export"],
        "unrecognized subcommand 'legacy-export'",
    );
}
