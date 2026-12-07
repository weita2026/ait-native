#![cfg(unix)]
#[path = "support/agent_teams_cli.rs"]
mod fixture;
use fixture::cli_result as cli_result_contract;
use fixture::*;
use std::fs;

#[test]
fn not_loaded_bound_session_is_reused_without_reload_or_replacement() {
    let t = fixture();
    fs::write(t.path().join("fake-1.not-loaded"), "").unwrap();
    let before = fs::read_to_string(t.path().join("rpc.log")).unwrap();
    let ready = run(&t, &["team", "session", "ensure", "--agent", "0"], true);
    assert_eq!(ready["action"], "reused");
    assert_eq!(ready["session_id"], "fake-1");
    assert_eq!(ready["host_status"], "notLoaded");
    let after = fs::read_to_string(t.path().join("rpc.log")).unwrap();
    let added = after.strip_prefix(&before).unwrap();
    for method in ["thread/start", "thread/resume", "thread/inject_items"] {
        assert!(
            !added.contains(&format!("\"method\":\"{method}\"")),
            "unexpected {method}"
        );
    }
}

#[test]
fn on_demand_role_assignment_and_reuse() {
    let t = fixture();
    run(&t, &["team", "session", "ensure", "--agent", "2"], true);
    let first = run(
        &t,
        &["team", "session", "ensure", "--agent", "3", "--role", "1"],
        true,
    );
    let again = run(&t, &["team", "session", "ensure", "--agent", "3"], true);
    assert_eq!(again["session_id"], first["session_id"]);
    assert_eq!(
        run(&t, &["team", "contacts",], true)["actual_member_count"],
        5
    );
    assert_eq!(
        fs::read_to_string(t.path().join("count")).unwrap().trim(),
        "3"
    );
}
#[test]
fn definite_project_rejection_leaves_seat_available_for_verified_caller_retry() {
    let temp = fixture();
    let root = temp.path();
    let ensure = ["team", "session", "ensure", "--agent", "6", "--role", "1"];
    let ops = root.join(".ait/team-session-bootstrap");
    fs::write(root.join("ambiguous-projects"), "").unwrap();
    let blocked = run(&temp, &ensure, false);
    assert!(blocked["detail"]
        .as_str()
        .unwrap()
        .contains("Ambiguous native project roots"));
    for name in ["agent-6.host", "agent-6.assignment", "agent-6.pending"] {
        assert!(!ops.join(name).exists());
    }
    fs::write(root.join("rpc.log"), "").unwrap();
    for expected_action in ["created", "reused"] {
        let result = command(&temp)
            .args(ensure)
            .env("CODEX_THREAD_ID", "fake-1")
            .env("CODEX_SESSION_ID", "fake-1")
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            cli_result_contract::messages(&result)
        );
        let data = cli_result_contract::output_data(&result);
        assert_eq!(data["agent_index"], 6);
        assert_eq!(data["role_index"], 1);
        assert_eq!(data["session_id"], "fake-2");
        assert_eq!(data["action"], expected_action);
    }
    let rpc = fs::read_to_string(root.join("rpc.log")).unwrap();
    assert_eq!(rpc.matches("\"method\":\"thread/start\"").count(), 1);
    assert_eq!(rpc.matches("Role MD:").count(), 1);
    for mutation in ["project/create", "project/update", "thread/metadata/update"] {
        assert!(!rpc.contains(mutation));
    }
    assert_eq!(
        fs::read_to_string(root.join("fake-2.project"))
            .unwrap()
            .trim(),
        "fixture-project"
    );
}

