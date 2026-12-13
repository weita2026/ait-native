use super::*;
use crate::agent_teams::{claude_desktop, codex_delivery, contacts_caller, ContactsCaller};
use ait_core::agent_binary_db::SessionProvider;
use std::collections::BTreeMap;
use std::sync::Mutex;

pub(crate) const PM_CONV: &str = "11111111-1111-4111-8111-111111111111";
const DEV_CONV: &str = "22222222-2222-4222-8222-222222222222";
const OTHER_CONV: &str = "33333333-3333-4333-8333-333333333333";
const PROJECT: &str = "ac25f7d6-7ab2-4cd7-8cae-2204139bf93d";
const LS_ADDR: &str = "127.0.0.1:54321";
const CSRF: &str = "secret-csrf-token-never-persist";

fn path_to_file_uri(path: &Path) -> String {
    let raw = path.to_string_lossy().replace('\\', "/");
    if raw.starts_with('/') {
        format!("file://{raw}")
    } else {
        format!("file:///{raw}")
    }
}

pub(crate) struct FakeProbe {
    pub(crate) env: BTreeMap<String, String>,
    _config_dir: tempfile::TempDir,
    config_root: PathBuf,
    cwd: PathBuf,
    ancestry: Vec<u32>,
    executables: BTreeMap<u32, PathBuf>,
    conversations: Mutex<BTreeMap<String, JsonValue>>,
    titles_updated: Mutex<Vec<(String, String)>>,
    created: Mutex<Vec<(String, String, String)>>,
    next_created_id: Mutex<Option<String>>,
}

impl FakeProbe {
    pub(crate) fn new(cwd: &Path, conv_id: &str, executable: &str) -> Self {
        let mut env = BTreeMap::new();
        env.insert("ANTIGRAVITY_AGENT".into(), "1".into());
        env.insert("ANTIGRAVITY_CONVERSATION_ID".into(), conv_id.into());
        env.insert("ANTIGRAVITY_PROJECT_ID".into(), PROJECT.into());
        env.insert("ANTIGRAVITY_LS_ADDRESS".into(), LS_ADDR.into());
        env.insert("ANTIGRAVITY_CSRF_TOKEN".into(), CSRF.into());
        env.insert("ANTIGRAVITY_APP_DATA_DIR".into(), "/tmp/agy-data".into());

        let config_dir = tempfile::tempdir().unwrap();
        let config_root = config_dir.path().to_path_buf();
        let bin_dir = config_root.join("bin");
        fs::create_dir(&bin_dir).unwrap();
        fs::write(bin_dir.join("ait"), "fixture ait").unwrap();
        fs::write(
            bin_dir.join(format!(
                "ait-antigravity-sidecar{}",
                std::env::consts::EXE_SUFFIX
            )),
            "fixture sidecar",
        )
        .unwrap();
        let projects_dir = config_root.join("projects");
        fs::create_dir_all(&projects_dir).unwrap();
        fs::write(
            projects_dir.join(format!("{PROJECT}.json")),
            json!({
                "id": PROJECT,
                "name": "fixture",
                "projectResources": {
                    "resources": [{"folderUri": path_to_file_uri(cwd)}]
                }
            })
            .to_string(),
        )
        .unwrap();

        let mut executables = BTreeMap::new();
        executables.insert(100, PathBuf::from("/bin/zsh"));
        executables.insert(
            50,
            PathBuf::from("/Applications/Antigravity.app/Contents/Resources/bin/language_server"),
        );
        executables.insert(10, PathBuf::from(executable));

        let mut conversations = BTreeMap::new();
        conversations.insert(
            conv_id.into(),
            json!({
                "id": conv_id,
                "metadata": {"projectId": PROJECT},
                "annotations": {"title": "Initial Title", "archived": false},
                "state": {"runState": "RUN_STATE_RUNNING"}
            }),
        );

        Self {
            env,
            _config_dir: config_dir,
            config_root,
            cwd: cwd.to_path_buf(),
            ancestry: vec![100, 50, 10],
            executables,
            conversations: Mutex::new(conversations),
            titles_updated: Mutex::new(Vec::new()),
            created: Mutex::new(Vec::new()),
            next_created_id: Mutex::new(Some(DEV_CONV.into())),
        }
    }
}

impl GeminiProbe for FakeProbe {
    fn env(&self, key: &str) -> Option<String> {
        self.env.get(key).cloned()
    }
    fn current_exe(&self) -> Option<PathBuf> {
        Some(self.config_root.join("bin/ait"))
    }
    fn path_env(&self) -> Option<std::ffi::OsString> {
        self.env("PATH").map(std::ffi::OsString::from)
    }
    fn gemini_config_root(&self) -> Option<PathBuf> {
        Some(self.config_root.clone())
    }
    fn current_dir(&self) -> Result<PathBuf, String> {
        Ok(self.cwd.clone())
    }
    fn ancestry(&self) -> Vec<u32> {
        self.ancestry.clone()
    }
    fn executable(&self, pid: u32) -> Option<PathBuf> {
        self.executables.get(&pid).cloned()
    }
    fn get_conversation(
        &self,
        _address: &str,
        _csrf: &str,
        conversation_id: &str,
    ) -> Result<ConversationLookup, String> {
        let map = self.conversations.lock().unwrap();
        Ok(match map.get(conversation_id) {
            Some(conv) => ConversationLookup::Found(conv.clone()),
            None => ConversationLookup::Missing,
        })
    }
    fn update_title(
        &self,
        _address: &str,
        _csrf: &str,
        conversation_id: &str,
        title: &str,
    ) -> Result<(), String> {
        self.titles_updated
            .lock()
            .unwrap()
            .push((conversation_id.into(), title.into()));
        if let Some(conv) = self.conversations.lock().unwrap().get_mut(conversation_id) {
            conv["annotations"]["title"] = json!(title);
        }
        Ok(())
    }
    fn create_conversation(
        &self,
        _address: &str,
        _csrf: &str,
        project_id: &str,
        title: &str,
        prompt: &str,
    ) -> Result<String, String> {
        self.created
            .lock()
            .unwrap()
            .push((project_id.into(), title.into(), prompt.into()));
        let id = self
            .next_created_id
            .lock()
            .unwrap()
            .take()
            .ok_or_else(|| "Unexpected second create_conversation call".to_string())?;
        self.conversations.lock().unwrap().insert(
            id.clone(),
            json!({
                "id": id,
                "metadata": {"projectId": project_id},
                "annotations": {"title": title, "archived": false},
                "state": {"runState": "RUN_STATE_RUNNING"}
            }),
        );
        Ok(id)
    }
}

