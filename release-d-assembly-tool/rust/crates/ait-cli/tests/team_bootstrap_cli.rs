#![cfg(unix)]
#[path = "support/agent_teams_cli.rs"]
mod fixture;
use ait_cli::runtime::RepoRuntime;
use ait_core::agent_binary_db::single_team;
use ait_core::binary_db::BinaryDb;
use fixture::cli_result as cli_result_contract;
use fixture::*;

fn retained_state(temp: &tempfile::TempDir) -> Vec<Option<Vec<u8>>> {
    [
        ".ait/binary-db/agents.bin",
        ".ait/binary-db/agents_payload.bin",
        ".ait/binary-db/task.bin",
        ".ait/binary-db/task_payload.bin",
        ".ait/binary-db/line.bin",
        ".ait/team-session-bootstrap/agent-0.activation",
        ".ait/team-session-bootstrap/agent-0.role-loaded",
        ".ait/unrelated-control",
    ]
    .map(|path| std::fs::read(temp.path().join(path)).ok())
    .into()
}

fn bind_developer(temp: &tempfile::TempDir) -> RepoRuntime {
    let repo = RepoRuntime::discover_from_path(temp.path()).unwrap();
    let db = repo.binary_db_stores::<1>().local_db();
    single_team::ensure_pool(&db).unwrap();
    let agents = single_team::read(&db).unwrap();
    single_team::assign(&db, 2, &agents[2], 1, "developer").unwrap();
    repo
}

