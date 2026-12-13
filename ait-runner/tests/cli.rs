use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::{Value as JsonValue, json};

#[test]
fn package_declares_the_owner_selected_apache_license() {
    assert_eq!(env!("CARGO_PKG_LICENSE"), "Apache-2.0");
    assert!(include_str!("../LICENSE").contains("Apache License"));

    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let notice = fs::read_to_string(repo_root.join("NOTICE")).expect("NOTICE");
    assert!(notice.contains("ait-runner"));
    assert!(notice.contains("`ait-core` commit selected by `ait-external.lock`"));
    assert_eq!(
        notice
            .matches("----- BEGIN GENERATED THIRD-PARTY NOTICES -----")
            .count(),
        1
    );
    assert!(!notice.contains("/.cargo/registry/"));
    assert!(!notice.contains("/Users/"));
    assert!(!notice.contains("/Volumes/"));

    let lock = fs::read_to_string(repo_root.join("Cargo.lock")).expect("Cargo.lock");
    let lock: toml::Value = toml::from_str(&lock).expect("Cargo.lock should parse");
    for package in lock
        .get("package")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .filter(|package| package.get("source").is_some())
    {
        let name = package
            .get("name")
            .and_then(toml::Value::as_str)
            .expect("locked package name");
        let version = package
            .get("version")
            .and_then(toml::Value::as_str)
            .expect("locked package version");
        let row_prefix = format!("{name}\t{version}\t");
        assert!(
            notice.lines().any(|line| line.starts_with(&row_prefix)),
            "NOTICE is missing locked package {name} {version}"
        );
    }

    for relative in ["ait-external.toml", "ait-external.lock"] {
        let pin = fs::read_to_string(repo_root.join(relative)).expect("core pin");
        assert!(
            pin.contains("commit = \"CMT-162D9D438556\""),
            "{relative} must select the admitted canonical-lock Core commit"
        );
    }
    let generator =
        fs::read_to_string(repo_root.join("ci/generate_notice.sh")).expect("notice wrapper");
    assert!(generator.contains(".ait-external/ait-core/ci/generate_rust_notice.sh"));
    assert!(generator.contains("--manifest \"$repo_root/Cargo.toml\""));
    assert!(generator.contains("run 'ait external update --locked --validate' first"));
    assert!(!generator.contains("ait external update ait-core --locked"));
}

