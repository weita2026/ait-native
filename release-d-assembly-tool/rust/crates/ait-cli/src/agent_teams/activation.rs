//! Caller cooperation never acquires the app's writer or starts a model turn.
use super::*;
use crate::team_remote::session_host::RegistrationState;
use sha2::{Digest, Sha256};

fn path(repo: &RepoRuntime) -> std::path::PathBuf {
    repo.authoritative_repo_root()
        .join(".ait/team-session-bootstrap/agent-0.activation")
}

fn read(repo: &RepoRuntime) -> Result<JsonValue, String> {
    let value = sessions::read_json(&path(repo))?;
    if value["host_scope"]
        .as_str()
        .is_some_and(|scope| scope.starts_with("opencode\n"))
    {
        return Ok(JsonValue::Null);
    }
    if !value.is_null()
        && (value["version"] != 1
            || value["repository"] != json!(repo.authoritative_repo_root())
            || value["agent_index"] != 0
            || !matches!(
                value["phase"].as_str(),
                Some("offered" | "acknowledged" | "complete")
            )
            || value["session_id"].as_str().is_none_or(str::is_empty)
            || value["token"].as_str().is_none_or(str::is_empty))
    {
        return Err("Invalid caller activation evidence; preserve it for recovery".into());
    }
    if value.get("replacement_reason").is_some() || value.get("previous_session_id").is_some() {
        let previous = value["previous_session_id"].as_str();
        if !matches!(
            value["replacement_reason"].as_str(),
            Some("archived" | "missing")
        ) || previous.is_none_or(str::is_empty)
            || value["previous_session_id"] != value["expected_agent"]["session"]
            || value["previous_session_id"] == value["session_id"]
        {
            return Err("Invalid former owner evidence; preserve it for recovery".into());
        }
    }
    if let Some(previous) = value.get("previous_host_scope") {
        if value["replacement_reason"] != "archived"
            || !previous
                .as_str()
                .zip(value["host_scope"].as_str())
                .is_some_and(|(old, current)| same_home_identity(old, current))
        {
            return Err("Invalid archived owner store evidence; preserve it for recovery".into());
        }
    }
    Ok(value)
}

pub(super) fn pending(repo: &RepoRuntime) -> Result<Option<JsonValue>, String> {
    let value = read(repo)?;
    Ok((!value.is_null() && value["phase"] != "complete").then_some(value))
}

pub(super) fn caller_session() -> Result<Option<String>, String> {
    let env = |key: &str| std::env::var(key).ok();
    if super::opencode::claimed(env) || super::gemini::claimed(env) {
        return Ok(None);
    }
    let Some(id) = std::env::var_os("CODEX_THREAD_ID") else {
        return Ok(None);
    };
    let id = id
        .into_string()
        .map_err(|_| "Invalid native caller identity")?;
    if id.is_empty() || id.trim() != id {
        return Err("Invalid native caller identity".into());
    }
    if let Some(session) = std::env::var_os("CODEX_SESSION_ID") {
        if session != std::ffi::OsStr::new(&id) {
            return Err("Native caller identities disagree; no adoption attempted".into());
        }
    }
    Ok(Some(id))
}

fn agent_state(agent: &Agent) -> JsonValue {
    json!({"name":agent.name,"session":agent.session,"role":agent.role,"archived":agent.archived})
}

fn verify_metadata(metadata: &JsonValue, saved: &JsonValue) -> Result<(), String> {
    if metadata["id"] != saved["session_id"]
        || metadata["cwd"] != saved["repository"]
        || metadata["name"] != saved["title"]
        || metadata["projectId"] != saved["project_id"]
    {
        return Err("Caller title/project readback differs; complete the listed app actions and retry acknowledgment".into());
    }
    Ok(())
}

fn verify_former_owner(
    host: &mut impl SessionHost,
    root: &Path,
    saved: &JsonValue,
) -> Result<(), String> {
    let Some(reason) = saved["replacement_reason"].as_str() else {
        return Ok(());
    };
    let id = saved["previous_session_id"]
        .as_str()
        .ok_or("Missing former owner identity")?;
    let state = host.registration_state(id, root)?;
    if matches!(
        (reason, state),
        ("archived", RegistrationState::Archived) | ("missing", RegistrationState::Missing)
    ) {
        Ok(())
    } else {
        Err(format!(
            "Former owner session {id} is no longer {reason}; repeat enable to reconcile ownership"
        ))
    }
}

