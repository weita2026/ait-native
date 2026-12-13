//! Best-effort guidance when Patchset CI waits with no runner claiming work.
//!
//! The server does not expose runner liveness. Report the observed queue and
//! running counts without inferring whether a Worker is installed or alive.
//! An operator may explicitly choose a scoped local one-shot Runner. Listing
//! failures are ignored: the hint is advice, never a gate.

use crate::runtime::RepoRuntime;
use ait_core::json_support::{json, JsonValue};
use ait_core::plan_http_client::{PlanHttpClientConfig, PlanHttpClientManager};
use std::path::PathBuf;
use std::process::Command;
use std::time::{Instant, SystemTime, UNIX_EPOCH};
mod attempt;
mod exact_job;

pub const RUNNER_HINT_PAYLOAD_KEY: &str = "runner_hint";
pub const RUNNER_HINT_CODE: &str = "no_runner_claiming_ci";
pub const CI_RUNNER_ONCE_PAYLOAD_KEY: &str = "ci_runner_once";

fn job_state(job: &JsonValue) -> String {
    for key in ["state", "diagnostic_status"] {
        if let Some(text) = job
            .get(key)
            .and_then(JsonValue::as_str)
            .map(str::trim)
            .filter(|text| !text.is_empty())
        {
            return text.to_ascii_lowercase();
        }
    }
    String::new()
}

fn worker_jobs(payload: &JsonValue) -> Vec<&JsonValue> {
    payload
        .get("jobs")
        .and_then(JsonValue::as_array)
        .or_else(|| payload.as_array())
        .map(|rows| rows.iter().collect())
        .unwrap_or_default()
}

/// Compatibility template. An executable fallback also requires the exact Job.
pub fn runner_once_command(server_url: &str, repository_index: Option<u32>) -> String {
    let repository_index = repository_index
        .map(|value| value.to_string())
        .unwrap_or_else(|| "<repository-index>".to_string());
    format!(
        "ait-runner run-job --server {server_url} --repository-index {repository_index} --worker-job-index <worker-job-index> --attempt-root <fresh-empty-dir>"
    )
}

/// Derive the hint from a Worker Job listing. `None` when a running Job is
/// observed or nothing is queued.
pub fn derive_runner_hint(
    jobs_payload: &JsonValue,
    server_url: &str,
    repository_index: Option<u32>,
) -> Option<JsonValue> {
    let jobs = worker_jobs(jobs_payload);
    let queued = jobs.iter().filter(|job| job_state(job) == "queued").count();
    let running = jobs
        .iter()
        .filter(|job| job_state(job) == "running")
        .count();
    if queued == 0 || running > 0 {
        return None;
    }
    Some(json!({
        "code": RUNNER_HINT_CODE,
        "queued_jobs": queued,
        "running_jobs": running,
        "server_url": server_url,
        "repository_index": repository_index,
        "detail": format!(
            "{queued} queued Worker Job(s) and no running Worker Job are currently reported. CI remains pending. A configured resident Worker normally claims CI; the submit/query client does not need ait-runner. The resident command below is an optional operator action on a host with the separate native Runner bundle. This queue summary does not select a Job for one-shot execution."
        ),
        // This is resident-Worker advice, never an executable one-shot selector.
        "command": format!("ait-runner serve --server {server_url} --worker-id <worker-name> --attempt-root <fresh-empty-dir>"),
    }))
}

fn payload_waits_for_ci(payload: &JsonValue) -> bool {
    let code = |value: Option<&JsonValue>| {
        value
            .and_then(JsonValue::as_str)
            .map(str::trim)
            .unwrap_or_default()
            .to_string()
    };
    code(payload.get("apply_status")) == "waiting_for_ci"
        || code(payload.get("next_action").and_then(|next| next.get("code"))) == "waiting_for_ci"
}

