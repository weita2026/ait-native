use super::*;
use ait_core::agent_binary_db::single_team;
use ait_core::json_support::json;
use std::fs;

type ReadAction = Box<dyn FnOnce(&Path)>;

struct FakeHost {
    _temp: tempfile::TempDir,
    member: MemberSession,
    on_read: Option<ReadAction>,
    drift_native_host: bool,
    source: SessionIdentity,
    observation: Observation,
    capabilities: Capabilities,
    sends: Vec<String>,
    resumes: usize,
    lost_ack: bool,
    wrong_acceptance: bool,
    wrong_reply: bool,
    reply_state: TurnState,
}
impl FakeHost {
    fn new() -> Self {
        Self::new_provider(Provider::Codex)
    }
    fn new_provider(provider: Provider) -> Self {
        let (temp, repo) = crate::agent_teams::tests::workflow_fixture();
        let root = repo.authoritative_repo_root();
        let db = repo.binary_db_stores::<1>().local_db();
        let before = single_team::read(&db).unwrap();
        let executable = match provider {
            Provider::Codex => "codex",
            Provider::Claude => "claude",
            Provider::OpenCode => "opencode",
            Provider::Gemini => "agy",
        };
        single_team::assign_for_executable(
            &db,
            2,
            &before[2],
            1,
            "original",
            Path::new(executable),
        )
        .unwrap();
        let directory = crate::agent_teams::directory(&repo).unwrap();
        let row = directory["members"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["agent_index"] == 2)
            .unwrap();
        let revision = row["role_revision_index"].as_u64().unwrap() as u32;
        let source = SessionIdentity {
            host: HostIdentity {
                provider,
                scope: if provider == Provider::OpenCode {
                    "opencode\nfixture-native-host"
                } else {
                    "fixture-native-host"
                }
                .into(),
            },
            session_id: "original".into(),
            cwd: root.clone(),
        };
        let member = MemberSession::from_agent(
            2,
            &single_team::read(&db).unwrap()[2],
            revision,
            source.host.scope.clone(),
            root.clone(),
        )
        .unwrap();
        let operational = root.join(".ait/team-session-bootstrap");
        fs::create_dir_all(&operational).unwrap();
        fs::write(operational.join("agent-2.host"), &source.host.scope).unwrap();
        // The pre-existing native role-evidence format, in this isolated fixture.
        let mut receipt = json!({"repository":root,
            "version":1,"agent_index":2,"session_id":"original","role_index":1,
            "revision":revision,"artifact_path":row["role_artifact_path"],"phase":"complete"});
        if provider == Provider::OpenCode {
            use sha2::{Digest, Sha256};
            receipt["delivery_method"] = json!("opencode_native_acknowledged");
            receipt["activation_token"] = json!("a".repeat(64));
            let body = crate::agent_teams::tests::role_context(&repo, 2, 1);
            // This abstract-host fixture supplies both halves of the existing
            // evidence; actual native role handling has separate checks.
            fs::write(
                operational.join("agent-2.activation"),
                json!({
                    "version":1,"repository":root,"agent_index":2,"session_id":"original",
                    "role_index":1,"revision":revision,"phase":"complete",
                    "host_scope":source.host.scope,"token":receipt["activation_token"],
                    "role_digest":format!("{:x}",Sha256::digest(body.as_bytes()))
                })
                .to_string(),
            )
            .unwrap();
        }
        fs::write(operational.join("agent-2.role-loaded"), receipt.to_string()).unwrap();
        Self {
            _temp: temp,
            member,
            on_read: None,
            drift_native_host: false,
            observation: Observation {
                source: source.clone(),
                state: SessionState::Idle,
            },
            source,
            capabilities: Capabilities {
                read: true,
                send: true,
                read_reply: true,
                resume: true,
            },
            sends: vec![],
            resumes: 0,
            lost_ack: false,
            wrong_acceptance: false,
            wrong_reply: false,
            reply_state: TurnState::InProgress,
        }
    }
}
impl NativeSessionHost for FakeHost {
    fn identity(&self) -> HostIdentity {
        self.source.host.clone()
    }
    fn capabilities(&self) -> Capabilities {
        self.capabilities
    }
    fn read_native(&mut self, _: &SessionIdentity) -> Result<Observation, SessionError> {
        if let Some(action) = self.on_read.take() {
            action(&self.source.cwd);
        }
        if self.drift_native_host {
            self.source.host.scope = "different-native-host".into();
        }
        Ok(self.observation.clone())
    }
    fn send_native(
        &mut self,
        target: &SessionIdentity,
        text: &str,
    ) -> Result<Acceptance, SessionError> {
        self.sends.push(text.into());
        if self.lost_ack {
            return Err(SessionError::Unknown("lost native ACK".into()));
        }
        let mut source = target.clone();
        if self.wrong_acceptance {
            source.session_id = "other".into();
        }
        Ok(Acceptance {
            source,
            native_turn_id: "native-turn".into(),
        })
    }
    fn read_reply_native(
        &mut self,
        target: &SessionIdentity,
        id: &str,
    ) -> Result<Reply, SessionError> {
        Ok(Reply {
            source: target.clone(),
            native_turn_id: if self.wrong_reply {
                "other".into()
            } else {
                id.into()
            },
            state: self.reply_state,
            text: (self.reply_state == TurnState::Completed).then(|| "native reply".into()),
        })
    }
    fn resume_native(&mut self, target: &SessionIdentity) -> Result<Observation, SessionError> {
        self.resumes += 1;
        Ok(Observation {
            source: target.clone(),
            state: SessionState::Idle,
        })
    }
}

