use super::*;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};

pub(crate) struct State {
    pub info: JsonValue,
    pub active: bool,
    pub missing: bool,
    pub inbox: Vec<JsonValue>,
    pub history: Vec<JsonValue>,
    pub lifecycle: Vec<JsonValue>,
    pub shells: Vec<JsonValue>,
    pub requests: Vec<(String, String, JsonValue)>,
    pub lose_ack: bool,
    pub prompt_error: Option<u16>,
    pub sessions: std::collections::BTreeMap<String, JsonValue>,
    pub inputs: std::collections::BTreeMap<String, Vec<JsonValue>>,
    pub histories: std::collections::BTreeMap<String, Vec<JsonValue>>,
    pub lose_create_ack: bool,
    pub instructions:
        std::collections::BTreeMap<String, std::collections::BTreeMap<String, JsonValue>>,
    pub instruction_put_error: Option<u16>,
    pub lose_instruction_ack: bool,
    pub ignore_instruction_put: bool,
    pub role_models: std::collections::BTreeMap<String, JsonValue>,
    pub models: Vec<JsonValue>,
    pub model_location: Option<JsonValue>,
    pub lose_model_ack: bool,
    pub model_set_error: Option<u16>,
    pub ignore_model_set: bool,
}
pub(crate) struct Fixture {
    _temp: tempfile::TempDir,
    pub repo: crate::runtime::RepoRuntime,
    pub file: PathBuf,
    pub state: Arc<Mutex<State>>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}
