use super::*;
use crate::team_remote::opencode_host::tests::Fixture;

#[test]
fn opencode_pm_selects_each_configured_model_before_the_first_role_input() {
    use crate::team_remote::opencode_host::tests::configure_role_model;
    let mut fixture = Fixture::new();
    register_fixture(&mut fixture);
    let developer = configure_role_model(&fixture, 1, "gpt-5.6-sol");
    let reviewer = configure_role_model(&fixture, 2, "gpt-6.2-astra");
    let pm = caller(&fixture, "ses_original");
    process_role(&fixture, &pm, 0, 0);
    for (index, role, expected) in [(2, 1, developer), (1, 2, reviewer)] {
        let pending = ensure(&fixture.repo, &pm, index, Some(role)).unwrap();
        assert_eq!(pending["action"], "member_created", "{pending}");
        let id = pending["session_id"].as_str().unwrap();
        {
            let state = fixture.state.lock().unwrap();
            assert_eq!(state.sessions[id]["model"], expected);
            let created = state
                .requests
                .iter()
                .position(|(method, path, body)| {
                    method == "POST" && path == "/api/session" && body["id"] == id
                })
                .unwrap();
            let prompted = state
                .requests
                .iter()
                .position(|(method, path, _)| {
                    method == "POST" && path == &format!("/api/session/{id}/prompt")
                })
                .unwrap();
            assert!(created < prompted);
            assert_eq!(state.requests[created].2["model"], expected);
            assert!(state.requests[created].2.get("agent").is_none());
        }
        assert!(super::sessions::current(&fixture.repo, index)
            .unwrap()
            .session
            .is_empty());
        let member = caller(&fixture, id);
        process_role(&fixture, &member, index, role);
        assert_eq!(
            super::sessions::current(&fixture.repo, index)
                .unwrap()
                .session,
            id
        );
        assert_eq!(
            fixture.state.lock().unwrap().sessions[id]["model"],
            expected
        );
    }
}

#[test]
fn opencode_pm_selects_the_model_on_the_original_loaded_member_without_another_prompt() {
    use crate::team_remote::opencode_host::tests::configure_role_model;
    let mut fixture = Fixture::new();
    register_fixture(&mut fixture);
    let pm = caller(&fixture, "ses_original");
    process_role(&fixture, &pm, 0, 0);
    let pending = ensure(&fixture.repo, &pm, 2, Some(1)).unwrap();
    let id = pending["session_id"].as_str().unwrap();
    process_role(&fixture, &caller(&fixture, id), 2, 1);
    let expected = configure_role_model(&fixture, 1, "gpt-5.6-sol");
    fixture.state.lock().unwrap().requests.clear();

    let reused = ensure(&fixture.repo, &pm, 2, Some(1)).unwrap();
    assert_eq!(reused["action"], "reused");
    assert_eq!(sessions::current(&fixture.repo, 2).unwrap().session, id);
    let state = fixture.state.lock().unwrap();
    assert_eq!(state.sessions[id]["model"], expected);
    let posts: Vec<_> = state
        .requests
        .iter()
        .filter(|(method, _, _)| method == "POST")
        .collect();
    assert_eq!(posts.len(), 1);
    assert_eq!(posts[0].1, format!("/api/session/{id}/model"));
}

#[test]
fn opencode_pm_keeps_the_original_pending_role_when_its_configured_model_changes() {
    use crate::team_remote::opencode_host::tests::configure_role_model;
    let mut fixture = Fixture::new();
    register_fixture(&mut fixture);
    let pm = caller(&fixture, "ses_original");
    process_role(&fixture, &pm, 0, 0);
    let expected = configure_role_model(&fixture, 1, "gpt-5.6-sol");
    let pending = ensure(&fixture.repo, &pm, 2, Some(1)).unwrap();
    let id = pending["session_id"].as_str().unwrap();
    let root = fixture.repo.authoritative_repo_root();
    let saved = read(&root, 2).unwrap();
    let posts = fixture.posts();
    configure_role_model(&fixture, 1, "gpt-6.2-astra");

    assert!(ensure(&fixture.repo, &pm, 2, Some(1)).is_err());
    assert_eq!(fixture.posts(), posts);
    assert_eq!(read(&root, 2).unwrap(), saved);
    assert_eq!(
        fixture.state.lock().unwrap().sessions[id]["model"],
        expected
    );
    assert!(sessions::current(&fixture.repo, 2)
        .unwrap()
        .session
        .is_empty());
}

#[test]
fn opencode_inherits_codex_markers_without_borrowing_the_parent_identity() {
    let env = |key: &str| match key {
        "OPENCODE_SESSION_ID" => Some("ses_original".into()),
        "OPENCODE" => Some("1".into()),
        "CODEX_THREAD_ID" => Some("parent-codex".into()),
        _ => None,
    };
    assert_eq!(contacts_caller(env), ContactsCaller::Other);
    let mut members =
        [json!({"provider":"codex","session_id":"123e4567-e89b-42d3-a456-426614174000"})];
    codex_delivery::project_contacts(
        &mut members,
        &ContactsCaller::OpenCode("ses_original".into()),
    );
    assert_eq!(
        members[0]["delivery"]["argv"],
        json!([
            "codex",
            "queue",
            "--thread",
            "123e4567-e89b-42d3-a456-426614174000",
            "--message",
            "<message>"
        ])
    );
}

fn acknowledgment_history(offer: &JsonValue) -> Vec<JsonValue> {
    vec![
        json!({"type":"assistant","content":[{"type":"tool","name":"shell","state":{"status":"completed","input":{"command":"ait team session ensure --agent 2 --role 1"},"content":[{"type":"text","text":offer.to_string()}]}}]}),
        json!({"type":"assistant","content":[{"type":"tool","id":"call_ack","name":"shell","state":{"status":"running","metadata":{"shellID":"shl_ack"},"input":{"command":offer["acknowledgment_command"]}}}]}),
    ]
}

fn native_call() -> NativeCall {
    NativeCall {
        call_id: "call_ack".into(),
        shell_id: "shl_ack".into(),
        pid: 200,
    }
}

fn caller(fixture: &Fixture, session: &str) -> Caller {
    Caller {
        session: session.into(),
        executable: PathBuf::from("/native/opencode"),
        host: OpenCodeHost::for_caller(
            &fixture.file,
            session,
            &fixture.repo.authoritative_repo_root(),
        )
        .unwrap(),
        native_call: native_call(),
    }
}
fn process_role(fixture: &Fixture, caller: &Caller, index: u32, role: u32) {
    let offer = ensure(&fixture.repo, caller, index, Some(role)).unwrap();
    let history = acknowledgment_history(&offer);
    if caller.session == "ses_original" {
        fixture.state.lock().unwrap().history = history;
    } else {
        fixture
            .state
            .lock()
            .unwrap()
            .histories
            .insert(caller.session.clone(), history);
    }
    acknowledge(
        &fixture.repo,
        caller,
        offer["activation_token"].as_str().unwrap(),
    )
    .unwrap();
}
fn register_fixture(fixture: &mut Fixture) {
    fixture
        .repo
        .config
        .insert("agent_teams".into(), json!(true));
    fixture
        .repo
        .config
        .insert("repository_index".into(), json!(0));
    fixture.repo.config.insert(
        "remotes".into(),
        json!({"echo":{"url":"http://127.0.0.1:1","repo_name":"fixture"}}),
    );
    fs::write(
        fixture
            .repo
            .authoritative_repo_root()
            .join(".ait/config.json"),
        JsonValue::Object(fixture.repo.config.clone()).to_string(),
    )
    .unwrap();
}