fn send(
    host: &mut FakeHost,
    target: &SessionIdentity,
    text: &str,
) -> Result<Acceptance, SessionError> {
    let member = MemberSession {
        session: target.clone(),
        ..host.member.clone()
    };
    super::send(&target.cwd, host, &member, text)
}

fn resume(host: &mut FakeHost, target: &SessionIdentity) -> Result<Observation, SessionError> {
    let member = MemberSession {
        session: target.clone(),
        ..host.member.clone()
    };
    super::resume(&target.cwd, host, &member)
}

#[test]
fn acceptance_is_not_completion_and_plain_text_is_passed_directly() {
    let mut host = FakeHost::new();
    let target = host.source.clone();
    let text = "handoff\n{plain text, no AIT envelope}";
    let accepted = send(&mut host, &target, text).unwrap();
    assert_eq!(host.sends, [text]);
    let pending = read_reply(&mut host, &target, &accepted.native_turn_id).unwrap();
    assert_eq!(pending.state, TurnState::InProgress);
    assert_eq!(pending.text, None);
    host.reply_state = TurnState::Completed;
    let reply = read_reply(&mut host, &target, &accepted.native_turn_id).unwrap();
    assert_eq!(reply.text.as_deref(), Some("native reply"));
    host.wrong_reply = true;
    assert_eq!(
        read_reply(&mut host, &target, &accepted.native_turn_id),
        Err(SessionError::IdentityMismatch)
    );
}

#[test]
fn busy_unknown_and_source_drift_never_dispatch_or_resume() {
    let mut host = FakeHost::new();
    let target = host.source.clone();
    for state in [
        SessionState::Busy,
        SessionState::NotLoaded,
        SessionState::Unknown,
        SessionState::Archived,
    ] {
        host.observation.state = state;
        assert!(send(&mut host, &target, "work").is_err());
        assert!(resume(&mut host, &target).is_err());
    }
    host.observation.state = SessionState::Idle;
    for field in 0..4 {
        let mut wrong = target.clone();
        match field {
            0 => wrong.host.provider = Provider::Claude,
            1 => wrong.host.scope = "other".into(),
            2 => wrong.session_id = "other".into(),
            _ => wrong.cwd = target.cwd.join("other"),
        }
        host.observation.source = wrong;
        assert_eq!(
            send(&mut host, &target, "work"),
            Err(SessionError::IdentityMismatch)
        );
    }
    assert!(host.sends.is_empty());
    assert_eq!(host.resumes, 0);
    host.observation.source = target.clone();
    host.observation.state = SessionState::Stopped;
    assert!(send(&mut host, &target, "work").is_err());
    assert_eq!(resume(&mut host, &target).unwrap().source, target);
    assert_eq!(host.resumes, 1);
}

