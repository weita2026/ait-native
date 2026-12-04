//! Parser/control coverage is deliberately separate from functional coverage.
#[path = "support/cli_binary.rs"]
mod cli_binary;
#[path = "support/native_home.rs"]
mod native_home;
#[path = "support/cli_result.rs"]
mod result_reader;
#[path = "support/sprint_card.rs"]
mod sprint_card;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::process::Command;

fn run(root: &std::path::Path, argv: &[String]) -> std::process::Output {
    let mut command = Command::new(cli_binary::selected(env!("CARGO_BIN_EXE_ait-cli")));
    command
        .current_dir(root)
        .args(argv)
        .env("CODEX_HOME", native_home::path());
    for name in [
        "CODEX_THREAD_ID",
        "CODEX_SESSION_ID",
        "CLAUDE_CODE_HOST_SESSION_ID",
        "OPENCODE_SESSION_ID",
        "OPENCODE",
        "ANTIGRAVITY_CONVERSATION_ID",
        "ANTIGRAVITY_AGENT",
        "ANTIGRAVITY_LS_ADDRESS",
        "ANTIGRAVITY_CSRF_TOKEN",
        "ANTIGRAVITY_PROJECT_ID",
        "ANTIGRAVITY_APP_DATA_DIR",
        "ANTIGRAVITY_EXECUTABLE_DATA_DIR",
    ] {
        command.env_remove(name);
    }
    let output = command.output().unwrap();
    cli_binary::capture(&command, &output);
    output
}

fn checked(root: &std::path::Path, args: &[&str]) -> Value {
    let output = run(
        root,
        &args.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
    );
    let value = result_reader::result(&output);
    assert!(output.status.success(), "{args:?}: {value}");
    value["data"].clone()
}