#[test]
fn opencode_reviewer_resolves_the_verified_member_seat_and_rejects_borrowed_evidence() {
    let local = Fixture::new();
    assert!(!registered(&local.repo).unwrap());
    check_opencode_reviewer(local);
    let mut fixture = Fixture::new();
    register_fixture(&mut fixture);
    check_opencode_reviewer(fixture);
}

fn check_opencode_reviewer(fixture: Fixture) {
    let pm = caller(&fixture, "ses_original");
    process_role(&fixture, &pm, 0, 0);
    let mut ids = Vec::new();
    for (index, role) in [(1, 2), (3, 2), (2, 1)] {
        let created = ensure(&fixture.repo, &pm, index, Some(role)).unwrap();
        let id = created["session_id"].as_str().unwrap().to_owned();
        process_role(&fixture, &caller(&fixture, &id), index, role);
        ids.push(id);
    }
    let primary = sessions::current(&fixture.repo, 1).unwrap();
    let extra = sessions::current(&fixture.repo, 3).unwrap();
    let dev = sessions::current(&fixture.repo, 2).unwrap();
    let primary_caller = caller(&fixture, &ids[0]);
    assert_eq!(
        calling_actor_name(&fixture.repo, &primary_caller, None, true).unwrap(),
        Some(primary.name.clone())
    );
    let extra_caller = caller(&fixture, &ids[1]);
    let dev_caller = caller(&fixture, &ids[2]);
    assert!(calling_actor_name(&fixture.repo, &dev_caller, None, true).is_err());
    assert_eq!(
        reviewer_name(&fixture.repo, &extra_caller, None).unwrap(),
        extra.name
    );
    assert_eq!(
        reviewer_name(&fixture.repo, &extra_caller, Some(&extra.name)).unwrap(),
        extra.name
    );
    assert_eq!(
        reviewer_name(&fixture.repo, &dev_caller, None).unwrap(),
        dev.name
    );
    assert!(reviewer_name(&fixture.repo, &extra_caller, Some(&primary.name)).is_err());
    assert!(reviewer_name(&fixture.repo, &caller(&fixture, &ids[0]), Some(&extra.name)).is_err());
    assert!(reviewer_name(&fixture.repo, &dev_caller, Some(&extra.name)).is_err());
    let root = fixture.repo.authoritative_repo_root();
    fixture.state.lock().unwrap().sessions.insert(
        "ses_unbound".into(),
        json!({"id":"ses_unbound","title":"unbound","projectID":"native-project","location":{"directory":root},"time":{}}),
    );
    assert_eq!(
        calling_actor_name(&fixture.repo, &caller(&fixture, "ses_unbound"), None, false).unwrap(),
        None
    );
    let valid = sessions::loaded_receipt(&root, 3).unwrap();
    let primary_receipt = sessions::loaded_receipt(&root, 1).unwrap();
    fs::write(sessions::loaded_path(&root, 3), primary_receipt.to_string()).unwrap();
    assert!(reviewer_name(&fixture.repo, &extra_caller, None).is_err());
    fs::write(sessions::loaded_path(&root, 3), valid.to_string()).unwrap();
    fs::write(host_path(&root, 3), "foreign-native-host").unwrap();
    assert!(reviewer_name(&fixture.repo, &extra_caller, None).is_err());
}

#[test]
fn opencode_losing_self_adoption_never_renames_a_native_session() {
    let fixture = Fixture::new();
    let winner = caller(&fixture, "ses_original");
    ensure(&fixture.repo, &winner, 2, Some(1)).unwrap();
    let root = fixture.repo.authoritative_repo_root();
    let original = fs::read(path(&root, 2)).unwrap();
    fixture.state.lock().unwrap().sessions.insert("ses_loser".into(),
        json!({"id":"ses_loser","title":"untouched loser","projectID":"native-project","location":{"directory":root},"time":{}}));
    let loser = caller(&fixture, "ses_loser");
    let start = fixture.state.lock().unwrap().requests.len();
    assert!(ensure(&fixture.repo, &loser, 2, Some(1)).is_err());
    assert_eq!(fs::read(path(&root, 2)).unwrap(), original);
    let state = fixture.state.lock().unwrap();
    assert_eq!(state.sessions["ses_loser"]["title"], "untouched loser");
    assert!(state.requests[start..]
        .iter()
        .all(|(method, _, _)| method == "GET"));
}

#[test]
fn opencode_creation_resumes_each_unsent_write_prefix_with_the_original_id() {
    for cut in 1..=5 {
        let fixture = Fixture::new();
        let pm = caller(&fixture, "ses_original");
        process_role(&fixture, &pm, 0, 0);
        let root = fixture.repo.authoritative_repo_root();
        let before = sessions::current(&fixture.repo, 2).unwrap();
        let role = roles::load(&fixture.repo, 1).unwrap();
        let mut writes = 0;
        let result =
            members::ensure_with_writer(&fixture.repo, &pm, 2, &before, &role, |file, text| {
                fence(file, text)?;
                writes += 1;
                if writes == cut {
                    Err("simulated interruption after durable preparation write".into())
                } else {
                    Ok(())
                }
            });
        assert!(result.is_err());
        let assignment = root.join(".ait/team-session-bootstrap/agent-2.assignment");
        let request = sessions::read_json(&assignment).unwrap();
        let id = request["session_id"].as_str().unwrap().to_owned();
        if cut <= 3 {
            assert_eq!(
                ensure(&fixture.repo, &pm, 2, None).unwrap()["session_id"],
                id
            );
        } else {
            // All creation fences may already precede a POST. Without a native
            // row, or with an unconfirmed role prompt, stop rather than resend.
            assert!(ensure(&fixture.repo, &pm, 2, None).is_err());
        }
        assert_eq!(sessions::read_json(&assignment).unwrap()["session_id"], id);
        let state = fixture.state.lock().unwrap();
        let creates = state
            .requests
            .iter()
            .filter(|(method, path, _)| method == "POST" && path == "/api/session")
            .count();
        let prompts = state
            .requests
            .iter()
            .filter(|(method, path, _)| method == "POST" && path.ends_with("/prompt"))
            .count();
        assert_eq!(creates, usize::from(cut <= 3 || cut == 5));
        assert_eq!(prompts, usize::from(cut <= 3));
        assert!(state
            .requests
            .iter()
            .filter(|(method, path, _)| method == "POST" && path == "/api/session")
            .all(|(_, _, body)| body["id"] == id));
    }
}