fn temp_repo() -> (tempfile::TempDir, RepoRuntime) {
    crate::agent_teams::tests::fixture()
}

#[test]
fn caller_verification_checks_loopback_ancestry_project_and_durable_scope() {
    let (_dir, repo) = temp_repo();
    let root = repo.authoritative_repo_root();
    let probe = FakeProbe::new(
        &root,
        PM_CONV,
        "/Applications/Antigravity.app/Contents/MacOS/Antigravity",
    );
    let verified = caller(&probe, &root).unwrap().unwrap();
    assert_eq!(verified.session, PM_CONV);
    assert_eq!(verified.project_id, PROJECT);
    assert_eq!(
        verified.scope,
        format!("antigravity\n/tmp/agy-data\n{PROJECT}")
    );
    assert!(!verified.scope.contains(LS_ADDR));
    assert!(!verified.scope.contains(CSRF));

    // Non-loopback LS address is rejected.
    let mut bad_addr = FakeProbe::new(&root, PM_CONV, "/Users/test/.local/bin/agy");
    bad_addr
        .env
        .insert("ANTIGRAVITY_LS_ADDRESS".into(), "192.168.1.5:8080".into());
    assert!(caller(&bad_addr, &root).is_err());

    // Foreign provider runtime between shell and Antigravity is rejected.
    let mut foreign = FakeProbe::new(&root, PM_CONV, "/Users/test/.local/bin/agy");
    foreign
        .executables
        .insert(50, PathBuf::from("/usr/local/bin/codex"));
    assert!(caller(&foreign, &root).is_err());

    // Archived conversation is rejected.
    let archived = FakeProbe::new(&root, PM_CONV, "/Users/test/.local/bin/agy");
    archived
        .conversations
        .lock()
        .unwrap()
        .get_mut(PM_CONV)
        .unwrap()["annotations"]["archived"] = json!(true);
    assert!(caller(&archived, &root).is_err());

    // Missing ANTIGRAVITY_AGENT=1 is rejected when conversation ID is claimed.
    let mut no_agent = FakeProbe::new(&root, PM_CONV, "/Users/test/.local/bin/agy");
    no_agent.env.remove("ANTIGRAVITY_AGENT");
    assert!(caller(&no_agent, &root).is_err());

    // Claim blocks inherited Codex/Claude markers in contacts_caller.
    assert_eq!(
        contacts_caller(|key| match key {
            "CODEX_THREAD_ID" => Some("123e4567-e89b-42d3-a456-426614174000".into()),
            "ANTIGRAVITY_CONVERSATION_ID" => Some(PM_CONV.into()),
            _ => None,
        }),
        ContactsCaller::Other
    );
}

#[test]
fn caller_rejects_missing_empty_mismatched_or_unsafe_project_placement_without_mutations() {
    let (_dir, repo) = temp_repo();
    let root = repo.authoritative_repo_root();
    let other_dir = tempfile::tempdir().unwrap();
    let project_file = |probe: &FakeProbe, id: &str| {
        probe
            .config_root
            .join("projects")
            .join(format!("{id}.json"))
    };

    // 1. Missing project JSON is rejected.
    let missing = FakeProbe::new(&root, PM_CONV, "/Users/test/.local/bin/agy");
    fs::remove_file(project_file(&missing, PROJECT)).unwrap();
    assert!(caller(&missing, &root).is_err());
    assert!(missing.titles_updated.lock().unwrap().is_empty());

    // 2. Empty resources array is rejected.
    let empty_resources = FakeProbe::new(&root, PM_CONV, "/Users/test/.local/bin/agy");
    fs::write(
        project_file(&empty_resources, PROJECT),
        json!({"id": PROJECT, "projectResources": {"resources": []}}).to_string(),
    )
    .unwrap();
    assert!(caller(&empty_resources, &root).is_err());
    assert!(empty_resources.titles_updated.lock().unwrap().is_empty());

    // 3. Mismatched folderUri (foreign repo/temp dir) is rejected before any title/sidecar/binding write.
    let mismatched = FakeProbe::new(&root, PM_CONV, "/Users/test/.local/bin/agy");
    fs::write(
        project_file(&mismatched, PROJECT),
        json!({
            "id": PROJECT,
            "projectResources": {"resources": [{"folderUri": path_to_file_uri(other_dir.path())}]}
        })
        .to_string(),
    )
    .unwrap();
    assert!(caller(&mismatched, &root).is_err());
    assert!(mismatched.titles_updated.lock().unwrap().is_empty());
    assert!(!mismatched.config_root.join("sidecars").exists());
    assert!(read_agents(&repo)
        .unwrap()
        .iter()
        .all(|agent| agent.session.is_empty()));

    // 4. Unsafe project_id (path traversal / separators) is rejected.
    for bad_id in ["../escape", "a/b", "a\\b", ".."] {
        let mut unsafe_id = FakeProbe::new(&root, PM_CONV, "/Users/test/.local/bin/agy");
        unsafe_id
            .env
            .insert("ANTIGRAVITY_PROJECT_ID".into(), bad_id.into());
        assert!(caller(&unsafe_id, &root).is_err(), "{bad_id}");
        assert!(unsafe_id.titles_updated.lock().unwrap().is_empty());
    }

    // 5. Percent-encoded matching folderUri passes.
    let spaced_parent = tempfile::tempdir().unwrap();
    let spaced_repo = spaced_parent.path().join("my repo");
    fs::create_dir(&spaced_repo).unwrap();
    let encoded_uri = format!(
        "file://{}",
        spaced_repo.to_string_lossy().replace(' ', "%20")
    );
    let spaced_probe = FakeProbe::new(&spaced_repo, PM_CONV, "/Users/test/.local/bin/agy");
    fs::write(
        project_file(&spaced_probe, PROJECT),
        json!({
            "id": PROJECT,
            "projectResources": {"resources": [{"folderUri": encoded_uri}]}
        })
        .to_string(),
    )
    .unwrap();
    assert!(caller(&spaced_probe, &spaced_repo).unwrap().is_some());
}

