//! Agent Teams uses local Agent bindings and numbered role Plans. No scheduler.
use crate::runtime::RepoRuntime;
use crate::team_remote::bootstrap::{fence, operation_lock};
use crate::team_remote::session_host::{CodexSessionHost, SessionHost};
use ait_core::agent_binary_db::{single_team, Agent, SessionProvider};
use ait_core::json_support::{json, JsonValue};
use std::{fs, path::Path};
mod activation;
mod claude_desktop;
mod codex_delivery;
pub mod gemini;
mod native_authority;
pub(crate) use native_authority::with_native_member_authority;
mod opencode;
mod roles;
mod sessions;
#[cfg(test)]
pub(crate) mod tests;

pub fn enabled(repo: &RepoRuntime) -> bool {
    repo.config.get("agent_teams").and_then(JsonValue::as_bool) == Some(true)
}
pub fn registered(repo: &RepoRuntime) -> Result<bool, String> {
    crate::team_remote::lookup::has_registration(repo)
}
pub(crate) struct VerifiedCaller {
    pub provider: SessionProvider,
    pub session_id: String,
    opencode: Option<opencode::Caller>,
}

impl VerifiedCaller {
    #[cfg(test)]
    pub(crate) fn synthetic(provider: SessionProvider, session_id: impl Into<String>) -> Self {
        Self {
            provider,
            session_id: session_id.into(),
            opencode: None,
        }
    }

    pub(crate) fn verify_bound_seat(
        &self,
        repo: &RepoRuntime,
        index: u32,
        agent: &Agent,
    ) -> Result<(), String> {
        if let Some(caller) = self.opencode.as_ref() {
            opencode::verify_bound_caller(repo, caller, index, agent)?;
        }
        Ok(())
    }
}

fn resolve_provider_caller<E, O, G, C, X>(
    env: E,
    root: &Path,
    opencode_caller: O,
    gemini_caller: G,
    claude_caller: C,
    codex_caller: X,
) -> Result<Option<VerifiedCaller>, String>
where
    E: Fn(&str) -> Option<String>,
    O: FnOnce(&Path) -> Result<Option<opencode::Caller>, String>,
    G: FnOnce(&Path) -> Result<Option<String>, String>,
    C: FnOnce(&Path) -> Result<Option<String>, String>,
    X: FnOnce() -> Result<Option<String>, String>,
{
    // Claimed OpenCode and Gemini contexts fail closed before Codex markers are
    // ever inspected, so inherited CODEX_THREAD_ID can never be borrowed.
    if opencode::claimed(&env) {
        let caller = opencode_caller(root)?.ok_or("Native OpenCode caller is unknown")?;
        return Ok(Some(VerifiedCaller {
            provider: SessionProvider::OpenCode,
            session_id: caller.session.clone(),
            opencode: Some(caller),
        }));
    }
    if gemini::claimed(&env) {
        let session_id = gemini_caller(root)?.ok_or("Native Gemini caller is unknown")?;
        return Ok(Some(VerifiedCaller {
            provider: SessionProvider::Gemini,
            session_id,
            opencode: None,
        }));
    }
    if let Some(session_id) = claude_caller(root)? {
        return Ok(Some(VerifiedCaller {
            provider: SessionProvider::Claude,
            session_id,
            opencode: None,
        }));
    }
    Ok(codex_caller()?.map(|session_id| VerifiedCaller {
        provider: SessionProvider::Codex,
        session_id,
        opencode: None,
    }))
}

pub(crate) fn verified_caller_for_repo(
    repo: &RepoRuntime,
) -> Result<Option<VerifiedCaller>, String> {
    let root = repo.authoritative_repo_root();
    resolve_provider_caller(
        |key| std::env::var(key).ok(),
        &root,
        opencode::system_caller,
        |root| Ok(gemini::system_caller(root)?.map(|caller| caller.session)),
        |root| Ok(claude_desktop::system_caller(root)?.map(|caller| caller.host_session)),
        activation::caller_session,
    )
}

pub(crate) fn opencode_reviewer_role_present(repo: &RepoRuntime) -> bool {
    if !opencode::claimed(|key| std::env::var(key).ok()) {
        return false;
    }
    opencode::system_caller(&repo.authoritative_repo_root())
        .ok()
        .flatten()
        .and_then(|caller| {
            opencode::calling_actor_name(repo, &caller, None, true)
                .ok()
                .flatten()
        })
        .is_some()
}
pub(crate) fn opencode_host_for_caller(
) -> Result<crate::team_remote::opencode_host::OpenCodeHost, String> {
    let root = RepoRuntime::discover()?.authoritative_repo_root();
    opencode::system_caller(&root)?
        .map(|caller| caller.host)
        .ok_or("No verified native OpenCode caller".into())
}
fn synchronize_assets(repo: &RepoRuntime) -> Result<JsonValue, String> {
    synchronize_assets_with_resource(repo, &crate::team_template_resources::RESOURCE)
}