#[test]
fn opencode_original_order_prefixes_without_assignment_recover_without_another_id() {
    for prefix in 1..=3 {
        let fixture = Fixture::new();
        let pm = caller(&fixture, "ses_original");
        process_role(&fixture, &pm, 0, 0);
        let root = fixture.repo.authoritative_repo_root();
        let before = sessions::current(&fixture.repo, 2).unwrap();
        let role = roles::load(&fixture.repo, 1).unwrap();
        let id = format!("ses_retained_prefix_{prefix}");
        let saved = offer(&fixture.repo, 2, &before, &role, &id, &pm.host).unwrap();
        fence(&path(&root, 2), &saved.to_string()).unwrap();
        if prefix >= 2 {
            fence(&host_path(&root, 2), &pm.host.scope()).unwrap();
        }
        if prefix >= 3 {
            fence(
                &root.join(".ait/team-session-bootstrap/agent-2.pending"),
                &id,
            )
            .unwrap();
        }
        let resumed = ensure(&fixture.repo, &pm, 2, None).unwrap();
        assert_eq!(resumed["session_id"], id);
        assert_eq!(read(&root, 2).unwrap(), saved);
        let state = fixture.state.lock().unwrap();
        assert_eq!(state.sessions.len(), 1);
        assert!(state.sessions.contains_key(&id));
        assert_eq!(
            state
                .requests
                .iter()
                .filter(|(method, path, _)| method == "POST" && path == "/api/session")
                .count(),
            1
        );
    }
}

#[test]
fn opencode_pm_cannot_take_over_a_live_original_self_offer() {
    let fixture = Fixture::new();
    let pm = caller(&fixture, "ses_original");
    process_role(&fixture, &pm, 0, 0);
    let root = fixture.repo.authoritative_repo_root();
    fixture.state.lock().unwrap().sessions.insert("ses_own_offer".into(),
        json!({"id":"ses_own_offer","title":"original self","projectID":"native-project","location":{"directory":root},"time":{}}));
    let own = caller(&fixture, "ses_own_offer");
    ensure(&fixture.repo, &own, 2, Some(1)).unwrap();
    let original = fs::read(path(&root, 2)).unwrap();
    let start = fixture.state.lock().unwrap().requests.len();
    assert!(ensure(&fixture.repo, &pm, 2, None).is_err());
    assert_eq!(fs::read(path(&root, 2)).unwrap(), original);
    assert!(fixture.state.lock().unwrap().requests[start..]
        .iter()
        .all(|(method, _, _)| method == "GET"));
}

#[test]
fn opencode_missing_member_recovery_retains_old_binding_until_original_candidate_loads() {
    for reappear in [false, true] {
        let fixture = Fixture::new();
        let pm = caller(&fixture, "ses_original");
        process_role(&fixture, &pm, 0, 0);
        let first = ensure(&fixture.repo, &pm, 2, Some(1)).unwrap();
        let old = first["session_id"].as_str().unwrap().to_owned();
        process_role(&fixture, &caller(&fixture, &old), 2, 1);
        let old_info = fixture.state.lock().unwrap().sessions.remove(&old).unwrap();
        let second = ensure(&fixture.repo, &pm, 2, Some(1)).unwrap();
        let new = second["session_id"].as_str().unwrap().to_owned();
        assert_ne!(new, old);
        assert_eq!(sessions::current(&fixture.repo, 2).unwrap().session, old);
        let candidate = caller(&fixture, &new);
        if reappear {
            fixture
                .state
                .lock()
                .unwrap()
                .sessions
                .insert(old.clone(), old_info);
            assert!(ensure(&fixture.repo, &candidate, 2, Some(1)).is_err());
            assert!(ensure(&fixture.repo, &pm, 2, Some(1)).is_err());
            assert_eq!(sessions::current(&fixture.repo, 2).unwrap().session, old);
        } else {
            process_role(&fixture, &candidate, 2, 1);
            assert_eq!(sessions::current(&fixture.repo, 2).unwrap().session, new);
            assert!(!members::has_preparation(
                &fixture.repo.authoritative_repo_root(),
                2
            ));
        }
    }
}

#[test]
fn opencode_pm_creates_two_original_members_without_publishing_queued_roles() {
    let mut fixture = Fixture::new();
    register_fixture(&mut fixture);
    let pm = caller(&fixture, "ses_original");
    process_role(&fixture, &pm, 0, 0);
    let mut ids = Vec::new();
    for (index, role) in [(2, 1), (1, 2)] {
        let queued = ensure(&fixture.repo, &pm, index, Some(role)).unwrap();
        let id = queued["session_id"].as_str().unwrap().to_owned();
        assert_eq!(
            fixture.state.lock().unwrap().instructions[&id]["ait-role"],
            sessions::context(
                &fixture.repo,
                index,
                &roles::load(&fixture.repo, role).unwrap()
            )
            .unwrap()
        );
        assert_eq!(queued["status"], "pending");
        assert_eq!(queued["role_reload_status"], "pending");
        assert!(sessions::current(&fixture.repo, index)
            .unwrap()
            .session
            .is_empty());
        assert!(
            sessions::loaded_receipt(&fixture.repo.authoritative_repo_root(), index)
                .unwrap()
                .is_null()
        );
        let child = caller(&fixture, &id);
        process_role(&fixture, &child, index, role);
        assert_eq!(sessions::current(&fixture.repo, index).unwrap().session, id);
        assert!(!members::has_preparation(
            &fixture.repo.authoritative_repo_root(),
            index
        ));
        assert_eq!(
            ensure(&fixture.repo, &pm, index, None).unwrap()["status"],
            "ready"
        );
        ids.push(id);
    }
    assert_ne!(ids[0], ids[1]);
    assert!(ids.iter().all(|id| id != &pm.session));
    let state = fixture.state.lock().unwrap();
    assert_eq!(
        state.instructions["ses_original"]["ait-role"],
        sessions::context(&fixture.repo, 0, &roles::load(&fixture.repo, 0).unwrap()).unwrap()
    );
    assert_ne!(
        state.instructions[&ids[0]]["ait-role"],
        state.instructions[&ids[1]]["ait-role"]
    );
    for id in &ids {
        let put = state
            .requests
            .iter()
            .position(|(m, p, _)| {
                m == "PUT"
                    && p == &format!("/api/experimental/session/{id}/instructions/entries/ait-role")
            })
            .unwrap();
        let prompt = state
            .requests
            .iter()
            .position(|(m, p, _)| m == "POST" && p == &format!("/api/session/{id}/prompt"))
            .unwrap();
        assert!(put < prompt);
    }
    assert_eq!(state.sessions.len(), 2);
    let creates = state
        .requests
        .iter()
        .filter(|(method, path, _)| method == "POST" && path == "/api/session")
        .collect::<Vec<_>>();
    assert_eq!(creates.len(), 2);
    for (_, _, body) in creates {
        assert!(body["parentID"].is_null());
        assert!(!body["title"].as_str().unwrap().is_empty());
    }
    drop(state);
    let reviewer = caller(&fixture, &ids[1]);
    assert_eq!(
        reviewer_name(&fixture.repo, &reviewer, None).unwrap(),
        "Einstein"
    );
    assert!(reviewer_name(&fixture.repo, &reviewer, Some("Maxwell")).is_err());
    assert!(reviewer_name(&fixture.repo, &caller(&fixture, &ids[0]), Some("Einstein")).is_err());
    assert!(reviewer_name(&fixture.repo, &pm, Some("Einstein")).is_err());
    let root = fixture.repo.authoritative_repo_root();
    let mut receipt = sessions::loaded_receipt(&root, 1).unwrap();
    receipt["phase"] = json!("injecting");
    fs::write(sessions::loaded_path(&root, 1), receipt.to_string()).unwrap();
    assert!(reviewer_name(&fixture.repo, &reviewer, None).is_err());
}