impl Fixture {
    pub(crate) fn new() -> Self {
        Self::from_repo(crate::agent_teams::tests::fixture())
    }
    pub(crate) fn for_provider() -> Self {
        Self::from_repo(crate::agent_teams::tests::workflow_fixture())
    }
    fn from_repo((temp, repo): (tempfile::TempDir, crate::runtime::RepoRuntime)) -> Self {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let url = format!("http://{}", server.server_addr());
        let file = temp.path().join("service.json");
        fs::write(&file,json!({"id":"native-instance-a","url":url,"pid":4242,"version":"2.4.2","password":"native-test-secret"}).to_string()).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
        }
        let state = Arc::new(Mutex::new(State {
            info: json!({"id":"ses_original","projectID":"native-project","location":{"directory":repo.authoritative_repo_root()},"time":{}}),
            active: false,
            missing: false,
            inbox: vec![],
            history: vec![],
            lifecycle: vec![],
            shells: vec![],
            requests: vec![],
            lose_ack: false,
            prompt_error: None,
            sessions: Default::default(),
            inputs: Default::default(),
            histories: Default::default(),
            lose_create_ack: false,
            instructions: Default::default(),
            instruction_put_error: None,
            lose_instruction_ack: false,
            ignore_instruction_put: false,
            role_models: Default::default(),
            models: vec![],
            model_location: None,
            lose_model_ack: false,
            model_set_error: None,
            ignore_model_set: false,
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let shared = state.clone();
        let stopping = stop.clone();
        let thread = std::thread::spawn(move || {
            while !stopping.load(Ordering::Relaxed) {
                let Some(mut request) = server.recv_timeout(Duration::from_millis(20)).unwrap()
                else {
                    continue;
                };
                let path = request.url().to_owned();
                let method = request.method().as_str().to_owned();
                let mut raw = String::new();
                request.as_reader().read_to_string(&mut raw).unwrap();
                let body = if raw.is_empty() {
                    JsonValue::Null
                } else {
                    crate::json_support::parse_value(&raw, "fixture").unwrap()
                };
                let mut state = shared.lock().unwrap();
                state
                    .requests
                    .push((method.clone(), path.clone(), body.clone()));
                if method == "GET"
                    && path == "/api/experimental/session/ses_original/log?follow=false"
                {
                    let mut stream = state
                        .lifecycle
                        .iter()
                        .map(|event| format!("data: {event}\n\n"))
                        .collect::<String>();
                    stream.push_str(&format!("data: {}\n\n",json!({"type":"log.synced","aggregateID":"ses_original","seq":state.lifecycle.len()})));
                    drop(state);
                    let header =
                        tiny_http::Header::from_bytes("Content-Type", "text/event-stream").unwrap();
                    let _ = request
                        .respond(tiny_http::Response::from_string(stream).with_header(header));
                    continue;
                }
                let (status, value) = match (method.as_str(), path.as_str()) {
                    ("GET", "/api/info") => (200, json!({"pid":4242,"version":"2.4.2"})),
                    ("GET", path) if path.starts_with("/api/agent/ait-role-") => {
                        let id = path
                            .strip_prefix("/api/agent/")
                            .unwrap()
                            .split('?')
                            .next()
                            .unwrap();
                        match state.role_models.get(id) {
                            Some(model) => (
                                200,
                                json!({"location":state.model_location.as_ref().unwrap_or(&state.info["location"]),
                                "data":{"id":id,"model":model}}),
                            ),
                            None => (404, json!({"_tag":"AgentNotFoundError"})),
                        }
                    }
                    ("GET", path) if path.starts_with("/api/model?") => (
                        200,
                        json!({"location":state.model_location.as_ref().unwrap_or(&state.info["location"]),"data":state.models}),
                    ),
                    (method, path) if path.starts_with("/api/experimental/session/") => {
                        let target = path.strip_prefix("/api/experimental/session/").unwrap();
                        let (id, operation) = target.split_once('/').unwrap_or((target, ""));
                        if (id == "ses_original" && state.missing)
                            || (id != "ses_original" && !state.sessions.contains_key(id))
                        {
                            (404, json!({"_tag":"SessionNotFoundError"}))
                        } else {
                            match (method, operation) {
                                ("GET", "instructions/entries") => (
                                    200,
                                    json!({"data":state.instructions.get(id).into_iter().flat_map(|rows|rows.iter().map(|(key,value)|json!({"key":key,"value":value}))).collect::<Vec<_>>()}),
                                ),
                                ("PUT", "instructions/entries/ait-role") => {
                                    if let Some(status) = state.instruction_put_error {
                                        (
                                            status,
                                            json!({"_tag":"ValueTooLargeError","message":"native instruction failure"}),
                                        )
                                    } else {
                                        if !state.ignore_instruction_put {
                                            state
                                                .instructions
                                                .entry(id.into())
                                                .or_default()
                                                .insert("ait-role".into(), body["value"].clone());
                                        }
                                        if state.lose_instruction_ack {
                                            drop(request);
                                            continue;
                                        }
                                        (204, JsonValue::Null)
                                    }
                                }
                                _ => (404, json!({"_tag":"NotFoundError"})),
                            }
                        }
                    }
                    ("GET", "/api/session/ses_original") if !state.missing => {
                        (200, json!({"data":state.info}))
                    }
                    ("PATCH", "/api/session/ses_original") => {
                        state.info["title"] = body["title"].clone();
                        (204, JsonValue::Null)
                    }
                    ("POST", "/api/session") => {
                        let id = body["id"].as_str().unwrap();
                        let mut info = json!({"id":id,"title":body["title"],"projectID":state.info["projectID"],"location":body["location"],"time":{}});
                        if let Some(model) = body.get("model") {
                            info["model"] = model.clone();
                        }
                        let info = state.sessions.entry(id.into()).or_insert(info).clone();
                        if state.lose_create_ack {
                            drop(request);
                            continue;
                        }
                        (200, json!({"data":info}))
                    }
                    ("GET", "/api/session/active") => (
                        200,
                        json!({"data":if state.active {json!({"ses_original":{"type":"running"}})} else {json!({})}}),
                    ),
                    ("GET", "/api/session/ses_original/inbox") => {
                        (200, json!({"data":state.inbox}))
                    }
                    ("GET", "/api/session/ses_original/message?limit=100&order=desc") => (
                        200,
                        json!({"data":state.history.iter().rev().take(100).cloned().collect::<Vec<_>>()}),
                    ),
                    ("GET", path) if path.starts_with("/api/session/ses_original/message/msg_") => {
                        let id = path
                            .strip_prefix("/api/session/ses_original/message/")
                            .unwrap();
                        match state.history.iter().find(|row| row["id"] == id) {
                            Some(row) => (200, json!({"data":row})),
                            None => (404, json!({"_tag":"MessageNotFoundError"})),
                        }
                    }
                    ("GET", path) if path.starts_with("/api/shell?") => (
                        200,
                        json!({"location":state.info["location"],"data":state.shells}),
                    ),
                    ("POST", "/api/session/ses_original/prompt") => {
                        if let Some(code) = state.prompt_error {
                            (
                                code,
                                json!({"_tag":"SkillLoadError","skill":"fixture","message":"native failure"}),
                            )
                        } else {
                            let row = state.inbox.iter().find(|row| row["id"] == body["id"]).cloned().unwrap_or_else(|| {
                                let row = json!({"id":body["id"],"type":"user","payload":{"text":body["text"]}});
                                state.inbox.push(row.clone());
                                record_event(&mut state,"session.inbox.enqueued",body["id"].as_str().unwrap());
                                row
                            });
                            if state.lose_ack {
                                drop(request);
                                continue;
                            }
                            (200, json!({"data":row}))
                        }
                    }
                    ("POST", path)
                        if path.starts_with("/api/session/") && path.ends_with("/model") =>
                    {
                        let id = path
                            .strip_prefix("/api/session/")
                            .unwrap()
                            .strip_suffix("/model")
                            .unwrap();
                        if let Some(status) = state.model_set_error {
                            (status, json!({"_tag":"ModelUnavailableError"}))
                        } else if (id == "ses_original" && state.missing)
                            || (id != "ses_original" && !state.sessions.contains_key(id))
                        {
                            (404, json!({"_tag":"SessionNotFoundError"}))
                        } else {
                            if !state.ignore_model_set {
                                if id == "ses_original" {
                                    state.info["model"] = body["model"].clone();
                                } else {
                                    state.sessions.get_mut(id).unwrap()["model"] =
                                        body["model"].clone();
                                }
                            }
                            if state.lose_model_ack {
                                drop(request);
                                continue;
                            }
                            (204, JsonValue::Null)
                        }
                    }
                    (method, path) if path.starts_with("/api/session/") => {
                        let target = path.strip_prefix("/api/session/").unwrap();
                        let (id, operation) = target.split_once('/').unwrap_or((target, ""));
                        if !state.sessions.contains_key(id) {
                            (404, json!({"_tag":"SessionNotFoundError"}))
                        } else {
                            match (method, operation) {
                                ("GET", "") => (200, json!({"data":state.sessions[id]})),
                                ("PATCH", "") => {
                                    state.sessions.get_mut(id).unwrap()["title"] =
                                        body["title"].clone();
                                    (204, JsonValue::Null)
                                }
                                ("GET", "inbox") => (
                                    200,
                                    json!({"data":state.inputs.get(id).cloned().unwrap_or_default()}),
                                ),
                                ("GET", "message?limit=100&order=desc") => (
                                    200,
                                    json!({"data":state.histories.get(id).cloned().unwrap_or_default().into_iter().rev().take(100).collect::<Vec<_>>()}),
                                ),
                                ("POST", "prompt") => {
                                    let rows = state.inputs.entry(id.into()).or_default();
                                    let row=rows.iter().find(|row|row["id"]==body["id"]).cloned().unwrap_or_else(|| {
                                    let row=json!({"id":body["id"],"type":"user","payload":{"text":body["text"]}});
                                    rows.push(row.clone()); row
                                });
                                    if state.lose_ack {
                                        drop(request);
                                        continue;
                                    }
                                    (200, json!({"data":row}))
                                }
                                _ => (404, json!({"_tag":"MessageNotFoundError"})),
                            }
                        }
                    }
                    _ => (404, json!({"_tag":"SessionNotFoundError"})),
                };
                drop(state);
                let _ = request.respond(
                    tiny_http::Response::from_string(value.to_string()).with_status_code(status),
                );
            }
        });
        Self {
            _temp: temp,
            repo,
            file,
            state,
            stop,
            thread: Some(thread),
        }
    }
    pub(crate) fn host(&self) -> OpenCodeHost {
        OpenCodeHost::for_caller(
            &self.file,
            "ses_original",
            &self.repo.authoritative_repo_root(),
        )
        .unwrap()
    }
    pub(crate) fn session(&self, host: &OpenCodeHost) -> SessionIdentity {
        SessionIdentity {
            host: host.identity(),
            session_id: "ses_original".into(),
            cwd: self.repo.authoritative_repo_root(),
        }
    }
    pub(crate) fn posts(&self) -> usize {
        self.state
            .lock()
            .unwrap()
            .requests
            .iter()
            .filter(|(m, _, _)| m == "POST")
            .count()
    }
}
pub(crate) fn configure_role_model(fixture: &Fixture, role: u32, id: &str) -> JsonValue {
    let model = json!({"providerID":"openai","id":id,"variant":"medium"});
    let mut state = fixture.state.lock().unwrap();
    state
        .role_models
        .insert(format!("ait-role-{role}"), model.clone());
    if !state
        .models
        .iter()
        .any(|row| row["providerID"] == "openai" && row["id"] == id)
    {
        state.models.push(
            json!({"providerID":"openai","id":id,"modelID":id,"enabled":true,
            "variants":[{"id":"medium","settings":{"reasoningEffort":"medium"}}]}),
        );
    }
    model
}

pub(crate) fn record_event(state: &mut State, kind: &str, id: &str) {
    let seq = state.lifecycle.len() + 1;
    state.lifecycle.push(json!({"id":format!("evt_{seq}"),"created":1,"type":kind,"durable":{"aggregateID":"ses_original","seq":seq,"version":1},"data":{"sessionID":"ses_original","inboxID":id}}));
}
impl Drop for Fixture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.thread.take().unwrap().join().unwrap();
    }
}