#[test]
fn bootstrap_acknowledge_member_creation_and_guidance_refresh_work_end_to_end() {
    check_gemini_member(2, 1);
    check_gemini_member(1, 2);
}

fn check_gemini_member(index: u32, role: u32) {
    let (_dir, repo) = temp_repo();
    let root = repo.authoritative_repo_root();
    let pm_probe = FakeProbe::new(
        &root,
        PM_CONV,
        "/Applications/Antigravity.app/Contents/MacOS/Antigravity",
    );
    let pm_caller = caller(&pm_probe, &root).unwrap().unwrap();

    // 1. Bootstrap adopts Agent 0 as Gemini PM and sets title via UpdateConversation.
    let offer = bootstrap_with_probe(&repo, &pm_caller, &pm_probe).unwrap();
    assert_eq!(offer["status"], "activation_required");
    assert_eq!(offer["provider"], "gemini");
    assert_eq!(offer["agent_index"], 0);
    assert_eq!(pm_probe.titles_updated.lock().unwrap().len(), 1);
    let token = offer["activation_token"].as_str().unwrap().to_owned();

    // 2. Acknowledge writes 0x04 into agents.bin layout 2, durable .host without secrets, and .role-loaded.
    let pm_caller_after_title = caller(&pm_probe, &root).unwrap().unwrap();
    let ack = acknowledge_with_probe(&repo, &pm_caller_after_title, &pm_probe, &token).unwrap();
    assert_eq!(ack["status"], "ready");
    assert_eq!(ack["action"], "activated");
    assert_eq!(ack["provider"], "gemini");
    assert_eq!(ack["delivery_method"], DELIVERY);

    let agents = read_agents(&repo).unwrap();
    assert_eq!(agents[0].provider, SessionProvider::Gemini);
    assert_eq!(agents[0].session, PM_CONV);
    assert_eq!(agents[0].role, Some(0));
    let raw_agents = fs::read(root.join(".ait/binary-db/agents.bin")).unwrap();
    assert_eq!(raw_agents[4 + 1], 4);
    let saved_host = fs::read_to_string(host_path(&root, 0)).unwrap();
    assert!(!saved_host.contains(CSRF));
    assert!(!saved_host.contains(LS_ADDR));

    // 3. Re-running ensure reuses current binding without rewriting offer.
    let reused = ensure_with_probe(&repo, &pm_caller_after_title, &pm_probe, 0, None).unwrap();
    assert_eq!(reused["status"], "ready");
    assert_eq!(reused["action"], "reused_current");

    // 4. Member creation calls CreateConversation once; repeat ensure returns member_pending.
    let member_created =
        ensure_with_probe(&repo, &pm_caller_after_title, &pm_probe, index, Some(role)).unwrap();
    assert_eq!(member_created["status"], "pending");
    assert_eq!(member_created["action"], "member_created");
    assert_eq!(member_created["session_id"], DEV_CONV);
    let member_token = member_created["activation_token"]
        .as_str()
        .unwrap()
        .to_owned();

    let member_retry =
        ensure_with_probe(&repo, &pm_caller_after_title, &pm_probe, index, Some(role)).unwrap();
    assert_eq!(member_retry["action"], "member_pending");
    assert_eq!(pm_probe.created.lock().unwrap().len(), 1);

    // PM cannot acknowledge its own member offer.
    assert!(
        acknowledge_with_probe(&repo, &pm_caller_after_title, &pm_probe, &member_token).is_err()
    );

    // New member conversation acknowledges and binds the requested seat.
    let mut dev_probe = FakeProbe::new(&root, DEV_CONV, "/Users/test/.local/bin/agy");
    dev_probe.conversations = Mutex::new(pm_probe.conversations.lock().unwrap().clone());
    let dev_caller = caller(&dev_probe, &root).unwrap().unwrap();
    let dev_ack = acknowledge_with_probe(&repo, &dev_caller, &dev_probe, &member_token).unwrap();
    assert_eq!(dev_ack["status"], "ready");
    assert_eq!(dev_ack["agent_index"], index);
    assert!(dev_ack["role_instructions"].as_str().is_some());

    let agents = read_agents(&repo).unwrap();
    assert_eq!(agents[index as usize].provider, SessionProvider::Gemini);
    assert_eq!(agents[index as usize].session, DEV_CONV);
    assert_eq!(agents[index as usize].role, Some(role));
    assert!(!registered(&repo).unwrap());

    // 5. PM calling ensure on bound member returns member_reload with send_message action.
    let reload = ensure_with_probe(&repo, &pm_caller_after_title, &pm_probe, index, None).unwrap();
    assert_eq!(reload["status"], "activation_required");
    assert_eq!(reload["action"], "member_reload");
    assert_eq!(reload["app_actions"][0]["tool"], "send_message");
    assert_eq!(reload["app_actions"][0]["arguments"]["Recipient"], DEV_CONV);

    // 6. Changing AGENTS.md invalidates loaded receipt and requires refresh.
    let agents_md = root.join("AGENTS.md");
    let mut text = fs::read_to_string(&agents_md).unwrap();
    text.push_str("\n<!-- changed -->\n");
    fs::write(&agents_md, text).unwrap();
    let refresh = ensure_with_probe(&repo, &pm_caller_after_title, &pm_probe, 0, None).unwrap();
    assert_eq!(refresh["status"], "activation_required");
    assert_eq!(refresh["action"], "refresh_current");
}