/// Profile deployment reconciles shipped documents, never provider sessions.
pub(crate) fn deploy_industry_assets(repo: &RepoRuntime) -> Result<(), String> {
    let (_op, _lock) = operation_lock(&repo.authoritative_repo_root())?;
    crate::industry_profile::validate_profile_paths(&repo.authoritative_repo_root())?;
    let result = synchronize_assets(repo)?;
    if result["status"] != "ready" {
        return Err("Industry documents were preserved; reconcile customized role defaults before selection".into());
    }
    Ok(())
}

/// Reuse bound members; prepare only missing profile roles through native ensure.
/// This deliberately does not enable Teams, bootstrap Newton or reload active sessions.
pub(crate) fn deploy_industry_sessions(repo: &RepoRuntime, required: &JsonValue) -> JsonValue {
    let result = (|| {
        let _lease = crate::config_surface::lock_root_config(repo, true)?;
        let repo = RepoRuntime::discover_from_path(&repo.authoritative_repo_root())?;
        let (_op, _lock) = operation_lock(&repo.authoritative_repo_root())?;
        if !enabled(&repo) || crate::industry_profile::summary(&repo)?["starter_roles"] != *required
        {
            return Err("Industry selection advanced during deployment; inspect config show before retrying".to_string());
        }
        Ok(deploy_industry_sessions_with(
            &repo,
            required,
            |repo, seat, role| {
                ensure_locked(repo,seat,role).unwrap_or_else(|detail|
                json!({"status":"pending","agent_index":seat,"role_index":role,"detail":detail,"work_started":false}))
            },
        ))
    })();
    result.unwrap_or_else(
        |detail: String| json!({"status":"pending","detail":detail,"work_started":false}),
    )
}