#[test]
fn opencode_role_instructions_replace_only_the_original_sessions_owned_entry() {
    let fixture = Fixture::for_provider();
    let host = fixture.host();
    let target = fixture.session(&host);
    let root = fixture.repo.authoritative_repo_root();
    host.create_session("ses_other", "Other role", &root, None)
        .unwrap();
    let other = SessionIdentity {
        session_id: "ses_other".into(),
        ..target.clone()
    };
    fixture
        .state
        .lock()
        .unwrap()
        .instructions
        .entry("ses_original".into())
        .or_default()
        .insert("unrelated".into(), json!({"preserve":[1,"original"]}));
    let body = "Canonical role\n'quoted' \"text\" $(no) `no`";
    host.ensure_role_instructions(&target, body).unwrap();
    host.ensure_role_instructions(&other, "Independent Reviewer body")
        .unwrap();
    host.ensure_role_instructions(&target, body).unwrap();
    assert_eq!(
        fixture
            .state
            .lock()
            .unwrap()
            .requests
            .iter()
            .filter(|(m, _, _)| m == "PUT")
            .count(),
        2
    );
    host.ensure_role_instructions(&target, "New role revision")
        .unwrap();
    let state = fixture.state.lock().unwrap();
    assert_eq!(
        state.instructions["ses_original"]["ait-role"],
        "New role revision"
    );
    assert_eq!(
        state.instructions["ses_original"]["unrelated"],
        json!({"preserve":[1,"original"]})
    );
    assert_eq!(
        state.instructions["ses_other"]["ait-role"],
        "Independent Reviewer body"
    );
    assert!(state
        .requests
        .iter()
        .all(|(m, p, _)| m != "DELETE"
            && (m != "PUT" || p.ends_with("/instructions/entries/ait-role"))));
    assert_eq!(
        state
            .requests
            .iter()
            .find(|(m, _, _)| m == "PUT")
            .unwrap()
            .2,
        json!({"value":body})
    );
}