#[test]
fn uncertain_ack_or_wrong_acceptance_is_unknown_without_automatic_retry() {
    let mut host = FakeHost::new();
    let target = host.source.clone();
    host.lost_ack = true;
    assert!(matches!(
        send(&mut host, &target, "once"),
        Err(SessionError::Unknown(_))
    ));
    assert_eq!(host.sends, ["once"]);
    host.lost_ack = false;
    host.wrong_acceptance = true;
    assert!(matches!(
        send(&mut host, &target, "second"),
        Err(SessionError::Unknown(_))
    ));
    assert_eq!(host.sends, ["once", "second"]);
}

#[test]
fn unsupported_and_wrong_host_do_not_call_mutating_operations() {
    let mut host = FakeHost::new();
    let mut target = host.source.clone();
    target.host.scope = "other".into();
    assert_eq!(
        send(&mut host, &target, "work"),
        Err(SessionError::IdentityMismatch)
    );
    target = host.source.clone();
    host.capabilities = Capabilities::default();
    assert_eq!(
        send(&mut host, &target, "work"),
        Err(SessionError::Unsupported {
            provider: Provider::Codex,
            operation: Operation::Send
        })
    );
    assert!(read(&mut host, &target).is_err());
    assert!(read_reply(&mut host, &target, "native-turn").is_err());
    assert!(resume(&mut host, &target).is_err());
    assert!(host.sends.is_empty());
    assert_eq!(host.resumes, 0);
    assert!(matches!(
        connect(Path::new("codex-helper")),
        Err(SessionError::UnsupportedExecutable(_))
    ));
}

#[test]
fn non_codex_executable_connect_diagnostics() {
    assert!(matches!(
        connect(Path::new("claude")),
        Err(SessionError::Unsupported {
            provider: Provider::Claude,
            operation: Operation::Connect
        })
    ));
    assert!(matches!(
        connect(Path::new("opencode")),
        Err(SessionError::Unknown(_))
    ));
}

#[test]
fn busy_queue_policy_is_scoped_to_opencode_and_keeps_member_role_authority() {
    let mut host = FakeHost::new_provider(Provider::OpenCode);
    let root = host.source.cwd.clone();
    let receipt_path = root.join(".ait/team-session-bootstrap/agent-2.role-loaded");
    host.observation.state = SessionState::Busy;
    let target = host.source.clone();
    assert!(send(&mut host, &target, "queued work").is_ok());
    assert_eq!(host.sends, ["queued work"]);
    let guidance = fs::read_to_string(root.join("AGENTS.md")).unwrap();
    fs::write(
        root.join("AGENTS.md"),
        format!("{guidance}\nUnacknowledged guidance.\n"),
    )
    .unwrap();
    assert_eq!(
        send(&mut host, &target, "stale role body"),
        Err(SessionError::AuthorityMismatch)
    );
    assert_eq!(host.sends, ["queued work"]);
    fs::write(root.join("AGENTS.md"), guidance).unwrap();
    assert_eq!(resume(&mut host, &target), Err(SessionError::Busy));
    fs::remove_file(receipt_path).unwrap();
    assert_eq!(
        send(&mut host, &target, "unloaded"),
        Err(SessionError::AuthorityMismatch)
    );
    assert_eq!(host.sends, ["queued work"]);
}