fn preserve_from_developer(
    temp: &tempfile::TempDir,
    args: &[&str],
) -> ait_core::json_support::JsonValue {
    let output = command(temp)
        .env("CODEX_THREAD_ID", "developer")
        .env("CODEX_SESSION_ID", "developer")
        .args(args.iter().copied())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{} {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let payload = cli_result_contract::output_data(&output);
    let team = if args[0] == "init" {
        &payload["agent_team_bootstrap"]
    } else {
        &payload["team_bootstrap"]
    };
    assert_eq!(team["status"], "preserved");
    assert_eq!(team["session_readiness"], "unchanged");
    assert_eq!(team["work_started"], false);
    payload
}

#[test]
fn init_and_config_preserve_owner_developer_and_workflow_without_host_access() {
    use ait_core::{line_store::BranchStore, local_snapshot::LocalCommitWriteStore};
    let temp = fixture();
    let repo = bind_developer(&temp);
    ait_core::task_workflow_store::create_task_with_task_workflow_task_store(
        &repo.task_store().unwrap(),
        &repo.repo_name(),
        "Retained Task",
        "Preserve unrelated work",
        None,
        None,
        None,
        None,
    )
    .unwrap();
    let lines = repo.binary_db_stores::<1>().lines();
    if lines.line_by_name("main").unwrap().is_none() {
        lines
            .create_line("main", None, "2026-11-01T00:00:00Z")
            .unwrap();
    }
    repo.local_snapshot_operation_store::<1>(&repo.workspace_root())
        .unwrap()
        .create_snapshot(&repo.repo_name(), "main", Some("retained head"), false)
        .unwrap();
    assert!(lines
        .line_by_name("main")
        .unwrap()
        .unwrap()
        .head_snapshot_id
        .is_some());
    std::fs::write(
        temp.path().join(".ait/unrelated-control"),
        b"retained control",
    )
    .unwrap();
    let before = retained_state(&temp);
    assert!(before[2].is_some());
    let rpc = std::fs::read(temp.path().join("rpc.log")).unwrap();
    for state in ["healthy", "archived", "missing", "denied", "system-error"] {
        let marker = temp.path().join(format!("fake-1.{state}"));
        std::fs::write(&marker, "").unwrap();
        for args in [
            vec!["init"],
            vec!["config", "set", "--agent-teams", "enabled"],
        ] {
            preserve_from_developer(&temp, &args);
            assert_eq!(retained_state(&temp), before, "{state}");
            assert_eq!(
                std::fs::read(temp.path().join("rpc.log")).unwrap(),
                rpc,
                "host contacted for {state}"
            );
        }
        std::fs::remove_file(marker).unwrap();
    }
    for args in [
        vec!["init"],
        vec!["config", "set", "--agent-teams", "enabled"],
    ] {
        let output = command(&temp)
            .env("CODEX_THREAD_ID", "developer")
            .env("CODEX_SESSION_ID", "developer")
            .args(args.iter().copied())
            .output()
            .unwrap();
        assert!(output.status.success());
        let data = cli_result_contract::output_data(&output);
        let team = if args[0] == "init" {
            &data["agent_team_bootstrap"]
        } else {
            &data["team_bootstrap"]
        };
        assert_eq!(team["session_readiness"], "unchanged");
        assert_eq!(team["work_started"], false);
    }
    run(&temp, &["config", "set", "--agent-teams", "disabled"], true);
    preserve_from_developer(&temp, &["config", "set", "--agent-teams", "enabled"]);
    assert_eq!(retained_state(&temp), before);
    assert_eq!(std::fs::read(temp.path().join("rpc.log")).unwrap(), rpc);
}

#[test]
fn unfinished_native_creation_is_preserved_until_explicit_ensure_recovery() {
    let temp = uninitialized_fixture();
    std::fs::write(temp.path().join("fail-prepare"), "").unwrap();
    let initial = run(&temp, &["init"], true);
    assert_eq!(initial["agent_team_bootstrap"]["status"], "pending");
    let operational = temp.path().join(".ait/team-session-bootstrap");
    let candidate = std::fs::read(operational.join("agent-0.pending")).unwrap();
    let assignment = std::fs::read(operational.join("agent-0.assignment")).unwrap();
    let rpc = std::fs::read(temp.path().join("rpc.log")).unwrap();
    for args in [
        vec!["init"],
        vec!["config", "set", "--agent-teams", "enabled"],
    ] {
        let result = run(&temp, &args, true);
        let team = if args[0] == "init" {
            &result["agent_team_bootstrap"]
        } else {
            &result["team_bootstrap"]
        };
        assert_eq!(team["status"], "preserved");
        assert_eq!(team["session_readiness"], "pending");
        assert_eq!(
            std::fs::read(operational.join("agent-0.pending")).unwrap(),
            candidate
        );
        assert_eq!(
            std::fs::read(operational.join("agent-0.assignment")).unwrap(),
            assignment
        );
        assert_eq!(std::fs::read(temp.path().join("rpc.log")).unwrap(), rpc);
    }
    // Only explicit recovery may replace the candidate after native absence proof.
    std::fs::write(temp.path().join("fake-1.missing"), "").unwrap();
    let recovered = run(&temp, &["team", "session", "ensure", "--agent", "0"], true);
    assert_eq!(recovered["status"], "ready");
    assert_eq!(recovered["session_id"], "fake-2");
    assert_eq!(
        std::fs::read_to_string(temp.path().join("count"))
            .unwrap()
            .trim(),
        "2"
    );
}

#[test]
fn init_and_enable_preserve_a_developer_binding_without_an_owner() {
    let temp = uninitialized_fixture();
    ait_cli::init_surface::init_repo(&ait_cli::init_surface::InitRequest {
        root: temp.path().into(),
        name: None,
        default_line: "main".into(),
        policy_profile: "prototype".into(),
        default_author_mode: "ai_with_human_review".into(),
        default_model: None,
        repair_existing: false,
    })
    .unwrap();
    bind_developer(&temp);
    let before = retained_state(&temp);
    preserve_from_developer(&temp, &["init"]);
    preserve_from_developer(&temp, &["config", "set", "--agent-teams", "enabled"]);
    assert_eq!(retained_state(&temp), before);
    assert!(!temp.path().join("rpc.log").exists());
}

#[test]
fn new_init_four_seats_and_repeated_enable_preserve_newton() {
    let temp = fixture();
    let roles = temp.path().join("docs/roles");
    let expected_roles = [
        (
            "0_Project Manager.md",
            "Coordinate product and verifier work",
        ),
        ("1_Developer.md", "preserve independent expectations"),
        ("2_Reviewer.md", "wrong results are rejected"),
        ("3_Product Manager.md", ""),
    ]
    .map(|(name, duty)| {
        let path = roles.join(name);
        let mut body = std::fs::read_to_string(&path).unwrap();
        let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("resources/team_templates/roles")
            .join(format!("{name}.in"));
        assert_eq!(body, std::fs::read_to_string(source).unwrap(), "{name}");
        if !duty.is_empty() {
            assert_eq!(body.matches(duty).count(), 1, "{name}");
            body.push_str("\nRepository-specific verifier notes.\n");
            std::fs::write(&path, &body).unwrap();
        }
        (path, body)
    });
    let shared = std::fs::read_to_string(temp.path().join("AGENTS.md")).unwrap();
    let unrelated_guidance =
        "\n## Repository notes\nPreserve this repository's validation instructions.\n";
    std::fs::write(
        temp.path().join("AGENTS.md"),
        format!("{shared}{unrelated_guidance}"),
    )
    .unwrap();
    let assert_state = |teams_enabled: bool, effective_author_mode: &str| {
        let config = run(&temp, &["config", "show"], true);
        assert_eq!(config["agent_teams"], teams_enabled);
        assert_eq!(config["default_author_mode"], "ai_with_human_review");
        assert_eq!(config["effective_author_mode"], effective_author_mode);
        let guidance = std::fs::read_to_string(temp.path().join("AGENTS.md")).unwrap();
        assert!(guidance.contains("scope=`local`"));
        assert!(guidance.contains(&format!("author-mode=`{effective_author_mode}`")));
        assert_eq!(guidance.contains("Fresh team candidates"), teams_enabled);
        for rule in [
            "With teams disabled, the current executor rebases",
            "With teams enabled, Developer does this work and Reviewer",
            "need no PM relay or approval.",
        ] {
            assert!(
                guidance.contains(rule),
                "missing shared rebase rule: {rule}"
            );
        }
        assert_eq!(
            guidance
                .matches("Rebase as needed when main or the target Branch advances")
                .count(),
            1
        );
        assert!(!guidance.contains("Newton"));
        assert!(!guidance.contains("<scope-args>"));
        assert!(guidance.ends_with(unrelated_guidance));
    };
    assert_state(true, "ai_only_experimental");
    let contacts = run(&temp, &["team", "contacts"], true);
    assert_eq!(contacts["actual_member_count"], 4);
    assert_eq!(contacts["bound_session_count"], 1);
    let newton = contacts["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|member| member["agent_index"] == 0)
        .unwrap();
    assert_eq!(newton["name"], "Newton");
    assert_eq!(newton["session_id"], "fake-1");
    let repo = RepoRuntime::discover_from_path(temp.path()).unwrap();
    let db = repo.binary_db_stores::<1>().local_db();
    assert_eq!(single_team::read(&db).unwrap().len(), 100);
    for path in [
        "agent_roles.bin",
        "agent_teams.bin",
        "agent_team_membership.bin",
    ] {
        assert!(!db.authority_root().as_path().join(path).exists());
    }
    run(&temp, &["config", "set", "--agent-teams", "disabled"], true);
    assert_state(false, "ai_with_human_review");
    let disabled_rpc = std::fs::read(temp.path().join("rpc.log")).unwrap();
    let existing = run(&temp, &["init"], true);
    assert_eq!(existing["agent_team_bootstrap"]["status"], "disabled");
    assert_eq!(
        existing["agent_team_bootstrap"]["synchronization"]["status"],
        "ready"
    );
    assert_state(false, "ai_with_human_review");
    assert_eq!(
        std::fs::read(temp.path().join("rpc.log")).unwrap(),
        disabled_rpc
    );
    for _ in 0..2 {
        let reenabled = run(&temp, &["config", "set", "--agent-teams", "enabled"], true);
        assert_eq!(reenabled["team_bootstrap"]["status"], "preserved");
        assert_eq!(
            reenabled["team_bootstrap"]["synchronization"]["status"],
            "ready"
        );
        for (path, expected) in &expected_roles {
            assert_eq!(
                &std::fs::read_to_string(path).unwrap(),
                expected,
                "{path:?}"
            );
        }
        assert_eq!(
            reenabled["team_bootstrap"]["session_id"],
            newton["session_id"]
        );
        assert_state(true, "ai_only_experimental");
        let contacts = run(&temp, &["team", "contacts"], true);
        assert_eq!(contacts["actual_member_count"], 4);
        assert_eq!(contacts["bound_session_count"], 1);
        let current_newton = contacts["members"]
            .as_array()
            .unwrap()
            .iter()
            .find(|member| member["agent_index"] == 0)
            .unwrap();
        for field in ["name", "role_index", "session_id"] {
            assert_eq!(current_newton[field], newton[field]);
        }
    }
    assert_eq!(
        std::fs::read_to_string(temp.path().join("count"))
            .unwrap()
            .trim(),
        "1"
    );
    for option in ["--workflow-mode", "--agent-team-size"] {
        assert!(!command(&temp)
            .args(["config", "set", option, "4"])
            .output()
            .unwrap()
            .status
            .success());
    }
}

#[test]
fn disabling_agent_teams_preserves_machine_shared_gemini_sidecar_config() {
    let temp = fixture();
    let fake_home = tempfile::tempdir().unwrap();
    let config_dir = fake_home.path().join(".gemini/config");
    let sidecar_dir = config_dir.join("sidecars/ait-contacts-bridge");
    std::fs::create_dir_all(&sidecar_dir).unwrap();
    let config_path = config_dir.join("config.json");
    let sidecar_path = sidecar_dir.join("sidecar.json");
    let original_config =
        "{\"sidecars\":{\"ait-contacts-bridge\":{\"enabled\":true}},\"theme\":\"dark\"}\n";
    let original_sidecar = "{\"command\":\"/usr/local/bin/ait-antigravity-sidecar\"}\n";
    std::fs::write(&config_path, original_config).unwrap();
    std::fs::write(&sidecar_path, original_sidecar).unwrap();

    let output = command(&temp)
        .env("HOME", fake_home.path())
        .args(["config", "set", "--agent-teams", "disabled"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{} {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        std::fs::read_to_string(&config_path).unwrap(),
        original_config
    );
    assert_eq!(
        std::fs::read_to_string(&sidecar_path).unwrap(),
        original_sidecar
    );
}

#[test]
fn reenable_from_bound_codex_caller_preserves_custom_roles_without_host_calls() {
    let temp = fixture();
    let repo = RepoRuntime::discover_from_path(temp.path()).unwrap();
    let role_paths = [
        (0, "docs/roles/0_Project Manager.md"),
        (1, "docs/roles/1_Developer.md"),
        (3, "docs/roles/3_Product Manager.md"),
    ];
    let mut custom_bodies = Vec::new();
    for (role_index, relative) in role_paths {
        let path = temp.path().join(relative);
        let body = format!(
            "# Custom Role {role_index} [plan-ref: agent-teams/role/{role_index}]\n\nRepository-specific instructions retained across disable/enable.\n",
        );
        std::fs::write(&path, &body).unwrap();
        run(&temp, &["plan", "sync", relative, "--local"], true);
        custom_bodies.push((relative, body));
    }
    // Deliver the updated custom role 0 revision to Agent 0 so Newton starts complete.
    run(&temp, &["team", "session", "ensure", "--agent", "0"], true);
    let provenance = temp
        .path()
        .join(".ait/team-session-bootstrap/role-defaults");
    if provenance.exists() {
        std::fs::remove_file(&provenance).unwrap();
    }
    let role_loaded_before = std::fs::read(
        temp.path()
            .join(".ait/team-session-bootstrap/agent-0.role-loaded"),
    )
    .unwrap();
    let contacts_before = run(&temp, &["team", "contacts"], true);
    let newton_before = contacts_before["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["agent_index"] == 0)
        .unwrap()
        .clone();
    assert_eq!(newton_before["role_reload_status"], "complete");
    let rpc_before = std::fs::read(temp.path().join("rpc.log")).unwrap();

    for _ in 0..2 {
        run(&temp, &["config", "set", "--agent-teams", "disabled"], true);
        let output = command(&temp)
            .env("CODEX_THREAD_ID", "fake-1")
            .env("CODEX_SESSION_ID", "fake-1")
            .args(["config", "set", "--agent-teams", "enabled"])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{} {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let data = cli_result_contract::output_data(&output);
        let boot = &data["team_bootstrap"];
        assert_eq!(boot["status"], "preserved");
        assert_eq!(boot["synchronization"]["status"], "ready");
        assert_eq!(boot["synchronization"]["contacts"]["added_count"], 0);
        assert_eq!(
            boot["synchronization"]["roles"]["conflicts"],
            ait_core::json_support::json!([])
        );
    }

    assert_eq!(
        std::fs::read(temp.path().join("rpc.log")).unwrap(),
        rpc_before
    );
    for (relative, body) in &custom_bodies {
        assert_eq!(
            std::fs::read_to_string(temp.path().join(relative)).unwrap(),
            *body
        );
    }
    assert_eq!(
        std::fs::read(
            temp.path()
                .join(".ait/team-session-bootstrap/agent-0.role-loaded")
        )
        .unwrap(),
        role_loaded_before
    );
    let contacts_after = run(&temp, &["team", "contacts"], true);
    let newton_after = contacts_after["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["agent_index"] == 0)
        .unwrap();
    assert_eq!(newton_after["session_id"], "fake-1");
    assert_eq!(newton_after["role_reload_status"], "complete");
    assert_eq!(
        newton_after["loaded_role_revision_index"],
        newton_before["loaded_role_revision_index"]
    );
    let _ = repo;
}