#[test]
fn bound_session_with_other_project_is_rejected_before_role_reload_or_cleanup() {
    let temp = fixture();
    let root = temp.path();
    let ensure = ["team", "session", "ensure", "--agent", "6", "--role", "1"];
    let created = run(&temp, &ensure, true);
    assert_eq!(created["session_id"], "fake-2");

    let ops = root.join(".ait/team-session-bootstrap");
    let receipt = ops.join("agent-6.role-loaded");
    let pending = ops.join("agent-6.pending");
    fs::remove_file(&receipt).unwrap();
    fs::write(&pending, "fake-2").unwrap();
    let agents = root.join(".ait/binary-db/agents.bin");
    let binding = fs::read(&agents).unwrap();
    fs::write(root.join("fake-2.project"), "other-project\n").unwrap();
    fs::write(root.join("ambiguous-projects"), "").unwrap();
    fs::write(root.join("rpc.log"), "").unwrap();

    let result = command(&temp)
        .args(ensure)
        .env("CODEX_THREAD_ID", "fake-1")
        .env("CODEX_SESSION_ID", "fake-1")
        .output()
        .unwrap();
    assert!(!result.status.success());
    let data = cli_result_contract::output_data(&result);
    assert_eq!(
        data["detail"],
        "Existing session has a different project; binding retained"
    );
    assert!(!receipt.exists());
    assert_eq!(fs::read_to_string(pending).unwrap(), "fake-2");
    assert_eq!(fs::read(&agents).unwrap(), binding);
    assert_eq!(
        fs::read_to_string(root.join("fake-2.project")).unwrap(),
        "other-project\n"
    );

    let rpc = fs::read_to_string(root.join("rpc.log")).unwrap();
    for row in rpc.lines() {
        let row: serde_json::Value = serde_json::from_str(row).unwrap();
        assert!(
            matches!(
                row["method"].as_str(),
                Some(
                    "initialize"
                        | "initialized"
                        | "project/list"
                        | "project/read"
                        | "thread/list"
                        | "thread/read"
                )
            ),
            "unexpected RPC: {row}"
        );
    }
}

#[test]
fn lost_start_reply_keeps_empty_fence_and_blocks_duplicate_retry() {
    let temp = fixture();
    let root = temp.path();
    let ensure = ["team", "session", "ensure", "--agent", "6", "--role", "1"];
    fs::write(root.join("rpc.log"), "").unwrap();
    fs::write(root.join("drop-start-reply"), "").unwrap();
    run(&temp, &ensure, false);
    fs::remove_file(root.join("drop-start-reply")).unwrap();
    let pending = root.join(".ait/team-session-bootstrap/agent-6.pending");
    assert_eq!(fs::read(pending).unwrap(), b"");
    let blocked = run(&temp, &ensure, false);
    assert!(blocked["detail"]
        .as_str()
        .unwrap()
        .contains("creation outcome unknown"));
    let rpc = fs::read_to_string(root.join("rpc.log")).unwrap();
    assert_eq!(rpc.matches("\"method\":\"thread/start\"").count(), 1);
    assert!(!rpc.contains("Role MD:"));
}