#[test]
fn opencode_creation_recovery_keeps_one_native_id_and_never_reposts_an_unknown_role() {
    for create_lost in [true, false] {
        let fixture = Fixture::new();
        let pm = caller(&fixture, "ses_original");
        process_role(&fixture, &pm, 0, 0);
        {
            let mut state = fixture.state.lock().unwrap();
            state.lose_create_ack = create_lost;
            state.lose_ack = !create_lost;
        }
        assert!(ensure(&fixture.repo, &pm, 2, Some(1)).is_err());
        let saved = read(&fixture.repo.authoritative_repo_root(), 2).unwrap();
        let original = saved["session_id"].as_str().unwrap().to_owned();
        {
            let mut state = fixture.state.lock().unwrap();
            state.lose_create_ack = false;
            state.lose_ack = false;
        }
        assert_eq!(
            ensure(&fixture.repo, &pm, 2, None).unwrap()["session_id"],
            original
        );
        assert_eq!(
            ensure(&fixture.repo, &pm, 2, None).unwrap()["session_id"],
            original
        );
        let state = fixture.state.lock().unwrap();
        assert_eq!(state.sessions.len(), 1);
        assert_eq!(
            state
                .requests
                .iter()
                .filter(|(method, path, _)| method == "POST" && path == "/api/session")
                .count(),
            1
        );
        assert_eq!(
            state
                .requests
                .iter()
                .filter(|(method, path, _)| method == "POST" && path.ends_with("/prompt"))
                .count(),
            1
        );
        drop(state);
        fixture.state.lock().unwrap().sessions.clear();
        assert!(ensure(&fixture.repo, &pm, 2, None).is_err());
        assert_eq!(
            read(&fixture.repo.authoritative_repo_root(), 2).unwrap(),
            saved
        );
        assert_eq!(
            fixture
                .state
                .lock()
                .unwrap()
                .requests
                .iter()
                .filter(|(method, path, _)| method == "POST" && path == "/api/session")
                .count(),
            1
        );
    }
}

#[test]
fn opencode_member_creation_respects_reserved_occupied_and_foreign_preparations() {
    let fixture = Fixture::new();
    let pm = caller(&fixture, "ses_original");
    process_role(&fixture, &pm, 0, 0);
    let start = fixture.posts();
    for (index, role) in [(1, 1), (2, 0), (0, 1)] {
        assert!(ensure(&fixture.repo, &pm, index, Some(role)).is_err());
    }
    let before = sessions::current(&fixture.repo, 2).unwrap();
    single_team::assign(
        &fixture.repo.binary_db_stores::<1>().local_db(),
        2,
        &before,
        1,
        "foreign-codex",
    )
    .unwrap();
    assert!(ensure(&fixture.repo, &pm, 2, None).is_err());
    let root = fixture.repo.authoritative_repo_root();
    let foreign = root.join(".ait/team-session-bootstrap/agent-3.assignment");
    fs::write(
        &foreign,
        "{\"version\":1,\"phase\":\"created\",\"session_id\":\"foreign\"}",
    )
    .unwrap();
    assert!(ensure(&fixture.repo, &pm, 3, Some(1)).is_err());
    assert_eq!(
        fs::read_to_string(foreign).unwrap(),
        "{\"version\":1,\"phase\":\"created\",\"session_id\":\"foreign\"}"
    );
    assert_eq!(fixture.posts(), start);
    fs::write(
        root.join(".ait/team-session-bootstrap/agent-4.retired"),
        [0xff],
    )
    .unwrap();
    assert!(ensure(&fixture.repo, &pm, 4, Some(1)).is_err());
    assert_eq!(fixture.posts(), start);
}

#[test]
fn opencode_original_session_can_load_a_dynamic_role_without_replacement() {
    let fixture = Fixture::new();
    let original = caller(&fixture, "ses_original");
    process_role(&fixture, &original, 2, 1);
    let root = fixture.repo.authoritative_repo_root();
    // The shipped catalog occupies 0–81; use a new index for this custom role.
    fs::write(
        root.join("docs/roles/82_Integrator.md"),
        "# Integrator [plan-ref: fixture/integrator]\n\nIntegrate reviewed candidates.\n",
    )
    .unwrap();
    roles::initialize(&fixture.repo).unwrap();
    let offer = ensure(&fixture.repo, &original, 2, Some(82)).unwrap();
    assert_eq!(offer["role_index"], 82);
    assert_eq!(sessions::current(&fixture.repo, 2).unwrap().role, Some(1));
    assert_eq!(
        sessions::loaded_receipt(&root, 2).unwrap()["phase"],
        "injecting"
    );
    fixture.state.lock().unwrap().history = acknowledgment_history(&offer);
    acknowledge(
        &fixture.repo,
        &original,
        offer["activation_token"].as_str().unwrap(),
    )
    .unwrap();
    let agent = sessions::current(&fixture.repo, 2).unwrap();
    assert_eq!(agent.session, original.session);
    assert_eq!(agent.role, Some(82));
    assert!(sessions::receipt_matches(
        &sessions::loaded_receipt(&root, 2).unwrap(),
        &agent,
        2,
        &roles::load(&fixture.repo, 82).unwrap()
    ));
    assert!(fixture.state.lock().unwrap().info["title"]
        .as_str()
        .unwrap()
        .contains("Integrator"));
    assert_eq!(fixture.posts(), 0);
}

#[test]
fn opencode_role_revision_replaces_the_owned_entry_and_still_requires_handling() {
    let fixture = Fixture::new();
    let original = caller(&fixture, "ses_original");
    process_role(&fixture, &original, 2, 1);
    let role = roles::load(&fixture.repo, 1).unwrap();
    let root = fixture.repo.authoritative_repo_root();
    fixture
        .state
        .lock()
        .unwrap()
        .instructions
        .get_mut("ses_original")
        .unwrap()
        .insert("unrelated".into(), json!({"keep":"unchanged"}));
    fs::write(
        root.join(&role.path),
        format!(
            "{}\nPreserve the new revision through compaction.\n",
            role.body
        ),
    )
    .unwrap();
    roles::initialize(&fixture.repo).unwrap();
    let current = roles::load(&fixture.repo, 1).unwrap();
    assert_ne!(role.revision, current.revision);
    let offer = ensure(&fixture.repo, &original, 2, None).unwrap();
    let token = offer["activation_token"].as_str().unwrap();
    assert_eq!(
        fixture.state.lock().unwrap().instructions["ses_original"]["ait-role"],
        offer["role_instructions"]
    );
    assert_eq!(
        sessions::loaded_receipt(&root, 2).unwrap()["phase"],
        "injecting"
    );
    assert!(acknowledge(&fixture.repo, &original, token).is_err());
    fixture.state.lock().unwrap().history = acknowledgment_history(&offer);
    acknowledge(&fixture.repo, &original, token).unwrap();
    assert_eq!(
        sessions::loaded_receipt(&root, 2).unwrap()["revision"],
        current.revision
    );
    assert_eq!(
        fixture.state.lock().unwrap().instructions["ses_original"]["unrelated"],
        json!({"keep":"unchanged"})
    );
    assert_eq!(fixture.posts(), 0);
}

