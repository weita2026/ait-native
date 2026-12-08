//! Existing OpenCode callers and role offer/acknowledgment, using existing evidence.
use super::*;
use crate::team_remote::{
    native_session::{self, NativeSessionHost, SessionIdentity},
    opencode_host::{InputState, OpenCodeHost},
};
use ait_core::agent_binary_db::provider_for_executable;
use sha2::{Digest, Sha256};
use std::path::PathBuf;
mod members;

pub(super) const DELIVERY: &str = "opencode_native_acknowledged";
pub(super) fn receipt_evidence(receipt: &JsonValue) -> bool {
    receipt["delivery_method"] == DELIVERY
        && receipt["activation_token"]
            .as_str()
            .is_some_and(|token| token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit()))
}
pub(super) fn receipt_body_matches(receipt: &JsonValue, index: u32, role: &roles::Role) -> bool {
    (|| -> Result<bool, String> {
        let root = Path::new(
            receipt["repository"]
                .as_str()
                .ok_or("Missing role repository")?,
        );
        let saved = read(root, index)?;
        Ok(saved["phase"] == "complete"
            && saved["session_id"] == receipt["session_id"]
            && saved["token"] == receipt["activation_token"]
            && offer_body_matches(root, index, role, &saved)?)
    })()
    .unwrap_or(false)
}
pub(super) fn claimed(env: impl Fn(&str) -> Option<String>) -> bool {
    env("OPENCODE_SESSION_ID").is_some() || env("OPENCODE").as_deref() == Some("1")
}