#[test]
fn retained_local_operations_share_one_owned_lifecycle_and_keep_recovery_content() {
    use ait_cli::init_surface::{init_repo, InitRequest};
    use std::fs;
    let temp = tempfile::tempdir().unwrap();
    let parent = temp.path().canonicalize().unwrap();
    let root = parent.join("repo");
    fs::create_dir(&root).unwrap();
    init_repo(&InitRequest {
        root: root.clone(),
        name: Some("public-output-fixture".into()),
        default_line: "main".into(),
        policy_profile: "prototype".into(),
        default_author_mode: "ai_only_experimental".into(),
        default_model: None,
        repair_existing: false,
    })
    .unwrap();
    checked(
        &root,
        &[
            "config",
            "set",
            "--agent-teams",
            "disabled",
            "--user-name",
            "Public output fixture",
        ],
    );
    let matrix = parent.join("native-matrix");
    fs::create_dir(&matrix).unwrap();
    for args in [
        vec![
            "release",
            "native-source",
            "REL-OUTPUT-FIXTURE",
            "--target",
            "aarch64-apple-darwin",
            "--source-dir",
            root.to_str().unwrap(),
            "--runner",
            "isolated-output-fixture",
            "--runner-image",
            "isolated-output-fixture",
            "--rust-toolchain",
            "stable",
            "--rustc-path",
            "rustc",
        ],
        vec![
            "release",
            "native-bundle",
            "REL-OUTPUT-FIXTURE",
            "--native-matrix-dir",
            matrix.to_str().unwrap(),
        ],
        vec!["release", "formula", "REL-OUTPUT-FIXTURE", "--name", "ait"],
    ] {
        let output = run(
            &root,
            &args.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
        );
        let result = result_reader::result(&output);
        assert_eq!(output.status.code(), Some(1), "{args:?}: {result}");
        assert_eq!(result["outcome"], "error");
        assert!(
            result["error"]["message"]
                .as_str()
                .unwrap()
                .contains(ait_core::agent_local_workflow_backend::LOCAL_WORKFLOW_AUTHORITY_ERROR),
            "{args:?}: {result}"
        );
    }
    assert!(!root.join(".ait/binary-db/workflow_record.bin").exists());
    let edit = parent.join("edit");
    let started = checked(
        &root,
        &[
            "task",
            "start",
            "--from",
            &sprint_card::write(
                &root,
                "public-writes",
                "Verify retained public writes and immutable recovery",
            ),
            "--local",
            "--intent",
            "Verify retained public writes and immutable recovery",
            "--edit-root",
            edit.to_str().unwrap(),
        ],
    );
    let task = started["task_id"].as_str().unwrap();
    let name = started["worktree"]["name"].as_str().unwrap();
    for args in [
        vec!["doctor", "memory-root"],
        vec!["doctor", "runtime-root"],
        vec!["doctor", "plan-authority"],
        vec!["workflow", "guide"],
        vec!["external", "status"],
        vec!["external", "doctor"],
    ] {
        checked(&root, &args);
    }
    fs::write(edit.join("proof.rs"), "pub fn retained() {}\n").unwrap();
    let capture = checked(&edit, &["commit", task, "-m", "Retain recovery content"]);
    let commit = capture["commit_id"].as_str().unwrap();
    checked(&edit, &["worktree", "restore-owned-head"]);
    checked(&root, &["worktree", "sync", name, "--dry-run"]);
    checked(&root, &["worktree", "sync", name]);
    assert_eq!(
        fs::read_to_string(edit.join("proof.rs")).unwrap(),
        "pub fn retained() {}\n"
    );
    checked(
        &root,
        &[
            "branch",
            "create",
            "archive-fixture",
            "--from-commit",
            commit,
        ],
    );
    let archived = checked(&root, &["branch", "archive", "archive-fixture"]);
    assert_eq!(archived["status"], "archived");
    let linked = parent.join("linked-development-source");
    fs::create_dir(&linked).unwrap();
    fs::write(root.join("ait-external.toml"), format!(
        "[[external]]\nname = \"fixture-dependency\"\nrepo_name = \"public-output-fixture\"\nrepository_index = 0\nremote = \"origin\"\nline = \"main\"\nsnapshot = \"{}\"\nmaterialize_to = \".ait-external/fixture-dependency\"\nlicense = \"Apache-2.0\"\n",
        result_reader::native_id(commit)
    )).unwrap();
    let blocked = run(
        &root,
        &[
            "external".into(),
            "doctor".into(),
            "--fail-on-blocking".into(),
        ],
    );
    assert_eq!(blocked.status.code(), Some(2));
    assert_eq!(result_reader::result(&blocked)["outcome"], "blocked");
    let link = checked(
        &root,
        &[
            "external",
            "link",
            "fixture-dependency",
            linked.to_str().unwrap(),
        ],
    );
    assert_eq!(link["state"], "linked");
    checked(&root, &["external", "status"]);
    let unlink = checked(&root, &["external", "unlink", "fixture-dependency"]);
    assert_eq!(unlink["state"], "unlinked");
    assert_eq!(unlink["restore_state"], "skipped_no_lockfile");

    // recover-task is the retained Remote recovery route, not Local admission.
    let refusal = run(
        &root,
        &["worktree", "recover-task", task, "--dry-run"]
            .iter()
            .map(|s| s.to_string())
            .collect::<Vec<_>>(),
    );
    assert!(!refusal.status.success());
    assert_eq!(
        result_reader::result(&refusal)["command"],
        "worktree.recover-task"
    );
    assert_eq!(
        fs::read_to_string(edit.join("proof.rs")).unwrap(),
        "pub fn retained() {}\n"
    );
    let finish = checked(&edit, &["task", "finish", task, "--local"]);
    assert_eq!(finish["result_commit_id"], commit);
    assert!(!edit.exists());
}

fn spellings(row: &Value, nodes: &BTreeMap<Vec<String>, &Value>) -> Vec<Vec<String>> {
    let path = row["path"].as_array().unwrap();
    let mut paths = vec![Vec::new()];
    for index in 1..path.len() {
        let prefix = path[..=index]
            .iter()
            .map(|s| s.as_str().unwrap().to_string())
            .collect::<Vec<_>>();
        let node = nodes[&prefix];
        let mut names = vec![path[index].as_str().unwrap().to_string()];
        names.extend(
            node["aliases"]
                .as_array()
                .unwrap()
                .iter()
                .map(|s| s.as_str().unwrap().to_string()),
        );
        paths = paths
            .into_iter()
            .flat_map(|path| {
                names.iter().map(move |name| {
                    let mut path = path.clone();
                    path.push(name.clone());
                    path
                })
            })
            .collect();
    }
    paths
}