fn deploy_industry_sessions_with(
    repo: &RepoRuntime,
    required: &JsonValue,
    mut prepare: impl FnMut(&RepoRuntime, u32, Option<u32>) -> JsonValue,
) -> JsonValue {
    let result = (|| {
        let mut agents = single_team::read(&repo.binary_db_stores::<1>().local_db())
            .map_err(|e| e.to_string())?;
        let known = roles::paths(&repo.authoritative_repo_root())?;
        let mut seats = Vec::new();
        for role in required
            .as_array()
            .ok_or("Industry starter roles must be an array")?
        {
            let index = role["role_index"].as_u64().ok_or("Invalid industry role")? as u32;
            let expected = role["filename"]
                .as_str()
                .ok_or("Missing industry role filename")?;
            if known.get(&index).is_none_or(|(path, _)| {
                Path::new(path).file_name().and_then(|name| name.to_str()) != Some(expected)
            }) {
                seats.push(json!({"status":"pending","role_index":index,
                    "detail":"Role index is missing or occupied by a project role; preserve it and append a new role ID in the effective profile","work_started":false}));
                continue;
            }
            if let Some((seat, agent)) = agents.iter().enumerate().find(|(_, agent)| {
                !agent.archived && !agent.session.is_empty() && agent.role == Some(index)
            }) {
                seats.push(
                    json!({"status":"ready","action":"preserved","agent_index":seat,
                    "role_index":index,"session_id":agent.session,"work_started":false}),
                );
                continue;
            }
            let seat = if index == 2 {
                agents
                    .get(1)
                    .filter(|agent| agent.session.is_empty() && !agent.archived)
                    .map(|_| 1)
            } else {
                agents
                    .iter()
                    .enumerate()
                    .skip(2)
                    .find(|(_, agent)| {
                        !agent.archived && agent.session.is_empty() && agent.role.is_none()
                    })
                    .map(|(seat, _)| seat)
            };
            let Some(seat) = seat else {
                seats.push(json!({"status":"pending","role_index":index,
                    "detail":"No vacant native seat; preserve existing bindings","work_started":false}));
                continue;
            };
            // Reserve it for this pass even when native activation is pending.
            agents[seat].role = Some(index);
            seats.push(prepare(repo, seat as u32, Some(index)));
        }
        let pending = seats
            .iter()
            .any(|seat| !matches!(seat["status"].as_str(), Some("ready" | "preserved")));
        Ok(
            json!({"status":if pending {"pending"} else {"ready"},"seats":seats,"work_started":false}),
        )
    })();
    result.unwrap_or_else(
        |detail: String| json!({"status":"pending","detail":detail,"work_started":false}),
    )
}
fn synchronize_assets_with_resource(
    repo: &RepoRuntime,
    resource: &crate::team_template_resources::Resource<'_>,
) -> Result<JsonValue, String> {
    let templates = resource.get()?;
    let before = single_team::read(&repo.binary_db_stores::<1>().local_db())
        .map_err(|e| e.to_string())?
        .len();
    single_team::pristine::ensure_pool(&repo.binary_db_stores::<1>().local_db(), &templates.pool)
        .map_err(|e| e.to_string())?;
    let roles = roles::initialize(repo)?;
    let count = single_team::ROSTER.len();
    Ok(
        json!({"status":roles["status"],"contacts":{"status":"ready","entry_count":count,"added_count":count-before},"roles":roles}),
    )
}
fn ensure_assets_synchronized(repo: &RepoRuntime) -> Result<JsonValue, String> {
    let agents =
        single_team::read(&repo.binary_db_stores::<1>().local_db()).map_err(|e| e.to_string())?;
    let has_bound = agents.iter().any(|agent| !agent.session.is_empty());
    let configured = if has_bound {
        roles::role_configured(repo, 0)?
    } else {
        !agents.is_empty() && roles::baseline_roles_configured(repo)?
    };
    if configured {
        return Ok(json!({
            "status": "ready",
            "contacts": {"status": "ready", "entry_count": agents.len(), "added_count": 0},
            "roles": {"status": "ready", "roles": [], "conflicts": []}
        }));
    }
    synchronize_assets(repo)
}
pub fn bootstrap(repo: &RepoRuntime) -> JsonValue {
    bootstrap_with(repo, None)
}
fn run_gemini_bootstrap(
    repo: &RepoRuntime,
    caller: &gemini::Caller,
    test_override: Option<(&dyn gemini::GeminiProbe, Option<&Path>)>,
    synchronization: JsonValue,
) -> Result<JsonValue, String> {
    let mut result = match preserve_session_state(repo, &Owner::Gemini(caller))? {
        Some(result) => result,
        None => match test_override {
            Some((probe, _)) => gemini::bootstrap_with_probe(repo, caller, probe)?,
            None => gemini::bootstrap(repo, caller)?,
        },
    };
    result["session_readiness"] = result["status"].clone();
    result["synchronization"] = synchronization;
    let sidecar = match test_override {
        Some((probe, sidecar_home)) => {
            gemini::sidecar::setup_for_caller_in_home(caller, sidecar_home, probe)
        }
        None => gemini::sidecar::setup_for_caller(caller),
    };
    if let Some(sidecar) = sidecar {
        result["sidecar"] = sidecar;
    }
    Ok(result)
}
pub(crate) fn bootstrap_with(
    repo: &RepoRuntime,
    gemini_override: Option<(&gemini::Caller, &dyn gemini::GeminiProbe, Option<&Path>)>,
) -> JsonValue {
    let result = (|| {
        let _lease = crate::config_surface::lock_root_config(repo, true)?;
        let repo = RepoRuntime::discover_from_path(&repo.authoritative_repo_root())?;
        let (_op, _lock) = operation_lock(&repo.authoritative_repo_root())?;
        let synchronization = ensure_assets_synchronized(&repo)?;
        if !enabled(&repo) {
            return Ok(
                json!({"status":"disabled","synchronization":synchronization,"session_readiness":"disabled","work_started":false}),
            );
        }
        if let Some((caller, probe, sidecar_home)) = gemini_override {
            return run_gemini_bootstrap(
                &repo,
                caller,
                Some((probe, sidecar_home)),
                synchronization,
            );
        }
        if let Some(caller) = opencode::system_caller(&repo.authoritative_repo_root())? {
            let mut result = match preserve_session_state(&repo, &Owner::OpenCode)? {
                Some(result) => result,
                None => opencode::bootstrap(&repo, &caller)?,
            };
            result["synchronization"] = synchronization;
            return Ok(result);
        }
        if let Some(caller) = gemini::system_caller(&repo.authoritative_repo_root())? {
            return run_gemini_bootstrap(&repo, &caller, None, synchronization);
        }
        let caller = claude_desktop::system_caller(&repo.authoritative_repo_root());
        let owner = match &caller {
            Ok(Some(caller)) => Owner::Claude(caller),
            Ok(None) => Owner::Codex,
            Err(_) => Owner::Any,
        };
        if let Some(mut preserved) = preserve_session_state(&repo, &owner)? {
            preserved["synchronization"] = synchronization;
            return Ok(preserved);
        }
        let result = match caller {
            Ok(Some(caller)) => claude_desktop::bootstrap(&repo, &caller),
            Ok(None) => codex_pm_seat(&repo).and_then(|()| {
                activation::caller_session().and_then(|caller| {
                    let mut host = CodexSessionHost::connect()?;
                    activation::prepare(&repo, &mut host, caller.as_deref())
                })
            }),
            Err(error) => Err(error),
        };
        let mut result = result.unwrap_or_else(|error| activation_failure(&repo, error));
        result["session_readiness"] = result["status"].clone();
        result["synchronization"] = synchronization;
        Ok(result)
    })();
    result.unwrap_or_else(|e: String| activation_failure(repo, e))
}

