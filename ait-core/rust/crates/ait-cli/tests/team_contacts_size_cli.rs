//! Planned seats plus committed extra bindings; no configurable team count.
#![cfg(unix)]
#[path = "support/agent_teams_cli.rs"]
mod fixture;
use fixture::*;
use std::fs;
#[test]
fn local_contacts_prepare_distinct_developer_and_reviewer_without_registration() {
    let t = fixture();
    let before = run(&t, &["team", "contacts"], true);
    assert_eq!(before["actual_member_count"], 4);
    let reviewer = before["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["agent_index"] == 1)
        .unwrap();
    assert_eq!(before["registered"], false);
    assert_eq!(reviewer["role_state"], "active");
    assert_eq!(reviewer["role_reload_status"], "unbound");
    let prepare = |seat: &str| run(&t, &["team", "session", "ensure", "--agent", seat], true);
    let developer = prepare("2");
    let einstein = prepare("1");
    assert_eq!(developer["name"], "Maxwell");
    assert_eq!(einstein["name"], "Einstein");
    assert_eq!(einstein["role_index"], 2);
    assert_eq!(einstein["work_started"], false);
    assert_eq!(developer["role_index"], 1);
    assert_eq!(developer["work_started"], false);
    assert_ne!(developer["session_id"], einstein["session_id"]);
    let starts = || {
        fs::read_to_string(t.path().join("rpc.log"))
            .unwrap()
            .matches("\"method\":\"thread/start\"")
            .count()
    };
    let count = starts();
    assert_eq!(count, 3);
    let reinit = run(&t, &["init"], true);
    assert_eq!(reinit["agent_team_bootstrap"]["status"], "preserved");
    assert_eq!(prepare("1")["session_id"], einstein["session_id"]);
    assert_eq!(prepare("2")["session_id"], developer["session_id"]);
    assert_eq!(starts(), count);
    let after = run(&t, &["team", "contacts"], true);
    assert_eq!(after["registered"], false);
    assert_eq!(after["bound_session_count"], 3);
    assert_eq!(after["actual_member_count"], 4);
    let bound = after["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["agent_index"] == 1)
        .unwrap();
    assert_eq!(bound["session_id"], einstein["session_id"]);
    assert_eq!(bound["role_reload_status"], "complete");
    assert_eq!(
        bound["loaded_role_revision_index"],
        bound["role_revision_index"]
    );
    run(
        &t,
        &["team", "session", "ensure", "--agent", "3", "--role", "1"],
        true,
    );
    assert_eq!(
        run(&t, &["team", "contacts",], true)["actual_member_count"],
        5
    );
}
#[test]
fn disabled_contacts_do_not_inspect_native_host_or_agent_store() {
    let t = fixture();
    run(&t, &["config", "set", "--agent-teams", "disabled"], true);
    let log = fs::read(t.path().join("rpc.log")).unwrap();
    fs::write(t.path().join(".ait/binary-db/agents.bin"), "corrupt").unwrap();
    let contacts = run(&t, &["team", "contacts"], true);
    assert_eq!(contacts["team_enabled"], false);
    assert!(contacts["members"].as_array().unwrap().is_empty());
    assert_eq!(fs::read(t.path().join("rpc.log")).unwrap(), log);
}