#[test]
fn legacy_empty_fence_requires_the_original_bound_caller_and_correlated_rejection() {
    use chrono::{DateTime, TimeDelta, Utc};
    use fixture::cli_result::output_data;
    use serde_json::json;
    use std::io::Write;

    let temp = fixture();
    let root = temp.path().canonicalize().unwrap();
    let ensure = ["team", "session", "ensure", "--agent", "6", "--role", "1"];
    let ops = root.join(".ait/team-session-bootstrap");
    let developer = run(&temp, &["team", "session", "ensure", "--agent", "2"], true);
    let role_revision = developer["role_revision_index"].as_u64().unwrap();
    fs::write(
        ops.join("agent-6.host"),
        fs::read(ops.join("agent-0.host")).unwrap(),
    )
    .unwrap();
    fs::write(
        ops.join("agent-6.assignment"),
        json!({"version":1,"expected_session":"","role_index":1,"revision":role_revision,"phase":"created"})
            .to_string(),
    )
    .unwrap();
    fs::write(ops.join("agent-6.pending"), "").unwrap();
    // Filesystem timestamp precision can differ from the wall clock. Build a
    // valid causal interval from the exact fence files this fixture supplies.
    let receipt_times = ["agent-6.host", "agent-6.assignment", "agent-6.pending"].map(|name| {
        let metadata = fs::metadata(ops.join(name)).unwrap();
        (metadata.created().unwrap(), metadata.modified().unwrap())
    });
    let started = (DateTime::<Utc>::from(
        receipt_times
            .iter()
            .map(|(created, _)| *created)
            .min()
            .unwrap(),
    ) - TimeDelta::seconds(1))
    .to_rfc3339();
    let finished = (DateTime::<Utc>::from(
        receipt_times
            .iter()
            .map(|(_, modified)| *modified)
            .max()
            .unwrap(),
    ) + TimeDelta::seconds(1))
    .to_rfc3339();

    let sessions = root.join("native-home/sessions");
    fs::create_dir(&sessions).unwrap();
    let mut rollout = fs::File::create(sessions.join("rollout-test-fake-1.jsonl")).unwrap();
    let rejected = json!({"command":"team.session.ensure","contract":"ait-cli-result/v2",
        "data":{"agent_index":6,"detail":"Ambiguous native project roots; no project created or renamed",
            "status":"pending","work_started":false},"outcome":"blocked"});
    for row in [
        json!({"type":"session_meta","payload":{"id":"fake-1"}}),
        json!({"type":"turn_context","payload":{"turn_id":"turn","cwd":root}}),
        json!({"timestamp":started,"type":"response_item","payload":{
            "type":"custom_tool_call","status":"completed","name":"exec","call_id":"call",
            "input":r#"const r=await tools.exec_command({cmd:"ait team session ensure --agent 6 --role 1","max_output_tokens":6000,"yield_time_ms":1000});store("legacy_rejection",r);text(r);"#,
            "internal_chat_message_metadata_passthrough":{"turn_id":"turn"}
        }}),
    ] {
        writeln!(rollout, "{row}").unwrap();
    }
    let run_as_caller = || {
        command(&temp)
            .args(ensure)
            .env("CODEX_THREAD_ID", "fake-1")
            .env("CODEX_SESSION_ID", "fake-1")
            .output()
            .unwrap()
    };
    let unconfirmed = run_as_caller();
    assert!(!unconfirmed.status.success());
    assert_eq!(fs::read(ops.join("agent-6.pending")).unwrap(), b"");

    writeln!(
        rollout, "{}",
        json!({"timestamp":finished,"type":"response_item","payload":{
            "type":"custom_tool_call_output","call_id":"call","output":[
                {"type":"input_text","text":"Script completed\nOutput:\n"},
                {"type":"input_text","text":json!({"exit_code":1,"output":rejected.to_string()}).to_string()}
            ]
        }})
    ).unwrap();
    assert!(run(&temp, &ensure, false)["detail"]
        .as_str()
        .unwrap()
        .contains("creation outcome unknown"));
    fs::write(root.join("ambiguous-projects"), "").unwrap();

    for action in ["created", "reused"] {
        let result = run_as_caller();
        assert!(
            result.status.success(),
            "{} {}",
            String::from_utf8_lossy(&result.stdout),
            cli_result_contract::messages(&result)
        );
        let data = output_data(&result);
        assert_eq!(data["action"], action);
        assert_eq!(data["session_id"], "fake-3");
        assert_eq!(data["role_revision_index"], role_revision);
    }
    assert_eq!(fs::read_to_string(root.join("count")).unwrap().trim(), "3");
}