/// Whose Agents init/enable counts. Each provider registers its own PM only
/// while it has no bound Agent; inconsistent Claude evidence counts everyone.
enum Owner<'a> {
    Any,
    Codex,
    OpenCode,
    Claude(&'a claude_desktop::DesktopCaller),
    Gemini(&'a gemini::Caller),
}
impl Owner<'_> {
    fn counts(&self, agent: &Agent) -> bool {
        !agent.session.is_empty()
            && match self {
                Owner::Any => true,
                Owner::Codex => agent.provider == SessionProvider::Codex,
                Owner::OpenCode => agent.provider == SessionProvider::OpenCode,
                Owner::Claude(_) => agent.provider == SessionProvider::Claude,
                Owner::Gemini(_) => agent.provider == SessionProvider::Gemini,
            }
    }
}

/// Codex registers its PM only as Agent 0, so a foreign-bound Agent 0 blocks it.
fn codex_pm_seat(repo: &RepoRuntime) -> Result<(), String> {
    let agents = single_team::read(&repo.binary_db_stores::<1>().local_db())
        .map_err(|error| error.to_string())?;
    match agents.first() {
        Some(agent) if !agent.session.is_empty() && agent.provider != SessionProvider::Codex => {
            let owner = match agent.provider {
                SessionProvider::Claude => "Claude",
                SessionProvider::OpenCode => "OpenCode",
                SessionProvider::Gemini => "Gemini",
                SessionProvider::Codex => "Codex",
            };
            Err(format!(
                "Agent 0 ({}) belongs to {owner}, and Codex registers its PM only as Agent 0; no Codex PM was registered and foreign bindings are unchanged",
                agent.name
            ))
        }
        _ if opencode::held(repo, 0)? => {
            Err("An OpenCode activation holds Agent 0; continue it in its original session".into())
        }
        _ if gemini::held(repo, &agents, 0)? => Err(
            "A Gemini activation holds Agent 0; continue it in its original conversation".into(),
        ),
        _ => Ok(()),
    }
}