fn host_path(root: &Path) -> std::path::PathBuf {
    root.join(".ait/team-session-bootstrap/agent-0.host")
}

fn same_home_identity(previous: &str, current: &str) -> bool {
    fn parse(scope: &str) -> Option<(&str, u64)> {
        let (path, identity) = scope.split_once('\n')?;
        let (device, inode) = identity.split_once(':')?;
        let parse_number = |value: &str| {
            let number = value.parse::<u64>().ok()?;
            (number.to_string() == value).then_some(number)
        };
        parse_number(device)?;
        let inode = parse_number(inode)?;
        (Path::new(path).is_absolute() && inode != 0).then_some((path, inode))
    }
    parse(previous).is_some_and(|identity| Some(identity) == parse(current))
}

fn verify_no_owner_preparation(root: &Path) -> Result<(), String> {
    let directory = root.join(".ait/team-session-bootstrap");
    for name in ["agent-0.pending", "agent-0.assignment", "agent-0.retired"] {
        match fs::symlink_metadata(directory.join(name)) {
            Ok(_) => {
                return Err(
                    "Existing owner preparation must be reconciled before re-registration".into(),
                )
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("Cannot verify owner preparation: {error}")),
        }
    }
    Ok(())
}

fn verify_unbound_caller(repo: &RepoRuntime, caller: &str) -> Result<(), String> {
    if single_team::read(&repo.binary_db_stores::<1>().local_db())
        .map_err(|error| error.to_string())?
        .iter()
        .skip(1)
        .any(|agent| {
            agent.provider == ait_core::agent_binary_db::SessionProvider::Codex
                && agent.session == caller
        })
    {
        return Err("Calling conversation belongs to another Agent; no adoption attempted".into());
    }
    Ok(())
}