#[test]
fn uncertain_prepare_preserves_candidate_without_duplicate_creation() {
    let t = fixture();
    fs::write(t.path().join("fail-prepare"), "").unwrap();
    run(
        &t,
        &["team", "session", "ensure", "--agent", "3", "--role", "1"],
        false,
    );
    let retry = run(
        &t,
        &["team", "session", "ensure", "--agent", "3", "--role", "1"],
        false,
    );
    assert!(retry["detail"].as_str().unwrap().contains("unknown"));
    assert_eq!(
        fs::read_to_string(t.path().join("count")).unwrap().trim(),
        "2"
    );
    assert_eq!(
        run(&t, &["team", "contacts",], true)["actual_member_count"],
        4
    );
}
#[test]
fn bound_recovery_preserves_valid_id_and_replaces_only_proven_missing() {
    let t = fixture();
    for index in ["2", "3", "7"] {
        run(
            &t,
            &[
                "team",
                "session",
                "ensure",
                "--agent",
                index,
                "--role",
                if index == "7" { "3" } else { "1" },
            ],
            true,
        );
    }
    let reused = run(&t, &["team", "session", "ensure", "--agent", "7"], true);
    assert_eq!(reused["session_id"], "fake-4");
    fs::write(t.path().join("bound-lost"), "").unwrap();
    let recovered = run(&t, &["team", "session", "ensure", "--agent", "7"], true);
    assert_eq!(recovered["session_id"], "fake-5");
    let again = run(&t, &["team", "session", "ensure", "--agent", "7"], true);
    assert_eq!(again["session_id"], "fake-5");
    assert_eq!(
        fs::read_to_string(t.path().join("count")).unwrap().trim(),
        "5"
    );
}
#[test]
fn role_plan_sync_saves_revision_without_host_io_or_loaded_evidence_changes() {
    let t = fixture();
    for id in ["2", "3"] {
        run(
            &t,
            &["team", "session", "ensure", "--agent", id, "--role", "1"],
            true,
        );
    }
    let receipt = |id| {
        t.path().join(format!(
            ".ait/team-session-bootstrap/agent-{id}.role-loaded"
        ))
    };
    let before: Vec<_> = [2, 3].map(|id| fs::read(receipt(id)).unwrap()).into();
    let agents = fs::read(t.path().join(".ait/binary-db/agents.bin")).unwrap();
    let path = t.path().join("docs/roles/1_Developer.md");
    fs::write(
        &path,
        fs::read_to_string(&path).unwrap() + "\nUpdated rule.\n",
    )
    .unwrap();
    fs::write(t.path().join("writer-busy"), "").unwrap();
    fs::write(t.path().join("rpc.log"), "").unwrap();

    let sync = run(
        &t,
        &["plan", "sync", "docs/roles/1_Developer.md", "--local"],
        true,
    );
    assert_eq!(sync["status"], "ok");
    assert!(sync.get("role_reload").is_none());
    assert_eq!(fs::read_to_string(t.path().join("rpc.log")).unwrap(), "");
    for (i, id) in [2, 3].into_iter().enumerate() {
        assert_eq!(fs::read(receipt(id)).unwrap(), before[i]);
    }
    assert_eq!(
        fs::read(t.path().join(".ait/binary-db/agents.bin")).unwrap(),
        agents
    );
    let repeat = run(&t, &["plan", "sync", "docs/roles", "--local"], true);
    assert_eq!(repeat["status"], "ok");
    assert!(repeat.get("role_reload").is_none());
    assert_eq!(fs::read_to_string(t.path().join("rpc.log")).unwrap(), "");

    // Only Newton's explicit ensure may attempt delivery; a busy host retains evidence.
    let busy = run(&t, &["team", "session", "ensure", "--agent", "2"], false);
    assert_eq!(busy["status"], "pending");
    assert_eq!(fs::read(receipt(2)).unwrap(), before[0]);
    fs::remove_file(t.path().join("writer-busy")).unwrap();
    let refresh = run(&t, &["team", "session", "ensure", "--agent", "2"], true);
    assert_eq!(refresh["action"], "reused");
    assert_eq!(refresh["session_id"], "fake-2");
    assert_ne!(fs::read(receipt(2)).unwrap(), before[0]);
    assert_eq!(fs::read(receipt(3)).unwrap(), before[1]);

    let directory = run(&t, &["team", "contacts"], true);
    let member = |id| {
        directory["members"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["agent_index"] == id)
            .unwrap()
    };
    assert_eq!(member(2)["role_reload_status"], "complete");
    assert_eq!(member(3)["role_reload_status"], "pending");
    assert_eq!(
        member(2)["loaded_role_revision_index"],
        member(2)["role_revision_index"]
    );
    assert_ne!(
        member(3)["loaded_role_revision_index"],
        member(3)["role_revision_index"]
    );
    assert_eq!(member(2)["session_id"], "fake-2");
    assert_eq!(member(3)["session_id"], "fake-3");
    fs::write(t.path().join("rpc.log"), "").unwrap();
    run(&t, &["team", "session", "ensure", "--agent", "2"], true);
    assert!(!fs::read_to_string(t.path().join("rpc.log"))
        .unwrap()
        .contains("thread/inject_items"));
    assert_eq!(
        fs::read_to_string(t.path().join("count")).unwrap().trim(),
        "3"
    );
}

#[test]
fn active_session_plan_sync_does_not_interrupt_until_explicit_ensure() {
    let t = fixture();
    run(&t, &["team", "session", "ensure", "--agent", "2"], true);
    let path = t.path().join("docs/roles/1_Developer.md");
    fs::write(
        &path,
        fs::read_to_string(&path).unwrap() + "\nUpdated active role.\n",
    )
    .unwrap();
    fs::write(t.path().join("rpc.log"), "").unwrap();
    fs::write(t.path().join("active-role"), "").unwrap();
    let sync = run(
        &t,
        &["plan", "sync", "docs/roles/1_Developer.md", "--local"],
        true,
    );
    assert_eq!(sync["status"], "ok");
    assert!(sync.get("role_reload").is_none());
    assert!(t.path().join("active-role").exists());
    assert_eq!(fs::read_to_string(t.path().join("rpc.log")).unwrap(), "");
    let ensured = run(&t, &["team", "session", "ensure", "--agent", "2"], true);
    assert_eq!(ensured["action"], "reused");
    assert_eq!(ensured["session_id"], "fake-2");
    let log = fs::read_to_string(t.path().join("rpc.log")).unwrap();
    assert!(log.find("turn/interrupt").unwrap() < log.find("thread/inject_items").unwrap());
    assert_eq!(
        fs::read_to_string(t.path().join("count")).unwrap().trim(),
        "2"
    );
}

