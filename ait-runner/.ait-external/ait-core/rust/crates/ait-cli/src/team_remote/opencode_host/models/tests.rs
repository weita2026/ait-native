use super::*;
use crate::team_remote::opencode_host::tests::{configure_role_model, Fixture};

#[test]
fn configured_role_creation_uses_native_refs_and_preserves_the_execution_agent() {
    let fixture = Fixture::for_provider();
    let root = fixture.repo.authoritative_repo_root();
    let host = fixture.host();
    for (role, id, session) in [
        (1, "gpt-5.6-sol", "ses_developer"),
        (2, "gpt-6.2-astra", "ses_reviewer"),
    ] {
        let expected = configure_role_model(&fixture, role, id);
        let model = host.configured_role_model(&root, role).unwrap().unwrap();
        host.create_session(session, "Configured member", &root, Some(&model))
            .unwrap();
        let state = fixture.state.lock().unwrap();
        assert_eq!(state.sessions[session]["model"], expected);
        let (_, _, body) = state
            .requests
            .iter()
            .find(|(method, path, body)| {
                method == "POST" && path == "/api/session" && body["id"] == session
            })
            .unwrap();
        assert_eq!(body["model"], expected);
        assert!(body.get("agent").is_none());
        assert!(body.get("parentID").is_none());
    }
}

#[test]
fn missing_role_model_keeps_the_original_create_and_delivery_contract() {
    let fixture = Fixture::for_provider();
    let root = fixture.repo.authoritative_repo_root();
    let host = fixture.host();
    let model = host.configured_role_model(&root, 1).unwrap();
    assert!(model.is_none());
    host.create_session("ses_default", "Default member", &root, model.as_ref())
        .unwrap();
    host.ensure_role_model("ses_original", &root, None, true)
        .unwrap();
    let action = host
        .delivery(
            &fixture.session(&host),
            "msg_default",
            Path::new("/native/opencode"),
            None,
        )
        .unwrap();
    assert!(action["preflight"].get("model").is_none());
    let state = fixture.state.lock().unwrap();
    let (_, _, body) = state
        .requests
        .iter()
        .find(|(m, p, _)| m == "POST" && p == "/api/session")
        .unwrap();
    assert!(body.get("model").is_none());
    assert!(!state
        .requests
        .iter()
        .any(|(m, p, _)| m == "POST" && p.ends_with("/model")));
}

#[test]
fn native_model_update_reconciles_lost_ack_without_replacement_or_repeat() {
    let fixture = Fixture::for_provider();
    let expected = configure_role_model(&fixture, 1, "gpt-5.6-sol");
    let root = fixture.repo.authoritative_repo_root();
    let host = fixture.host();
    let model = host.configured_role_model(&root, 1).unwrap().unwrap();
    {
        let mut state = fixture.state.lock().unwrap();
        state.info["agent"] = json!("build");
        state.info["model"] = json!({"providerID":"other","id":"default"});
        state.lose_model_ack = true;
    }
    host.ensure_role_model("ses_original", &root, Some(&model), true)
        .unwrap();
    host.ensure_role_model("ses_original", &root, Some(&model), true)
        .unwrap();
    let state = fixture.state.lock().unwrap();
    assert_eq!(state.info["id"], "ses_original");
    assert_eq!(state.info["agent"], "build");
    assert_eq!(state.info["model"], expected);
    assert_eq!(
        state
            .requests
            .iter()
            .filter(|(m, p, _)| m == "POST" && p.ends_with("/model"))
            .count(),
        1
    );
    assert!(!state
        .requests
        .iter()
        .any(|(m, p, _)| m == "POST" && (p == "/api/session" || p.ends_with("/prompt"))));
}