#[test]
fn opencode_role_instruction_failures_reconcile_the_same_key_without_repeating_put() {
    let fixture = Fixture::for_provider();
    let host = fixture.host();
    let target = fixture.session(&host);
    fixture.state.lock().unwrap().instruction_put_error = Some(413);
    assert!(
        matches!(host.ensure_role_instructions(&target, "Canonical role"),
        Err(SessionError::Rejected(detail)) if detail.contains("413") && detail.contains("/instructions/entries/ait-role"))
    );
    {
        let mut state = fixture.state.lock().unwrap();
        state.instruction_put_error = None;
        state.lose_instruction_ack = true;
    }
    host.ensure_role_instructions(&target, "Canonical role")
        .unwrap();
    {
        let mut state = fixture.state.lock().unwrap();
        state.ignore_instruction_put = true;
    }
    assert!(
        matches!(host.ensure_role_instructions(&target, "Next revision"),
        Err(SessionError::Unknown(detail)) if detail.contains("entry differs") && detail.contains("no write was repeated"))
    );
    let state = fixture.state.lock().unwrap();
    assert_eq!(
        state.instructions["ses_original"]["ait-role"],
        "Canonical role"
    );
    assert_eq!(
        state.requests.iter().filter(|(m, _, _)| m == "PUT").count(),
        3
    );
    assert!(
        state
            .requests
            .iter()
            .filter(|(m, p, _)| m == "GET" && p.ends_with("/instructions/entries"))
            .count()
            >= 5
    );
    drop(state);
    assert_eq!(fixture.posts(), 0);
}