#[test]
fn contacts_projection_maps_run_states_and_cross_provider_delivery_matrix() {
    let (_dir, repo) = temp_repo();
    let root = repo.authoritative_repo_root();
    let app_data = tempfile::tempdir().unwrap();
    let agentapi = app_data.path().join("bin/agentapi");
    fs::create_dir_all(agentapi.parent().unwrap()).unwrap();
    fs::write(&agentapi, "#!/bin/sh\n").unwrap();
    fs::create_dir_all(root.join(".ait/team-session-bootstrap")).unwrap();
    let scope = format!("antigravity\n{}\n{PROJECT}", app_data.path().display());
    fs::write(host_path(&root, 0), &scope).unwrap();
    fs::write(host_path(&root, 2), &scope).unwrap();

    let mut members = vec![
        json!({
            "agent_index": 0,
            "name": "Newton",
            "role_title": "Project Manager",
            "provider": "gemini",
            "session_id": PM_CONV,
            "availability": "unknown",
            "host_status": "unknown"
        }),
        json!({
            "agent_index": 2,
            "name": "Maxwell",
            "role_title": "Developer",
            "provider": "gemini",
            "session_id": DEV_CONV,
            "availability": "unknown",
            "host_status": "unknown"
        }),
        json!({
            "agent_index": 3,
            "name": "Curie",
            "role_title": "Developer",
            "provider": "codex",
            "session_id": "123e4567-e89b-42d3-a456-426614174000",
            "availability": "unknown",
            "host_status": "unknown"
        }),
        json!({
            "agent_index": 4,
            "name": "Feynman",
            "role_title": "Developer",
            "provider": "claude",
            "session_id": "local_aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa",
            "availability": "unknown",
            "host_status": "unknown"
        }),
    ];

    let caller = ContactsCaller::Gemini {
        session: PM_CONV.into(),
        project_id: PROJECT.into(),
    };
    project_contacts_with_probes(
        &repo,
        &mut members,
        &caller,
        |id| match id {
            PM_CONV => Some(ConversationLookup::Found(json!({
                "id": PM_CONV,
                "annotations": {"archived": false},
                "state": {"runState": "RUN_STATE_RUNNING"}
            }))),
            DEV_CONV => Some(ConversationLookup::Found(json!({
                "id": DEV_CONV,
                "annotations": {"archived": false},
                "state": {"runState": "RUN_STATE_IDLE"}
            }))),
            _ => Some(ConversationLookup::Missing),
        },
        |_| false,
        |_, _| None,
        None,
    );
    codex_delivery::project_contacts(&mut members, &caller);
    claude_desktop::project_contacts(&repo, &mut members, &caller, || None);

    // Self gets running status and no delivery.
    assert_eq!(members[0]["availability"], "busy");
    assert_eq!(members[0]["host_status"], "running");
    assert!(members[0].get("delivery").is_none());

    // Peer Gemini member gets idle status and agentapi send-message delivery.
    assert_eq!(members[1]["availability"], "idle");
    assert_eq!(members[1]["host_status"], "idle");
    assert_eq!(members[1]["delivery"]["route"], "antigravity_agentapi_send");
    assert_eq!(
        members[1]["delivery"]["argv"],
        json!([
            agentapi.to_string_lossy().as_ref(),
            "send-message",
            DEV_CONV,
            "<message>"
        ])
    );
    assert_eq!(members[1]["delivery"]["placeholder"], "<message>");
    assert_eq!(
        members[1]["delivery"]["instructions"],
        "Replace <message> in argv with your literal message argument and execute argv directly."
    );

    // Gemini caller reaches Codex via codex_cli_queue and Claude via unavailable/bridge.
    assert_eq!(members[2]["delivery"]["route"], "codex_cli_queue");
    assert_eq!(members[3]["delivery"]["route"], "unavailable");

    // Archived and missing Gemini targets emit unavailable for both Gemini and external callers.
    for (state, lookup_val) in [
        (
            "archived",
            ConversationLookup::Found(json!({
                "id": DEV_CONV,
                "annotations": {"archived": true},
                "state": {"runState": "RUN_STATE_IDLE"}
            })),
        ),
        ("missing", ConversationLookup::Missing),
    ] {
        for caller in [
            ContactsCaller::Gemini {
                session: PM_CONV.into(),
                project_id: PROJECT.into(),
            },
            ContactsCaller::Codex("123e4567-e89b-42d3-a456-426614174000".into()),
        ] {
            let mut target = vec![json!({
                "agent_index": 2,
                "name": "Maxwell",
                "role_title": "Developer",
                "provider": "gemini",
                "session_id": DEV_CONV,
                "availability": "unknown",
                "host_status": "unknown"
            })];
            project_contacts_with_probes(
                &repo,
                &mut target,
                &caller,
                |_| Some(lookup_val.clone()),
                |_| true,
                |_, _| None,
                None,
            );
            assert_eq!(target[0]["availability"], state);
            assert_eq!(target[0]["host_status"], state);
            assert_eq!(target[0]["delivery"]["route"], "unavailable");
            assert_eq!(
                target[0]["delivery"]["detail"],
                "Target Antigravity conversation is archived or missing"
            );
        }
    }

    // Removing bin/agentapi causes Gemini peer delivery to fall back to unavailable.
    fs::remove_file(&agentapi).unwrap();
    let mut no_agentapi = vec![json!({
        "agent_index": 2,
        "name": "Maxwell",
        "role_title": "Developer",
        "provider": "gemini",
        "session_id": DEV_CONV,
        "availability": "unknown",
        "host_status": "unknown"
    })];
    project_contacts_with_probes(
        &repo,
        &mut no_agentapi,
        &caller,
        |_| {
            Some(ConversationLookup::Found(json!({
                "id": DEV_CONV,
                "annotations": {"archived": false},
                "state": {"runState": "RUN_STATE_IDLE"}
            })))
        },
        |_| false,
        |_, _| None,
        None,
    );
    assert_eq!(no_agentapi[0]["delivery"]["route"], "unavailable");

    // External caller (Codex) without a live sidecar socket sees Gemini member delivery as unavailable.
    let mut external = vec![json!({
        "agent_index": 5,
        "name": "Newton",
        "role_title": "Project Manager",
        "provider": "gemini",
        "session_id": OTHER_CONV,
        "availability": "unknown",
        "host_status": "unknown"
    })];
    project_contacts_with_probes(
        &repo,
        &mut external,
        &ContactsCaller::Codex("123e4567-e89b-42d3-a456-426614174000".into()),
        |_| None,
        |_| false,
        |_, _| None,
        None,
    );
    assert_eq!(external[0]["availability"], "unknown");
    assert_eq!(external[0]["delivery"]["route"], "unavailable");
    assert_eq!(
        external[0]["delivery"]["detail"],
        "Antigravity sidecar bridge socket is unavailable; enable Agent Teams from Antigravity Desktop or check sidecar status"
    );
}

