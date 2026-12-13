#[path = "support/cli_binary.rs"]
mod cli_binary;
#[path = "support/cli_result.rs"]
mod cli_result_contract;
use assert_cmd::Command;
use serde_json::Value;

fn command_in(root: &std::path::Path) -> Command {
    let mut command = Command::new(cli_binary::selected(env!("CARGO_BIN_EXE_ait-cli")));
    command.current_dir(root);
    command
}

fn init_external_fixture() -> tempfile::TempDir {
    let root = tempfile::tempdir().expect("temporary external fixture");
    command_in(root.path()).args(["init"]).assert().success();
    std::fs::write(
        root.path().join("ait-external.toml"),
        r#"[[external]]
name = "ait-db"
repo_name = "ait-db"
repository_index = 1
remote = "origin"
line = "main"
snapshot = "SNP-MISSING"
materialize_to = ".ait-external/ait-db"
license = "Apache-2.0"
"#,
    )
    .expect("external manifest");
    root
}

#[test]
fn external_doctor_fail_on_blocking_preserves_json_report_and_returns_two() {
    let root = init_external_fixture();

    let diagnostic = command_in(root.path())
        .args(["external", "doctor"])
        .output()
        .expect("diagnostic doctor");
    assert!(diagnostic.status.success());
    let diagnostic_payload: Value = cli_result_contract::output_data(&diagnostic);
    assert_eq!(diagnostic_payload["release_ready"], false);
    assert_eq!(diagnostic_payload["summary"]["release_blocking"], 2);

    let blocking = command_in(root.path())
        .args(["external", "doctor", "--fail-on-blocking"])
        .output()
        .expect("blocking doctor");
    assert_eq!(blocking.status.code(), Some(2));
    assert!(blocking.stderr.is_empty());
    let blocking_payload: Value = cli_result_contract::output_data(&blocking);
    assert_eq!(blocking_payload, diagnostic_payload);

    let blocking_text = command_in(root.path())
        .args(["external", "doctor", "--fail-on-blocking"])
        .output()
        .expect("blocking text doctor");
    assert_eq!(blocking_text.status.code(), Some(2));
    assert!(blocking_text.stderr.is_empty());
    let blocking_text = cli_result_contract::output_data(&blocking_text);
    assert_eq!(blocking_text, diagnostic_payload);
}

#[test]
fn external_doctor_fail_on_blocking_succeeds_for_an_empty_external_set() {
    let root = tempfile::tempdir().expect("temporary empty external fixture");
    command_in(root.path()).args(["init"]).assert().success();

    let output = command_in(root.path())
        .args(["external", "doctor", "--fail-on-blocking"])
        .output()
        .expect("ready doctor");

    assert!(output.status.success());
    let payload: Value = cli_result_contract::output_data(&output);
    assert_eq!(payload["release_ready"], true);
}

#[test]
fn external_update_locked_validation_preserves_summary_types() {
    let root = tempfile::tempdir().expect("temporary empty external fixture");
    command_in(root.path()).args(["init"]).assert().success();
    command_in(root.path())
        .args(["external", "update"])
        .assert()
        .success();

    let output = command_in(root.path())
        .args([
            "external",
            "update",
            "--locked",
            "--validate",
            "--no-recursive",
        ])
        .output()
        .expect("locked external update with validation");

    assert_eq!(output.status.code(), Some(0));
    let result = cli_result_contract::result(&output);
    assert_eq!(result["command"], "external.update");
    assert_eq!(result["outcome"], "ok");
    let data = &result["data"];
    assert_eq!(data["locked"], true);
    assert_eq!(data["validated"], true);
    assert_eq!(data["recursive"], false);
    assert_eq!(data["lockfile_changed"], false);
    assert_eq!(
        data["validation"]["summary"],
        serde_json::json!({"errors": 0, "findings": 0, "passed": true, "warnings": 0})
    );
}

#[test]
fn external_update_invalid_selection_combinations_exit_two_before_repo_discovery() {
    let root = tempfile::tempdir().expect("temporary parser fixture");
    let invalid = [
        &["external", "update", "ait-db"][..],
        &["external", "update", "--to", "SNP-DB-NEW"][..],
        &["external", "update", "--latest"][..],
        &[
            "external",
            "update",
            "ait-db",
            "--to",
            "SNP-DB-NEW",
            "--latest",
        ][..],
        &["external", "update", "ait-db", "--locked"][..],
    ];

    for args in invalid {
        let output = command_in(root.path())
            .args(args)
            .output()
            .expect("invalid external update");
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        let result = cli_result_contract::result(&output);
        assert!(result["command"].is_null());
        assert_eq!(result["error"]["code"], "cli.invalid_usage");
        let stderr = result["error"]["message"].as_str().unwrap();
        assert!(
            stderr.contains("Usage: ait external update"),
            "{args:?}: {stderr}"
        );
    }
}