#[test]
fn opencode_native_queue_keeps_literal_input_and_separates_queued_from_reply() {
    let fixture = Fixture::for_provider();
    let mut host = fixture.host();
    let target = fixture.session(&host);
    fixture.state.lock().unwrap().active = true;
    assert_eq!(host.read_native(&target).unwrap().state, SessionState::Busy);
    let literal = "--flag; 'literal' \"quote\"\n$(printf no) `no` <message>";
    let accepted = host.prompt(&target, "msg_original", literal, None).unwrap();
    assert_eq!(accepted.native_turn_id, "msg_original");
    let state = fixture.state.lock().unwrap();
    let body = &state
        .requests
        .iter()
        .find(|(m, _, _)| m == "POST")
        .unwrap()
        .2;
    assert_eq!(
        body,
        &json!({"id":"msg_original","text":literal,"delivery":"queue"})
    );
    drop(state);
    assert_eq!(
        host.read_reply_native(&target, "msg_original")
            .unwrap()
            .state,
        TurnState::Queued
    );
    {
        let mut state = fixture.state.lock().unwrap();
        state.inbox.clear();
        state
            .history
            .push(json!({"id":"msg_original","type":"user","text":literal}));
    }
    assert_eq!(
        host.read_reply_native(&target, "msg_original")
            .unwrap()
            .state,
        TurnState::Unknown
    );
    fixture.state.lock().unwrap().history.push(json!({"id":"msg_reply","type":"assistant","time":{"completed":1},"content":[{"type":"text","text":"actual reply"}]}));
    let reply = host.read_reply_native(&target, "msg_original").unwrap();
    assert_eq!(
        (reply.state, reply.text.as_deref()),
        (TurnState::Completed, Some("actual reply"))
    );
    assert_eq!(fixture.posts(), 1);
}

#[test]
fn opencode_known_invalid_target_never_sends_or_creates() {
    let fixture = Fixture::for_provider();
    let host = fixture.host();
    let target = fixture.session(&host);
    let recorded = std::cell::Cell::new(false);
    for archived in [
        json!(0),
        json!(1),
        json!("2026-11-28T00:00:00Z"),
        json!(false),
    ] {
        fixture.state.lock().unwrap().info["time"]["archived"] = archived;
        assert!(host
            .prompt_with_receipt(&target, "msg_no", "no", None, || {
                recorded.set(true);
                Ok(())
            })
            .is_err());
        assert!(!recorded.get());
        assert!(host.prompt(&target, "msg_no", "no", None).is_err());
        assert!(host.ensure_role_instructions(&target, "no").is_err());
    }
    fixture.state.lock().unwrap().info["time"] = json!({});
    fixture.state.lock().unwrap().info["projectID"] = json!("foreign-project");
    assert!(host.prompt(&target, "msg_no", "no", None).is_err());
    assert!(host.ensure_role_instructions(&target, "no").is_err());
    fixture.state.lock().unwrap().info["projectID"] = json!("native-project");
    fixture.state.lock().unwrap().missing = true;
    assert!(host.prompt(&target, "msg_no", "no", None).is_err());
    assert!(host.ensure_role_instructions(&target, "no").is_err());
    assert_eq!(fixture.posts(), 0);
    assert!(fixture
        .state
        .lock()
        .unwrap()
        .requests
        .iter()
        .all(|(m, _, _)| m != "PUT"));
    let scope = host.scope();
    let mut registration =
        crate::json_support::parse_value(&fs::read_to_string(&fixture.file).unwrap(), "fixture")
            .unwrap();
    registration["id"] = json!("replacement-service");
    fs::write(&fixture.file, registration.to_string()).unwrap();
    assert!(OpenCodeHost::from_scope(&scope).is_err());
}

