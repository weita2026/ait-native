#[path = "support/cli_binary.rs"]
mod cli_binary;
#[path = "support/cli_result.rs"]
mod cli_result;
use serde_json::Value;
use std::process::{Command, Output};
use tempfile::TempDir;

fn ait_command() -> Command {
    let mut command = Command::new(cli_binary::selected(env!("CARGO_BIN_EXE_ait-cli")));
    command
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
        .env_remove("ANTIGRAVITY_EXECUTABLE_DATA_DIR");
    command
}

fn invoke(args: &[&str]) -> (Output, Value) {
    let root = TempDir::new().unwrap();
    let mut command = ait_command();
    command.current_dir(root.path()).args(args);
    let output = command.output().unwrap();
    cli_binary::capture(&command, &output);
    let result = cli_result::result(&output);
    (output, result)
}

#[test]
fn public_cli_identity_help_is_ait() {
    let (output, result) = invoke(&["--help"]);
    assert!(output.status.success());
    assert_eq!(result["command"], "help");
    assert_eq!(result["data"]["usage"]["program"], "ait");
    let children = result["data"]["children"].as_array().unwrap();
    let branch = children
        .iter()
        .find(|child| child["name"] == "branch")
        .unwrap();
    assert_eq!(branch["kind"], "namespace");
    assert_eq!(branch["aliases"], serde_json::json!([]));
    assert!(!children.iter().any(|child| child["name"] == "line"));
    assert_eq!(
        children
            .iter()
            .find(|child| child["name"] == "commit")
            .unwrap()["canonical_command"],
        "commit.create"
    );
    assert!(children
        .iter()
        .any(|child| child["name"] == "help" && child["kind"] == "control"));
    for hidden in [
        "binary-db",
        "current-source-cache",
        "auth",
        "change",
        "ci-host",
        "install",
        "agent",
        "test",
    ] {
        assert!(
            !children.iter().any(|child| child["name"] == hidden),
            "{hidden}"
        );
    }
    assert_eq!(result["data"]["target_path"], serde_json::json!([]));
}

#[test]
fn public_cli_identity_version_is_package_version() {
    let (output, result) = invoke(&["--version"]);
    assert!(output.status.success());
    assert_eq!(result["command"], "version");
    assert_eq!(
        result["data"],
        serde_json::json!({"program":"ait","version":env!("CARGO_PKG_VERSION")})
    );
}