#[test]
fn opencode_guidance_only_bound_reload_requires_a_new_original_ack() {
    for phase in ["complete", "acknowledged"] {
        let fixture = Fixture::new();
        let original = caller(&fixture, "ses_original");
        process_role(&fixture, &original, 2, 1);
        let root = fixture.repo.authoritative_repo_root();
        let role = roles::load(&fixture.repo, 1).unwrap();
        let mut prior = read(&root, 2).unwrap();
        let old_token = prior["token"].as_str().unwrap().to_owned();
        prior["phase"] = json!(phase);
        fence(&path(&root, 2), &prior.to_string()).unwrap();
        let guidance = fs::read_to_string(root.join("AGENTS.md")).unwrap();
        fs::write(
            root.join("AGENTS.md"),
            format!("{guidance}\nNew repository instruction.\n"),
        )
        .unwrap();
        let pending = ensure_bound(&fixture.repo, 2, None).unwrap();
        assert_eq!(pending["role_reload_status"], "pending");
        let saved = read(&root, 2).unwrap();
        let new_token = saved["token"].as_str().unwrap();
        assert_ne!(old_token, new_token);
        assert_eq!(
            roles::load(&fixture.repo, 1).unwrap().revision,
            role.revision
        );
        assert_eq!(
            fixture.state.lock().unwrap().instructions["ses_original"]["ait-role"],
            sessions::context(&fixture.repo, 2, &role).unwrap()
        );
        assert_eq!(
            sessions::loaded_receipt(&root, 2).unwrap()["phase"],
            "injecting"
        );
        assert!(acknowledge(&fixture.repo, &original, &old_token).is_err());
        assert!(acknowledge(&fixture.repo, &original, new_token).is_err());
        assert!(!sessions::receipt_matches(
            &sessions::loaded_receipt(&root, 2).unwrap(),
            &sessions::current(&fixture.repo, 2).unwrap(),
            2,
            &role
        ));
        let current = ensure(&fixture.repo, &original, 2, None).unwrap();
        assert_eq!(current["activation_token"], new_token);
        fixture.state.lock().unwrap().history = acknowledgment_history(&current);
        acknowledge(&fixture.repo, &original, new_token).unwrap();
        let writes = fixture
            .state
            .lock()
            .unwrap()
            .requests
            .iter()
            .filter(|(m, _, _)| m == "PUT")
            .count();
        assert_eq!(
            ensure_bound(&fixture.repo, 2, None).unwrap()["action"],
            "reused"
        );
        assert_eq!(
            fixture
                .state
                .lock()
                .unwrap()
                .requests
                .iter()
                .filter(|(m, _, _)| m == "PUT")
                .count(),
            writes
        );
        assert_eq!(fixture.posts(), 1);
    }
}

#[test]
fn opencode_guidance_only_self_reload_requires_handling_and_reuses_identical_content() {
    for phase in ["complete", "acknowledged"] {
        let fixture = Fixture::new();
        let original = caller(&fixture, "ses_original");
        process_role(&fixture, &original, 2, 1);
        let root = fixture.repo.authoritative_repo_root();
        let role = roles::load(&fixture.repo, 1).unwrap();
        let mut prior = read(&root, 2).unwrap();
        let old_token = prior["token"].as_str().unwrap().to_owned();
        prior["phase"] = json!(phase);
        fence(&path(&root, 2), &prior.to_string()).unwrap();
        let guidance = fs::read_to_string(root.join("AGENTS.md")).unwrap();
        fs::write(
            root.join("AGENTS.md"),
            format!("{guidance}\nNew self-session instruction.\n"),
        )
        .unwrap();
        let current = ensure(&fixture.repo, &original, 2, None).unwrap();
        assert_eq!(current["status"], "activation_required");
        let token = current["activation_token"].as_str().unwrap();
        assert_ne!(token, old_token);
        assert_eq!(
            roles::load(&fixture.repo, 1).unwrap().revision,
            role.revision
        );
        assert!(acknowledge(&fixture.repo, &original, &old_token).is_err());
        assert!(acknowledge(&fixture.repo, &original, token).is_err());
        fixture.state.lock().unwrap().history = acknowledgment_history(&current);
        acknowledge(&fixture.repo, &original, token).unwrap();
        assert!(sessions::receipt_matches(
            &sessions::loaded_receipt(&root, 2).unwrap(),
            &sessions::current(&fixture.repo, 2).unwrap(),
            2,
            &role
        ));
        let writes = fixture
            .state
            .lock()
            .unwrap()
            .requests
            .iter()
            .filter(|(m, _, _)| m == "PUT")
            .count();
        assert_eq!(
            ensure(&fixture.repo, &original, 2, None).unwrap()["action"],
            "reused_current"
        );
        assert_eq!(
            fixture
                .state
                .lock()
                .unwrap()
                .requests
                .iter()
                .filter(|(m, _, _)| m == "PUT")
                .count(),
            writes
        );
        assert_eq!(fixture.posts(), 0);
        fs::write(
            root.join("AGENTS.md"),
            format!("{guidance}\nChanged after the completed ACK.\n"),
        )
        .unwrap();
        assert!(acknowledge(&fixture.repo, &original, token)
            .unwrap_err()
            .contains("guidance changed"));
        assert!(!sessions::receipt_matches(
            &sessions::loaded_receipt(&root, 2).unwrap(),
            &sessions::current(&fixture.repo, 2).unwrap(),
            2,
            &role
        ));
    }
}

#[test]
fn opencode_failed_instruction_install_never_publishes_or_reuses_complete_activation() {
    let fixture = Fixture::new();
    let original = caller(&fixture, "ses_original");
    let root = fixture.repo.authoritative_repo_root();
    let offer = ensure(&fixture.repo, &original, 2, Some(1)).unwrap();
    let token = offer["activation_token"].as_str().unwrap();
    {
        let mut state = fixture.state.lock().unwrap();
        state.history = acknowledgment_history(&offer);
        state
            .instructions
            .get_mut("ses_original")
            .unwrap()
            .remove("ait-role");
        state.instruction_put_error = Some(413);
    }
    assert!(acknowledge(&fixture.repo, &original, token)
        .unwrap_err()
        .contains("413"));
    assert!(sessions::current(&fixture.repo, 2)
        .unwrap()
        .session
        .is_empty());
    assert!(sessions::loaded_receipt(&root, 2).unwrap().is_null());
    fixture.state.lock().unwrap().instruction_put_error = None;
    acknowledge(&fixture.repo, &original, token).unwrap();
    {
        let mut state = fixture.state.lock().unwrap();
        state
            .instructions
            .get_mut("ses_original")
            .unwrap()
            .remove("ait-role");
        state.instruction_put_error = Some(413);
    }
    assert!(ensure(&fixture.repo, &original, 2, None)
        .unwrap_err()
        .contains("413"));
    assert_eq!(
        sessions::loaded_receipt(&root, 2).unwrap()["phase"],
        "injecting"
    );
    assert_eq!(
        sessions::current(&fixture.repo, 2).unwrap().session,
        original.session
    );
    assert_eq!(fixture.posts(), 0);
}