#[test]
fn opencode_contact_action_uses_native_argv_and_one_literal_json_text_value() {
    let fixture = Fixture::for_provider();
    let host = fixture.host();
    let target = fixture.session(&host);
    let action = host
        .delivery(
            &target,
            "msg_contact",
            Path::new("/official/opencode"),
            None,
        )
        .unwrap();
    let argv = action["argv"].as_array().unwrap();
    assert_eq!(argv[0], "/official/opencode");
    assert_eq!(argv[4], "POST");
    assert_eq!(argv[5], "/api/session/ses_original/prompt");
    let mut body =
        crate::json_support::parse_value(argv[7].as_str().unwrap(), "native body").unwrap();
    assert_eq!(
        body,
        json!({"id":"msg_contact","text":"<message>","delivery":"queue"})
    );
    let literal = "'quoted' \"text\"\n$(no) `no` <message>";
    body["text"] = json!(literal);
    assert_eq!(
        crate::json_support::parse_value(&body.to_string(), "round trip").unwrap()["text"],
        literal
    );
    assert_eq!(action["preflight"]["session_id"], "ses_original");
    assert!(!action.to_string().contains("native-test-secret"));
    assert_eq!(fixture.posts(), 0);
}

#[test]
fn opencode_uncertain_ack_and_native_error_retain_the_id_without_retry() {
    let fixture = Fixture::for_provider();
    let host = fixture.host();
    let target = fixture.session(&host);
    fixture.state.lock().unwrap().lose_ack = true;
    let error = host
        .prompt(&target, "msg_lost", "literal", None)
        .unwrap_err();
    assert!(matches!(error,SessionError::Unknown(ref detail) if detail.contains("msg_lost")));
    assert!(host.pending("ses_original", "msg_lost").unwrap());
    assert_eq!(fixture.posts(), 1);
    fixture.state.lock().unwrap().lose_ack = false;
    assert!(matches!(
        host.prompt(&target, "msg_lost", "changed", None),
        Err(SessionError::Rejected(_))
    ));
    assert_eq!(fixture.state.lock().unwrap().inbox.len(), 1);
    fixture.state.lock().unwrap().prompt_error = Some(502);
    let error = host
        .prompt(&target, "msg_skill", "literal", None)
        .unwrap_err();
    assert!(
        matches!(error,SessionError::Unknown(ref detail) if detail.contains("502") && detail.contains("SkillLoadError") && detail.contains("msg_skill"))
    );
    assert_eq!(fixture.posts(), 3);
}