#[test]
fn execute_reads_typed_stdin_and_leaves_attempt_parent_empty() {
    let source = tempfile::tempdir().expect("source");
    let attempts = tempfile::tempdir().expect("attempts");
    fs::create_dir(source.path().join("ci")).expect("ci directory");
    let script = source.path().join("ci/run.sh");
    fs::write(&script, "#!/bin/sh\nset -eu\nprintf 'cli-ok'\n").expect("script");
    fs::write(
        source.path().join("ci/run.ps1"),
        "[Console]::Out.Write('cli-ok')\n",
    )
    .expect("PowerShell script");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).expect("chmod");
    }

    let request = json!({
        "contract": "ait.runner.native-job.v3",
        "source": {
            "kind": "local_directory",
            "path": "."
        },
        "command": {
            "argv": ["./ci/run", "patchset"]
        },
        "timeout_ms": 5000
    });
    let mut child = Command::new(env!("CARGO_BIN_EXE_ait-runner"))
        .args([
            "execute",
            "--source-root",
            source.path().to_str().expect("source path"),
            "--attempt-root",
            attempts.path().to_str().expect("attempt path"),
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start CLI");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(request.to_string().as_bytes())
        .expect("write request");
    let output = child.wait_with_output().expect("CLI output");
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let result: JsonValue = serde_json::from_slice(&output.stdout).expect("result JSON");
    assert_eq!(result["contract"], "ait.runner.native-result.v1");
    assert_eq!(result["status"], "succeeded");
    assert_eq!(result["cleanup"]["attempt_root_removed"], true);
    assert_eq!(
        fs::read_dir(attempts.path())
            .expect("attempt parent")
            .count(),
        0
    );
}

#[test]
fn execute_rejects_shell_text_before_creating_attempt() {
    let source = tempfile::tempdir().expect("source");
    let attempts = tempfile::tempdir().expect("attempts");
    let request = json!({
        "contract": "ait.runner.native-job.v3",
        "source": {
            "kind": "local_directory",
            "path": "."
        },
        "command": {
            "argv": ["sh", "-c", "echo unsafe"]
        }
    });
    let mut child = Command::new(env!("CARGO_BIN_EXE_ait-runner"))
        .args([
            "execute",
            "--source-root",
            source.path().to_str().expect("source path"),
            "--attempt-root",
            attempts.path().to_str().expect("attempt path"),
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start CLI");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(request.to_string().as_bytes())
        .expect("write request");
    let output = child.wait_with_output().expect("CLI output");
    assert!(!output.status.success());
    let error: JsonValue = serde_json::from_slice(&output.stderr).expect("error JSON");
    assert_eq!(error["contract"], "ait.runner.error.v1");
    assert!(error["error"].as_str().unwrap().contains("./ci/run"));
    assert_eq!(
        fs::read_dir(attempts.path())
            .expect("attempt parent")
            .count(),
        0
    );
}

#[test]
fn execute_remote_commit_without_a_source_provider_reports_the_commit_requirement() {
    let source = tempfile::tempdir().expect("source");
    let attempts = tempfile::tempdir().expect("attempts");
    let request_file = source.path().join("request.json");
    let request = json!({
        "contract": "ait.runner.native-job.v3",
        "source": {
            "kind": "remote_snapshot",
            "repository_index": 4,
            "repository_name": "fixture",
            "snapshot_id": "SNP-000000000001"
        },
        "command": {"argv": ["./ci/run", "patchset"]}
    });
    fs::write(&request_file, request.to_string()).expect("write request");

    let output = Command::new(env!("CARGO_BIN_EXE_ait-runner"))
        .env_remove("AIT_RUNNER_ISOLATION_PROFILE")
        .arg("execute")
        .arg("--source-root")
        .arg(source.path())
        .arg("--attempt-root")
        .arg(attempts.path())
        .arg("--request")
        .arg(&request_file)
        .output()
        .expect("execute CLI");
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let error: JsonValue = serde_json::from_slice(&output.stderr).expect("error JSON");
    assert_eq!(error["contract"], "ait.runner.error.v1");
    assert_eq!(
        error["error"],
        "invalid native job request: remote commit execution requires an ait-server source provider"
    );
    assert_eq!(
        fs::read_dir(attempts.path())
            .expect("attempt parent")
            .count(),
        0
    );
}

#[test]
fn removed_configuration_environment_cannot_supply_required_cli_arguments() {
    let doctor = Command::new(env!("CARGO_BIN_EXE_ait-runner"))
        .arg("doctor")
        .env("AIT_SERVER_URL", "http://127.0.0.1:1")
        .output()
        .expect("run doctor argument validation");
    assert!(!doctor.status.success());
    assert!(String::from_utf8_lossy(&doctor.stderr).contains("--server"));

    let serve = Command::new(env!("CARGO_BIN_EXE_ait-runner"))
        .args(["serve", "--server", "http://127.0.0.1:1", "--once"])
        .env("AIT_RUNNER_WORKER_ID", "ambient-worker")
        .output()
        .expect("run serve argument validation");
    assert!(!serve.status.success());
    assert!(String::from_utf8_lossy(&serve.stderr).contains("--worker-id"));
}

#[test]
fn serve_rejects_the_repository_filter_during_argument_parsing() {
    let temp = tempfile::tempdir().expect("temp dir");
    let attempt_root = temp.path().join("attempts");

    for once in [None, Some("--once")] {
        let output = Command::new(env!("CARGO_BIN_EXE_ait-runner"))
            .args([
                "serve",
                "--server",
                "http://127.0.0.1:1",
                "--worker-id",
                "fixture-worker",
            ])
            .args(once)
            .args(["--repository-index", "4", "--attempt-root"])
            .arg(&attempt_root)
            .output()
            .expect("parse serve arguments");
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        assert!(
            String::from_utf8_lossy(&output.stderr)
                .contains("unexpected argument '--repository-index'")
        );
        assert!(!attempt_root.exists());
    }
}

#[test]
fn run_job_requires_both_parts_of_its_numeric_identity() {
    for (provided, missing) in [
        ("--repository-index", "--worker-job-index"),
        ("--worker-job-index", "--repository-index"),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_ait-runner"))
            .args(["run-job", "--server", "http://127.0.0.1:1", provided, "4"])
            .output()
            .expect("parse run-job arguments");
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        assert!(String::from_utf8_lossy(&output.stderr).contains(missing));
    }
}

#[test]
fn child_attempt_root_environment_does_not_configure_the_runner_cli() {
    let source = tempfile::tempdir().expect("source");
    fs::create_dir(source.path().join("ci")).expect("ci directory");
    let script = source.path().join("ci/run.sh");
    fs::write(&script, "#!/bin/sh\nset -eu\nprintf 'explicit-cli-only'\n").expect("script");
    fs::write(
        source.path().join("ci/run.ps1"),
        "[Console]::Out.Write('explicit-cli-only')\n",
    )
    .expect("PowerShell script");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).expect("chmod");
    }

    let blocked_parent = tempfile::NamedTempFile::new().expect("blocking file");
    let request = json!({
        "contract": "ait.runner.native-job.v3",
        "source": {
            "kind": "local_directory",
            "path": "."
        },
        "command": {
            "argv": ["./ci/run", "patchset"]
        },
        "timeout_ms": 5000
    });
    let mut child = Command::new(env!("CARGO_BIN_EXE_ait-runner"))
        .args([
            "execute",
            "--source-root",
            source.path().to_str().expect("source path"),
        ])
        .env("AIT_RUNNER_ATTEMPT_ROOT", blocked_parent.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start CLI");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(request.to_string().as_bytes())
        .expect("write request");
    let output = child.wait_with_output().expect("CLI output");
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(blocked_parent.path().is_file());
}