/// Init/config synchronize assets, but the owner's existing bindings and
/// unfinished initial preparation belong to explicit session operations,
/// regardless of host health.
fn preserve_session_state(repo: &RepoRuntime, owner: &Owner) -> Result<Option<JsonValue>, String> {
    let agents = single_team::read(&repo.binary_db_stores::<1>().local_db())
        .map_err(|error| error.to_string())?;
    let bound = agents.iter().any(|agent| owner.counts(agent));
    let mut offer = None;
    let mut pending = false;
    let mut hold = None;
    if let Owner::Claude(caller) = owner {
        if let Some(foreign) = claude_desktop::foreign_pm_offer(repo, &agents, caller)? {
            pending = true;
            hold = Some((
                foreign["session_id"].clone(),
                "Another Claude Desktop session's PM activation is pending; continue it there.",
            ));
        }
    } else if let Owner::Gemini(caller) = owner {
        if let Some(foreign) = gemini::foreign_pm_offer(repo, &agents, caller)? {
            pending = true;
            hold = Some((
                foreign["session_id"].clone(),
                "Another Antigravity conversation's Gemini PM activation is pending; continue it there.",
            ));
        }
    } else if matches!(owner, Owner::OpenCode) {
        for index in 0..agents.len() as u32 {
            pending |= opencode::held(repo, index)?;
        }
    } else {
        offer = activation::pending(repo)?;
        pending = offer.is_some();
        let operational = repo
            .authoritative_repo_root()
            .join(".ait/team-session-bootstrap");
        for name in ["agent-0.pending", "agent-0.assignment", "agent-0.retired"] {
            match fs::symlink_metadata(operational.join(name)) {
                Ok(_) => pending = true,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => {
                    return Err(format!(
                        "Cannot inspect existing session preparation: {error}"
                    ))
                }
            }
        }
        if matches!(owner, Owner::Codex) && !pending && claude_desktop::held(repo, &agents, 0)? {
            pending = true;
            hold = Some((
                JsonValue::Null,
                "A Claude Desktop activation for Agent 0 is pending; Codex PM registration waits until it completes or lapses.",
            ));
        } else if matches!(owner, Owner::Codex) && !pending && gemini::held(repo, &agents, 0)? {
            pending = true;
            hold = Some((
                JsonValue::Null,
                "A Gemini activation for Agent 0 is pending; Codex PM registration waits until it completes or lapses.",
            ));
        }
    }
    if !bound && !pending {
        return Ok(None);
    }
    let session = match owner {
        Owner::Claude(_) | Owner::Gemini(_) => agents
            .iter()
            .find(|agent| owner.counts(agent) && agent.role == Some(0))
            .or_else(|| agents.iter().find(|agent| owner.counts(agent)))
            .map(|agent| json!(agent.session))
            .or_else(|| hold.as_ref().map(|(session, _)| session.clone())),
        _ => agents
            .first()
            .filter(|agent| owner.counts(agent))
            .map(|agent| json!(agent.session))
            .or_else(|| offer.as_ref().map(|offer| offer["session_id"].clone())),
    };
    Ok(Some(json!({
        "status":"preserved",
        "action":if bound {"bindings_preserved"} else {"preparation_preserved"},
        "session_id":session,
        "session_readiness":if pending {"pending"} else {"unchanged"},
        "host_activation":"not_performed",
        "condition":if offer.is_some() {
            "Existing activation is preserved. Continue its original acknowledgment, or use explicit team session ensure in the original conversation for recovery."
        } else if let Some((_, condition)) = hold {
            condition
        } else if pending {
            "Existing native session preparation is preserved. Use explicit team session ensure for recovery."
        } else {
            "Existing session bindings are preserved. Use explicit team session ensure for recovery or role delivery."
        },
        "work_started":false
    })))
}
fn activation_failure(repo: &RepoRuntime, detail: String) -> JsonValue {
    let owner = sessions::current(repo, 0)
        .ok()
        .map(|agent| agent.session)
        .filter(|id| !id.is_empty());
    let pending = activation::pending(repo).ok().flatten();
    let candidate = pending
        .as_ref()
        .and_then(|v| v["session_id"].as_str().map(str::to_owned));
    json!({"status":"pending","session_readiness":"pending","detail":detail,"work_started":false,
        "target_session_id":candidate.clone().or_else(||activation::caller_session().ok().flatten()),
        "previous_session_id":pending.as_ref().map(|v|v["previous_session_id"].clone()),
        "replacement_reason":pending.as_ref().map(|v|v["replacement_reason"].clone()),
        "session_id":owner.or(candidate).or_else(||activation::caller_session().ok().flatten())})
}
pub fn acknowledge(repo: &RepoRuntime, token: &str) -> JsonValue {
    acknowledge_with(repo, token, None)
}
fn complete_acknowledge_step(
    repo: &RepoRuntime,
    outcome: Result<JsonValue, String>,
) -> Result<JsonValue, String> {
    let synchronization = ensure_assets_synchronized(repo)?;
    let mut result = outcome.unwrap_or_else(|error| activation_failure(repo, error));
    result["synchronization"] = synchronization;
    result["session_readiness"] = result["status"].clone();
    Ok(result)
}
pub(crate) fn acknowledge_with(
    repo: &RepoRuntime,
    token: &str,
    gemini_override: Option<(&gemini::Caller, &dyn gemini::GeminiProbe)>,
) -> JsonValue {
    let result = (|| {
        let _lease = crate::config_surface::lock_root_config(repo, true)?;
        let repo = RepoRuntime::discover_from_path(&repo.authoritative_repo_root())?;
        if !enabled(&repo) {
            return Err("Agent Teams is disabled".into());
        }
        let (_op, _lock) = operation_lock(&repo.authoritative_repo_root())?;
        if let Some((caller, probe)) = gemini_override {
            return complete_acknowledge_step(
                &repo,
                gemini::acknowledge_with_probe(&repo, caller, probe, token),
            );
        }
        if let Some(caller) = opencode::system_caller(&repo.authoritative_repo_root())? {
            return opencode::acknowledge(&repo, &caller, token);
        }
        if let Some(caller) = gemini::system_caller(&repo.authoritative_repo_root())? {
            return complete_acknowledge_step(&repo, gemini::acknowledge(&repo, &caller, token));
        }
        if let Some(caller) = claude_desktop::system_caller(&repo.authoritative_repo_root())? {
            return complete_acknowledge_step(
                &repo,
                claude_desktop::acknowledge(&repo, &caller, token),
            );
        }
        let caller = activation::caller_session()?
            .ok_or("Native caller identity is required for acknowledgment")?;
        let outcome = CodexSessionHost::connect().and_then(|mut host| {
            activation::acknowledge_with_host(&repo, &mut host, &caller, token)
        });
        complete_acknowledge_step(&repo, outcome)
    })();
    result.unwrap_or_else(|error| activation_failure(repo, error))
}
pub fn render_activation(value: &JsonValue) -> Option<String> {
    (value["status"] == "activation_required").then(|| {
        format!(
            "{}\nApp actions: {}\n{}",
            value["instructions"].as_str().unwrap_or(""),
            value["app_actions"],
            value["role_instructions"].as_str().unwrap_or("")
        )
    })
}
pub fn ensure(repo: &RepoRuntime, index: u32, role: Option<u32>) -> JsonValue {
    let result = (|| {
        let _lease = crate::config_surface::lock_root_config(repo, true)?;
        let repo = RepoRuntime::discover_from_path(&repo.authoritative_repo_root())?;
        if !enabled(&repo) {
            return Err("Agent Teams is disabled".into());
        }
        let (_op, _lock) = operation_lock(&repo.authoritative_repo_root())?;
        ensure_locked(&repo, index, role)
    })();
    result.unwrap_or_else(
        |e: String| json!({"status":"pending","agent_index":index,"detail":e,"work_started":false}),
    )
}
fn ensure_locked(repo: &RepoRuntime, index: u32, role: Option<u32>) -> Result<JsonValue, String> {
    if let Some(caller) = opencode::system_caller(&repo.authoritative_repo_root())? {
        return opencode::ensure(repo, &caller, index, role);
    }
    if let Some(caller) = gemini::system_caller(&repo.authoritative_repo_root())? {
        return gemini::ensure(repo, &caller, index, role);
    }
    if let Some(caller) = claude_desktop::system_caller(&repo.authoritative_repo_root())? {
        return claude_desktop::ensure(repo, &caller, index, role);
    }
    if sessions::current(repo, index)?.provider == SessionProvider::OpenCode {
        let caller = activation::caller_session()?
            .ok_or("Native caller identity is required for OpenCode role dispatch")?;
        CodexSessionHost::connect()?
            .activation_metadata(&caller, &repo.authoritative_repo_root())?;
        return opencode::ensure_bound(repo, index, role);
    }
    if index == 0 && role.is_none_or(|role| role == 0) {
        if let Some(offer) = activation::pending(repo)? {
            let caller = activation::caller_session()?;
            if let Some(caller) = caller.filter(|id| offer["session_id"] == *id) {
                let mut host = CodexSessionHost::connect()?;
                return activation::prepare_explicit(repo, &mut host, &caller);
            }
            return Err("Caller activation is pending; continue in its original conversation before session ensure".into());
        }
    }
    let mut host = CodexSessionHost::connect()?;
    if let Ok(Some(caller)) = activation::caller_session() {
        if index == 0 && role.is_none_or(|role| role == 0) {
            if let Some(offer) =
                activation::prepare_archived_recovery_if_needed(repo, &mut host, &caller)?
            {
                return Ok(offer);
            }
        }
        let agents = single_team::read(&repo.binary_db_stores::<1>().local_db())
            .map_err(|error| error.to_string())?;
        if agents.iter().any(|agent| {
            !agent.archived && agent.provider == SessionProvider::Codex && agent.session == caller
        }) {
            host.set_bound_project_caller(caller);
        }
    }
    sessions::ensure_with_host(repo, &mut host, index, role)
}