#[test]
fn external_contacts_derive_sidecar_socket_deduplicate_health_probes_and_project_schemas() {
    let (_dir, repo) = temp_repo();
    let root = repo.authoritative_repo_root();
    let app_data = tempfile::tempdir().unwrap();
    let expected_socket = sidecar::default_socket_path(app_data.path());

    fs::create_dir_all(root.join(".ait/team-session-bootstrap")).unwrap();
    let scope = format!("antigravity\n{}\n{PROJECT}", app_data.path().display());
    fs::write(host_path(&root, 0), &scope).unwrap();
    fs::write(host_path(&root, 2), &scope).unwrap();

    let template = vec![
        json!({
            "agent_index": 0,
            "name": "Newton",
            "role_index": 0,
            "role_title": "Project Manager",
            "role_artifact_path": "docs/roles/0_Project Manager.md",
            "role_revision_index": 1,
            "session_id": PM_CONV,
            "loaded_role_revision_index": 1,
            "role_reload_status": "complete",
            "role_state": "active",
            "provider": "gemini",
            "availability": "unknown",
            "host_status": "unknown"
        }),
        json!({
            "agent_index": 2,
            "name": "Maxwell",
            "role_index": 1,
            "role_title": "Developer",
            "role_artifact_path": "docs/roles/1_Developer.md",
            "role_revision_index": 1,
            "session_id": DEV_CONV,
            "loaded_role_revision_index": 1,
            "role_reload_status": "complete",
            "role_state": "active",
            "provider": "gemini",
            "availability": "unknown",
            "host_status": "unknown"
        }),
    ];

    for caller in [
        ContactsCaller::Codex("123e4567-e89b-42d3-a456-426614174000".into()),
        ContactsCaller::Claude("local_aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa".into()),
        ContactsCaller::OpenCode("ses_123456".into()),
    ] {
        let mut healthy_members = template.clone();
        let mut probe_count = 0usize;
        project_contacts_with_sidecar(
            &repo,
            &mut healthy_members,
            &caller,
            |_| None,
            |socket| {
                assert_eq!(socket, expected_socket);
                probe_count += 1;
                true
            },
        );
        assert_eq!(probe_count, 1, "sidecar health check must be deduplicated");
        for (member, session_id) in healthy_members.iter().zip([PM_CONV, DEV_CONV]) {
            assert_eq!(member["delivery"]["route"], "antigravity_sidecar_send");
            assert_eq!(
                member["delivery"]["socket_path"],
                expected_socket.to_string_lossy().as_ref()
            );
            assert_eq!(member["delivery"]["method"], "POST");
            assert_eq!(member["delivery"]["url"], "http://localhost/send");
            assert_eq!(
                member["delivery"]["body"],
                json!({"conversation_id": session_id, "message": "<message>"})
            );
            assert_eq!(
                member["delivery"]["argv"],
                json!([
                    "curl",
                    "-sS",
                    "--fail-with-body",
                    "--unix-socket",
                    expected_socket.to_string_lossy().as_ref(),
                    "-X",
                    "POST",
                    "http://localhost/send",
                    "-H",
                    "Content-Type: application/json",
                    "--data-binary",
                    "@-"
                ])
            );
            assert_eq!(member["delivery"]["placeholder"], "<message>");
            assert_eq!(
                member["delivery"]["instructions"],
                "Replace <message> in body with your literal message text, serialize body as JSON, and pipe it to stdin of argv."
            );
        }

        // External callers populate availability/host_status from Sidecar /status and block archived/missing targets.
        let mut status_members = template.clone();
        project_contacts_with_probes(
            &repo,
            &mut status_members,
            &caller,
            |_| None,
            |_| true,
            |_, id| match id {
                PM_CONV => Some(sidecar::SidecarConversationStatus {
                    availability: "busy".into(),
                    host_status: "running".into(),
                    active: true,
                }),
                DEV_CONV => Some(sidecar::SidecarConversationStatus {
                    availability: "archived".into(),
                    host_status: "archived".into(),
                    active: false,
                }),
                _ => None,
            },
            None,
        );
        assert_eq!(status_members[0]["availability"], "busy");
        assert_eq!(status_members[0]["host_status"], "running");
        assert_eq!(
            status_members[0]["delivery"]["route"],
            "antigravity_sidecar_send"
        );
        assert_eq!(status_members[1]["availability"], "archived");
        assert_eq!(status_members[1]["host_status"], "archived");
        assert_eq!(status_members[1]["delivery"]["route"], "unavailable");
        assert_eq!(
            status_members[1]["delivery"]["detail"],
            "Target Antigravity conversation is archived or missing"
        );

        let mut missing_members = vec![template[1].clone()];
        project_contacts_with_probes(
            &repo,
            &mut missing_members,
            &caller,
            |_| None,
            |_| true,
            |_, _| {
                Some(sidecar::SidecarConversationStatus {
                    availability: "missing".into(),
                    host_status: "missing".into(),
                    active: false,
                })
            },
            None,
        );
        assert_eq!(missing_members[0]["availability"], "missing");
        assert_eq!(missing_members[0]["host_status"], "missing");
        assert_eq!(missing_members[0]["delivery"]["route"], "unavailable");

        let contacts_payload = json!({
            "status": "ok",
            "team_enabled": true,
            "authority": format!("local:{}", root.display()),
            "owner_agent_index": 0,
            "planned_seat_count": 4,
            "actual_member_count": 2,
            "bound_session_count": 2,
            "registered": true,
            "members": status_members,
            "mutated": false,
        });
        let projected = crate::cli_result::complete_native(
            Some("team.contacts"),
            Some(contacts_payload),
            0,
            None,
        );
        assert_eq!(projected.result["outcome"], "ok", "{}", projected.result);

        let mut unhealthy_members = template.clone();
        project_contacts_with_sidecar(&repo, &mut unhealthy_members, &caller, |_| None, |_| false);
        assert_eq!(unhealthy_members[0]["delivery"]["route"], "unavailable");
        let unavailable_payload = json!({
            "status": "ok",
            "team_enabled": true,
            "members": unhealthy_members,
            "mutated": false,
        });
        let projected = crate::cli_result::complete_native(
            Some("team.contacts"),
            Some(unavailable_payload),
            0,
            None,
        );
        assert_eq!(projected.result["outcome"], "ok", "{}", projected.result);
    }
}