#[test]
fn opencode_uncertain_instruction_install_retains_one_original_member_before_prompt() {
    let fixture = Fixture::new();
    let pm = caller(&fixture, "ses_original");
    process_role(&fixture, &pm, 0, 0);
    {
        let mut state = fixture.state.lock().unwrap();
        state.lose_instruction_ack = true;
        state.ignore_instruction_put = true;
    }
    let error = ensure(&fixture.repo, &pm, 2, Some(1)).unwrap_err();
    assert!(error.contains("entry is absent"));
    let id = {
        let state = fixture.state.lock().unwrap();
        assert_eq!(state.sessions.len(), 1);
        assert!(state.inputs.is_empty());
        state.sessions.keys().next().unwrap().clone()
    };
    assert!(sessions::current(&fixture.repo, 2)
        .unwrap()
        .session
        .is_empty());
    fixture.state.lock().unwrap().ignore_instruction_put = false;
    let result = ensure(&fixture.repo, &pm, 2, Some(1)).unwrap();
    assert_eq!(result["session_id"], id);
    let state = fixture.state.lock().unwrap();
    assert_eq!(state.inputs[&id].len(), 1);
    assert_eq!(
        state
            .requests
            .iter()
            .filter(|(m, p, _)| m == "POST" && p == "/api/session")
            .count(),
        1
    );
}

#[test]
fn parallel_native_sessions_require_the_actual_shell_pid_session_and_call() {
    let shells = vec![
        json!({"id":"shl_a","pid":200,"status":"running","metadata":{"sessionID":"ses_a","callID":"call_a"}}),
        json!({"id":"shl_b","pid":300,"status":"running","metadata":{"sessionID":"ses_b","callID":"call_b"}}),
    ];
    let history = |call: &str, shell: &str| {
        vec![
            json!({"type":"assistant","content":[{"type":"tool","id":call,"name":"shell","state":{"status":"running","metadata":{"shellID":shell},"input":{"command":"ait team contacts"}}}]}),
        ]
    };
    let a = history("call_a", "shl_a");
    let b = history("call_b", "shl_b");
    assert_eq!(
        caller_call(&[201, 200, 150], "ses_a", &a, &shells)
            .unwrap()
            .call_id,
        "call_a"
    );
    assert_eq!(
        caller_call(&[301, 300, 150], "ses_b", &b, &shells)
            .unwrap()
            .call_id,
        "call_b"
    );
    assert!(caller_call(&[201, 200, 150], "ses_b", &b, &shells).is_err());
    assert!(caller_call(&[301, 300, 150], "ses_a", &a, &shells).is_err());
    // A shell may exec AIT in place, and its server may run in a separate
    // persistent-process daemon. Neither requires a shared-server ancestor.
    assert!(caller_call(&[200, 150], "ses_a", &a, &shells).is_ok());
    assert!(caller_call(&[201, 200, 300], "ses_b", &b, &shells).is_err());
    assert!(caller_call(
        &[201, 200],
        "ses_a",
        &history("foreign_call", "shl_a"),
        &shells
    )
    .is_err());
    assert!(caller_call(
        &[201, 200],
        "ses_a",
        &history("call_a", "foreign_shell"),
        &shells
    )
    .is_err());
    let mut missing_call = shells.clone();
    missing_call[0]["metadata"]["callID"] = JsonValue::Null;
    assert!(caller_call(&[201, 200], "ses_a", &a, &missing_call).is_err());
    let mut ambiguous = shells.clone();
    ambiguous.push(shells[0].clone());
    assert!(caller_call(&[201, 200], "ses_a", &a, &ambiguous).is_err());
    assert!(foreign_runtime(&[201, 180, 200, 90], 200, |pid| (pid
        == 180)
        .then_some(SessionProvider::Codex)));
    assert!(!foreign_runtime(&[201, 200, 90], 200, |pid| (pid == 90)
        .then_some(SessionProvider::Codex)));
}