pub fn directory(repo: &RepoRuntime) -> Result<JsonValue, String> {
    if !enabled(repo) {
        return Ok(json!({"status":"ok","team_enabled":false,"members":[],"mutated":false}));
    }
    let registered = registered(repo)?;
    let agents =
        single_team::read(&repo.binary_db_stores::<1>().local_db()).map_err(|e| e.to_string())?;
    let mut members = Vec::new();
    for (i, agent) in agents.iter().enumerate() {
        let baseline = single_team::BASE_SEATS
            .iter()
            .find(|(id, _)| *id == i as u32)
            .map(|(_, role)| *role);
        if baseline.is_none() && agent.session.is_empty() {
            continue;
        }
        if agent.archived {
            continue;
        }
        let role = if agent.session.is_empty() {
            baseline
        } else {
            agent.role
        };
        let definition = role.map(|role| roles::load(repo, role)).transpose()?;
        let receipt = sessions::loaded_receipt(&repo.authoritative_repo_root(), i as u32)?;
        let loaded = definition
            .as_ref()
            .is_some_and(|r| sessions::receipt_matches(&receipt, agent, i as u32, r));
        // Same provider evidence rule as `sessions::receipt_matches`.
        let provider_evidence = sessions::provider_evidence(&receipt, agent.provider);
        let loaded_revision = (receipt["phase"] == "complete"
            && provider_evidence
            && receipt["session_id"] == agent.session
            && receipt["role_index"] == json!(role))
        .then(|| receipt["revision"].as_u64())
        .flatten();
        members.push(json!({"agent_index":i,"name":agent.name,"role_index":role,
            "role_title":definition.as_ref().map(|r|&r.title),"role_artifact_path":definition.as_ref().map(|r|&r.path),
            "role_revision_index":definition.as_ref().map(|r|r.revision),"session_id":agent.session,
            "loaded_role_revision_index":loaded_revision,
            "role_reload_status":if agent.session.is_empty(){"unbound"}else if loaded{"complete"}else{"pending"},
            "provider":claude_desktop::provider_name(agent),
            "role_state":"active",
            "availability":if agent.session.is_empty(){"unbound"}else{"unknown"},"host_status":"unknown"}));
    }
    // Reserve identities are not members until their bindings are committed.
    let bound = members
        .iter()
        .filter(|m| m["session_id"].as_str().is_some_and(|s| !s.is_empty()))
        .count();
    let actual = members.len();
    Ok(
        json!({"status":"ok","team_enabled":true,"authority":format!("local:{}",repo.authoritative_repo_root().display()),
        "owner_agent_index":0,"planned_seat_count":4,"actual_member_count":actual,"bound_session_count":bound,
        "registered":registered,"members":members,
        "next_unused_agent_index":claude_desktop::next_unused(repo, &agents)?,"mutated":false}),
    )
}
/// The calling session for contacts `delivery`, read from its environment only.
/// Each provider's projection excludes the caller's own row by this ID.
#[derive(Clone, Debug, Eq, PartialEq)]
enum ContactsCaller {
    /// A Codex caller and its own `CODEX_THREAD_ID`.
    Codex(String),
    /// A Claude Desktop caller and its own `local_` ID.
    Claude(String),
    /// Verified by its original native server, tool context and repository scope.
    OpenCode(String),
    /// Verified Antigravity (Gemini) caller, its conversation UUID, and project ID.
    Gemini {
        session: String,
        project_id: String,
    },
    Other,
}