/// Attach `runner_hint` to a workflow payload that stopped at `waiting_for_ci`.
/// Every failure to observe the server is ignored.
pub fn attach_runner_hint_best_effort(
    repo: &RepoRuntime,
    remote_name: Option<&str>,
    payload: &mut JsonValue,
) {
    let pending = payload_waits_for_ci(payload);
    let package_without_patchset =
        payload["mode"] == "workflow_package" && crate::ci_guidance::patchset_id(payload).is_none();
    if !pending && !package_without_patchset {
        return;
    }
    let Ok(remote_row) = repo.remote_row(remote_name) else {
        return;
    };
    if let Some(command) = crate::ci_guidance::inspection_command(payload, Some(&remote_row.name)) {
        if let Some(next) = payload
            .get_mut("next_action")
            .and_then(JsonValue::as_object_mut)
        {
            // The producer may already provide a guarded apply or recovery
            // command. Read-only inspection supplements a missing next step.
            let has_command = next
                .get("command")
                .and_then(JsonValue::as_str)
                .is_some_and(|command| !command.trim().is_empty());
            if !has_command {
                next.insert("command".to_string(), json!(command));
            }
        }
    }
    if !pending {
        return;
    }
    if let Ok(hint) = exact_job::hint(repo, payload, Some(&remote_row.name)) {
        if hint["eligible"].as_bool() != Some(true)
            || attempt::was_dispatched(repo, &hint).unwrap_or(true)
        {
            return;
        }
        if let Some(object) = payload.as_object_mut() {
            object.insert(RUNNER_HINT_PAYLOAD_KEY.to_string(), hint);
        }
    }
}

/// Text appended to a rendered workflow result when a hint is present.
pub fn runner_hint_text(payload: &JsonValue) -> Option<String> {
    let hint = payload
        .get(RUNNER_HINT_PAYLOAD_KEY)
        .and_then(JsonValue::as_object)?;
    let detail = hint.get("detail").and_then(JsonValue::as_str)?;
    Some(match hint.get("command").and_then(JsonValue::as_str) {
        Some(command) => {
            let label = if hint.get("worker_job_index").is_some() {
                "Optional exact Job fallback"
            } else {
                "Resident Worker"
            };
            format!("runner: {detail}\n{label}: `{command}`")
        }
        None => format!("runner: {detail}"),
    })
}

pub fn ci_diagnostic_text(payload: &JsonValue) -> Option<String> {
    let ci = payload.get("patchset_ci_status")?;
    let tests = ci
        .get("tests_status")
        .and_then(JsonValue::as_str)
        .unwrap_or("unknown");
    let job = ci.get("latest_job").map(job_state).unwrap_or_default();
    let status = if matches!(tests, "fail" | "failed" | "hard_fail" | "soft_fail") {
        "tests failed; CI gate remains closed"
    } else if job == "failed" {
        "execution failed; CI gate remains closed"
    } else if job == "running" {
        "running; awaiting the selected Patchset result"
    } else if job == "queued" {
        "queued; awaiting a worker claim"
    } else if tests == "pass" {
        "tests passed; remaining review and policy gates still apply"
    } else {
        "pending or unavailable; no passing result is inferred"
    };
    let patchset = payload
        .pointer("/patchset/patchset_id")
        .and_then(JsonValue::as_str)
        .unwrap_or("unknown");
    let revision = payload
        .pointer("/patchset/revision_snapshot_id")
        .and_then(JsonValue::as_str)
        .unwrap_or("unknown");
    let mut text = format!("CI: {status}\n- Patchset: {patchset}; revision: {revision}");
    if let Some(notice) = crate::ci_guidance::terminal_worker_notice(ci) {
        text.push_str(&format!("\n- {notice}"));
    }
    Some(text)
}