#[test]
fn stored_provider_is_retained_without_treating_the_binding_as_authentication() {
    // Provider tags are shared stored metadata. Retaining a foreign tag does
    // not authenticate it to the Codex host used by the routine test.
    let agent = ait_core::agent_binary_db::Agent {
        archived: false,
        role: Some(1),
        name: "member".into(),
        session: "original".into(),
        provider: Provider::Claude,
    };
    let mut host = FakeHost::new();
    let foreign =
        SessionIdentity::from_agent(&agent, host.identity().scope, host.source.cwd.clone())
            .unwrap();
    assert_eq!(foreign.host.provider, Provider::Claude);
    assert_eq!(
        read(&mut host, &foreign),
        Err(SessionError::IdentityMismatch)
    );
    let mut codex = agent.clone();
    codex.provider = Provider::Codex;
    let target =
        SessionIdentity::from_agent(&codex, host.identity().scope, host.source.cwd.clone())
            .unwrap();
    assert_eq!(read(&mut host, &target).unwrap().source, target);
    let mut invalid = agent;
    invalid.archived = true;
    assert!(
        SessionIdentity::from_agent(&invalid, target.host.scope.clone(), target.cwd.clone())
            .is_err()
    );
    invalid.archived = false;
    invalid.session.clear();
    assert!(SessionIdentity::from_agent(&invalid, target.host.scope, target.cwd).is_err());
}

#[test]
fn claude_stored_provider_read_retains_binding_and_authentication_boundary() {
    let agent = ait_core::agent_binary_db::Agent {
        archived: false,
        role: Some(1),
        name: "member".into(),
        session: "original".into(),
        provider: Provider::Claude,
    };
    let mut host = FakeHost::new();
    host.source.host.provider = Provider::Claude;
    host.observation.source.host.provider = Provider::Claude;
    let target =
        SessionIdentity::from_agent(&agent, host.identity().scope, host.source.cwd.clone())
            .unwrap();
    assert_eq!(target.host.provider, Provider::Claude);
    assert_eq!(read(&mut host, &target).unwrap().source, target);
    let mut wrong = target.clone();
    wrong.host.provider = Provider::Codex;
    assert_eq!(read(&mut host, &wrong), Err(SessionError::IdentityMismatch));
    let mut invalid = agent.clone();
    invalid.archived = true;
    assert!(
        SessionIdentity::from_agent(&invalid, target.host.scope.clone(), target.cwd.clone())
            .is_err()
    );
    invalid.archived = false;
    invalid.session.clear();
    assert!(SessionIdentity::from_agent(&invalid, target.host.scope, target.cwd).is_err());
}

fn mutate_member(root: &Path, mutate: impl FnOnce(&mut Vec<u8>)) {
    use ait_core::agent_binary_db::agents_file;
    use ait_core::binary_db::{BinaryDbCommandScope, BinaryDbWriteTxn};
    let repo = crate::runtime::RepoRuntime::discover_from_path(root).unwrap();
    let db = repo.binary_db_stores::<1>().local_db();
    let mut tx = BinaryDbWriteTxn::begin(&db, BinaryDbCommandScope::General).unwrap();
    let mut changed = tx.read_record(agents_file(), 2).unwrap();
    mutate(&mut changed);
    let mut rows = agents_file().layout_id().to_le_bytes().to_vec();
    for index in 0..tx.record_count(agents_file()).unwrap() {
        rows.extend(if index == 2 {
            changed.clone()
        } else {
            tx.read_record(agents_file(), index).unwrap()
        });
    }
    tx.commit_with_atomic_file_replacement(agents_file(), &rows, "member-authority-fixture")
        .unwrap();
}