#[test]
fn desktop_detection_and_native_result_projection_cover_all_gemini_flows() {
    let (_dir, repo) = temp_repo();
    let root = repo.authoritative_repo_root();
    let temp = tempfile::tempdir().unwrap();
    let desktop_app_data = temp.path().join("desktop-data");
    fs::create_dir_all(desktop_app_data.join("bin")).unwrap();
    fs::write(desktop_app_data.join("bin/agentapi"), "#!/bin/sh\n").unwrap();

    let mut probe = FakeProbe::new(
        &root,
        PM_CONV,
        "/Applications/Antigravity.app/Contents/MacOS/Antigravity",
    );
    probe.env.insert(
        "ANTIGRAVITY_APP_DATA_DIR".into(),
        desktop_app_data.to_string_lossy().into_owned(),
    );
    let desktop_caller = caller(&probe, &root).unwrap().unwrap();
    assert!(sidecar::is_antigravity_desktop(&desktop_caller));

    let mut cli_caller = desktop_caller.clone();
    cli_caller.executable = PathBuf::from("/usr/local/bin/antigravity-cli");
    assert!(!sidecar::is_antigravity_desktop(&cli_caller));

    let no_agentapi = temp.path().join("empty-app-data");
    fs::create_dir_all(&no_agentapi).unwrap();
    let mut missing_api_caller = desktop_caller.clone();
    missing_api_caller.app_data_dir = no_agentapi;
    assert!(!sidecar::is_antigravity_desktop(&missing_api_caller));

    // Verify native CLI result projection for ensure, acknowledge, contacts, and config.set.
    let offer = bootstrap_with_probe(&repo, &desktop_caller, &probe).unwrap();
    let ensure_projected = crate::cli_result::complete_native(
        Some("team.session.ensure"),
        Some(offer.clone()),
        0,
        None,
    );
    assert_eq!(
        ensure_projected.result["outcome"], "blocked",
        "{}",
        ensure_projected.result
    );

    let token = offer["activation_token"].as_str().unwrap().to_owned();
    let caller_after = caller(&probe, &root).unwrap().unwrap();
    let ack = acknowledge_with_probe(&repo, &caller_after, &probe, &token).unwrap();
    let ack_projected =
        crate::cli_result::complete_native(Some("team.session.acknowledge"), Some(ack), 0, None);
    assert_eq!(
        ack_projected.result["outcome"], "ok",
        "{}",
        ack_projected.result
    );

    let member_created = ensure_with_probe(&repo, &caller_after, &probe, 2, Some(1)).unwrap();
    let member_token = member_created["activation_token"]
        .as_str()
        .unwrap()
        .to_owned();
    let mut dev_probe = FakeProbe::new(&root, DEV_CONV, "/Users/test/.local/bin/agy");
    dev_probe.env.insert(
        "ANTIGRAVITY_APP_DATA_DIR".into(),
        desktop_app_data.to_string_lossy().into_owned(),
    );
    dev_probe.conversations = Mutex::new(probe.conversations.lock().unwrap().clone());
    let dev_caller = caller(&dev_probe, &root).unwrap().unwrap();
    acknowledge_with_probe(&repo, &dev_caller, &dev_probe, &member_token).unwrap();

    // Verified bound Gemini PM (role 0) and Developer (role 1) resolve their own names,
    // reject spoofing another member, and unbound Gemini sessions fall back to user_name.
    let pm_resolved = crate::reviewer_identity::ActingReviewer::resolve_for_caller(
        &repo,
        None,
        Some(&crate::agent_teams::VerifiedCaller::synthetic(
            SessionProvider::Gemini,
            caller_after.session.clone(),
        )),
    )
    .unwrap();
    assert_eq!(pm_resolved.name, sessions::current(&repo, 0).unwrap().name);
    let dev_name = sessions::current(&repo, 2).unwrap().name;
    let dev_session = crate::agent_teams::VerifiedCaller::synthetic(
        SessionProvider::Gemini,
        dev_caller.session.clone(),
    );
    assert_eq!(
        crate::reviewer_identity::ActingReviewer::resolve_for_caller(
            &repo,
            None,
            Some(&dev_session)
        )
        .unwrap()
        .name,
        dev_name
    );
    assert!(
        crate::reviewer_identity::ActingReviewer::resolve_for_caller(
            &repo,
            Some("Newton"),
            Some(&dev_session),
        )
        .unwrap_err()
        .contains("conflicts")
    );
    let mut fallback_repo = RepoRuntime::discover_from_path(&root).unwrap();
    fallback_repo
        .config
        .insert("user_name".into(), json!("Gemini Account Fallback"));
    assert_eq!(
        crate::reviewer_identity::ActingReviewer::resolve_for_caller(
            &fallback_repo,
            None,
            Some(&crate::agent_teams::VerifiedCaller::synthetic(
                SessionProvider::Gemini,
                "99999999-9999-4999-8999-999999999999",
            )),
        )
        .unwrap()
        .name,
        "Gemini Account Fallback"
    );

    let reload = ensure_with_probe(&repo, &caller_after, &probe, 2, None).unwrap();
    let reload_projected =
        crate::cli_result::complete_native(Some("team.session.ensure"), Some(reload), 0, None);
    assert_eq!(
        reload_projected.result["outcome"], "blocked",
        "{}",
        reload_projected.result
    );

    let mut config_payload = crate::config_surface::config_show(&repo).unwrap();
    let mut team_bootstrap = offer;
    team_bootstrap["sidecar"] = json!({
        "id": "ait-contacts-bridge",
        "socket_path": "/tmp/agy/sidecar_data/ait-contacts-bridge/data/bridge.sock",
        "status": "configured_pending_load"
    });
    config_payload["team_bootstrap"] = team_bootstrap;
    let config_projected =
        crate::cli_result::complete_native(Some("config.set"), Some(config_payload), 0, None);
    assert_eq!(
        config_projected.result["outcome"], "ok",
        "{}",
        config_projected.result
    );
}