/// Absence of an advisory hint says nothing about whether CI was queued.
pub fn no_runner_hint_outcome(payload: &JsonValue, remote_name: Option<&str>) -> JsonValue {
    let pending = payload_waits_for_ci(payload);
    let command = pending
        .then(|| crate::ci_guidance::inspection_command(payload, remote_name))
        .flatten();
    json!({
        "status": "skipped",
        "reason": if pending { "no_runner_hint" } else { "no_pending_ci" },
        "detail": if pending {
            "CI remains pending. No one-shot runner hint could be resolved; a Worker may already be running or Job metadata may be unavailable. Inspect the known Task, package Job or Patchset in its original remote scope. No new publication, CI run or readiness is inferred."
        } else {
            "The selected workflow is not waiting for CI; no one-shot runner was started."
        },
        "command": command,
    })
}

pub(crate) fn no_runner_hint_for_repository(
    repo: &RepoRuntime,
    payload: &JsonValue,
    remote_name: Option<&str>,
) -> JsonValue {
    let remote = repo.remote_row(remote_name).ok();
    no_runner_hint_outcome(
        payload,
        remote.as_ref().map(|row| row.name.as_str()).or(remote_name),
    )
}

/// Locate `ait-runner`: a sibling of the running `ait` executable first, then
/// the PATH lookup the hint command itself relies on.
pub fn resolve_runner_executable() -> PathBuf {
    if let Ok(current) = std::env::current_exe() {
        if let Some(parent) = current.parent() {
            for name in ["ait-runner", "ait-runner.exe"] {
                let candidate = parent.join(name);
                if candidate.is_file() {
                    return candidate;
                }
            }
        }
    }
    PathBuf::from("ait-runner")
}

fn output_tail(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let text = text.trim_end();
    let count = text.chars().count();
    if count <= 2000 {
        text.to_string()
    } else {
        text.chars().skip(count - 2000).collect()
    }
}

/// Run one exact Job. Only its authoritative CI state can establish success.
pub fn run_ci_once(hint: &JsonValue) -> JsonValue {
    run_ci_once_with_executable(hint, None)
}

fn run_ci_once_with_executable(hint: &JsonValue, executable: Option<PathBuf>) -> JsonValue {
    run_ci_once_with_executable_outcome(hint, executable).0
}