#[test]
fn packaged_public_inventory_controls_aliases_and_rejections_match_real_entrypoints() {
    let inventory: Value =
        serde_json::from_slice(include_bytes!("fixtures/language_cli_inventory.json")).unwrap();
    let rows = inventory["commands"].as_array().unwrap();
    let nodes = rows
        .iter()
        .map(|row| {
            (
                row["path"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|s| s.as_str().unwrap().to_string())
                    .collect::<Vec<_>>(),
                row,
            )
        })
        .collect::<BTreeMap<_, _>>();
    let visible = |row: &&Value| {
        let path = row["path"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s.as_str().unwrap().to_string())
            .collect::<Vec<_>>();
        (1..=path.len()).all(|n| nodes[&path[..n]]["hidden"] != true)
    };
    let public = rows.iter().filter(visible).collect::<Vec<_>>();
    let canonical = public
        .iter()
        .filter_map(|row| row["canonical_command"].as_str())
        .filter(|id| *id != "help")
        .collect::<BTreeSet<_>>();
    let selected = rows
        .iter()
        .filter(|row| {
            visible(row)
                || row["canonical_command"]
                    .as_str()
                    .is_some_and(|id| canonical.contains(id))
        })
        .filter(|row| row["kind"] != "control")
        .collect::<Vec<_>>();
    let root = tempfile::tempdir().unwrap();
    let mut seen = BTreeSet::new();
    for row in selected {
        for path in spellings(row, &nodes) {
            if !seen.insert(path.clone()) {
                continue;
            }
            for short in [false, true] {
                let mut argv = path.clone();
                argv.push(if short { "-h".into() } else { "--help".into() });
                let output = run(root.path(), &argv);
                let value = result_reader::result(&output);
                assert!(output.status.success(), "{argv:?}: {value}");
                assert_eq!(value["command"], "help", "{argv:?}");
                assert!(value["data"]["arguments"].is_array());
            }
            let mut help = vec!["help".to_string()];
            help.extend(path.clone());
            let output = run(root.path(), &help);
            assert!(output.status.success(), "{help:?}: {:?}", output);
            assert_eq!(result_reader::result(&output)["command"], "help");
            if row["kind"] == "namespace" {
                let output = run(root.path(), &path);
                assert!(output.status.success(), "{path:?}: {:?}", output);
                assert_eq!(result_reader::result(&output)["command"], "help");
            }
            if row["canonical_command"].is_string() {
                for flag in [
                    "--json",
                    "--full",
                    "--include-text",
                    "--ait-output-audit-invalid",
                ] {
                    let mut argv = path.clone();
                    argv.push(flag.into());
                    let output = run(root.path(), &argv);
                    let value = result_reader::result(&output);
                    assert_eq!(output.status.code(), Some(2), "{argv:?}: {value}");
                    assert_eq!(value["outcome"], "error", "{argv:?}: {value}");
                    assert_eq!(
                        value["data"]["operation_started"], false,
                        "{argv:?}: {value}"
                    );
                    assert_eq!(
                        value["error"]["code"],
                        if flag == "--ait-output-audit-invalid" {
                            "cli.invalid_usage"
                        } else {
                            "cli.removed_output_option"
                        },
                        "{argv:?}: {value}"
                    );
                }
                for language in ["rust", "node", "python"] {
                    assert!(
                        row["facade"]["availability"][language].is_boolean(),
                        "unclassified availability: {} {language}",
                        row["path"]
                    );
                }
            }
        }
    }
    for flag in ["-V", "--version"] {
        let output = run(root.path(), &[flag.into()]);
        assert!(output.status.success());
        assert_eq!(result_reader::result(&output)["command"], "version");
    }
}