#[test]
fn opencode_role_offer_needs_original_handling_before_binding_or_loaded_receipt() {
    let fixture = Fixture::new();
    let caller = Caller {
        session: "ses_original".into(),
        executable: PathBuf::from("/native/opencode"),
        host: fixture.host(),
        native_call: native_call(),
    };
    let root = fixture.repo.authoritative_repo_root();
    let offer = ensure(&fixture.repo, &caller, 2, Some(1)).unwrap();
    let token = offer["activation_token"].as_str().unwrap();
    assert_eq!(offer["status"], "activation_required");
    assert!(sessions::current(&fixture.repo, 2)
        .unwrap()
        .session
        .is_empty());
    assert!(sessions::loaded_receipt(&root, 2).unwrap().is_null());
    fixture
        .state
        .lock()
        .unwrap()
        .inbox
        .push(json!({"id":format!("msg_{token}")}));
    assert!(acknowledge(&fixture.repo, &caller, token).is_err());
    assert!(sessions::current(&fixture.repo, 2)
        .unwrap()
        .session
        .is_empty());
    fixture.state.lock().unwrap().history = acknowledgment_history(&offer);
    assert_eq!(
        acknowledge(&fixture.repo, &caller, token).unwrap()["status"],
        "ready"
    );
    let agent = sessions::current(&fixture.repo, 2).unwrap();
    assert_eq!(
        (agent.provider, agent.session.as_str()),
        (SessionProvider::OpenCode, "ses_original")
    );
    assert!(sessions::receipt_matches(
        &sessions::loaded_receipt(&root, 2).unwrap(),
        &agent,
        2,
        &roles::load(&fixture.repo, 1).unwrap()
    ));
    assert_eq!(
        ensure(&fixture.repo, &caller, 2, None).unwrap()["action"],
        "reused_current"
    );
    assert_eq!(fixture.posts(), 0);
    let receipt = sessions::loaded_receipt(&root, 2).unwrap();
    let mut codex = agent.clone();
    codex.provider = SessionProvider::Codex;
    assert!(!sessions::receipt_matches(
        &receipt,
        &codex,
        2,
        &roles::load(&fixture.repo, 1).unwrap()
    ));
    let member = directory(&fixture.repo).unwrap()["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["agent_index"] == 2)
        .unwrap()
        .clone();
    assert_eq!(member["role_reload_status"], "complete");
}

#[test]
fn opencode_queued_or_promoted_input_alone_is_not_handled_role_proof() {
    let token = "a".repeat(64);
    let role = "full role and repository guidance";
    let row = json!({"id":format!("msg_{token}"),"type":"user","text":format!("{role} {token}")});
    assert!(!role_handled(
        std::slice::from_ref(&row),
        &token,
        role,
        &native_call()
    ));
    let user_shell = json!({"type":"shell","command":format!("ait team session acknowledge --activation {token}"),"status":"running"});
    assert!(!role_handled(
        &[row.clone(), user_shell],
        &token,
        role,
        &native_call()
    ));
    let actual_tool = json!({"type":"assistant","content":[{"type":"tool","id":"call_ack","name":"shell","state":{"status":"running","metadata":{"shellID":"shl_ack"},"input":{"command":format!("ait team session acknowledge --activation {token}")}}}]});
    let mut foreign = native_call();
    foreign.call_id = "another_call".into();
    assert!(!role_handled(
        &[row.clone(), actual_tool.clone()],
        &token,
        role,
        &foreign
    ));
    assert!(role_handled(
        &[row, actual_tool],
        &token,
        role,
        &native_call()
    ));
}

#[test]
fn opencode_cannot_overwrite_another_providers_activation_offer() {
    let fixture = Fixture::new();
    let caller = Caller {
        session: "ses_original".into(),
        executable: PathBuf::from("/native/opencode"),
        host: fixture.host(),
        native_call: native_call(),
    };
    let root = fixture.repo.authoritative_repo_root();
    let original = json!({"version":1,"repository":root,"agent_index":2,"session_id":"codex-original","host_scope":"original-codex-store","phase":"offered"});
    fs::create_dir_all(path(&root, 2).parent().unwrap()).unwrap();
    fs::write(path(&root, 2), original.to_string()).unwrap();
    assert!(ensure(&fixture.repo, &caller, 2, Some(1)).is_err());
    assert_eq!(sessions::read_json(&path(&root, 2)).unwrap(), original);
    assert!(sessions::current(&fixture.repo, 2)
        .unwrap()
        .session
        .is_empty());
}

#[test]
fn opencode_role_rejects_stale_body_foreign_context_and_uncertain_send_retries() {
    let fixture = Fixture::new();
    let caller = Caller {
        session: "ses_original".into(),
        executable: PathBuf::from("/native/opencode"),
        host: fixture.host(),
        native_call: native_call(),
    };
    let offer = ensure(&fixture.repo, &caller, 2, Some(1)).unwrap();
    let token = offer["activation_token"].as_str().unwrap();
    fixture.state.lock().unwrap().history = acknowledgment_history(&offer);
    let mut foreign = Caller {
        session: "ses_foreign".into(),
        executable: PathBuf::from("/native/opencode"),
        host: fixture.host(),
        native_call: native_call(),
    };
    assert!(acknowledge(&fixture.repo, &foreign, token).is_err());
    foreign.session = caller.session.clone();
    let role = roles::load(&fixture.repo, 1).unwrap();
    let role_path = fixture.repo.authoritative_repo_root().join(&role.path);
    fs::write(&role_path, format!("{}\nunsynced change", role.body)).unwrap();
    assert!(acknowledge(&fixture.repo, &caller, token).is_err());
    fs::write(&role_path, &role.body).unwrap();
    acknowledge(&fixture.repo, &caller, token).unwrap();
    fs::remove_file(sessions::loaded_path(
        &fixture.repo.authoritative_repo_root(),
        2,
    ))
    .unwrap();
    // A new role request has one durable activation/native identity before send.
    fs::remove_file(path(&fixture.repo.authoritative_repo_root(), 2)).unwrap();
    fixture.state.lock().unwrap().lose_ack = true;
    assert!(ensure_bound(&fixture.repo, 2, None).is_err());
    assert_eq!(fixture.posts(), 1);
    assert_eq!(
        ensure_bound(&fixture.repo, 2, None).unwrap()["status"],
        "pending"
    );
    assert_eq!(fixture.posts(), 1);
    fixture.state.lock().unwrap().inbox.clear();
    fixture.state.lock().unwrap().history.clear();
    assert!(ensure_bound(&fixture.repo, 2, None).unwrap()["detail"]
        .as_str()
        .unwrap()
        .contains("unknown"));
    assert_eq!(fixture.posts(), 1);
}

#[test]
fn production_retry_uses_original_id_beyond_recent_history_and_never_posts_again() {
    for expected in ["promotion", "cancellation", "unknown"] {
        let fixture = Fixture::new();
        let root = fixture.repo.authoritative_repo_root();
        let host = fixture.host();
        let db = fixture.repo.binary_db_stores::<1>().local_db();
        let before = sessions::current(&fixture.repo, 2).unwrap();
        single_team::assign_for_executable(
            &db,
            2,
            &before,
            1,
            "ses_original",
            Path::new("opencode"),
        )
        .unwrap();
        fs::create_dir_all(host_path(&root, 2).parent().unwrap()).unwrap();
        fs::write(host_path(&root, 2), host.scope()).unwrap();
        fixture.state.lock().unwrap().lose_ack = true;
        assert!(ensure_bound(&fixture.repo, 2, None).is_err());
        let saved = read(&root, 2).unwrap();
        let id = format!("msg_{}", saved["token"].as_str().unwrap());
        {
            let mut state = fixture.state.lock().unwrap();
            state.inbox.clear();
            state.lose_ack = false;
            match expected {
                "promotion" => {
                    state
                        .history
                        .push(json!({"id":id,"type":"user","text":"original native input"}));
                    state.history.extend((0..250).map(|i|json!({"id":format!("msg_later_{i}"),"type":"user","text":"later input"})));
                }
                "cancellation" => crate::team_remote::opencode_host::tests::record_event(
                    &mut state,
                    "session.inbox.cancelled",
                    &id,
                ),
                _ => state.lifecycle.clear(),
            }
        }
        if expected == "promotion" {
            assert!(host
                .messages("ses_original")
                .unwrap()
                .iter()
                .all(|row| row["id"] != id));
        }
        let start = fixture.state.lock().unwrap().requests.len();
        for _ in 0..2 {
            let result = ensure_bound(&fixture.repo, 2, None).unwrap();
            assert!(
                result["detail"].as_str().unwrap().contains(expected),
                "{result}"
            );
            assert_eq!(result["native_message_id"], id);
        }
        let state = fixture.state.lock().unwrap();
        let requests = &state.requests[start..];
        assert!(requests.iter().all(|(method, _, _)| method != "POST"));
        assert!(requests
            .iter()
            .any(|(_, path, _)| path == &format!("/api/session/ses_original/message/{id}")));
        assert!(requests
            .iter()
            .all(|(_, path, _)| !path.contains("message?limit=")));
        assert_eq!(
            requests.iter().any(|(_, path, _)| path.contains("/log?")),
            expected != "promotion"
        );
        assert_eq!(read(&root, 2).unwrap()["token"], saved["token"]);
    }
}

#[test]
fn cross_repo_contacts_allows_verified_opencode_caller_while_keeping_mutations_repo_scoped() {
    use crate::agent_teams::{claude_desktop, codex_delivery, gemini, ContactsCaller};

    // Repo A holds the OpenCode caller session (`ses_original` in `fixture`) with an active shell and tool call.
    let mut fixture = Fixture::new();
    register_fixture(&mut fixture);
    {
        let mut state = fixture.state.lock().unwrap();
        state.shells = vec![json!({
            "id": "shl_a",
            "pid": 200,
            "status": "running",
            "metadata": {"sessionID": "ses_original", "callID": "call_a"}
        })];
        state.history = vec![json!({
            "type": "assistant",
            "content": [{
                "type": "tool",
                "id": "call_a",
                "name": "shell",
                "state": {"status": "running", "metadata": {"shellID": "shl_a"}, "input": {"command": "ait team contacts"}}
            }]
        })];
    }
    let root_a = fixture.repo.authoritative_repo_root();

    // Repo B is a separate sibling repository with its own bound peer roster.
    let (_dir_b, repo_b) = crate::agent_teams::tests::fixture();
    let root_b = repo_b.authoritative_repo_root();

    // Repo B's OpenCode peer session lives on the OpenCode host in root_b.
    let oc_peer = "ses_repo_b_peer";
    let oc_peer_role = roles::load(&repo_b, 2).unwrap();
    fixture.state.lock().unwrap().sessions.insert(
        oc_peer.into(),
        json!({
            "id": oc_peer,
            "title": "Repo B OpenCode Reviewer",
            "projectID": "native-project",
            "location": {"directory": root_b},
            "time": {}
        }),
    );
    let db_b = repo_b.binary_db_stores::<1>().local_db();
    single_team::ensure_pool(&db_b).unwrap();
    let agents_b = single_team::read(&db_b).unwrap();
    single_team::assign_for_executable(
        &db_b,
        1,
        &agents_b[1],
        oc_peer_role.index,
        oc_peer,
        Path::new("opencode"),
    )
    .unwrap();
    fs::create_dir_all(host_path(&root_b, 1).parent().unwrap()).unwrap();
    fs::write(host_path(&root_b, 1), fixture.host().scope()).unwrap();
    let mut receipt = sessions::loaded_record(&root_b, 1, oc_peer, &oc_peer_role);
    receipt["delivery_method"] = json!(DELIVERY);
    receipt["activation_token"] = json!("b".repeat(64));
    fence(&sessions::loaded_path(&root_b, 1), &receipt.to_string()).unwrap();

    // Repo B's Gemini peer has an active Antigravity host + healthy sidecar socket.
    let gemini_data = tempfile::tempdir().unwrap();
    let gemini_sock = gemini::sidecar::default_socket_path(gemini_data.path());
    fs::create_dir_all(gemini_sock.parent().unwrap()).unwrap();
    fs::write(
        root_b.join(".ait/team-session-bootstrap/agent-4.host"),
        format!("antigravity\n{}\nproj-b", gemini_data.path().display()),
    )
    .unwrap();

    // Mutating / repo-scoped verification for ses_original (root_a) MUST reject Repo B.
    assert!(OpenCodeHost::for_caller(&fixture.file, "ses_original", &root_b).is_err());

    // Read-only contacts verification succeeds for ses_original regardless of target Repo B!
    let (contacts_host, caller_dir) =
        OpenCodeHost::for_contacts_caller(&fixture.file, "ses_original").unwrap();
    assert_eq!(caller_dir, root_a);
    let shells = contacts_host
        .contacts_shells("ses_original", &caller_dir)
        .unwrap();
    let messages = contacts_host.messages("ses_original").unwrap();
    let native_call_val = caller_call(&[201, 200], "ses_original", &messages, &shells).unwrap();
    assert_eq!(native_call_val.call_id, "call_a");
    assert!(!foreign_runtime(
        &[201, 200],
        native_call_val.pid,
        |_| Some(SessionProvider::OpenCode)
    ));
    assert!(foreign_runtime(&[201, 200], native_call_val.pid, |pid| {
        (pid == 201).then_some(SessionProvider::Codex)
    }));

    // Strict mutating ensure and acknowledge against Repo B using ses_original still FAIL.
    let verified_caller_from_a = Caller {
        session: "ses_original".into(),
        executable: PathBuf::from("/native/opencode"),
        host: contacts_host,
        native_call: native_call_val,
    };
    assert!(ensure(&repo_b, &verified_caller_from_a, 2, Some(1)).is_err());
    assert!(acknowledge(&repo_b, &verified_caller_from_a, &"a".repeat(64)).is_err());

    // Cross-repo contacts projection emits full peer delivery routes for Repo B across all 4 providers.
    let mut members = vec![
        json!({
            "agent_index": 1,
            "name": agents_b[1].name,
            "role_title": oc_peer_role.title,
            "provider": "opencode",
            "session_id": oc_peer,
            "role_reload_status": "complete",
            "availability": "unknown",
            "host_status": "unknown"
        }),
        json!({
            "agent_index": 2,
            "name": "Curie",
            "role_title": "Developer",
            "provider": "codex",
            "session_id": "123e4567-e89b-42d3-a456-426614174000",
            "availability": "unknown",
            "host_status": "unknown"
        }),
        json!({
            "agent_index": 3,
            "name": "Feynman",
            "role_title": "Developer",
            "provider": "claude",
            "session_id": "local_aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa",
            "availability": "unknown",
            "host_status": "unknown"
        }),
        json!({
            "agent_index": 4,
            "name": "Maxwell",
            "role_title": "Developer",
            "provider": "gemini",
            "session_id": "22222222-2222-4222-8222-222222222222",
            "availability": "unknown",
            "host_status": "unknown"
        }),
    ];

    let contacts_caller_val = ContactsCaller::OpenCode("ses_original".into());
    project_contacts_with_executable(&repo_b, &mut members, &contacts_caller_val, |_| {
        Some(PathBuf::from("/native/opencode"))
    });
    codex_delivery::project_contacts(&mut members, &contacts_caller_val);
    let claude_title = sessions::title_text(&repo_b, "Feynman", "Developer");
    claude_desktop::project_contacts(&repo_b, &mut members, &contacts_caller_val, || {
        Some(vec![json!({
            "kind": "interactive",
            "name": claude_title,
            "cwd": root_b,
            "status": "idle",
            "sessionId": "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb"
        })])
    });
    gemini::project_contacts_with_sidecar(
        &repo_b,
        &mut members,
        &contacts_caller_val,
        |_| {
            Some(gemini::ConversationLookup::Found(json!({
                "id": "22222222-2222-4222-8222-222222222222",
                "annotations": {"archived": false},
                "state": {"runState": "RUN_STATE_IDLE"}
            })))
        },
        |_| true,
    );

    assert_eq!(members[0]["delivery"]["route"], "opencode_native_prompt");
    assert_eq!(members[1]["delivery"]["route"], "codex_cli_queue");
    assert_eq!(members[2]["delivery"]["route"], "claude_cli_bridge");
    assert_eq!(members[3]["delivery"]["route"], "antigravity_sidecar_send");

    // Archived OpenCode caller session is rejected even in contacts mode.
    fixture.state.lock().unwrap().info["time"] = json!({"archived": 123});
    assert!(OpenCodeHost::for_contacts_caller(&fixture.file, "ses_original").is_err());
}