pub(super) struct Caller {
    pub session: String,
    pub executable: PathBuf,
    pub host: OpenCodeHost,
    pub native_call: NativeCall,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct NativeCall {
    pub call_id: String,
    pub shell_id: String,
    pub pid: u32,
}
pub(super) fn system_caller(root: &Path) -> Result<Option<Caller>, String> {
    system_caller_with_scope(Some(root))
}

pub(super) fn system_contacts_caller() -> Result<Option<Caller>, String> {
    system_caller_with_scope(None)
}

fn system_caller_with_scope(target_root: Option<&Path>) -> Result<Option<Caller>, String> {
    if !claimed(|key| std::env::var(key).ok()) {
        return Ok(None);
    }
    let session = std::env::var("OPENCODE_SESSION_ID")
        .map_err(|_| "OpenCode native tool session is unavailable")?;
    if std::env::var("OPENCODE").as_deref() != Ok("1") {
        return Err("OpenCode caller requires its native tool context, not a session claim".into());
    }
    let registration = OpenCodeHost::registration().map_err(native_error)?;
    let (host, shells) = if let Some(root) = target_root {
        let actual = std::env::current_dir().map_err(|e| e.to_string())?;
        if RepoRuntime::discover_from_path(&actual)?.authoritative_repo_root() != root {
            return Err("OpenCode tool cwd is outside the assigned repository/worktree".into());
        }
        let host = OpenCodeHost::for_caller(&registration, &session, root).map_err(native_error)?;
        let shells = host.shells(&session, root).map_err(native_error)?;
        (host, shells)
    } else {
        let (host, caller_dir) =
            OpenCodeHost::for_contacts_caller(&registration, &session).map_err(native_error)?;
        let shells = host
            .contacts_shells(&session, &caller_dir)
            .map_err(native_error)?;
        (host, shells)
    };
    let native_executable = executable(host.pid())
        .filter(|path| provider_for_executable(path) == Some(SessionProvider::OpenCode))
        .ok_or("Original native OpenCode executable is unknown")?;
    let ancestors = ancestry();
    let messages = host.messages(&session).map_err(native_error)?;
    let native_call = caller_call(&ancestors, &session, &messages, &shells)?;
    if foreign_runtime(&ancestors, native_call.pid, |pid| {
        executable(pid).and_then(|path| provider_for_executable(&path))
    }) {
        return Err("Another native runtime lies inside the OpenCode shell; inherited OpenCode markers grant no identity".into());
    }
    if !ancestry().contains(&native_call.pid) {
        return Err(
            "Native OpenCode shell no longer owns this process; identity is unknown".into(),
        );
    }
    Ok(Some(Caller {
        session,
        executable: native_executable,
        host,
        native_call,
    }))
}
fn caller_call(
    ancestors: &[u32],
    session: &str,
    messages: &[JsonValue],
    shells: &[JsonValue],
) -> Result<NativeCall, String> {
    // Match the actual innermost native shell before consulting the claimed ID.
    // A shared server PID or another session's running tool is not caller proof.
    let owned = ancestors
        .iter()
        .find_map(|pid| {
            let matches: Vec<_> = shells
                .iter()
                .filter(|row| row["pid"].as_u64() == Some(u64::from(*pid)))
                .collect();
            (!matches.is_empty()).then_some((*pid, matches))
        })
        .ok_or("No native OpenCode shell PID belongs to this process chain")?;
    let (pid, rows) = owned;
    let [shell] = rows.as_slice() else {
        return Err("Native OpenCode shell ownership is ambiguous".into());
    };
    if shell["status"] != "running" || shell["metadata"]["sessionID"] != session {
        return Err("Claimed OpenCode session does not own the actual native shell".into());
    }
    let call_id = shell["metadata"]["callID"]
        .as_str()
        .filter(|id| !id.is_empty())
        .ok_or("Native shell has no model tool call identity")?;
    let shell_id = shell["id"]
        .as_str()
        .filter(|id| !id.is_empty())
        .ok_or("Native shell has no identity")?;
    let native_call = NativeCall {
        call_id: call_id.into(),
        shell_id: shell_id.into(),
        pid,
    };
    if tools(messages)
        .filter(|tool| current_call(tool, &native_call))
        .count()
        != 1
    {
        return Err("Native shell/session/call does not match one actual model tool in the original session".into());
    }
    Ok(native_call)
}
fn foreign_runtime(
    ancestors: &[u32],
    shell_pid: u32,
    provider: impl Fn(u32) -> Option<SessionProvider>,
) -> bool {
    ancestors
        .iter()
        .take_while(|pid| **pid != shell_pid)
        .any(|pid| provider(*pid).is_some_and(|provider| provider != SessionProvider::OpenCode))
}
fn ancestry() -> Vec<u32> {
    let mut pid = std::process::id();
    let mut rows = vec![pid];
    for _ in 0..64 {
        let Some(parent) = ps(pid, "ppid=")
            .and_then(|p| p.trim().parse::<u32>().ok())
            .filter(|p| *p > 1 && *p != pid)
        else {
            break;
        };
        rows.push(parent);
        pid = parent;
    }
    rows
}
fn executable(pid: u32) -> Option<PathBuf> {
    #[cfg(target_os = "linux")]
    {
        fs::read_link(format!("/proc/{pid}/exe")).ok()
    }
    #[cfg(not(target_os = "linux"))]
    {
        ps(pid, "comm=").map(|p| PathBuf::from(p.trim_end_matches(['\n', '\r'])))
    }
}
#[cfg(unix)]
fn ps(pid: u32, field: &str) -> Option<String> {
    let output = std::process::Command::new("ps")
        .args(["-o", field, "-p", &pid.to_string()])
        .stdin(std::process::Stdio::null())
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}
#[cfg(not(unix))]
fn ps(_: u32, _: &str) -> Option<String> {
    None
}
fn tools(messages: &[JsonValue]) -> impl Iterator<Item = &JsonValue> {
    messages
        .iter()
        .filter(|row| row["type"] == "assistant")
        .filter_map(|row| row["content"].as_array())
        .flatten()
        .filter(|part| part["type"] == "tool")
}
fn current_call(tool: &JsonValue, native: &NativeCall) -> bool {
    tool["id"] == native.call_id
        && tool["state"]["metadata"]["shellID"] == native.shell_id
        && (tool["state"]["status"] == "running"
            || (tool["state"]["status"] == "completed"
                && tool["state"]["metadata"]["status"] == "running"))
}
fn native_error(error: native_session::SessionError) -> String {
    format!("{error:?}")
}
fn digest(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}
fn path(root: &Path, index: u32) -> PathBuf {
    root.join(format!(
        ".ait/team-session-bootstrap/agent-{index}.activation"
    ))
}
fn host_path(root: &Path, index: u32) -> PathBuf {
    root.join(format!(".ait/team-session-bootstrap/agent-{index}.host"))
}
fn state(agent: &Agent) -> JsonValue {
    json!({"name":agent.name,"session":agent.session,"role":agent.role,"archived":agent.archived,"provider":claude_desktop::provider_name(agent)})
}
fn read(root: &Path, index: u32) -> Result<JsonValue, String> {
    let saved = sessions::read_json(&path(root, index))?;
    if saved.is_null()
        || !saved["host_scope"]
            .as_str()
            .is_some_and(|s| s.starts_with("opencode\n"))
    {
        return Ok(JsonValue::Null);
    }
    if saved["version"] != 1
        || saved["repository"] != json!(root)
        || saved["agent_index"] != index
        || !matches!(
            saved["phase"].as_str(),
            Some("offered" | "acknowledged" | "complete")
        )
        || saved["token"].as_str().is_none_or(str::is_empty)
    {
        return Err("Invalid OpenCode native activation evidence; preserve it for recovery".into());
    }
    Ok(saved)
}
fn record_offer(root: &Path, index: u32, saved: &JsonValue) -> Result<(), String> {
    let prior = sessions::read_json(&path(root, index))?;
    if !prior.is_null()
        && !prior["host_scope"]
            .as_str()
            .is_some_and(|scope| scope.starts_with("opencode\n"))
    {
        return Err("Another provider's original activation evidence holds this Agent; nothing was overwritten".into());
    }
    fence(&path(root, index), &saved.to_string())
}
pub(super) fn held(repo: &RepoRuntime, index: u32) -> Result<bool, String> {
    let saved = read(&repo.authoritative_repo_root(), index)?;
    Ok(!saved.is_null() && saved["phase"] != "complete")
}
fn target(
    repo: &RepoRuntime,
    index: u32,
    role: Option<u32>,
) -> Result<(Agent, roles::Role), String> {
    let before = sessions::current(repo, index)?;
    if before.archived {
        return Err("Archived Agent cannot be assigned".into());
    }
    if !before.session.is_empty() && before.provider != SessionProvider::OpenCode {
        return Err(
            "OpenCode manages only its original session and unbound identities; binding retained"
                .into(),
        );
    }
    let role_index = role
        .or(before.role)
        .or_else(|| {
            single_team::BASE_SEATS
                .iter()
                .find(|(i, _)| *i == index)
                .map(|(_, r)| *r)
        })
        .ok_or("Specify --role for a new member")?;
    if (index == 0 && role_index != 0)
        || (index == 1 && role_index != 2)
        || (role_index == 0 && index != 0)
    {
        return Err("Newton and Einstein retain their fixed responsibilities".into());
    }
    if role_index == 2 && !registered(repo)? {
        return Err("Reviewer is pending ait-server registration".into());
    }
    let role = roles::load(repo, role_index)?;
    Ok((before, role))
}
pub(super) fn bootstrap(repo: &RepoRuntime, caller: &Caller) -> Result<JsonValue, String> {
    let agents =
        single_team::read(&repo.binary_db_stores::<1>().local_db()).map_err(|e| e.to_string())?;
    if let Some(index) = agents
        .iter()
        .position(|a| a.provider == SessionProvider::OpenCode && a.session == caller.session)
    {
        return ensure(repo, caller, index as u32, None);
    }
    for index in 0..agents.len() as u32 {
        let saved = read(&repo.authoritative_repo_root(), index)?;
        if saved["session_id"] == caller.session.as_str() && saved["phase"] != "complete" {
            let role = saved["role_index"]
                .as_u64()
                .and_then(|role| u32::try_from(role).ok())
                .ok_or("Invalid pending OpenCode role")?;
            return ensure(repo, caller, index, Some(role));
        }
    }
    ensure(repo, caller, 0, Some(0))
}
pub(super) fn ensure(
    repo: &RepoRuntime,
    caller: &Caller,
    index: u32,
    requested: Option<u32>,
) -> Result<JsonValue, String> {
    let root = repo.authoritative_repo_root();
    let (before, role) = target(repo, index, requested)?;
    let agents =
        single_team::read(&repo.binary_db_stores::<1>().local_db()).map_err(|e| e.to_string())?;
    if agents.iter().enumerate().any(|(mine, agent)| {
        mine != index as usize
            && agent.provider == SessionProvider::OpenCode
            && agent.session == caller.session
    }) {
        return members::ensure(repo, caller, index, &before, &role);
    }
    if !before.session.is_empty()
        && before.session != caller.session
        && !members::is_original_candidate(repo, caller, index, &before)?
    {
        return Err("Continue role loading in the original bound OpenCode session; no replacement attempted".into());
    }
    if !before.session.is_empty() {
        let original = fs::read_to_string(host_path(&root, index))
            .map_err(|_| "Original OpenCode host scope is unavailable; binding retained")?;
        let old: Vec<_> = original.split('\n').collect();
        let current = caller.host.scope();
        let new: Vec<_> = current.split('\n').collect();
        // Explicit self revalidation may recover a restarted managed process,
        // while retaining the original registration/store and native project.
        if old.len() != 4
            || new.len() != 4
            || old[0] != new[0]
            || old[1] != new[1]
            || old[3] != new[3]
        {
            return Err("OpenCode original native store/project changed; binding retained".into());
        }
    }
    let agents =
        single_team::read(&repo.binary_db_stores::<1>().local_db()).map_err(|e| e.to_string())?;
    if agents.iter().enumerate().any(|(i, a)| {
        i != index as usize
            && a.provider == SessionProvider::OpenCode
            && a.session == caller.session
    }) {
        return Err("This native OpenCode session belongs to another Agent".into());
    }
    if before.session.is_empty()
        && (claude_desktop::held(repo, &agents, index)?
            || gemini::held(repo, &agents, index)?
            || (members::has_preparation(&root, index)
                && !members::is_original_candidate(repo, caller, index, &before)?))
    {
        return Err("Existing native preparation holds this Agent; no adoption attempted".into());
    }
    let raw = sessions::read_json(&path(&root, index))?;
    if !raw.is_null()
        && !raw["host_scope"]
            .as_str()
            .is_some_and(|scope| scope.starts_with("opencode\n"))
    {
        return Err("Another provider's original activation holds this Agent; no native metadata was changed".into());
    }
    let prior = read(&root, index)?;
    if !prior.is_null()
        && prior["phase"] != "complete"
        && prior["session_id"] != caller.session.as_str()
    {
        return Err("Another original OpenCode session's activation is pending".into());
    }
    super::native_authority::with_role_read_lease(repo, index, &before, &role, || {
        install_role_instructions(repo, index, &role, &caller.host, &caller.session)?;
        caller
            .host
            .set_title(
                &caller.session,
                &sessions::session_title(repo, &before, &role),
                &root,
            )
            .map_err(native_error)
    })?;
    if before.session == caller.session
        && sessions::receipt_matches(
            &sessions::loaded_receipt(&root, index)?,
            &before,
            index,
            &role,
        )
        && fs::read_to_string(host_path(&root, index)).ok().as_deref() == Some(&caller.host.scope())
    {
        return Ok(
            json!({"status":"ready","action":"reused_current","provider":"opencode","agent_index":index,"name":before.name,"session_id":caller.session,"role_index":role.index,"role_revision_index":role.revision,"role_reload_status":"complete","work_started":false}),
        );
    }
    let saved = offer(repo, index, &before, &role, &caller.session, &caller.host)?;
    if prior["phase"] == "acknowledged"
        && prior["session_id"] == caller.session.as_str()
        && prior["host_scope"] == caller.host.scope()
        && offer_body_matches(&root, index, &role, &prior)?
    {
        return activation_result(repo, index, &before, &role, &prior);
    }
    sessions::verify(repo, index, &before, &role)?;
    super::native_authority::with_role_read_lease(repo, index, &before, &role, || {
        record_offer(&root, index, &saved)?;
        pending_role(&root, index)?;
        activation_result(repo, index, &before, &role, &saved)
    })
}
fn pending_role(root: &Path, index: u32) -> Result<(), String> {
    let mut loaded = sessions::loaded_receipt(root, index)?;
    if !loaded.is_null() {
        loaded["phase"] = json!("injecting");
        fence(&sessions::loaded_path(root, index), &loaded.to_string())?;
    }
    Ok(())
}
// Call under the existing role authority lease, after original-session checks.
fn install_role_instructions(
    repo: &RepoRuntime,
    index: u32,
    role: &roles::Role,
    host: &OpenCodeHost,
    session: &str,
) -> Result<(), String> {
    let root = repo.authoritative_repo_root();
    let target = SessionIdentity {
        host: host.identity(),
        session_id: session.into(),
        cwd: root.clone(),
    };
    let model = host
        .configured_role_model(&root, role.index)
        .map_err(native_error)?;
    if model.is_some() {
        let prior = read(&root, index)?;
        let assignment = sessions::read_json(&root.join(format!(
            ".ait/team-session-bootstrap/agent-{index}.assignment"
        )))?;
        let may_change = prior.is_null()
            || prior["phase"] == "complete"
            || (assignment["session_id"] == session && assignment["phase"] == "created");
        host.ensure_role_model(session, &root, model.as_ref(), may_change)
            .map_err(native_error)?;
    }
    let body = sessions::context(repo, index, role)?;
    if let Err(error) = host.ensure_role_instructions(&target, &body) {
        let detail = native_error(error);
        return match pending_role(&root, index) {
            Ok(()) => Err(detail),
            Err(pending) => Err(format!(
                "{detail}; cannot retain incomplete activation: {pending}"
            )),
        };
    }
    Ok(())
}
fn offer(
    repo: &RepoRuntime,
    index: u32,
    before: &Agent,
    role: &roles::Role,
    session: &str,
    host: &OpenCodeHost,
) -> Result<JsonValue, String> {
    // Reuse the native activation format and role tuple. No extra receipt/store.
    let body = sessions::context(repo, index, role)?;
    let mut saved = json!({"version":1,"repository":repo.authoritative_repo_root(),"agent_index":index,"session_id":session,"expected_agent":state(before),"host_scope":host.scope(),"role_index":role.index,"revision":role.revision,"role_digest":digest(&body),"title":sessions::session_title(repo,before,role),"project_id":host.project(),"role_delivery_required":true,"phase":"offered"});
    saved["token"] = json!(digest(&saved.to_string()));
    Ok(saved)
}
fn offer_body_matches(
    root: &Path,
    index: u32,
    role: &roles::Role,
    saved: &JsonValue,
) -> Result<bool, String> {
    Ok(saved["role_index"] == role.index
        && saved["revision"] == role.revision
        && saved["role_digest"] == digest(&sessions::context_at(root, index, role)?))
}
fn activation_result(
    repo: &RepoRuntime,
    index: u32,
    before: &Agent,
    role: &roles::Role,
    saved: &JsonValue,
) -> Result<JsonValue, String> {
    let token = saved["token"]
        .as_str()
        .ok_or("Invalid native activation token")?;
    Ok(
        json!({"status":"activation_required","action":"activate_current","provider":"opencode","agent_index":index,"name":before.name,"session_id":saved["session_id"],"title":saved["title"],"role_index":role.index,"role_revision_index":role.revision,"role_artifact_path":role.path,"role_reload_status":"pending","activation_token":token,"acknowledgment_command":format!("ait team session acknowledge --activation {token}"),"instructions":"Apply the complete role_instructions in this original OpenCode conversation, then run acknowledgment here. A queued prompt or idle host does not confirm role processing. Do not create or switch sessions.","app_actions":[],"role_instructions":sessions::context(repo,index,role)?,"work_started":false}),
    )
}
pub(super) fn ensure_bound(
    repo: &RepoRuntime,
    index: u32,
    requested: Option<u32>,
) -> Result<JsonValue, String> {
    let root = repo.authoritative_repo_root();
    let (before, role) = target(repo, index, requested)?;
    if before.session.is_empty() {
        return Err("Adopt an existing OpenCode session from its native tool context first".into());
    }
    let scope = fs::read_to_string(host_path(&root, index))
        .map_err(|_| "Original OpenCode native host evidence is missing")?;
    let mut host = OpenCodeHost::from_scope(&scope).map_err(native_error)?;
    let session =
        SessionIdentity::from_agent(&before, scope, root.clone()).map_err(native_error)?;
    native_session::read(&mut host, &session).map_err(native_error)?;
    super::native_authority::with_role_read_lease(repo, index, &before, &role, || {
        install_role_instructions(repo, index, &role, &host, &before.session)?;
        host.set_title(
            &before.session,
            &sessions::session_title(repo, &before, &role),
            &root,
        )
        .map_err(native_error)
    })?;
    if sessions::receipt_matches(
        &sessions::loaded_receipt(&root, index)?,
        &before,
        index,
        &role,
    ) {
        return Ok(
            json!({"status":"ready","action":"reused","provider":"opencode","agent_index":index,"session_id":before.session,"role_index":role.index,"role_revision_index":role.revision,"role_reload_status":"complete","work_started":false}),
        );
    }
    let saved = offer(repo, index, &before, &role, &before.session, &host)?;
    let prior = read(&root, index)?;
    if prior["phase"] == "acknowledged"
        && prior["session_id"] == before.session
        && offer_body_matches(&root, index, &role, &prior)?
    {
        return Ok(
            json!({"status":"pending","provider":"opencode","agent_index":index,"session_id":before.session,"detail":"Native acknowledgment publication is unfinished; continue its original token in the original session","work_started":false}),
        );
    }
    let token = saved["token"].as_str().unwrap();
    let id = format!("msg_{token}");
    if prior["token"] == token {
        let observed = host
            .reconcile_input(&before.session, &id)
            .map_err(native_error)?;
        let detail = match observed {
            InputState::Queued => "Native role prompt is queued only; awaiting original-session acknowledgment",
            InputState::Promoted => "Native input promotion is confirmed by its original ID; role acknowledgment remains pending",
            InputState::Cancelled => "Native role prompt cancellation is confirmed; no resend was made. Continue role loading with self ensure in the original session",
            InputState::Unknown => "Native delivery outcome remains unknown after original-ID message/log reads; do not resend",
        };
        return Ok(
            json!({"status":"pending","provider":"opencode","agent_index":index,"session_id":before.session,"native_message_id":id,"role_reload_status":"pending","detail":detail,"work_started":false}),
        );
    }
    sessions::verify(repo, index, &before, &role)?;
    let instructions = format!("{}\nApply this role in this original session, then run `ait team session acknowledge --activation {token}` from {}. Acknowledge only after handling the complete instructions. Preserve all existing Task ownership.",sessions::context(repo,index,&role)?,root.display());
    // The facade's existing operation/role fences are held here. OpenCode's
    // queue allows Busy; no generic provider readiness rule is weakened.
    let accepted =
        super::native_authority::with_role_read_lease(repo, index, &before, &role, || {
            host.prompt_with_receipt(&session, &id, &instructions, None, || {
                record_offer(&root, index, &saved)
                    .and_then(|()| pending_role(&root, index))
                    .map_err(native_session::SessionError::Unknown)
            })
            .map_err(native_error)
        })?;
    Ok(
        json!({"status":"pending","provider":"opencode","agent_index":index,"session_id":before.session,"native_message_id":accepted.native_turn_id,"role_reload_status":"pending","detail":"Native prompt queued; actual original-session role acknowledgment is pending","work_started":false}),
    )
}
pub(super) fn acknowledge(
    repo: &RepoRuntime,
    caller: &Caller,
    token: &str,
) -> Result<JsonValue, String> {
    let root = repo.authoritative_repo_root();
    let agents =
        single_team::read(&repo.binary_db_stores::<1>().local_db()).map_err(|e| e.to_string())?;
    let mut found = None;
    for index in 0..agents.len() as u32 {
        let saved = read(&root, index)?;
        if saved["token"] == token {
            found = Some((index, saved));
            break;
        }
    }
    let (index, mut saved) = found.ok_or("No native OpenCode activation matches this token")?;
    if saved["session_id"] != caller.session.as_str()
        || saved["host_scope"] != caller.host.scope()
        || saved["project_id"] != caller.host.project()
    {
        return Err("OpenCode acknowledgment belongs to another original native context".into());
    }
    let role_index = saved["role_index"]
        .as_u64()
        .and_then(|v| u32::try_from(v).ok())
        .ok_or("Invalid native role")?;
    let (before, role) = target(repo, index, Some(role_index))?;
    if !offer_body_matches(&root, index, &role, &saved)?
        || fs::read_to_string(root.join(&role.path)).map_err(|e| e.to_string())? != role.body
    {
        return Err(
            "Role Plan/body or repository guidance changed; obtain the current role offer before acknowledging".into(),
        );
    }
    let already = before.provider == SessionProvider::OpenCode
        && before.session == caller.session
        && before.role == Some(role.index);
    if !before.session.is_empty()
        && before.session != caller.session
        && !members::is_original_candidate(repo, caller, index, &before)?
    {
        return Err(
            "Original session absence or replacement ownership is unproven; binding retained"
                .into(),
        );
    }
    if saved["expected_agent"] != state(&before) && !(saved["phase"] != "offered" && already) {
        return Err("Agent changed after the native role offer".into());
    }
    super::native_authority::with_role_read_lease(repo, index, &before, &role, || {
        install_role_instructions(repo, index, &role, &caller.host, &caller.session)
    })?;
    if saved["phase"] == "complete"
        && already
        && sessions::receipt_matches(
            &sessions::loaded_receipt(&root, index)?,
            &before,
            index,
            &role,
        )
    {
        members::complete_preparation(&root, index, &caller.session)?;
        return Ok(
            json!({"status":"ready","action":"reused_current","provider":"opencode","agent_index":index,"session_id":caller.session,"role_index":role.index,"role_revision_index":role.revision,"role_reload_status":"complete","delivery_method":DELIVERY,"work_started":false}),
        );
    }
    let messages = caller
        .host
        .messages(&caller.session)
        .map_err(native_error)?;
    if !role_handled(
        &messages,
        token,
        &sessions::context(repo, index, &role)?,
        &caller.native_call,
    ) {
        return Err("No actual original-session role handling/acknowledgment tool evidence; queued/idle is insufficient".into());
    }
    sessions::verify(repo, index, &before, &role)?;
    if !offer_body_matches(&root, index, &role, &saved)? {
        return Err(
            "Repository guidance changed during acknowledgment; obtain the current role offer"
                .into(),
        );
    }
    if !before.session.is_empty()
        && before.session != caller.session
        && !members::is_original_candidate(repo, caller, index, &before)?
    {
        return Err("Original session reappeared before publication; binding retained".into());
    }
    saved["phase"] = json!("acknowledged");
    fence(&path(&root, index), &saved.to_string())?;
    fence(&host_path(&root, index), &caller.host.scope())?;
    single_team::assign_for_executable(
        &repo.binary_db_stores::<1>().local_db(),
        index,
        &before,
        role.index,
        &caller.session,
        &caller.executable,
    )
    .map_err(|e| e.to_string())?;
    let mut expected = before;
    expected.provider = SessionProvider::OpenCode;
    expected.session = caller.session.clone();
    expected.role = Some(role.index);
    sessions::verify(repo, index, &expected, &role)?;
    let mut receipt = sessions::loaded_record(&root, index, &caller.session, &role);
    receipt["delivery_method"] = json!(DELIVERY);
    receipt["activation_token"] = json!(token);
    fence(&sessions::loaded_path(&root, index), &receipt.to_string())?;
    saved["phase"] = json!("complete");
    fence(&path(&root, index), &saved.to_string())?;
    members::complete_preparation(&root, index, &caller.session)?;
    Ok(
        json!({"status":"ready","action":"activated","provider":"opencode","agent_index":index,"session_id":caller.session,"role_index":role.index,"role_revision_index":role.revision,"role_reload_status":"complete","delivery_method":DELIVERY,"work_started":false}),
    )
}
pub(super) fn verify_bound_caller(
    repo: &RepoRuntime,
    caller: &Caller,
    index: u32,
    agent: &Agent,
) -> Result<(), String> {
    if agent.role == Some(2) && !registered(repo)? {
        return Err("Reviewer is pending ait-server registration".into());
    }
    let root = repo.authoritative_repo_root();
    if fs::read_to_string(host_path(&root, index)).ok().as_deref() != Some(&caller.host.scope()) {
        return Err("Original OpenCode caller host evidence is missing or stale".into());
    }
    if let Some(role_index) = agent.role {
        let role = roles::load(repo, role_index)?;
        if !sessions::receipt_matches(
            &sessions::loaded_receipt(&root, index)?,
            agent,
            index,
            &role,
        ) || fs::read_to_string(root.join(&role.path)).map_err(|e| e.to_string())? != role.body
        {
            return Err("Original OpenCode caller host/role evidence is missing or stale".into());
        }
    }
    if caller
        .host
        .session(&caller.session, &root)
        .map_err(native_error)?
        .is_none()
    {
        return Err("Original OpenCode caller session is unavailable on its host".into());
    }
    Ok(())
}

pub(super) fn calling_actor_name(
    repo: &RepoRuntime,
    caller: &Caller,
    requested: Option<&str>,
    require_reviewer_role: bool,
) -> Result<Option<String>, String> {
    let agents =
        single_team::read(&repo.binary_db_stores::<1>().local_db()).map_err(|e| e.to_string())?;
    let candidates = agents
        .iter()
        .enumerate()
        .filter(|(_, agent)| {
            agent.provider == SessionProvider::OpenCode && agent.session == caller.session
        })
        .collect::<Vec<_>>();
    if candidates.is_empty() {
        return Ok(None);
    }
    let [(index, agent)] = candidates.as_slice() else {
        return Err(
            "Original OpenCode caller does not resolve one unique native Agent binding".into(),
        );
    };
    let index = u32::try_from(*index).map_err(|_| "Native Agent index is invalid")?;
    if agent.archived {
        return Err("The calling Agent is archived; native review identity is unavailable".into());
    }
    if agent.provider != SessionProvider::OpenCode || agent.session != caller.session {
        return Err("The original OpenCode caller does not match the native binding".into());
    }
    if require_reviewer_role && agent.role != Some(2) {
        return Err("The original OpenCode caller is not the assigned Reviewer; Developer self-review and borrowed identities are refused".into());
    }
    verify_bound_caller(repo, caller, index, agent)?;
    if agent.name.trim() != agent.name
        || agent.name.is_empty()
        || agent.name.len() > usize::from(u8::MAX)
        || agent.name.chars().any(char::is_control)
    {
        return Err(
            "The bound Agent name requires normalization; reconcile the binding before review"
                .into(),
        );
    }
    if agents.iter().enumerate().any(|(other_index, other)| {
        other_index != index as usize && !other.session.is_empty() && other.name == agent.name
    }) {
        return Err("Calling Agent display identity is ambiguous across native bindings".into());
    }
    if requested.is_some_and(|name| name.trim() != agent.name) {
        return Err("Supplied Reviewer identity conflicts with the calling Agent binding".into());
    }
    Ok(Some(agent.name.clone()))
}

#[cfg(test)]
pub(super) fn reviewer_name(
    repo: &RepoRuntime,
    caller: &Caller,
    requested: Option<&str>,
) -> Result<String, String> {
    calling_actor_name(repo, caller, requested, false)?.ok_or_else(|| {
        "Original OpenCode caller does not resolve one unique native Agent binding".into()
    })
}
fn role_handled(messages: &[JsonValue], token: &str, role: &str, native: &NativeCall) -> bool {
    if !tools(messages).any(|tool| current_call(tool, native)) {
        return false;
    }
    let encoded = json!(role).to_string();
    let output = tools(messages).any(|tool| {
        tool["state"]["status"] == "completed"
            && tool["state"]["content"].as_array().is_some_and(|parts| {
                parts.iter().any(|part| {
                    part["text"].as_str().is_some_and(|s| {
                        s.contains(token) && (s.contains(role) || s.contains(&encoded))
                    })
                })
            })
    });
    output
        || messages.iter().any(|row| {
            row["id"] == format!("msg_{token}")
                && row["type"] == "user"
                && row["text"]
                    .as_str()
                    .is_some_and(|s| s.contains(token) && s.contains(role))
        })
}

#[cfg(test)]
mod tests;

pub(super) fn project_contacts(
    repo: &RepoRuntime,
    members: &mut [JsonValue],
    caller: &ContactsCaller,
) {
    project_contacts_with_executable(repo, members, caller, executable);
}

fn project_contacts_with_executable(
    repo: &RepoRuntime,
    members: &mut [JsonValue],
    caller: &ContactsCaller,
    executable_for_pid: impl Fn(u32) -> Option<PathBuf>,
) {
    for member in members {
        if member["provider"] != "opencode" {
            continue;
        }
        let observed = (|| {
            let index = member["agent_index"]
                .as_u64()
                .and_then(|v| u32::try_from(v).ok())
                .ok_or("Invalid Agent")?;
            let agent = sessions::current(repo, index)?;
            let scope = fs::read_to_string(host_path(&repo.authoritative_repo_root(), index))
                .map_err(|e| e.to_string())?;
            let mut host = OpenCodeHost::from_scope(&scope).map_err(native_error)?;
            let session =
                SessionIdentity::from_agent(&agent, scope, repo.authoritative_repo_root())
                    .map_err(native_error)?;
            let observed = native_session::read(&mut host, &session).map_err(native_error)?;
            member["availability"] =
                json!(if observed.state == native_session::SessionState::Busy {
                    "busy"
                } else {
                    "idle"
                });
            member["host_status"] =
                json!(if observed.state == native_session::SessionState::Busy {
                    "running"
                } else {
                    "idle"
                });
            if member["role_reload_status"] == "complete"
                && !matches!(caller, ContactsCaller::Other)
                && !matches!(caller,ContactsCaller::OpenCode(own) if own == &agent.session)
            {
                let native_executable = executable_for_pid(host.pid())
                    .filter(|path| provider_for_executable(path) == Some(SessionProvider::OpenCode))
                    .ok_or("Original OpenCode executable is unknown")?;
                let role =
                    roles::load(repo, agent.role.ok_or("Original OpenCode role is unknown")?)?;
                if fs::read_to_string(repo.authoritative_repo_root().join(&role.path))
                    .map_err(|e| e.to_string())?
                    != role.body
                {
                    return Err("OpenCode role Markdown differs from its current Plan head".into());
                }
                let model = host
                    .configured_role_model(&repo.authoritative_repo_root(), role.index)
                    .map_err(native_error)?;
                member["delivery"] = host
                    .delivery(
                        &session,
                        &crate::team_remote::opencode_host::message_id(),
                        &native_executable,
                        model.as_ref(),
                    )
                    .map_err(native_error)?;
            }
            Ok::<(), String>(())
        })();
        if observed.is_err() {
            member["availability"] = json!("unknown");
            member["host_status"] = json!("unknown");
        }
    }
}