fn resolve_contacts_caller<E, O, G>(env: E, opencode_caller: O, gemini_caller: G) -> ContactsCaller
where
    E: Fn(&str) -> Option<String>,
    O: FnOnce() -> Result<Option<String>, String>,
    G: FnOnce() -> Result<Option<(String, String)>, String>,
{
    if opencode::claimed(&env) {
        return opencode_caller()
            .ok()
            .flatten()
            .map(ContactsCaller::OpenCode)
            .unwrap_or(ContactsCaller::Other);
    }
    if gemini::claimed(&env) {
        return gemini_caller()
            .ok()
            .flatten()
            .map(|(session, project_id)| ContactsCaller::Gemini {
                session,
                project_id,
            })
            .unwrap_or(ContactsCaller::Other);
    }
    contacts_caller(&env)
}

fn contacts_caller(env: impl Fn(&str) -> Option<String>) -> ContactsCaller {
    // A claim blocks inherited parent identities; only the native probe below
    // can promote it to OpenCode or Gemini authority.
    if opencode::claimed(&env) || gemini::claimed(&env) {
        return ContactsCaller::Other;
    }
    match (env("CODEX_THREAD_ID"), env("CLAUDE_CODE_HOST_SESSION_ID")) {
        (Some(thread), _) if !thread.is_empty() => ContactsCaller::Codex(thread),
        (_, Some(id)) if id.starts_with("local_") => ContactsCaller::Claude(id),
        _ => ContactsCaller::Other,
    }
}
pub fn contacts(repo: &RepoRuntime) -> JsonValue {
    let result = (|| {
        let repo = RepoRuntime::discover_from_path(&repo.authoritative_repo_root())?;
        let mut result = directory(&repo)?;
        if !enabled(&repo) {
            return Ok(result);
        }
        let bindings = single_team::read(&repo.binary_db_stores::<1>().local_db())
            .map_err(|e| e.to_string())?;
        let mut host = bindings
            .iter()
            .any(|agent| agent.provider == SessionProvider::Codex && !agent.session.is_empty())
            .then(|| CodexSessionHost::connect_for_contacts().ok())
            .flatten();
        if let Some(members) = result["members"].as_array_mut() {
            for member in members.iter_mut() {
                let index = member["agent_index"]
                    .as_u64()
                    .ok_or("Invalid Agent index")?;
                if bindings
                    .get(index as usize)
                    .ok_or("Agent binding changed")?
                    .provider
                    != ait_core::agent_binary_db::SessionProvider::Codex
                {
                    // `project_contacts` adds the Claude CLI inventory observation.
                    member["availability"] = json!("unknown");
                    member["host_status"] = json!("unknown");
                    continue;
                }
                if let Some(id) = member["session_id"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                {
                    let status = host
                        .as_mut()
                        .map(|h| {
                            h.contact_health(
                                &id,
                                &repo.authoritative_repo_root(),
                                fs::read_to_string(repo.authoritative_repo_root().join(format!(
                                    ".ait/team-session-bootstrap/agent-{}.host",
                                    member["agent_index"]
                                )))
                                .ok()
                                .as_deref(),
                            )
                        })
                        .unwrap_or_else(
                            || json!({"availability":"unknown","host_status":"unknown"}),
                        );
                    member["availability"] = status["availability"].clone();
                    member["host_status"] = status["host_status"].clone();
                }
            }
            let caller = resolve_contacts_caller(
                |key| std::env::var(key).ok(),
                || Ok(opencode::system_contacts_caller()?.map(|caller| caller.session)),
                || {
                    Ok(gemini::system_contacts_caller()?
                        .map(|caller| (caller.session, caller.project_id)))
                },
            );
            claude_desktop::project_contacts(
                &repo,
                members,
                &caller,
                claude_desktop::contacts_inventory,
            );
            codex_delivery::project_contacts(members, &caller);
            opencode::project_contacts(&repo, members, &caller);
            gemini::project_contacts(&repo, members, &caller, gemini::system_conversation_status);
        }
        let fresh = directory(&repo)?;
        if single_team::read(&repo.binary_db_stores::<1>().local_db()).map_err(|e| e.to_string())?
            != bindings
        {
            return Err("Directory changed during host inspection; retry contacts".into());
        }
        if fresh["members"] != result["members"] {
            // Host fields are observational. Verify binding identities independently.
            let ids = |v: &JsonValue| {
                v["members"].as_array().map(|a| {
                    a.iter()
                        .map(|m| {
                            (
                                m["agent_index"].clone(),
                                m["session_id"].clone(),
                                m["role_index"].clone(),
                                m["role_revision_index"].clone(),
                                m["role_artifact_path"].clone(),
                                m["loaded_role_revision_index"].clone(),
                                m["role_reload_status"].clone(),
                            )
                        })
                        .collect::<Vec<_>>()
                })
            };
            if ids(&fresh) != ids(&result) {
                return Err("Directory changed during host inspection; retry contacts".into());
            }
        }
        Ok(result)
    })();
    result.unwrap_or_else(|e: String| json!({"status":"blocked","detail":e,"mutated":false}))
}
pub fn render_contacts(v: &JsonValue) -> String {
    if v["team_enabled"] == false {
        return "Agent Teams disabled.".into();
    }
    if v["status"] != "ok" {
        return format!("Agent Teams unavailable: {}", v["detail"]);
    }
    let mut text = format!(
        "Agent Teams: {} members, {} bound sessions\nAgent\tName\tRole\tSession\tHost / reload\tRole latest / loaded",
        v["actual_member_count"], v["bound_session_count"]
    );
    if let Some(rows) = v["members"].as_array() {
        for m in rows {
            text.push_str(&format!(
                "\n{}\t{}\t{} ({})\t{}\t{} / {}\t{} / {}",
                m["agent_index"],
                m["name"].as_str().unwrap_or(""),
                m["role_title"].as_str().unwrap_or("unassigned"),
                m["role_state"].as_str().unwrap_or(""),
                m["session_id"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .unwrap_or("unbound"),
                m["host_status"],
                m["role_reload_status"],
                m["role_revision_index"],
                m["loaded_role_revision_index"]
            ));
        }
    }
    text
}
pub struct CoordinatorSource;
impl crate::team_remote::CoordinatorSource for CoordinatorSource {
    fn resolve(
        &self,
        q: &crate::team_remote::ContactQuery,
    ) -> Result<crate::team_remote::CoordinatorContact, crate::team_remote::ContactUnavailable>
    {
        use crate::team_remote::ContactUnavailable as E;
        let repo = RepoRuntime::discover_from_path(&q.repository_root)
            .map_err(|_| E::SourceUnavailable)?;
        if !enabled(&repo) {
            return Err(E::MissingBinding);
        }
        let agents = single_team::read(&repo.binary_db_stores::<1>().local_db())
            .map_err(|_| E::SourceUnavailable)?;
        let a = agents
            .first()
            .filter(|a| {
                !a.archived
                    && a.provider == ait_core::agent_binary_db::SessionProvider::Codex
                    && a.role == Some(0)
                    && !a.session.is_empty()
            })
            .ok_or(E::MissingBinding)?;
        Ok(crate::team_remote::CoordinatorContact {
            authority: format!("local:{}", q.repository_root.display()),
            team_index: None,
            agent_index: 0,
            name: a.name.clone(),
            session_id: a.session.clone(),
        })
    }
}
pub fn before_plan_sync(repo: &RepoRuntime, target: &Path, prune: bool) -> Result<(), String> {
    if !enabled(repo) || !prune {
        return Ok(());
    }
    let root = repo.authoritative_repo_root();
    let path = if target.is_absolute() {
        target.to_path_buf()
    } else {
        root.join(target)
    };
    let role_dir = root.join("docs/roles");
    if !path.starts_with(&role_dir) && !role_dir.starts_with(&path) {
        return Ok(());
    }
    let known = roles::paths(&root)?;
    for a in single_team::read_for_role_prune(&root, &repo.repo_name())? {
        if !a.session.is_empty() && a.role.is_some_and(|r| !known.contains_key(&r)) {
            return Err(
                "Cannot prune a bound role MD; preserve its readable Plan and restore the file"
                    .into(),
            );
        }
    }
    Ok(())
}