#[test]
fn public_cli_identity_errors_use_ait_usage() {
    let (output, result) = invoke(&["not-a-command"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(result["command"].is_null());
    assert_eq!(result["error"]["code"], "cli.invalid_usage");
    assert_eq!(result["error"]["details"]["kind"], "unknown_command");
    let native = ait_core::json_support::JsonCodec::parse_slice_with_error_prefix(
        &output.stdout,
        "native parser result",
    )
    .unwrap();
    assert_eq!(
        ait_cli::cli_result::cli_format_result(&native).unwrap(),
        result["error"]["message"].as_str().unwrap()
    );
    assert!(!result["error"]["message"]
        .as_str()
        .unwrap()
        .contains("ait-cli"));
}

#[test]
fn retired_vcs_names_are_unknown_commands_for_operations_and_help() {
    for name in ["snapshot", "line"] {
        for args in [
            vec![name],
            vec![name, "list"],
            vec![name, "--help"],
            vec!["help", name],
        ] {
            let (output, result) = invoke(&args);
            assert_eq!(output.status.code(), Some(2), "{args:?}: {result}");
            assert_eq!(result["outcome"], "error", "{args:?}: {result}");
            assert_eq!(result["error"]["code"], "cli.invalid_usage");
            assert_eq!(result["error"]["details"]["kind"], "unknown_command");
        }
    }
}

#[test]
fn canonical_vcs_refusals_keep_branch_commit_wording_and_leave_history_unchanged() {
    let root = TempDir::new().unwrap();
    let run = |args: &[&str]| {
        let output = ait_command()
            .current_dir(root.path())
            .args(args)
            .output()
            .unwrap();
        let result = cli_result::result(&output);
        (output, result)
    };
    let (initialized, result) = run(&["init"]);
    assert!(initialized.status.success(), "{result}");
    let sentinel = root.path().join("sentinel.rs");
    std::fs::write(&sentinel, "preserve this workspace\n").unwrap();
    let (listed, before) = run(&["commit", "list", "--all"]);
    assert!(listed.status.success(), "{before}");
    for (args, message) in [
        (vec!["worktree", "restore", "--branch", "main", "--path", "sentinel.rs", "--dry-run"],
            "Branch main has no head Commit to restore selected paths from."),
        (vec!["commit", "LCT-0001", "--message", "refused authoring"],
            "Commit creation requires an active Task worktree; repository-root authoring is forbidden."),
    ] {
        let (output, result) = run(&args);
        assert_eq!(output.status.code(), Some(1), "{result}");
        assert_eq!(result["outcome"], "error");
        assert_eq!(result["error"]["code"], "NATIVE_OPERATION_FAILED");
        assert_eq!(result["error"]["message"], message);
    }
    let (listed, after) = run(&["commit", "list", "--all"]);
    assert!(listed.status.success(), "{after}");
    assert_eq!(after["data"], before["data"]);
    let (shown, branch) = run(&["branch", "show", "main"]);
    assert!(shown.status.success(), "{branch}");
    assert_eq!(branch["data"]["head_commit_id"], Value::Null);
    assert_eq!(
        std::fs::read_to_string(sentinel).unwrap(),
        "preserve this workspace\n"
    );
}

#[test]
fn public_namespaces_return_only_retained_children() {
    for (namespace, expected) in [
        (
            "repo",
            vec![
                "show",
                "jobs",
                "ci-capabilities",
                "retire",
                "restore",
                "help",
            ],
        ),
        (
            "doctor",
            vec!["memory-root", "runtime-root", "plan-authority", "help"],
        ),
    ] {
        let (output, result) = invoke(&[namespace]);
        assert!(output.status.success());
        let mut actual = result["data"]["children"]
            .as_array()
            .unwrap()
            .iter()
            .map(|child| child["name"].as_str().unwrap())
            .collect::<Vec<_>>();
        let mut expected = expected;
        actual.sort();
        expected.sort();
        assert_eq!(actual, expected);
    }
}

#[test]
fn removed_commands_remain_unavailable() {
    for args in [
        vec!["install"],
        vec!["test"],
        vec!["gc", "pack"],
        vec!["gc", "optimize"],
        vec!["repo", "storage"],
        vec!["repo", "validate"],
        vec!["repo", "pack"],
        vec!["repo", "optimize"],
        vec!["repo", "gc"],
        vec!["repo", "metrics"],
        vec!["repo", "readiness"],
        vec!["repo", "reconcile"],
        vec!["repo", "run-ci"],
        vec!["repo", "ci-runs"],
        vec!["doctor", "postgres"],
        vec!["doctor", "plan-authority-wheel"],
        vec!["plan", "audit-receipts"],
        vec!["binary-db", "repair-content-indexes"],
    ] {
        let (output, result) = invoke(&args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(result["command"].is_null());
        assert_eq!(result["error"]["details"]["kind"], "unknown_command");
    }
}

#[test]
fn root_and_nested_help_forms_share_the_native_control() {
    for args in [
        vec![],
        vec!["-h"],
        vec!["help"],
        vec!["task", "help"],
        vec!["help", "task"],
        vec!["task", "--help"],
    ] {
        let (output, result) = invoke(&args);
        assert!(output.status.success(), "{args:?}: {result}");
        assert_eq!(result["command"], "help");
        let target = if args.contains(&"task") {
            serde_json::json!(["task"])
        } else {
            serde_json::json!([])
        };
        assert_eq!(result["data"]["target_path"], target);
    }
    for (args, target) in [
        (
            vec!["branch", "show", "--help"],
            serde_json::json!(["branch", "show"]),
        ),
        (
            vec!["worktree", "open", "--help"],
            serde_json::json!(["worktree", "path"]),
        ),
        (vec!["commit", "--help"], serde_json::json!(["commit"])),
        (
            vec!["help", "commit", "diff"],
            serde_json::json!(["commit", "diff"]),
        ),
    ] {
        let (output, result) = invoke(&args);
        assert!(output.status.success(), "{args:?}: {result}");
        assert_eq!(result["data"]["target_path"], target);
    }
}

#[test]
fn packaged_commit_help_matches_the_canonical_cli_and_native_help() {
    let metadata = ait_cli::cli_metadata_asset::packaged_inventory().unwrap();
    assert!(metadata["commands"]
        .as_array()
        .unwrap()
        .iter()
        .any(|entry| {
            entry["parser_path"] == serde_json::json!(["ait", "commit"])
                && entry["canonical_command"] == "commit.create"
        }));
    let help = &metadata["controls"]["help"];
    assert!(help.get("snapshot").is_none());
    assert!(help.get("line").is_none());
    for (path, canonical) in [
        (&["commit"][..], "commit"),
        (&["commit", "diff"][..], "commit.diff"),
    ] {
        let native_path = path
            .iter()
            .map(|part| (*part).to_owned())
            .collect::<Vec<_>>();
        let native = ait_cli::cli_result::cli_help(&native_path);
        let args = [path, &["--help"]].concat();
        let (output, installed) = invoke(&args);
        assert!(output.status.success(), "{args:?}");
        assert_eq!(native.exit_code, 0);
        assert_eq!(help[canonical], native.to_value());
        assert_eq!(native.result, installed);
    }
    let children = help["commit"]["result"]["data"]["children"]
        .as_array()
        .unwrap();
    for child in children {
        let name = child["name"].as_str().unwrap();
        assert_ne!(name, "create");
        if child["kind"] == "control" {
            assert_eq!(name, "help");
            let (output, result) = invoke(&["commit", "help"]);
            assert!(output.status.success(), "{result}");
            assert_eq!(result, help["commit"]["result"]);
            continue;
        }
        let (output, result) = invoke(&["commit", name, "--help"]);
        assert!(output.status.success(), "{name}: {result}");
        assert_eq!(
            result["data"]["target_path"],
            serde_json::json!(["commit", name])
        );
    }
}

#[test]
fn review_template_and_workflow_guide_share_repository_admission() {
    use ait_cli::cli_result::{cli_review_code_template, cli_workflow_guide, CliCompletion};
    let root = TempDir::new().unwrap();
    let compare = |args: &[&str], completion: CliCompletion| {
        let output = ait_command()
            .current_dir(root.path())
            .env_remove("AIT_REPO_ROOT")
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(i32::from(completion.exit_code)));
        assert_eq!(cli_result::result(&output), completion.result);
        completion
    };
    let template = || {
        compare(
            &["review", "code", "template", "--style", "numbered"],
            cli_review_code_template(root.path(), Some("numbered")),
        )
    };
    let guide = || {
        compare(
            &["workflow", "guide", "inventory"],
            cli_workflow_guide(root.path(), Some("inventory")),
        )
    };

    for unavailable in [template(), guide()] {
        assert_eq!(unavailable.exit_code, 1);
        assert_eq!(
            unavailable.result["error"]["code"],
            "REPOSITORY_UNAVAILABLE"
        );
        assert!(unavailable.result["error"]["message"]
            .as_str()
            .unwrap()
            .contains("No .ait directory found"));
    }

    let init = ait_command()
        .current_dir(root.path())
        .arg("init")
        .output()
        .unwrap();
    assert!(init.status.success(), "{}", cli_result::result(&init));
    let available = template();
    assert_eq!(available.exit_code, 0);
    assert_eq!(available.result["data"]["style"], "numbered");
    assert!(available.result["data"]["template"]
        .as_str()
        .is_some_and(|text| !text.is_empty()));
    let guide = guide();
    assert_eq!(guide.exit_code, 0);
    assert_eq!(guide.result["data"]["topic"], "inventory");
}

#[test]
fn corrected_invocation_tracks_commands_after_a_retired_root_option() {
    let (_, result) = invoke(&[
        "--json",
        "task",
        "start",
        "--title=--full",
        "--intent",
        "--full",
        "--include-text",
    ]);
    assert_eq!(result["error"]["code"], "cli.removed_output_option");
    assert_eq!(
        result["error"]["details"]["corrected_invocation"],
        serde_json::json!(["ait", "task", "start", "--title=--full", "--intent"])
    );
}

#[test]
fn removed_flags_are_pre_entry_errors_and_corrected_tokens_redact_secrets() {
    for option in ["--json", "--full", "--include-text"] {
        let root = TempDir::new().unwrap();
        let output = ait_command()
            .current_dir(root.path())
            .args(["init", option])
            .output()
            .unwrap();
        let result = cli_result::result(&output);
        assert_eq!(output.status.code(), Some(2));
        assert_eq!(result["error"]["code"], "cli.removed_output_option");
        assert_eq!(result["data"]["operation_started"], false);
        assert_eq!(
            result["error"]["details"]["corrected_invocation"],
            serde_json::json!(["ait", "init"])
        );
        assert!(!root.path().join(".ait").exists());
    }
    let (output, result) = invoke(&[
        "remote",
        "add",
        "origin",
        "https://user:secret@example.invalid",
        "--json",
    ]);
    assert_eq!(output.status.code(), Some(2));
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(!text.contains("user:secret"));
    assert_eq!(
        result["error"]["details"]["corrected_invocation"][4],
        "https://[REDACTED]@example.invalid"
    );
}

#[test]
fn output_option_spelling_can_be_an_actual_argument_value() {
    for args in [
        vec!["commit", "show", "--", "--json"],
        vec!["task", "start", "--title=--full", "--intent=literal value"],
        vec!["commit", "LCT-1", "--message=--include-text"],
    ] {
        let (_, result) = invoke(&args);
        assert_ne!(
            result["error"]["code"], "cli.removed_output_option",
            "{args:?}"
        );
        assert!(result["command"].is_string(), "{result}");
    }
}

#[test]
fn installed_executable_contains_its_exact_metadata_bytes() {
    let binary = std::fs::read(env!("CARGO_BIN_EXE_ait-cli")).unwrap();
    let asset = ait_cli::cli_metadata_asset::extract_embedded_metadata(&binary).unwrap();
    assert_eq!(
        asset,
        ait_cli::cli_metadata_asset::embedded_metadata_bytes()
    );
    ait_cli::cli_metadata_asset::validate_sidecar(&binary, asset).unwrap();
    let mut stale = asset.to_vec();
    stale.push(b' ');
    assert!(ait_cli::cli_metadata_asset::validate_sidecar(&binary, &stale).is_err());
}