pub(super) fn prepare_archived_recovery_if_needed(
    repo: &RepoRuntime,
    host: &mut impl SessionHost,
    caller: &str,
) -> Result<Option<JsonValue>, String> {
    let before = sessions::current(repo, 0)?;
    if before.provider != SessionProvider::Codex
        || before.session.is_empty()
        || before.session == caller
    {
        return Ok(None);
    }
    let Ok(original) = fs::read_to_string(host_path(&repo.authoritative_repo_root())) else {
        return Ok(None);
    };
    let scope = host.recovery_scope()?;
    if !same_home_identity(&original, &scope) {
        return Ok(None);
    }
    if original == scope
        && !matches!(
            host.registration_state(&before.session, &repo.authoritative_repo_root())?,
            RegistrationState::Archived
        )
    {
        return Ok(None);
    }
    prepare_inner(repo, host, Some(caller), ActivationEntry::ArchivedRecovery).map(Some)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ActivationEntry {
    Bootstrap,
    ExplicitEnsure,
    ArchivedRecovery,
}

pub(super) fn prepare_explicit(
    repo: &RepoRuntime,
    host: &mut impl SessionHost,
    caller: &str,
) -> Result<JsonValue, String> {
    prepare_inner(repo, host, Some(caller), ActivationEntry::ExplicitEnsure)
}

pub(super) fn prepare(
    repo: &RepoRuntime,
    host: &mut impl SessionHost,
    caller: Option<&str>,
) -> Result<JsonValue, String> {
    prepare_inner(repo, host, caller, ActivationEntry::Bootstrap)
}

fn prepare_inner(
    repo: &RepoRuntime,
    host: &mut impl SessionHost,
    caller: Option<&str>,
    entry: ActivationEntry,
) -> Result<JsonValue, String> {
    let before = sessions::current(repo, 0)?;
    if before.provider != ait_core::agent_binary_db::SessionProvider::Codex {
        return Err("Claude caller activation is unsupported; binding retained".into());
    }
    let prior = read(repo)?;
    fs::create_dir_all(path(repo).parent().unwrap()).map_err(|e| e.to_string())?;
    let Some(caller) = caller else {
        if let Some(saved) = pending(repo)? {
            return Ok(
                json!({"status":"pending","action":"caller_activation_pending",
                "session_id":saved["session_id"],"detail":"Continue activation in the recorded calling conversation",
                "work_started":false}),
            );
        }
        return sessions::ensure_with_host(repo, host, 0, Some(0));
    };
    let root = repo.authoritative_repo_root();
    let scope = host.recovery_scope()?;
    if before.archived || (!before.session.is_empty() && before.role != Some(0)) {
        return Err("Owner identity is archived or has an incompatible role".into());
    }
    let role = roles::load(repo, 0)?;
    let title = sessions::session_title(repo, &before, &role);
    verify_unbound_caller(repo, caller)?;
    if entry != ActivationEntry::Bootstrap
        && prior["phase"] == "acknowledged"
        && prior["previous_host_scope"].is_string()
        && prior["revision"] == role.revision
        && prior["title"] == title
    {
        if prior["session_id"] != caller {
            return Err(
                "Another caller activation is pending; no transfer or replacement attempted".into(),
            );
        }
        return acknowledge_with_host(repo, host, caller, prior["token"].as_str().unwrap());
    }
    let require_archived_owner = entry == ActivationEntry::ArchivedRecovery
        || (prior["phase"] != "complete" && prior["previous_host_scope"].is_string());
    let mut previous_scope = None;
    if !before.session.is_empty() {
        let original = fs::read_to_string(host_path(&root))
            .map_err(|_| "Original native host evidence missing")?;
        if original != scope || require_archived_owner {
            if entry == ActivationEntry::Bootstrap
                || before.session == caller
                || !same_home_identity(&original, &scope)
            {
                return Err("Owner belongs to another native store; binding retained".into());
            }
            previous_scope = Some(original);
        }
    }
    if let Some(saved) = pending(repo)? {
        if saved["session_id"] != caller || saved["host_scope"] != scope {
            return Err(
                "Another caller activation is pending; no transfer or replacement attempted".into(),
            );
        }
        if saved["phase"] == "acknowledged"
            && saved["revision"] == role.revision
            && saved["title"] == title
        {
            return acknowledge_with_host(repo, host, caller, saved["token"].as_str().unwrap());
        }
        if saved["previous_host_scope"].as_str() != previous_scope.as_deref() {
            return Err("Original native host evidence changed during activation".into());
        }
        if (saved["phase"] == "offered" || previous_scope.is_some())
            && saved["expected_agent"] != agent_state(&before)
        {
            return Err("Owner changed during caller activation; no binding changed".into());
        }
    }
    let replacement_reason = if previous_scope.is_some() {
        verify_no_owner_preparation(&root)?;
        host.verify_archived_owner(&before.session, &root)?;
        Some("archived")
    } else if !before.session.is_empty() && before.session != caller {
        match host.registration_state(&before.session, &root)? {
            RegistrationState::Available(metadata) => {
                let project = host.activation_project(&root)?;
                let loaded = sessions::receipt_matches(
                    &sessions::loaded_receipt(&root, 0)?,
                    &before,
                    0,
                    &role,
                );
                return Ok(
                    json!({"status":if loaded && metadata["name"]==title && metadata["projectId"]==project {"ready"} else {"pending"},
                    "action":"existing_owner","caller_adopted":false,"condition":"A different owner conversation is already bound; continue there. No transfer was attempted.",
                    "agent_index":0,"session_id":before.session,"title":title,"project_id":project,
                    "role_revision_index":role.revision,"role_reload_status":if loaded{"complete"}else{"pending"},
                    "host_status":metadata["status"]["type"],"work_started":false}),
                );
            }
            RegistrationState::Archived => Some("archived"),
            RegistrationState::Missing => Some("missing"),
        }
    } else {
        None
    };
    if previous_scope.is_none()
        && replacement_reason.is_some()
        && ["agent-0.pending", "agent-0.assignment"]
            .iter()
            .any(|name| root.join(".ait/team-session-bootstrap").join(name).exists())
    {
        return Err("Existing owner preparation must be reconciled before re-registration".into());
    }
    if before.session.is_empty()
        && ["agent-0.pending", "agent-0.assignment", "agent-0.retired"]
            .iter()
            .any(|name| root.join(".ait/team-session-bootstrap").join(name).exists())
    {
        return Err("Existing owner preparation must be reconciled before caller adoption".into());
    }
    let metadata = host.activation_metadata(caller, &root)?;
    let project = host.activation_project(&root)?;
    let loaded = before.session == caller
        && sessions::receipt_matches(&sessions::loaded_receipt(&root, 0)?, &before, 0, &role);
    sessions::verify(repo, 0, &before, &role)?;
    if loaded && metadata["name"] == title && metadata["projectId"] == project {
        return Ok(
            json!({"status":"ready","action":"reused_current","agent_index":0,
            "session_id":caller,"title":title,"project_id":project,"role_revision_index":role.revision,
            "role_reload_status":"complete","work_started":false}),
        );
    }
    let mut saved = json!({"version":1,"repository":root,"agent_index":0,"session_id":caller,
        "expected_agent":agent_state(&before),"host_scope":scope,"role_index":0,
        "revision":role.revision,"role_digest":format!("{:x}",Sha256::digest(role.body.as_bytes())),
        "title":title,"project_id":project,"role_delivery_required":!loaded,"phase":"offered"});
    if let Some(reason) = replacement_reason {
        saved["previous_session_id"] = json!(before.session);
        saved["replacement_reason"] = json!(reason);
    }
    if let Some(previous_scope) = previous_scope {
        saved["previous_host_scope"] = json!(previous_scope);
    }
    let token = format!("{:x}", Sha256::digest(saved.to_string().as_bytes()));
    saved["token"] = json!(token);
    let repeat = prior == saved;
    fence(&path(repo), &saved.to_string())?;
    if metadata["projectId"] != project {
        host.set_activation_project(caller, &root, &project)?;
        sessions::verify(repo, 0, &before, &role)?;
    }
    let mut actions = Vec::new();
    if metadata["name"] != title {
        actions.push(json!({"tool":"mcp__codex_app__set_thread_title","arguments":{"threadId":caller,"title":title}}));
    }
    let acknowledgment = format!("ait team session acknowledge --activation {token}");
    let instructions = format!("Continue Agent Teams activation in this same conversation. {} Execute the listed app-tool actions, then run `{acknowledgment}` from {} to acknowledge receipt and verify title/project/binding. Do not start work or another conversation. Report activation complete only after native acknowledgment returns ready.",
        if loaded {"The current role is already acknowledged; retain applicable guidance in context. Recover missing guidance after compaction."} else if repeat {"Reuse the complete role and AGENTS.md supplied by the preceding offer. Fetch role_artifact_path and repository AGENTS.md only if their complete content is missing from context, including after compaction; this exact retry does not repeat the unchanged delivery."} else {"Apply the complete role_instructions below without fetching the same files again before acknowledging."}, root.display());
    Ok(
        json!({"status":"activation_required","action":"activate_current","agent_index":0,
        "session_id":caller,"title":title,"project_id":project,"role_revision_index":role.revision,
        "previous_session_id":saved["previous_session_id"],"replacement_reason":saved["replacement_reason"],
        "role_artifact_path":role.path,"role_reload_status":if loaded{"complete"}else{"pending"},
        "activation_token":token,"instructions":instructions,"app_actions":actions,
        "role_instructions":if !loaded && !repeat {Some(sessions::context(repo,0,&role)?)}else{None},
        "acknowledgment_command":acknowledgment,"work_started":false}),
    )
}

pub(super) fn acknowledge_with_host(
    repo: &RepoRuntime,
    host: &mut impl SessionHost,
    caller: &str,
    token: &str,
) -> Result<JsonValue, String> {
    let mut saved = read(repo)?;
    if saved.is_null() || saved["session_id"] != caller || saved["token"] != token {
        return Err(
            "Activation acknowledgment does not match this calling conversation and offer".into(),
        );
    }
    let root = repo.authoritative_repo_root();
    let scope = host.recovery_scope()?;
    if saved["host_scope"] != scope {
        return Err("Native caller store changed; acknowledgment refused".into());
    }
    let role = roles::load(repo, 0)?;
    if saved["revision"] != role.revision
        || saved["role_digest"] != format!("{:x}", Sha256::digest(role.body.as_bytes()))
        || fs::read_to_string(root.join(&role.path)).map_err(|e| e.to_string())? != role.body
    {
        return Err(
            "Role changed after delivery; run explicit team session ensure --agent 0 in the original conversation to receive the current role".into(),
        );
    }
    let before = sessions::current(repo, 0)?;
    if before.provider != ait_core::agent_binary_db::SessionProvider::Codex {
        return Err("Claude caller acknowledgment is unsupported; binding retained".into());
    }
    if saved["title"] != sessions::session_title(repo, &before, &role) {
        return Err("Activation title differs from the authoritative repository name; run explicit team session ensure --agent 0 in the original conversation to reconcile it".into());
    }
    let already_bound = !before.archived && before.session == caller && before.role == Some(0);
    if saved["expected_agent"] != agent_state(&before)
        && !(saved["phase"] != "offered"
            && already_bound
            && saved["expected_agent"]["name"] == before.name)
    {
        return Err("Owner changed after role delivery; acknowledgment refused".into());
    }
    let previous_scope = saved["previous_host_scope"].as_str();
    if let Some(previous_scope) = previous_scope {
        verify_unbound_caller(repo, caller)?;
        verify_no_owner_preparation(&root)?;
        let original = fs::read_to_string(host_path(&root))
            .map_err(|_| "Original native host evidence missing")?;
        let valid = match saved["phase"].as_str() {
            Some("complete") => already_bound && original == scope,
            Some("acknowledged") if already_bound => {
                original == previous_scope || original == scope
            }
            _ => !already_bound && original == previous_scope,
        };
        if !valid {
            return Err("Original native host evidence changed; acknowledgment refused".into());
        }
    }
    verify_metadata(&host.activation_metadata(caller, &root)?, &saved)?;
    if host.activation_project(&root)? != saved["project_id"] {
        return Err("Native project changed; run explicit team session ensure --agent 0 in the original conversation before acknowledging".into());
    }
    if !already_bound {
        if previous_scope.is_some() {
            host.verify_archived_owner(&before.session, &root)?;
        } else {
            verify_former_owner(host, &root, &saved)?;
        }
    }
    sessions::verify(repo, 0, &before, &role)?;
    let recovering_archived_owner = previous_scope.is_some();
    let mut loaded = sessions::loaded_record(&root, 0, caller, &role);
    loaded["delivery_method"] = json!("caller_acknowledged");
    loaded["activation_token"] = json!(token);
    let receipt_present =
        recovering_archived_owner && sessions::loaded_receipt(&root, 0)? == loaded;
    if recovering_archived_owner && saved["phase"] == "complete" {
        if !receipt_present {
            return Err("Completed owner activation has no matching role receipt".into());
        }
        return Ok(acknowledged_result(&saved, caller, role.revision));
    }
    // This journal records explicit caller receipt, never private-host injection.
    // A retry can finish the CAS/receipt steps without repeating the role body.
    saved["phase"] = json!("acknowledged");
    fence(&path(repo), &saved.to_string())?;
    let host_path = host_path(&root);
    if !recovering_archived_owner {
        fence(&host_path, &scope)?;
    }
    if !recovering_archived_owner || !already_bound {
        single_team::assign(
            &repo.binary_db_stores::<1>().local_db(),
            0,
            &before,
            0,
            caller,
        )
        .map_err(|error| error.to_string())?;
    }
    if recovering_archived_owner
        && fs::read_to_string(&host_path).map_err(|error| error.to_string())? != scope
    {
        // Keep the old fence until the Agent assignment is authoritative.
        fence(&host_path, &scope)?;
    }
    let mut expected = before;
    expected.session = caller.into();
    expected.role = Some(0);
    sessions::verify(repo, 0, &expected, &role)?;
    verify_metadata(&host.activation_metadata(caller, &root)?, &saved)?;
    if !receipt_present {
        fence(&sessions::loaded_path(&root, 0), &loaded.to_string())?;
    }
    saved["phase"] = json!("complete");
    fence(&path(repo), &saved.to_string())?;
    Ok(acknowledged_result(&saved, caller, role.revision))
}

fn acknowledged_result(saved: &JsonValue, caller: &str, revision: u32) -> JsonValue {
    json!({"status":"ready","action":"activated_current","agent_index":0,"session_id":caller,
        "previous_session_id":saved["previous_session_id"],"replacement_reason":saved["replacement_reason"],
        "title":saved["title"],"project_id":saved["project_id"],"role_revision_index":revision,
        "role_reload_status":"complete","delivery_method":"caller_acknowledged","work_started":false})
}
