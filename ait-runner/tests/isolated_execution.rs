#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output};

use ait_runner::environment_contract::names::{AIT_RUNNER_ISOLATION_PROFILE, AIT_SERVER_TOKEN};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};
use tempfile::TempDir;

fn execute(profile: &Path, body: &str, timeout_ms: u64) -> Output {
    let fixture = TempDir::new().unwrap();
    let source = fixture.path().join("source");
    let attempts = fixture.path().join("attempts");
    fs::create_dir_all(source.join("ci")).unwrap();
    let entrypoint = source.join("ci/run.sh");
    fs::write(&entrypoint, format!("#!/bin/sh\nset -eu\n{body}\n")).unwrap();
    fs::set_permissions(entrypoint, fs::Permissions::from_mode(0o755)).unwrap();
    let outside = fixture.path().join("host-canary");
    fs::write(&outside, "not in the workspace").unwrap();
    fs::write(source.join("host-path"), outside.to_str().unwrap()).unwrap();
    let request = fixture.path().join("request.json");
    fs::write(
        &request,
        json!({
            "contract": "ait.runner.native-job.v3",
            "source": {"kind": "local_directory", "path": "."},
            "command": {"argv": ["./ci/run", "patchset"], "working_directory": ".", "environment": {
                "UNAPPROVED_JOB_ENV": "fake request value"
            }},
            "timeout_ms": timeout_ms
        })
        .to_string(),
    )
    .unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_ait-runner"))
        .env(AIT_RUNNER_ISOLATION_PROFILE, profile)
        .env(AIT_SERVER_TOKEN, "fake control credential")
        .env("UNAPPROVED_PARENT_ENV", "fake ambient value")
        .args(["execute", "--source-root"])
        .arg(&source)
        .arg("--attempt-root")
        .arg(&attempts)
        .arg("--request")
        .arg(&request)
        .output()
        .unwrap();
    if attempts.exists() {
        assert_eq!(fs::read_dir(attempts).unwrap().count(), 0);
    }
    assert_eq!(fs::read_to_string(outside).unwrap(), "not in the workspace");
    assert!(!source.join("guest-output").exists());
    result
}

#[test]
fn a_missing_required_profile_cannot_fall_back_to_host_execution() {
    let missing = TempDir::new().unwrap().path().join("missing.json");
    let result = execute(&missing, "printf wrong-host-path", 10_000);
    assert!(!result.status.success());
    assert!(result.stdout.is_empty());
    assert!(
        String::from_utf8(result.stderr)
            .unwrap()
            .contains("required Docker isolation")
    );
}

#[test]
#[ignore = "requires a private disposable Docker daemon and a pinned Linux image"]
fn docker_isolation_applies_environment_network_resource_and_cleanup_boundaries() {
    let profile = std::env::var_os(AIT_RUNNER_ISOLATION_PROFILE).expect("private profile");
    let profile = Path::new(&profile);
    let probe = r#"
test "$(id -u)" = 65534
test "$PWD" = /ait/workspace
test -z "${AIT_SERVER_TOKEN+x}"
test -z "${UNAPPROVED_PARENT_ENV+x}"
test -z "${UNAPPROVED_JOB_ENV+x}"
test ! -e "$(cat host-path)"
test ! -e /var/run/docker.sock
test "$(ls /sys/class/net)" = lo
test "$(cat /sys/fs/cgroup/pids.max)" = 64
test "$(cat /sys/fs/cgroup/memory.max)" = 805306368
awk '$1 != 100000 || $2 != 100000 { exit 1 }' /sys/fs/cgroup/cpu.max
df -k /ait | awk 'NR == 2 && $2 > 262144 { exit 1 }'
printf sandbox-owned > guest-output
printf configured-check
"#;
    let configured = execute(profile, probe, 15_000);
    assert!(configured.status.success(), "{configured:?}");
    let configured: Value = serde_json::from_slice(&configured.stdout).unwrap();
    assert_eq!(configured["status"], "succeeded", "{configured}");
    let tail = configured["suite_results"][0]["execution"]["stdout"]["tail_base64"]
        .as_str()
        .unwrap();
    assert_eq!(STANDARD.decode(tail).unwrap(), b"configured-check");

    let empty = execute(profile, "exit 0", 15_000);
    let empty: Value = serde_json::from_slice(&empty.stdout).unwrap();
    assert_eq!(empty["status"], "succeeded");
    assert_eq!(
        empty["suite_results"][0]["execution"]["stdout"]["byte_count"],
        0
    );

    let timed_out = execute(profile, "sleep 60 & wait", 1_500);
    let timed_out: Value = serde_json::from_slice(&timed_out.stdout).unwrap();
    assert_eq!(timed_out["status"], "timed_out");
    assert_eq!(timed_out["cleanup"]["remaining_owned_paths"], 0);

    let overflow = execute(profile, "head -c 1048577 /dev/zero", 15_000);
    assert!(!overflow.status.success());
    assert!(
        String::from_utf8(overflow.stderr)
            .unwrap()
            .contains("isolated process output limit exceeded")
    );
}