fn run_ci_once_with_executable_outcome(
    hint: &JsonValue,
    executable: Option<PathBuf>,
) -> (JsonValue, Option<std::io::ErrorKind>) {
    let Some(server_url) = hint.get("server_url").and_then(JsonValue::as_str) else {
        return (
            json!({"status": "skipped", "reason": "hint_missing_server_url"}),
            None,
        );
    };
    let Some(repository_index) = hint.get("repository_index").and_then(JsonValue::as_u64) else {
        return (
            json!({"status": "skipped", "reason": "hint_missing_repository_index"}),
            None,
        );
    };
    let Some(worker_job_index) = hint.get("worker_job_index").and_then(JsonValue::as_u64) else {
        return (
            json!({"status":"skipped","reason":"hint_missing_worker_job_index"}),
            None,
        );
    };
    let Some(task_id) = hint["task_id"]
        .as_str()
        .filter(|task| !task.trim().is_empty())
    else {
        return (
            json!({"status":"skipped","reason":"hint_missing_task_id"}),
            None,
        );
    };
    let package_bound =
        ait_core::workflow_expected_identity::PackageWorkflowExpectedIdentity::from_value(
            &hint["expected_identity"],
        )
        .is_ok_and(|identity| {
            u64::from(identity.repository_index) == repository_index
                && u64::from(identity.worker_job_index) == worker_job_index
        });
    let patchset_bound =
        ait_core::workflow_expected_identity::WorkflowExpectedIdentity::from_value(
            &hint["expected_identity"],
        )
        .is_ok_and(|identity| {
            u64::from(identity.repository_index) == repository_index
                && hint["patchset_index"]
                    .as_u64()
                    .is_some_and(|index| u32::try_from(index).is_ok())
                && hint["ci_run_seq"].as_u64().is_some_and(|seq| seq > 0)
        });
    if u32::try_from(repository_index).is_err()
        || u32::try_from(worker_job_index).is_err()
        || hint["eligible"].as_bool() != Some(true)
        || (!package_bound && !patchset_bound)
    {
        return (
            json!({"status":"skipped","reason":"original_job_not_eligible","observed_job":hint["observed_job"]}),
            None,
        );
    }
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|value| value.as_millis())
        .unwrap_or_default();
    let worker_id = format!("ait-ready-once-{}-{stamp}", std::process::id());
    let attempt_root = std::env::temp_dir().join(format!("ait-runner-once-{worker_id}"));
    let executable = executable.unwrap_or_else(resolve_runner_executable);
    let argv = vec![
        "run-job".to_string(),
        "--server".to_string(),
        server_url.to_string(),
        "--repository-index".to_string(),
        repository_index.to_string(),
        "--worker-job-index".to_string(),
        worker_job_index.to_string(),
        "--attempt-root".to_string(),
        attempt_root.to_string_lossy().to_string(),
    ];
    let started = Instant::now();
    let outcome = crate::child_output::output(Command::new(&executable).args(&argv), "ci_runner");
    let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    let command_text = format!("{} {}", executable.display(), argv.join(" "));
    match outcome {
        Ok(output) => (
            json!({
                "status": if output.status.success() { "succeeded" } else { "failed" },
                "exit_code": output.status.code(),
                "server_url":server_url,"repository_index":repository_index,"worker_job_index":worker_job_index,
                "task_id":task_id,"expected_identity":hint["expected_identity"],
                "attempt_root": attempt_root.to_string_lossy().to_string(),
                "command": command_text,
                "duration_ms": duration_ms,
                "stdout_tail": output_tail(&output.stdout),
                "stderr_tail": output_tail(&output.stderr),
            }),
            None,
        ),
        Err(error) => (
            json!({
                "status": "spawn_failed",
                "server_url":server_url,"repository_index":repository_index,"worker_job_index":worker_job_index,
                "task_id":task_id,"expected_identity":hint["expected_identity"],
                "error": format!("{}: {error}", executable.display()),
                "command": command_text,
                "detail": if error.kind() == std::io::ErrorKind::NotFound {
                    "The explicitly requested local one-shot could not find ait-runner beside `ait` or on PATH. Use the separately shipped native Runner bundle on the chosen Worker host; PyPI does not include Runner. Normal remote CI is claimed by its configured Worker, so the submit/query client does not need to install Runner. CI remains pending."
                } else {
                    "The explicitly requested local one-shot Runner could not be launched. Inspect the launch error on the chosen Worker host. Normal remote CI is claimed by its configured Worker; the submit/query client does not need to install Runner. No readiness is inferred from this launch failure."
                },
            }),
            Some(error.kind()),
        ),
    }
}

pub(crate) fn run_ci_once_for_repository(
    repo: &RepoRuntime,
    state: &JsonValue,
    remote_name: Option<&str>,
) -> JsonValue {
    let mut outcome = match exact_job::hint(repo, state, remote_name) {
        Ok(hint) => {
            let mut outcome = if hint["eligible"].as_bool() != Some(true) {
                run_ci_once(&hint)
            } else {
                match attempt::reserve(repo, &hint) {
                    Ok(Some(reservation)) => {
                        let (mut outcome, error) = run_ci_once_with_executable_outcome(&hint, None);
                        // NotFound establishes that no executable was started.
                        // Every child exit, interruption or uncertain I/O keeps
                        // the reservation, even if Server still reports queued/0.
                        if error == Some(std::io::ErrorKind::NotFound) {
                            if let Err(error) = reservation.release_missing_executable() {
                                let detail = outcome["detail"].as_str().unwrap_or_default();
                                outcome["detail"] = json!(format!("{detail} Local one-shot reservation could not be released: {error}. Inspect the original Job; no further launch is authorized."));
                            }
                        }
                        outcome
                    }
                    Ok(None) => json!({"status":"skipped","reason":"one_shot_already_attempted",
                        "detail":"An earlier explicit one-shot for this exact Job has already been dispatched or has an uncertain outcome. Observe the original Job; do not launch or enqueue it again."}),
                    Err(error) => {
                        json!({"status":"skipped","reason":"one_shot_reservation_unavailable",
                        "detail":format!("The exact one-shot attempt could not be reserved safely: {error}. Observe the original Job without launching or enqueueing.")})
                    }
                }
            };
            for key in [
                "server_url",
                "repository_index",
                "worker_job_index",
                "task_id",
                "expected_identity",
                "patchset_index",
                "ci_run_seq",
            ] {
                if !hint[key].is_null() {
                    outcome[key] = hint[key].clone();
                }
            }
            outcome
        }
        Err(error) => json!({"status":"skipped","reason":"original_job_unverified","detail":error}),
    };
    exact_job::observe_after_attempt(repo, state, remote_name, &mut outcome);
    if matches!(
        outcome["reason"].as_str(),
        Some("one_shot_already_attempted" | "one_shot_reservation_unavailable")
    ) {
        outcome["wait_for_ci"] = json!(false);
    }
    outcome
}