#[test]
fn pending_busy_failed_and_ignored_model_changes_never_queue_role_input() {
    for scenario in ["pending", "busy", "rejected", "ignored"] {
        let fixture = Fixture::for_provider();
        configure_role_model(&fixture, 1, "gpt-5.6-sol");
        let root = fixture.repo.authoritative_repo_root();
        let host = fixture.host();
        let model = host.configured_role_model(&root, 1).unwrap().unwrap();
        let previous = json!({"providerID":"other","id":"original"});
        {
            let mut state = fixture.state.lock().unwrap();
            state.info["model"] = previous.clone();
            state.active = scenario == "busy";
            state.model_set_error = (scenario == "rejected").then_some(409);
            state.ignore_model_set = scenario == "ignored";
        }
        assert!(
            host.ensure_role_model("ses_original", &root, Some(&model), scenario != "pending")
                .is_err(),
            "{scenario}"
        );
        let state = fixture.state.lock().unwrap();
        assert_eq!(state.info["model"], previous, "{scenario}");
        assert!(
            !state
                .requests
                .iter()
                .any(|(m, p, _)| m == "POST" && (p == "/api/session" || p.ends_with("/prompt"))),
            "{scenario}"
        );
        if matches!(scenario, "pending" | "busy") {
            assert!(
                !state.requests.iter().any(|(m, _, _)| m == "POST"),
                "{scenario}"
            );
        }
    }
}

#[test]
fn unavailable_ambiguous_or_foreign_role_selection_has_no_native_writes() {
    for scenario in [
        "missing",
        "disabled",
        "variant",
        "duplicate",
        "foreign",
        "shape",
    ] {
        let fixture = Fixture::for_provider();
        configure_role_model(&fixture, 1, "gpt-5.6-sol");
        let root = fixture.repo.authoritative_repo_root();
        let host = fixture.host();
        let other = tempfile::tempdir().unwrap();
        {
            let mut state = fixture.state.lock().unwrap();
            match scenario {
                "missing" => state.models.clear(),
                "disabled" => state.models[0]["enabled"] = json!(false),
                "variant" => state.models[0]["variants"] = json!([]),
                "duplicate" => {
                    let duplicate = state.models[0].clone();
                    state.models.push(duplicate);
                }
                "foreign" => state.model_location = Some(json!({"directory":other.path()})),
                "shape" => {
                    state
                        .role_models
                        .insert("ait-role-1".into(), json!("openai/gpt-5.6-sol#medium"));
                }
                _ => unreachable!(),
            }
        }
        assert!(host.configured_role_model(&root, 1).is_err(), "{scenario}");
        assert_eq!(fixture.posts(), 0, "{scenario}");
    }
}

#[test]
fn delivery_checks_the_configured_model_without_changing_it() {
    let fixture = Fixture::for_provider();
    let expected = configure_role_model(&fixture, 2, "gpt-6.2-astra");
    let root = fixture.repo.authoritative_repo_root();
    let host = fixture.host();
    let model = host.configured_role_model(&root, 2).unwrap().unwrap();
    let target = fixture.session(&host);
    assert!(host
        .delivery(
            &target,
            "msg_wrong",
            Path::new("/native/opencode"),
            Some(&model)
        )
        .is_err());
    assert_eq!(fixture.posts(), 0);
    fixture.state.lock().unwrap().info["model"] = expected.clone();
    let action = host
        .delivery(
            &target,
            "msg_correct",
            Path::new("/native/opencode"),
            Some(&model),
        )
        .unwrap();
    assert_eq!(action["preflight"]["model"], expected);
    assert_eq!(fixture.posts(), 0);
}

#[test]
fn existing_creation_with_another_model_is_never_overwritten() {
    let fixture = Fixture::for_provider();
    configure_role_model(&fixture, 1, "gpt-5.6-sol");
    let root = fixture.repo.authoritative_repo_root();
    let host = fixture.host();
    let model = host.configured_role_model(&root, 1).unwrap().unwrap();
    let prior = json!({"id":"ses_existing","title":"Original","projectID":"native-project",
        "location":{"directory":root},"time":{},"model":{"providerID":"other","id":"original"}});
    fixture
        .state
        .lock()
        .unwrap()
        .sessions
        .insert("ses_existing".into(), prior.clone());
    assert!(host
        .create_session("ses_existing", "Original", &root, Some(&model))
        .is_err());
    assert_eq!(
        fixture.state.lock().unwrap().sessions["ses_existing"],
        prior
    );
}