/// This exercises this adapter against the qualified official binary. It queues
/// with resume:false and never binds an Agent or starts a model. It is separate
/// from the later original-session role/correction acceptance.
#[test]
#[ignore = "Requires the explicit qualified official binary; run once for adapter integration"]
fn opencode_official_adapter_existing_session_queue_and_archive_precheck() {
    struct OwnedServer(std::process::Child);
    impl Drop for OwnedServer {
        fn drop(&mut self) {
            #[cfg(unix)]
            unsafe {
                libc::kill(self.0.id() as i32, libc::SIGTERM);
            }
            let deadline = std::time::Instant::now() + Duration::from_secs(3);
            while self.0.try_wait().unwrap().is_none() && std::time::Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
            if self.0.try_wait().unwrap().is_none() {
                self.0.kill().unwrap();
            }
            self.0.wait().unwrap();
        }
    }
    let binary =
        std::env::var_os("AIT_TEST_OPENCODE_BINARY").expect("explicit qualified binary required");
    let (temp, repo) = crate::agent_teams::tests::fixture();
    let profile = temp.path().join("official-provider");
    for name in ["state", "data", "cache", "config", "tmp"] {
        fs::create_dir_all(profile.join(name)).unwrap();
    }
    let log = fs::File::create(profile.join("native.log")).unwrap();
    let mut command = std::process::Command::new(binary);
    command
        .args([
            "serve",
            "--service",
            "--hostname",
            "127.0.0.1",
            "--port",
            "0",
        ])
        .current_dir(repo.authoritative_repo_root())
        .env("XDG_STATE_HOME", profile.join("state"))
        .env("XDG_DATA_HOME", profile.join("data"))
        .env("XDG_CACHE_HOME", profile.join("cache"))
        .env("XDG_CONFIG_HOME", profile.join("config"))
        .env("TMPDIR", profile.join("tmp"))
        .env("OPENCODE_CONFIG_DIR", profile.join("config/opencode"))
        .env("OPENCODE_DISABLE_MODELS_FETCH", "1")
        .env("OPENCODE_DISABLE_AUTOUPDATE", "1")
        .env("OPENCODE_CONFIG_PROJECT_DISABLE", "1")
        .env("OPENCODE_DISABLE_FILEWATCHER", "1")
        .stdin(std::process::Stdio::null())
        .stdout(log.try_clone().unwrap())
        .stderr(log);
    for name in [
        "OPENCODE_CONFIG",
        "OPENCODE_CONFIG_CONTENT",
        "OPENCODE_PASSWORD",
        "OPENCODE_SERVER_PASSWORD",
        "OPENCODE_MODELS_URL",
        "OPENCODE_MODELS_PATH",
        "OPENCODE_SIMULATE",
    ] {
        command.env_remove(name);
    }
    let mut server = OwnedServer(command.spawn().unwrap());
    let file = profile.join("state/opencode/service.json");
    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    while !file.is_file() && std::time::Instant::now() < deadline {
        assert!(
            server.0.try_wait().unwrap().is_none(),
            "Owned native host failed: {}",
            fs::read_to_string(profile.join("native.log")).unwrap()
        );
        std::thread::sleep(Duration::from_millis(40));
    }
    let service = Service::read(&file).unwrap_or_else(|error| {
        panic!(
            "{error:?}: {}",
            fs::read_to_string(profile.join("native.log")).unwrap()
        )
    });
    let a = service.request("POST","/api/session",Some(&json!({"title":"Core adapter A","location":{"directory":repo.authoritative_repo_root()}}))).unwrap();
    let b = service.request("POST","/api/session",Some(&json!({"title":"Core adapter B","location":{"directory":repo.authoritative_repo_root()}}))).unwrap();
    let a_id = a["data"]["id"].as_str().unwrap();
    let b_id = b["data"]["id"].as_str().unwrap();
    let mut host = OpenCodeHost::for_caller(&file, a_id, &repo.authoritative_repo_root()).unwrap();
    let member_id = message_id().replacen("msg_", "ses_", 1);
    let root = repo.authoritative_repo_root();
    host.create_session(&member_id, "AIT native member", &root, None)
        .unwrap();
    host.create_session(&member_id, "AIT native member", &root, None)
        .unwrap();
    assert!(host
        .create_session(&member_id, "another title", &root, None)
        .is_err());
    assert_eq!(
        host.session(&member_id, &root).unwrap().unwrap()["title"],
        "AIT native member"
    );
    host.set_title(&member_id, "AIT renamed member", &root)
        .unwrap();
    host.set_title(&member_id, "AIT renamed member", &root)
        .unwrap();
    assert_eq!(
        host.session(&member_id, &root).unwrap().unwrap()["title"],
        "AIT renamed member"
    );
    let target = SessionIdentity {
        host: host.identity(),
        session_id: a_id.into(),
        cwd: repo.authoritative_repo_root(),
    };
    let entries = format!("/api/experimental/session/{a_id}/instructions/entries");
    service
        .request(
            "PUT",
            &format!("{entries}/fixture-other"),
            Some(&json!({"value":{"keep":"original"}})),
        )
        .unwrap();
    host.ensure_role_instructions(&target, "Canonical Developer role\nAGENTS.md body")
        .unwrap();
    let reviewer = SessionIdentity {
        session_id: b_id.into(),
        ..target.clone()
    };
    host.ensure_role_instructions(&reviewer, "Canonical Reviewer role\nAGENTS.md body")
        .unwrap();
    host.ensure_role_instructions(&target, "Updated Developer revision\nAGENTS.md body")
        .unwrap();
    let saved = service.request("GET", &entries, None).unwrap();
    let saved = saved["data"].as_array().unwrap();
    assert_eq!(saved.len(), 2);
    assert!(saved.iter().any(
        |entry| entry["key"] == "fixture-other" && entry["value"] == json!({"keep":"original"})
    ));
    assert_eq!(
        host.role_instruction(&entries).unwrap(),
        Some(json!("Updated Developer revision\nAGENTS.md body"))
    );
    assert_eq!(
        host.role_instruction(&format!(
            "/api/experimental/session/{b_id}/instructions/entries"
        ))
        .unwrap(),
        Some(json!("Canonical Reviewer role\nAGENTS.md body"))
    );
    let id = message_id();
    let literal = "Core adapter literal: 'quotes' \"double\"\n$(no) `no` <message>";
    assert_eq!(
        host.prompt(&target, &id, literal, Some(false))
            .unwrap()
            .native_turn_id,
        id
    );
    assert_eq!(
        host.read_reply_native(&target, &id).unwrap().state,
        TurnState::Queued
    );
    let a_inbox = service
        .request(
            "GET",
            &format!("{}/inbox", session_path(a_id).unwrap()),
            None,
        )
        .unwrap();
    let b_inbox = service
        .request(
            "GET",
            &format!("{}/inbox", session_path(b_id).unwrap()),
            None,
        )
        .unwrap();
    assert_eq!(a_inbox["data"].as_array().unwrap().len(), 1);
    assert_eq!(a_inbox["data"][0]["payload"]["text"], literal);
    assert!(b_inbox["data"].as_array().unwrap().is_empty());
    assert!(host
        .shells(a_id, &repo.authoritative_repo_root())
        .unwrap()
        .is_empty());
    service
        .request(
            "DELETE",
            &format!("{}/inbox/{id}", session_path(a_id).unwrap()),
            None,
        )
        .unwrap();
    let lifecycle = service
        .response(
            "GET",
            &format!("/api/experimental/session/{a_id}/log?follow=false"),
            None,
        )
        .unwrap()
        .text()
        .unwrap();
    let summary = lifecycle.lines().filter_map(|line|line.strip_prefix("data:")).map(|line| {
        let event = crate::json_support::parse_value(line.trim(),"native diagnostic").unwrap();
        json!({"type":event["type"],"durable":event["durable"],"aggregateID":event["aggregateID"],"seq":event["seq"],"sessionID":event["data"]["sessionID"],"inboxID":event["data"]["inboxID"]})
    }).collect::<Vec<_>>();
    // Official2.4.2 Bus defaults persist=false. It retains this watermark
    // without event payloads; never infer cancellation from that absence.
    assert!(summary.iter().all(|event| event["type"] == "log.synced"));
    assert_eq!(
        host.reconcile_input(a_id, &id).unwrap(),
        InputState::Unknown
    );
    service
        .request(
            "PATCH",
            &session_path(a_id).unwrap(),
            Some(&json!({"archived":true})),
        )
        .unwrap();
    assert!(host
        .prompt(&target, &message_id(), "must not send", Some(false))
        .is_err());
    assert!(host.messages(a_id).unwrap().is_empty());
    assert_eq!(
        service.request("GET", "/api/session/active", None).unwrap()["data"],
        json!({})
    );
    assert!(single_team_unbound(&repo));
    eprintln!("official 2.4.2 adapter: exact queue/B exclusion; original-ID message/log read preserves unknown after cancellation without retained payloads; scoped shell read; no Agent binding/model");
}

fn single_team_unbound(repo: &crate::runtime::RepoRuntime) -> bool {
    ait_core::agent_binary_db::single_team::read(&repo.binary_db_stores::<1>().local_db())
        .unwrap()
        .iter()
        .all(|a| a.session.is_empty())
}