#[test]
fn cross_repo_contacts_allows_verified_gemini_caller_and_blocks_cross_project_agentapi() {
    let (_dir_a, repo_a) = temp_repo();
    let root_a = repo_a.authoritative_repo_root();
    let (_dir_b, repo_b) = temp_repo();
    let root_b = repo_b.authoritative_repo_root();
    let project_b = "proj-repo-b-id";

    // Caller lives inside Antigravity Project A / Repo A with cwd also in Repo A.
    let probe_a = FakeProbe::new(&root_a, PM_CONV, "/Users/test/.local/bin/agy");
    probe_a.conversations.lock().unwrap().insert(
        DEV_CONV.into(),
        json!({
            "id": DEV_CONV,
            "metadata": {"projectId": PROJECT},
            "annotations": {"title": "Dev in Project A", "archived": false}
        }),
    );

    // Mutating/repo-scoped caller checks MUST still reject Repo B, blocking bootstrap/ensure/ack.
    let err = caller(&probe_a, &root_b).unwrap_err();
    assert!(
        err.contains("outside") || err.contains("registered folder"),
        "{err}"
    );
    assert!(verify_project_placement(&probe_a, PROJECT, &root_b).is_err());
    let caller_in_a = caller_for_contacts(&probe_a).unwrap().unwrap();
    assert_eq!(caller_in_a.session, PM_CONV);
    assert_eq!(caller_in_a.project_id, PROJECT);
    // Strict ensure and acknowledge against Repo B also fail when targeting Repo B.
    assert!(ensure_with_probe(&repo_b, &caller_in_a, &probe_a, 2, Some(1)).is_err());
    assert!(acknowledge_with_probe(&repo_b, &caller_in_a, &probe_a, &"a".repeat(64)).is_err());

    // Prepare Repo B's local hosts:
    // - Seat 0: own self conversation (if recorded in Repo B),
    // - Seat 2: same-project Gemini peer (PROJECT, should get antigravity_agentapi_send),
    // - Seat 5: cross-project Gemini peer (project_b, MUST get unavailable, never sidecar),
    // - Seat 6: Gemini peer with missing project_id in .host (MUST get unavailable),
    // - Seat 3: Codex peer, Seat 4: Claude peer.
    let app_data = tempfile::tempdir().unwrap();
    let bin = app_data.path().join("bin");
    fs::create_dir_all(&bin).unwrap();
    let agentapi = bin.join("agentapi");
    fs::write(&agentapi, "#!/bin/sh\n").unwrap();
    fs::create_dir_all(host_path(&root_b, 2).parent().unwrap()).unwrap();
    fs::write(
        host_path(&root_b, 2),
        format!("antigravity\n{}\n{PROJECT}", app_data.path().display()),
    )
    .unwrap();
    fs::write(
        host_path(&root_b, 5),
        format!("antigravity\n{}\n{project_b}", app_data.path().display()),
    )
    .unwrap();
    fs::write(
        host_path(&root_b, 6),
        format!("antigravity\n{}", app_data.path().display()),
    )
    .unwrap();

    let conv_other_proj = "44444444-4444-4444-8444-444444444444";
    let conv_no_host_proj = "55555555-5555-4555-8555-555555555555";
    let mut members = vec![
        json!({
            "agent_index": 0,
            "name": "Newton",
            "role_title": "Project Manager",
            "provider": "gemini",
            "session_id": PM_CONV,
            "availability": "unknown",
            "host_status": "unknown"
        }),
        json!({
            "agent_index": 2,
            "name": "SameProjectPeer",
            "role_title": "Developer",
            "provider": "gemini",
            "session_id": DEV_CONV,
            "availability": "unknown",
            "host_status": "unknown"
        }),
        json!({
            "agent_index": 5,
            "name": "OtherProjectPeer",
            "role_title": "Reviewer",
            "provider": "gemini",
            "session_id": conv_other_proj,
            "availability": "unknown",
            "host_status": "unknown"
        }),
        json!({
            "agent_index": 6,
            "name": "UnverifiedHostPeer",
            "role_title": "Developer",
            "provider": "gemini",
            "session_id": conv_no_host_proj,
            "availability": "unknown",
            "host_status": "unknown"
        }),
        json!({
            "agent_index": 3,
            "name": "Curie",
            "role_title": "Developer",
            "provider": "codex",
            "session_id": "123e4567-e89b-42d3-a456-426614174000",
            "availability": "unknown",
            "host_status": "unknown"
        }),
        json!({
            "agent_index": 4,
            "name": "Feynman",
            "role_title": "Developer",
            "provider": "claude",
            "session_id": "local_aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa",
            "availability": "unknown",
            "host_status": "unknown"
        }),
    ];

    let contacts_caller_val = ContactsCaller::Gemini {
        session: caller_in_a.session.clone(),
        project_id: caller_in_a.project_id.clone(),
    };
    project_contacts_with_probes(
        &repo_b,
        &mut members,
        &contacts_caller_val,
        |id| match id {
            PM_CONV => Some(ConversationLookup::Found(json!({
                "id": PM_CONV,
                "annotations": {"archived": false},
                "state": {"runState": "RUN_STATE_RUNNING"}
            }))),
            DEV_CONV => Some(ConversationLookup::Found(json!({
                "id": DEV_CONV,
                "annotations": {"archived": false},
                "state": {"runState": "RUN_STATE_IDLE"}
            }))),
            _ => Some(ConversationLookup::Found(json!({
                "id": id,
                "annotations": {"archived": false},
                "state": {"runState": "RUN_STATE_IDLE"}
            }))),
        },
        // Even if sidecar is healthy, Gemini callers must NEVER be routed via sidecar.
        |_| true,
        |_, _| None,
        Some(app_data.path()),
    );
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

    assert!(members[0].get("delivery").is_none());
    assert_eq!(members[1]["delivery"]["route"], "antigravity_agentapi_send");
    assert_eq!(members[2]["delivery"]["route"], "unavailable");
    assert!(members[2]["delivery"]["detail"]
        .as_str()
        .unwrap()
        .contains("PermissionDenied"));
    assert_ne!(members[2]["delivery"]["route"], "antigravity_sidecar_send");
    assert_eq!(members[3]["delivery"]["route"], "unavailable");
    assert_eq!(members[4]["delivery"]["route"], "codex_cli_queue");
    assert_eq!(members[5]["delivery"]["route"], "claude_cli_bridge");

    // Unverified, archived, and foreign-runtime-nested Gemini callers fail closed in caller_for_contacts.
    let mut foreign = FakeProbe::new(&root_a, PM_CONV, "/Users/test/.local/bin/agy");
    foreign
        .executables
        .insert(50, PathBuf::from("/usr/local/bin/codex"));
    assert!(caller_for_contacts(&foreign).is_err());

    let archived = FakeProbe::new(&root_a, PM_CONV, "/Users/test/.local/bin/agy");
    archived
        .conversations
        .lock()
        .unwrap()
        .get_mut(PM_CONV)
        .unwrap()["annotations"]["archived"] = json!(true);
    assert!(caller_for_contacts(&archived).is_err());

    let mut bad_agent = FakeProbe::new(&root_a, PM_CONV, "/Users/test/.local/bin/agy");
    bad_agent.env.remove("ANTIGRAVITY_AGENT");
    assert!(caller_for_contacts(&bad_agent).is_err());
}