#[test]
fn missing_or_wrong_member_role_revision_and_repository_never_mutate() {
    let mut host = FakeHost::new();
    let root = host.source.cwd.clone();
    for field in 0..4 {
        let mut member = host.member.clone();
        match field {
            0 => member.agent_index = 49,
            1 => member.agent_index = u32::MAX,
            2 => member.role_index = 0,
            _ => member.role_revision_index += 1,
        }
        assert_eq!(
            super::send(&root, &mut host, &member, "work"),
            Err(SessionError::AuthorityMismatch)
        );
        assert_eq!(
            super::resume(&root, &mut host, &member),
            Err(SessionError::AuthorityMismatch)
        );
    }
    let other = FakeHost::new();
    let member = host.member.clone();
    assert_eq!(
        super::send(&other.source.cwd, &mut host, &member, "work"),
        Err(SessionError::AuthorityMismatch)
    );
    assert_eq!(
        super::resume(&other.source.cwd, &mut host, &member),
        Err(SessionError::AuthorityMismatch)
    );
    mutate_member(&root, |row| row[12..16].fill(0));
    let repo = crate::runtime::RepoRuntime::discover_from_path(&root).unwrap();
    let agent = single_team::read(&repo.binary_db_stores::<1>().local_db())
        .unwrap()
        .remove(2);
    assert!(
        SessionIdentity::from_agent(&agent, member.session.host.scope.clone(), root.clone())
            .is_ok()
    );
    assert_eq!(
        MemberSession::from_agent(
            2,
            &agent,
            member.role_revision_index,
            member.session.host.scope.clone(),
            root.clone()
        ),
        Err(SessionError::AuthorityMismatch)
    );
    assert_eq!(
        read(&mut host, &member.session).unwrap().state,
        SessionState::Idle
    );
    // Manually claiming a role cannot bypass the actual entry's authority check.
    assert_eq!(
        super::send(&root, &mut host, &member, "work"),
        Err(SessionError::AuthorityMismatch)
    );
    assert_eq!(
        super::resume(&root, &mut host, &member),
        Err(SessionError::AuthorityMismatch)
    );
    assert!(host.sends.is_empty());
    assert_eq!(host.resumes, 0);
}

#[test]
fn authority_drift_during_native_preflight_is_rejected_before_send_and_resume() {
    for resume_operation in [false, true] {
        for drift in 0..6 {
            let mut host = FakeHost::new();
            let root = host.source.cwd.clone();
            let member = host.member.clone();
            host.on_read = Some(Box::new(move |root| match drift {
                0 => mutate_member(root, |row| row[12..16].fill(0)),
                1 => mutate_member(root, |row| row[1] = 3),
                2 => fs::write(
                    root.join(".ait/team-session-bootstrap/agent-2.host"),
                    "other-host",
                )
                .unwrap(),
                3 => fs::remove_file(root.join(".ait/team-session-bootstrap/agent-2.role-loaded"))
                    .unwrap(),
                4 => {
                    let repo = crate::runtime::RepoRuntime::discover_from_path(root).unwrap();
                    let db = repo.binary_db_stores::<1>().local_db();
                    let before = single_team::read(&db).unwrap();
                    single_team::assign(&db, 2, &before[2], 1, "replacement").unwrap();
                }
                _ => {
                    let repo = crate::runtime::RepoRuntime::discover_from_path(root).unwrap();
                    let path = root.join("docs/roles/1_Developer.md");
                    fs::write(
                        &path,
                        fs::read_to_string(&path).unwrap() + "\nChanged role revision.\n",
                    )
                    .unwrap();
                    let sync = ait_core::plan_sync_execution::execute_plan_sync_command_request_json(
                            &json!({"root_path":root,"repo_name":repo.repo_name(),"target":path,"local":true,
                                "plan_storage":repo.plan_binary_db_storage_request::<1>().unwrap()}).to_string()).unwrap();
                    assert_eq!(sync["status"], "ok");
                }
            }));
            if resume_operation {
                assert_eq!(
                    super::resume(&root, &mut host, &member),
                    Err(SessionError::AuthorityMismatch),
                    "drift {drift}"
                );
            } else {
                assert_eq!(
                    super::send(&root, &mut host, &member, "work"),
                    Err(SessionError::AuthorityMismatch),
                    "drift {drift}"
                );
            }
            assert!(host.sends.is_empty(), "drift {drift}");
            assert_eq!(host.resumes, 0, "drift {drift}");
        }
    }
}

#[test]
fn native_host_drift_after_preflight_never_reaches_mutating_call() {
    for resume_operation in [false, true] {
        let mut host = FakeHost::new();
        let root = host.source.cwd.clone();
        let member = host.member.clone();
        host.drift_native_host = true;
        if resume_operation {
            assert_eq!(
                super::resume(&root, &mut host, &member),
                Err(SessionError::IdentityMismatch)
            );
        } else {
            assert_eq!(
                super::send(&root, &mut host, &member, "work"),
                Err(SessionError::IdentityMismatch)
            );
        }
        assert!(host.sends.is_empty());
        assert_eq!(host.resumes, 0);
    }
}