#[test]
fn disabled_role_plan_sync_keeps_solo_route_and_never_calls_host() {
    let t = fixture();
    run(&t, &["config", "set", "--agent-teams", "disabled"], true);
    let agents = fs::read(t.path().join(".ait/binary-db/agents.bin")).unwrap();
    let file = t.path().join("docs/roles/1_Developer.md");
    fs::write(
        &file,
        fs::read_to_string(&file).unwrap() + "\nSolo document update.\n",
    )
    .unwrap();
    fs::write(t.path().join("rpc.log"), "").unwrap();
    let sync = run(&t, &["plan", "sync", "docs/roles", "--local"], true);
    assert_eq!(sync["status"], "ok");
    assert!(sync.get("role_reload").is_none());
    assert_eq!(fs::read_to_string(t.path().join("rpc.log")).unwrap(), "");
    assert_eq!(
        fs::read(t.path().join(".ait/binary-db/agents.bin")).unwrap(),
        agents
    );
    assert_eq!(run(&t, &["team", "contacts",], true)["team_enabled"], false);
    assert!(fs::read_to_string(t.path().join("AGENTS.md"))
        .unwrap()
        .contains("scope=`local`"));
}

#[test]
fn contacts_rejects_loaded_evidence_that_changes_during_host_inspection() {
    let t = fixture();
    run(&t, &["team", "session", "ensure", "--agent", "2"], true);
    let codex = t.path().join("bin/codex");
    let receipt = t
        .path()
        .join(".ait/team-session-bootstrap/agent-2.role-loaded");
    let marker = t.path().join("change-proof");
    let branch = "*'\"method\":\"thread/read\"'*)";
    let mutation = format!(
        "{branch}\n      if test -f '{}'; then\n        sed 's/\"phase\":\"complete\"/\"phase\":\"loaded\"/' '{}' > '{}.tmp'\n        mv '{}.tmp' '{}'\n        rm '{}'\n      fi",
        marker.display(), receipt.display(), receipt.display(),
        receipt.display(), receipt.display(), marker.display()
    );
    let source = fs::read_to_string(&codex).unwrap();
    assert!(source.contains(branch));
    fs::write(&codex, source.replacen(branch, &mutation, 1)).unwrap();
    fs::write(marker, "").unwrap();
    let changed = run(&t, &["team", "contacts"], false);
    assert_eq!(changed["status"], "blocked");
    assert!(changed["detail"]
        .as_str()
        .unwrap()
        .contains("Directory changed"));
    let fresh = run(&t, &["team", "contacts"], true);
    let member = fresh["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["agent_index"] == 2)
        .unwrap();
    assert_eq!(member["role_reload_status"], "pending");
    assert!(member["loaded_role_revision_index"].is_null());
    assert_eq!(member["session_id"], "fake-2");
}

#[test]
fn known_missing_pending_candidate_recovers_automatically_but_inventory_ambiguity_blocks() {
    let t = fixture();
    let op = t.path().join(".ait/team-session-bootstrap");
    fs::copy(op.join("agent-0.host"), op.join("agent-3.host")).unwrap();
    fs::write(op.join("agent-3.pending"), "lost").unwrap();
    let before = fs::read(t.path().join(".ait/binary-db/agents.bin")).unwrap();
    let args = ["team", "session", "ensure", "--agent", "3", "--role", "1"];
    for marker in ["listed-candidate", "archived-candidate", "bad-cursor"] {
        fs::write(t.path().join(marker), "").unwrap();
        run(&t, &args, false);
        assert_eq!(
            fs::read_to_string(op.join("agent-3.pending")).unwrap(),
            "lost"
        );
        assert_eq!(
            fs::read(t.path().join(".ait/binary-db/agents.bin")).unwrap(),
            before
        );
        assert_eq!(
            fs::read_to_string(t.path().join("count")).unwrap().trim(),
            "1"
        );
        fs::remove_file(t.path().join(marker)).unwrap();
    }
    let recovered = run(&t, &args, true);
    assert_eq!(recovered["action"], "recovered");
    assert_eq!(recovered["session_id"], "fake-2");
    assert_eq!(run(&t, &args, true)["session_id"], "fake-2");
    assert_eq!(
        fs::read_to_string(t.path().join("count")).unwrap().trim(),
        "2"
    );
    assert_eq!(
        fs::read_to_string(t.path().join("rpc.log"))
            .unwrap()
            .matches("\"method\":\"thread/inject_items\"")
            .count(),
        2
    );
}

#[test]
fn unavailable_archived_mismatched_or_still_listed_bound_session_is_not_replaced() {
    let t = fixture();
    let before = fs::read(t.path().join(".ait/binary-db/agents.bin")).unwrap();
    let args = ["team", "session", "ensure", "--agent", "0"];
    for mode in ["denied", "archived", "mismatch"] {
        fs::write(t.path().join("health-mode"), mode).unwrap();
        run(&t, &args, false);
        assert_eq!(
            fs::read(t.path().join(".ait/binary-db/agents.bin")).unwrap(),
            before
        );
    }
    fs::write(t.path().join("health-mode"), "missing").unwrap();
    for marker in ["health-listed", "health-archived", "bad-cursor"] {
        fs::write(t.path().join(marker), "").unwrap();
        run(&t, &args, false);
        fs::remove_file(t.path().join(marker)).unwrap();
    }
    assert_eq!(
        fs::read(t.path().join(".ait/binary-db/agents.bin")).unwrap(),
        before
    );
    assert_eq!(
        fs::read_to_string(t.path().join("count")).unwrap().trim(),
        "1"
    );
}

const ENSURE_REVIEWER: &[&str] = &["team", "session", "ensure", "--agent", "1"];

fn archived_reviewer_fixture() -> tempfile::TempDir {
    let temp = fixture();
    let config_path = temp.path().join(".ait/config.json");
    let mut config: serde_json::Value =
        serde_json::from_slice(&fs::read(&config_path).unwrap()).unwrap();
    config["repository_index"] = serde_json::json!(7);
    config["default_remote"] = serde_json::json!("origin");
    config["remotes"] = serde_json::json!({
        "origin":{"remote_id":1,"url":"http://127.0.0.1:1","repo_name":"fixture"}
    });
    fs::write(config_path, config.to_string()).unwrap();
    let old = run(&temp, ENSURE_REVIEWER, true);
    assert_eq!(old["session_id"], "fake-2");
    assert_eq!(old["name"], "Einstein");
    assert_eq!(old["role_index"], 2);
    fs::write(temp.path().join("fake-2.archived"), "").unwrap();
    fs::write(temp.path().join("fake-2.persisted"), "old history").unwrap();
    fs::write(temp.path().join("rpc.log"), "").unwrap();
    temp
}

fn assert_archived_reviewer_rebound(temp: &tempfile::TempDir) {
    let ready = run(temp, ENSURE_REVIEWER, true);
    assert_eq!(ready["action"], "recovered");
    assert_eq!(ready["agent_index"], 1);
    assert_eq!(ready["role_index"], 2);
    assert_eq!(ready["name"], "Einstein");
    assert_eq!(ready["session_id"], "fake-3");
    assert_eq!(ready["work_started"], false);
    assert_eq!(run(temp, ENSURE_REVIEWER, true)["session_id"], "fake-3");
    let root = temp.path();
    assert!(root.join("fake-2.archived").exists());
    assert_eq!(
        fs::read_to_string(root.join("fake-2.persisted")).unwrap(),
        "old history"
    );
    assert!(root.join("fake-3.reviewer-preset").exists());
    assert_eq!(
        fs::read_to_string(root.join("fake-3.project"))
            .unwrap()
            .trim(),
        "fixture-project"
    );
    let rpc = fs::read_to_string(root.join("rpc.log")).unwrap();
    assert_eq!(rpc.matches("\"method\":\"thread/start\"").count(), 1);
    assert_eq!(rpc.matches("\"method\":\"thread/inject_items\"").count(), 2);
    assert_eq!(rpc.matches("AIT provisioning checkpoint.").count(), 1);
    assert_eq!(rpc.matches("Role MD:").count(), 1);
    assert!(rpc.contains("\"model_reasoning_effort\":\"medium\""));
    assert!(!rpc.contains("\"method\":\"turn/start\""));
}

#[test]
fn archived_codex_reviewer_rebinds_the_same_seat_and_preserves_history() {
    assert_archived_reviewer_rebound(&archived_reviewer_fixture());
}

#[test]
fn archived_codex_reviewer_restored_before_bind_keeps_original_binding() {
    let temp = archived_reviewer_fixture();
    let agents = temp.path().join(".ait/binary-db/agents.bin");
    let before = fs::read(&agents).unwrap();
    fs::write(temp.path().join("restore-reviewer-on-inject"), "").unwrap();
    let blocked = run(&temp, ENSURE_REVIEWER, false);
    assert!(blocked["detail"]
        .as_str()
        .unwrap()
        .contains("no longer confirmed archived"));
    assert_eq!(fs::read(&agents).unwrap(), before);
    run(&temp, ENSURE_REVIEWER, false);
    assert_eq!(fs::read(&agents).unwrap(), before);
    fs::write(temp.path().join("fake-2.archived"), "").unwrap();
    assert_archived_reviewer_rebound(&temp);
}

#[test]
fn archived_codex_reviewer_retry_uses_confirmed_candidate_after_disconnect() {
    let temp = archived_reviewer_fixture();
    let agents = temp.path().join(".ait/binary-db/agents.bin");
    let before = fs::read(&agents).unwrap();
    fs::write(temp.path().join("drop-after-reviewer-create"), "").unwrap();
    run(&temp, ENSURE_REVIEWER, false);
    assert_eq!(fs::read(&agents).unwrap(), before);
    assert_eq!(
        fs::read_to_string(
            temp.path()
                .join(".ait/team-session-bootstrap/agent-1.pending")
        )
        .unwrap(),
        "fake-3"
    );
    assert_archived_reviewer_rebound(&temp);
}

#[test]
fn archived_codex_reviewer_unconfirmed_rollout_keeps_empty_fence() {
    let temp = archived_reviewer_fixture();
    let root = temp.path();
    let agents = root.join(".ait/binary-db/agents.bin");
    let before = fs::read(&agents).unwrap();
    fs::write(root.join("drop-before-reviewer-checkpoint"), "").unwrap();
    run(&temp, ENSURE_REVIEWER, false);
    assert!(!root.join("fake-3.persisted").exists());
    assert_eq!(
        fs::read_to_string(root.join(".ait/team-session-bootstrap/agent-1.pending")).unwrap(),
        ""
    );
    let retry = run(&temp, ENSURE_REVIEWER, false);
    assert!(retry["detail"]
        .as_str()
        .unwrap()
        .contains("rollout is unconfirmed"));
    let rpc = fs::read_to_string(root.join("rpc.log")).unwrap();
    assert_eq!(rpc.matches("\"method\":\"thread/start\"").count(), 1);
    assert!(!rpc.contains("Role MD:"));
    assert_eq!(fs::read(agents).unwrap(), before);
}

#[test]
fn archived_codex_reviewer_moved_candidate_gets_no_role_or_metadata_writes() {
    let temp = archived_reviewer_fixture();
    let root = temp.path();
    let agents = root.join(".ait/binary-db/agents.bin");
    let before = fs::read(&agents).unwrap();
    fs::write(root.join("drop-after-reviewer-create"), "").unwrap();
    run(&temp, ENSURE_REVIEWER, false);
    fs::write(root.join("fake-3.project"), "different-project\n").unwrap();
    let prior = fs::read_to_string(root.join("rpc.log")).unwrap();
    let retry = run(&temp, ENSURE_REVIEWER, false);
    assert!(retry["detail"]
        .as_str()
        .unwrap()
        .contains("replacement project differs"));
    let rpc = fs::read_to_string(root.join("rpc.log")).unwrap();
    let added = rpc.strip_prefix(&prior).unwrap();
    for method in [
        "thread/start",
        "thread/resume",
        "thread/inject_items",
        "thread/metadata/update",
        "thread/name/set",
    ] {
        assert!(!added.contains(method), "unexpected {method}");
    }
    assert_eq!(
        fs::read_to_string(root.join("fake-3.project")).unwrap(),
        "different-project\n"
    );
    assert_eq!(fs::read(agents).unwrap(), before);
    fs::write(root.join("fake-3.project"), "fixture-project\n").unwrap();
    assert_archived_reviewer_rebound(&temp);
}

fn concurrent_ensure_retries_same_identity(t: &tempfile::TempDir, args: &[&str], expected: &str) {
    use std::{
        process::Stdio,
        time::{Duration, Instant},
    };
    fs::write(t.path().join("hold-create"), "").unwrap();
    let child = command(t)
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !t.path().join("entered-create").exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    let entered = t.path().join("entered-create").exists();
    let second = entered.then(|| command(t).args(args).output().unwrap());
    fs::remove_file(t.path().join("hold-create")).unwrap();
    let first = child.wait_with_output().unwrap();
    assert!(entered, "first ensure never reached creation");
    assert!(
        first.status.success(),
        "{}",
        cli_result_contract::messages(&first)
    );
    let first = cli_result_contract::output_data(&first);
    assert_eq!(first["session_id"], expected);
    let second = second.unwrap();
    assert!(
        !second.status.success(),
        "concurrent ensure unexpectedly acquired preparation"
    );
    let second = cli_result_contract::output_data(&second);
    assert_eq!(second["status"], "pending");
    assert_eq!(run(t, args, true)["session_id"], expected);
}

#[test]
fn concurrent_creation_then_retry_does_not_create_duplicate() {
    let t = fixture();
    concurrent_ensure_retries_same_identity(
        &t,
        &["team", "session", "ensure", "--agent", "3", "--role", "1"],
        "fake-2",
    );
    assert_eq!(
        fs::read_to_string(t.path().join("count")).unwrap().trim(),
        "2"
    );
}

#[test]
fn concurrent_missing_recovery_then_retry_does_not_create_duplicate() {
    let t = fixture();
    for index in ["2", "3", "7"] {
        run(
            &t,
            &[
                "team",
                "session",
                "ensure",
                "--agent",
                index,
                "--role",
                if index == "7" { "3" } else { "1" },
            ],
            true,
        );
    }
    fs::write(t.path().join("bound-lost"), "").unwrap();
    concurrent_ensure_retries_same_identity(
        &t,
        &["team", "session", "ensure", "--agent", "7"],
        "fake-5",
    );
    assert_eq!(
        fs::read_to_string(t.path().join("count")).unwrap().trim(),
        "5"
    );
}

#[test]
fn removed_recovery_options_are_rejected_without_mutation() {
    let t = fixture();
    let before = fs::read(t.path().join(".ait/binary-db/agents.bin")).unwrap();
    for option in ["--recover-session", "--recover-pending"] {
        let output = command(&t)
            .args([
                "team", "session", "ensure", "--agent", "0", option, "fake-1",
            ])
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert!(cli_result_contract::messages(&output).contains("unexpected argument"));
    }
    assert_eq!(
        fs::read(t.path().join(".ait/binary-db/agents.bin")).unwrap(),
        before
    );
    assert_eq!(
        fs::read_to_string(t.path().join("count")).unwrap().trim(),
        "1"
    );
}

#[test]
fn disabled_ensure_preserves_solo_and_does_not_contact_host() {
    let t = fixture();
    run(&t, &["config", "set", "--agent-teams", "disabled"], true);
    let before = fs::read(t.path().join(".ait/binary-db/agents.bin")).unwrap();
    fs::write(t.path().join("rpc.log"), "").unwrap();
    assert_eq!(
        run(&t, &["team", "session", "ensure", "--agent", "0",], false)["status"],
        "pending"
    );
    assert_eq!(fs::read_to_string(t.path().join("rpc.log")).unwrap(), "");
    assert_eq!(
        fs::read(t.path().join(".ait/binary-db/agents.bin")).unwrap(),
        before
    );
    assert!(fs::read_to_string(t.path().join("AGENTS.md"))
        .unwrap()
        .contains("scope=`local`"));
}

#[test]
fn unavailable_host_preserves_binding_without_new_pending_candidate() {
    let t = fixture();
    let before = fs::read(t.path().join(".ait/binary-db/agents.bin")).unwrap();
    fs::rename(
        t.path().join("bin/codex"),
        t.path().join("bin/codex-unavailable"),
    )
    .unwrap();
    let result = run(&t, &["team", "session", "ensure", "--agent", "0"], false);
    assert_eq!(result["status"], "pending");
    assert_eq!(
        fs::read(t.path().join(".ait/binary-db/agents.bin")).unwrap(),
        before
    );
    assert_eq!(
        fs::read_to_string(t.path().join("count")).unwrap().trim(),
        "1"
    );
    assert!(!t
        .path()
        .join(".ait/team-session-bootstrap/agent-0.pending")
        .exists());
}