/// Text line for a `ci_runner_once` result; none when absent.
pub fn ci_runner_once_text(payload: &JsonValue) -> Option<String> {
    let result = payload
        .get(CI_RUNNER_ONCE_PAYLOAD_KEY)
        .and_then(JsonValue::as_object)?;
    let status = result
        .get("status")
        .and_then(JsonValue::as_str)
        .unwrap_or("unknown");
    let mut line = format!("ci runner once: {status}");
    if let Some(code) = result.get("exit_code").and_then(JsonValue::as_i64) {
        line.push_str(&format!(" (exit {code})"));
    }
    if let Some(reason) = result.get("reason").and_then(JsonValue::as_str) {
        line.push_str(&format!(" ({reason})"));
    }
    if status != "succeeded" {
        if let Some(tail) = result
            .get("stderr_tail")
            .and_then(JsonValue::as_str)
            .and_then(|text| text.lines().last())
            .or_else(|| result.get("error").and_then(JsonValue::as_str))
        {
            line.push_str(&format!("\nci runner output: {tail}"));
            let lower = tail.to_ascii_lowercase();
            if lower.contains("inspect repository ci entrypoint")
                && (lower.contains("no such file") || lower.contains("not found"))
            {
                line.push_str("\nMissing repository CI entrypoint: include executable ci/run.sh (Unix) or ci/run.ps1 (Windows) in the candidate Commit. ci/patch_ci.json alone does not supply the executable entrypoint. CI remains failed; prepare a corrected candidate before requesting CI again.");
            }
        }
        if let Some(detail) = result.get("detail").and_then(JsonValue::as_str) {
            line.push_str(&format!("\n{detail}"));
        }
        if let Some(command) = result.get("command").and_then(JsonValue::as_str) {
            let label = if status == "skipped" {
                "Inspect with"
            } else {
                "Runner invocation"
            };
            line.push_str(&format!("\n{label}: `{command}`"));
        }
    }
    Some(line)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queue_advice_describes_resident_runner_without_selecting_a_job() {
        let jobs = json!({"jobs": [
            {"worker_job_index": 1, "state": "queued"},
            {"worker_job_index": 2, "state": "succeeded"}
        ]});
        let hint = derive_runner_hint(&jobs, "http://127.0.0.1:8088", Some(7)).unwrap();
        assert_eq!(hint["code"], json!(RUNNER_HINT_CODE));
        assert_eq!(hint["queued_jobs"], json!(1));
        assert_eq!(
            hint["command"],
            json!("ait-runner serve --server http://127.0.0.1:8088 --worker-id <worker-name> --attempt-root <fresh-empty-dir>")
        );
        let text = runner_hint_text(&json!({RUNNER_HINT_PAYLOAD_KEY: hint})).unwrap();
        assert!(text.starts_with("runner: 1 queued Worker Job(s)"), "{text}");
        assert!(
            text.ends_with("--attempt-root <fresh-empty-dir>`"),
            "{text}"
        );
    }

    #[test]
    fn running_job_or_empty_queue_yields_no_hint() {
        let active = json!({"jobs": [
            {"state": "queued"},
            {"state": "running"}
        ]});
        assert!(derive_runner_hint(&active, "http://x", Some(1)).is_none());
        let idle = json!({"jobs": [{"state": "succeeded"}]});
        assert!(derive_runner_hint(&idle, "http://x", Some(1)).is_none());
        assert!(derive_runner_hint(&json!({}), "http://x", None).is_none());
        assert!(runner_hint_text(&json!({})).is_none());
    }

    #[test]
    fn diagnostic_status_and_bare_arrays_are_accepted() {
        let jobs = json!([{"diagnostic_status": "Queued"}]);
        let hint = derive_runner_hint(&jobs, "http://x", None).unwrap();
        assert_eq!(hint["repository_index"], JsonValue::Null);
        assert!(!hint["command"]
            .as_str()
            .unwrap()
            .contains("--repository-index"));
    }

    #[test]
    fn run_ci_once_reports_missing_hint_fields_without_spawning() {
        assert_eq!(
            run_ci_once(&json!({}))["reason"],
            json!("hint_missing_server_url")
        );
        assert_eq!(
            run_ci_once(&json!({"server_url": "http://x"}))["reason"],
            json!("hint_missing_repository_index")
        );
        let executable = resolve_runner_executable();
        assert!(executable.to_string_lossy().contains("ait-runner"));
        let text = ci_runner_once_text(&json!({
            CI_RUNNER_ONCE_PAYLOAD_KEY: {"status": "failed", "exit_code": 2, "stderr_tail": "a\nboom"}
        }))
        .unwrap();
        assert_eq!(
            text,
            "ci runner once: failed (exit 2)\nci runner output: boom"
        );
        assert!(ci_runner_once_text(&json!({})).is_none());
    }

    #[test]
    fn missing_optional_runner_explains_remote_ci_without_changing_readiness() {
        let temp = tempfile::tempdir().unwrap();
        let hint = json!({"server_url":"http://127.0.0.1:1","repository_index":0,"task_id":"LT-0001",
            "worker_job_index":0,"eligible":true,"expected_identity":{"repository_index":0,
                "worker_job_index":0,"package_hash":"ab".repeat(32),
                "base_snapshot_id":"SNP-000000000001","revision_snapshot_id":"SNP-000000000002"}});
        let result = run_ci_once_with_executable(&hint, Some(temp.path().join("missing-runner")));
        assert_eq!(result["status"], "spawn_failed");
        let detail = result["detail"].as_str().unwrap();
        assert!(detail.contains("explicitly requested local one-shot"));
        assert!(detail.contains("native Runner bundle"));
        assert!(detail.contains("PyPI does not include Runner"));
        assert!(detail.contains("submit/query client does not need to install Runner"));
        assert!(detail.contains("CI remains pending"));
        assert!(!temp.path().join("missing-runner").exists());
        let completion = crate::cli_result::complete_native(
            Some("workflow.ready"),
            Some(
                json!({"apply_status":"stopped","next_action":{"code":"waiting_for_ci"},
                CI_RUNNER_ONCE_PAYLOAD_KEY:result}),
            ),
            0,
            None,
        );
        assert_eq!(completion.result["outcome"], "blocked");
        assert_eq!(completion.exit_code, 0);
    }

    #[cfg(unix)]
    #[test]
    fn one_shot_uses_only_the_exact_pair_and_skips_existing_attempts() {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempfile::tempdir().unwrap();
        let executable = temp.path().join("argv-only-runner");
        // Observe process arguments only; this does not claim a Job or supply CI.
        std::fs::write(&executable, "#!/bin/sh\nprintf '%s\\n' \"$@\"\n").unwrap();
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).unwrap();
        let mut hint = json!({"server_url":"http://127.0.0.1:1","repository_index":0,
            "worker_job_index":19,"task_id":"LT-0001","eligible":true,"expected_identity":{
                "repository_index":0,"worker_job_index":19,"package_hash":"ab".repeat(32),
                "base_snapshot_id":"SNP-000000000001","revision_snapshot_id":"SNP-000000000002"}});
        let result = run_ci_once_with_executable(&hint, Some(executable.clone()));
        assert_eq!(result["status"], "succeeded");
        let args = result["stdout_tail"]
            .as_str()
            .unwrap()
            .lines()
            .collect::<Vec<_>>();
        assert_eq!(
            &args[..7],
            [
                "run-job",
                "--server",
                "http://127.0.0.1:1",
                "--repository-index",
                "0",
                "--worker-job-index",
                "19"
            ]
        );
        assert_eq!(args[7], "--attempt-root");
        assert_eq!(args.len(), 9);
        hint["eligible"] = json!(false);
        assert_eq!(
            run_ci_once_with_executable(&hint, Some(executable))["status"],
            "skipped"
        );
        hint["eligible"] = json!(true);
        hint["expected_identity"]["repository_index"] = json!(1);
        assert_eq!(
            run_ci_once_with_executable(&hint, None)["status"],
            "skipped"
        );
    }

    #[test]
    fn only_waiting_for_ci_payloads_are_eligible() {
        assert!(payload_waits_for_ci(
            &json!({"apply_status": "waiting_for_ci"})
        ));
        assert!(payload_waits_for_ci(
            &json!({"next_action": {"code": "waiting_for_ci"}})
        ));
        assert!(!payload_waits_for_ci(&json!({"apply_status": "done"})));
    }

    #[test]
    fn missing_hint_preserves_pending_ci_and_exact_inspection_command() {
        let pending = json!({"next_action": {"code": "waiting_for_ci"}, "patchset": {"patchset_id": "RT-1/P-02"}});
        let result = no_runner_hint_outcome(&pending, Some("review-origin"));
        assert_eq!(result["reason"], json!("no_runner_hint"));
        assert_eq!(
            result["command"],
            json!("ait patchset ci-status RT-1/P-02 --remote review-origin")
        );
        assert!(result["detail"]
            .as_str()
            .unwrap()
            .contains("CI remains pending"));
        let internal = json!({"next_action":{"code":"waiting_for_ci"},"patchset":{"patchset_id":"RT-1/C-01/P-02"}});
        assert_eq!(
            no_runner_hint_outcome(&internal, None)["command"],
            JsonValue::Null
        );
        assert_eq!(
            no_runner_hint_outcome(&json!({"apply_status":"done"}), None)["reason"],
            json!("no_pending_ci")
        );
    }

    #[test]
    fn ci_diagnostics_distinguish_worker_state_from_test_failure() {
        for (job, tests, expected) in [
            ("queued", "pending", "queued"),
            ("running", "pending", "running"),
            ("succeeded", "fail", "tests failed"),
            ("failed", "none", "execution failed"),
        ] {
            let text = ci_diagnostic_text(&json!({"patchset":{"patchset_id":"RT-1/P-02","revision_snapshot_id":"SNP-CANDIDATE"},"patchset_ci_status":{"tests_status":tests,"latest_job":{"state":job}}})).unwrap();
            assert!(text.contains(expected), "{text}");
            assert!(text.contains("SNP-CANDIDATE"), "{text}");
        }
    }

    #[test]
    fn missing_entrypoint_output_explains_candidate_repair_without_bypassing_ci() {
        let text = ci_runner_once_text(&json!({CI_RUNNER_ONCE_PAYLOAD_KEY:{"status":"failed","exit_code":1,"stderr_tail":"inspect repository CI entrypoint ci/run.sh: No such file or directory (os error 2)"}})).unwrap();
        assert!(text.contains("Missing repository CI entrypoint"), "{text}");
        assert!(text.contains("CI remains failed"), "{text}");
        assert!(text.contains("ci/patch_ci.json alone"), "{text}");
    }
}
