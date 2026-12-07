//! Gemini (Antigravity `agy` / Antigravity Desktop) Agents: native caller
//! evidence, PM adoption, member onboarding and read-only contacts projection.
//!
//! Uses only documented Antigravity environment variables and Connect HTTP+JSON
//! `ConversationService` endpoints on the local loopback language server.
//! Ephemeral LS addresses and CSRF tokens are never written to disk or contacts.
use super::*;
use ait_core::agent_binary_db::{provider_for_executable, SessionProvider};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

pub mod sidecar;

/// `delivery_method` of an Antigravity (Gemini) loaded-role receipt.
pub(super) const DELIVERY: &str = "antigravity_acknowledged";
const MESSAGE: &str = "<message>";
const READ_TIMEOUT: Duration = Duration::from_secs(5);
const WRITE_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum ConversationLookup {
    Found(JsonValue),
    Missing,
}

/// Native observations and documented `ConversationService` calls behind an
/// Antigravity (Gemini) caller.
pub(crate) trait GeminiProbe {
    fn env(&self, key: &str) -> Option<String>;
    fn current_exe(&self) -> Option<PathBuf>;
    fn path_env(&self) -> Option<std::ffi::OsString>;
    fn gemini_config_root(&self) -> Option<PathBuf>;
    fn current_dir(&self) -> Result<PathBuf, String>;
    fn ancestry(&self) -> Vec<u32>;
    fn executable(&self, pid: u32) -> Option<PathBuf>;
    fn get_conversation(
        &self,
        address: &str,
        csrf: &str,
        conversation_id: &str,
    ) -> Result<ConversationLookup, String>;
    fn update_title(
        &self,
        address: &str,
        csrf: &str,
        conversation_id: &str,
        title: &str,
    ) -> Result<(), String>;
    fn create_conversation(
        &self,
        address: &str,
        csrf: &str,
        project_id: &str,
        title: &str,
        prompt: &str,
    ) -> Result<String, String>;
}

pub(crate) struct SystemProbe;

impl GeminiProbe for SystemProbe {
    fn env(&self, key: &str) -> Option<String> {
        std::env::var(key).ok()
    }
    fn current_exe(&self) -> Option<PathBuf> {
        std::env::current_exe().ok()
    }
    fn path_env(&self) -> Option<std::ffi::OsString> {
        std::env::var_os("PATH")
    }
    fn gemini_config_root(&self) -> Option<PathBuf> {
        std::env::var_os("HOME")
            .filter(|v| !v.is_empty())
            .map(|home| PathBuf::from(home).join(".gemini").join("config"))
    }
    fn current_dir(&self) -> Result<PathBuf, String> {
        std::env::current_dir().map_err(|e| e.to_string())
    }
    fn ancestry(&self) -> Vec<u32> {
        system_ancestry()
    }
    fn executable(&self, pid: u32) -> Option<PathBuf> {
        system_executable(pid)
    }
    fn get_conversation(
        &self,
        address: &str,
        csrf: &str,
        conversation_id: &str,
    ) -> Result<ConversationLookup, String> {
        http_get_conversation(address, csrf, conversation_id)
    }
    fn update_title(
        &self,
        address: &str,
        csrf: &str,
        conversation_id: &str,
        title: &str,
    ) -> Result<(), String> {
        http_update_title(address, csrf, conversation_id, title)
    }
    fn create_conversation(
        &self,
        address: &str,
        csrf: &str,
        project_id: &str,
        title: &str,
        prompt: &str,
    ) -> Result<String, String> {
        http_create_conversation(address, csrf, project_id, title, prompt)
    }
}

fn system_ancestry() -> Vec<u32> {
    let mut pid = std::process::id();
    let mut rows = vec![pid];
    for _ in 0..64 {
        let Some(parent) = ps_field(pid, "ppid=")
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

fn system_executable(pid: u32) -> Option<PathBuf> {
    #[cfg(target_os = "linux")]
    {
        fs::read_link(format!("/proc/{pid}/exe")).ok()
    }
    #[cfg(not(target_os = "linux"))]
    {
        let path = ps_field(pid, "comm=")?;
        let path = path.trim_end_matches(['\n', '\r']);
        (!path.is_empty()).then(|| PathBuf::from(path))
    }
}

#[cfg(unix)]
fn ps_field(pid: u32, field: &str) -> Option<String> {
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
fn ps_field(_: u32, _: &str) -> Option<String> {
    None
}

/// Validates that `ANTIGRAVITY_LS_ADDRESS` is a bare loopback `host:port`.
fn valid_loopback_address(address: &str) -> bool {
    if address.is_empty() || address.contains('/') || address.contains('@') || address.contains('?')
    {
        return false;
    }
    let Some((host, port)) = address.rsplit_once(':') else {
        return false;
    };
    let Ok(port) = port.parse::<u16>() else {
        return false;
    };
    port != 0 && matches!(host, "127.0.0.1" | "localhost" | "[::1]")
}

fn connect_post(
    address: &str,
    csrf: &str,
    method: &str,
    body: &JsonValue,
    timeout: Duration,
) -> Result<(u16, String), String> {
    if !valid_loopback_address(address) {
        return Err("Antigravity LS address must be a loopback host:port".into());
    }
    let client = reqwest::blocking::Client::builder()
        .timeout(timeout)
        .no_proxy()
        .build()
        .map_err(|e| format!("Cannot build Antigravity HTTP client: {e}"))?;
    let url = format!("http://{address}/product.v1.ConversationService/{method}");
    let response = client
        .post(url)
        .header("Content-Type", "application/json")
        .header("Connect-Protocol-Version", "1")
        .header("x-antigravity-csrf-token", csrf)
        .body(body.to_string())
        .send()
        .map_err(|e| format!("Antigravity ConversationService/{method} failed: {e}"))?;
    let status = response.status().as_u16();
    let text = response
        .text()
        .map_err(|e| format!("Cannot read Antigravity ConversationService/{method} body: {e}"))?;
    Ok((status, text))
}

fn http_get_conversation(
    address: &str,
    csrf: &str,
    conversation_id: &str,
) -> Result<ConversationLookup, String> {
    http_get_conversation_with_timeout(address, csrf, conversation_id, READ_TIMEOUT)
}

pub(super) fn http_get_conversation_with_timeout(
    address: &str,
    csrf: &str,
    conversation_id: &str,
    timeout: Duration,
) -> Result<ConversationLookup, String> {
    let (status, text) = connect_post(
        address,
        csrf,
        "GetConversation",
        &json!({"conversationId": conversation_id}),
        timeout,
    )?;
    if status == 404 {
        return Ok(ConversationLookup::Missing);
    }
    let parsed =
        crate::json_support::parse_value(&text, "Invalid Antigravity GetConversation response")?;
    if status == 200 {
        return Ok(ConversationLookup::Found(parsed));
    }
    if parsed["code"] == "not_found" {
        return Ok(ConversationLookup::Missing);
    }
    Err(format!(
        "Antigravity GetConversation returned HTTP {status}"
    ))
}

/// Maps a `ConversationLookup` to `(availability, host_status, active)`.
pub(super) fn classify_conversation_lookup(
    lookup: &ConversationLookup,
) -> (&'static str, &'static str, bool) {
    match lookup {
        ConversationLookup::Missing => ("missing", "missing", false),
        ConversationLookup::Found(conv) => {
            if conv["annotations"]["archived"].as_bool() == Some(true) {
                ("archived", "archived", false)
            } else {
                match conv["state"]["runState"].as_str() {
                    Some("RUN_STATE_RUNNING" | "RUN_STATE_CANCELLING") => ("busy", "running", true),
                    Some("RUN_STATE_IDLE") => ("idle", "idle", true),
                    _ => ("unknown", "unknown", false),
                }
            }
        }
    }
}

fn http_update_title(
    address: &str,
    csrf: &str,
    conversation_id: &str,
    title: &str,
) -> Result<(), String> {
    let (status, text) = connect_post(
        address,
        csrf,
        "UpdateConversation",
        &json!({"conversationId": conversation_id, "annotations": {"title": title}}),
        WRITE_TIMEOUT,
    )?;
    if status != 200 {
        return Err(format!(
            "Antigravity UpdateConversation returned HTTP {status}"
        ));
    }
    let parsed =
        crate::json_support::parse_value(&text, "Invalid Antigravity UpdateConversation response")?;
    if parsed["annotations"]["title"].as_str() != Some(title) {
        return Err("Antigravity title update did not read back the requested title".into());
    }
    Ok(())
}

fn http_create_conversation(
    address: &str,
    csrf: &str,
    project_id: &str,
    title: &str,
    prompt: &str,
) -> Result<String, String> {
    let (status, text) = connect_post(
        address,
        csrf,
        "CreateConversation",
        &json!({
            "projectId": project_id,
            "title": title,
            "prompt": [{"text": prompt}]
        }),
        WRITE_TIMEOUT,
    )?;
    if status != 200 {
        return Err(format!(
            "Antigravity CreateConversation returned HTTP {status}"
        ));
    }
    let parsed =
        crate::json_support::parse_value(&text, "Invalid Antigravity CreateConversation response")?;
    parsed["conversation"]["id"]
        .as_str()
        .filter(|id| claude_desktop::uuid_shaped(id))
        .map(str::to_owned)
        .ok_or_else(|| "Antigravity CreateConversation returned no valid conversation ID".into())
}

/// Returns true when the environment carries Antigravity caller markers.
/// Inherited foreign markers cannot override a Gemini/Antigravity claim.
pub(super) fn claimed(env: impl Fn(&str) -> Option<String>) -> bool {
    env("ANTIGRAVITY_CONVERSATION_ID").is_some_and(|v| !v.is_empty())
        || env("ANTIGRAVITY_AGENT").as_deref() == Some("1")
        || env("ANTIGRAVITY_LS_ADDRESS").is_some_and(|v| !v.is_empty())
}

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
        let saved = read_offer(root, index)?;
        Ok(saved["phase"] == "complete"
            && saved["session_id"] == receipt["session_id"]
            && saved["token"] == receipt["activation_token"]
            && offer_body_matches(root, index, role, &saved)?)
    })()
    .unwrap_or(false)
}

/// Verified Antigravity (Gemini) caller identity.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Caller {
    pub session: String,
    pub project_id: String,
    pub executable: PathBuf,
    pub app_data_dir: PathBuf,
    pub title: String,
    /// Durable scope without ephemeral LS port or CSRF token.
    pub scope: String,
    pub ls_address: String,
    pub csrf_token: String,
}

fn unsupported(detail: &str) -> String {
    format!("Antigravity (Gemini) caller identity is unsupported: {detail}; nothing was bound")
}

fn same_dir(a: &Path, b: &Path) -> bool {
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

fn safe_project_id(project_id: &str) -> bool {
    if project_id.is_empty()
        || project_id == "."
        || project_id == ".."
        || project_id.contains('/')
        || project_id.contains('\\')
        || project_id.contains("..")
        || project_id.contains('\0')
    {
        return false;
    }
    let mut components = Path::new(project_id).components();
    matches!(
        (components.next(), components.next()),
        (Some(std::path::Component::Normal(_)), None)
    )
}

fn percent_decode_uri_path(raw: &str) -> Option<String> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return None;
            }
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok()?;
            let val = u8::from_str_radix(hex, 16).ok()?;
            out.push(val);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn file_uri_to_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let rest = rest
        .strip_prefix("localhost")
        .filter(|tail| tail.starts_with('/'))
        .unwrap_or(rest);
    if !rest.starts_with('/') {
        return None;
    }
    let decoded = percent_decode_uri_path(rest)?;
    #[cfg(windows)]
    let decoded = {
        let bytes = decoded.as_bytes();
        if bytes.len() >= 3
            && bytes[0] == b'/'
            && bytes[1].is_ascii_alphabetic()
            && bytes[2] == b':'
        {
            decoded[1..].to_string()
        } else {
            decoded
        }
    };
    let trimmed = if decoded.len() > 1 {
        decoded.trim_end_matches('/')
    } else {
        decoded.as_str()
    };
    (!trimmed.is_empty()).then(|| PathBuf::from(trimmed))
}

fn verify_project_placement(
    probe: &dyn GeminiProbe,
    project_id: &str,
    root: &Path,
) -> Result<(), String> {
    if !safe_project_id(project_id) {
        return Err(unsupported(
            "ANTIGRAVITY_PROJECT_ID is not a valid project identifier",
        ));
    }
    let config_root = probe.gemini_config_root().ok_or_else(|| {
        unsupported("cannot locate Antigravity config root for project verification")
    })?;
    let project_file = config_root
        .join("projects")
        .join(format!("{project_id}.json"));
    let text = fs::read_to_string(&project_file).map_err(|_| {
        unsupported("the Antigravity project configuration for ANTIGRAVITY_PROJECT_ID is missing")
    })?;
    let parsed =
        crate::json_support::parse_value(&text, "Invalid Antigravity project configuration")
            .map_err(|_| unsupported("the Antigravity project configuration is invalid"))?;
    if let Some(id) = parsed["id"].as_str() {
        if id != project_id {
            return Err(unsupported(
                "the Antigravity project configuration ID does not match ANTIGRAVITY_PROJECT_ID",
            ));
        }
    }
    let resources = parsed["projectResources"]["resources"]
        .as_array()
        .filter(|rows| !rows.is_empty())
        .ok_or_else(|| unsupported("the Antigravity project has no configured folder resources"))?;
    let matches = resources.iter().any(|entry| {
        entry["folderUri"]
            .as_str()
            .and_then(file_uri_to_path)
            .is_some_and(|folder| same_dir(&folder, root))
    });
    if !matches {
        return Err(unsupported(
            "the repository is not a registered folder resource of ANTIGRAVITY_PROJECT_ID",
        ));
    }
    Ok(())
}

pub(crate) fn caller(probe: &dyn GeminiProbe, root: &Path) -> Result<Option<Caller>, String> {
    caller_with_repo_scope(probe, Some(root))
}

pub(crate) fn caller_for_contacts(probe: &dyn GeminiProbe) -> Result<Option<Caller>, String> {
    caller_with_repo_scope(probe, None)
}

fn caller_with_repo_scope(
    probe: &dyn GeminiProbe,
    target_root: Option<&Path>,
) -> Result<Option<Caller>, String> {
    if !claimed(|key| probe.env(key)) {
        return Ok(None);
    }
    if probe.env("ANTIGRAVITY_AGENT").as_deref() != Some("1") {
        return Err(unsupported(
            "native agent shell marker ANTIGRAVITY_AGENT=1 is missing",
        ));
    }
    let session = probe
        .env("ANTIGRAVITY_CONVERSATION_ID")
        .filter(|id| claude_desktop::uuid_shaped(id))
        .ok_or_else(|| unsupported("ANTIGRAVITY_CONVERSATION_ID is missing or not a valid UUID"))?;
    let ls_address = probe
        .env("ANTIGRAVITY_LS_ADDRESS")
        .filter(|addr| valid_loopback_address(addr))
        .ok_or_else(|| unsupported("ANTIGRAVITY_LS_ADDRESS is missing or not loopback"))?;
    let csrf_token = probe
        .env("ANTIGRAVITY_CSRF_TOKEN")
        .filter(|t| !t.is_empty())
        .ok_or_else(|| unsupported("ANTIGRAVITY_CSRF_TOKEN is missing"))?;
    let app_data_dir = probe
        .env("ANTIGRAVITY_APP_DATA_DIR")
        .filter(|d| !d.is_empty())
        .ok_or_else(|| unsupported("ANTIGRAVITY_APP_DATA_DIR is missing"))?;
    let project_id = probe
        .env("ANTIGRAVITY_PROJECT_ID")
        .filter(|p| !p.is_empty())
        .ok_or_else(|| unsupported("ANTIGRAVITY_PROJECT_ID is missing"))?;
    if !safe_project_id(&project_id) {
        return Err(unsupported(
            "ANTIGRAVITY_PROJECT_ID is not a valid project identifier",
        ));
    }

    if let Some(root) = target_root {
        let cwd = probe
            .current_dir()
            .map_err(|e| unsupported(&format!("cannot inspect cwd: {e}")))?;
        let cwd_matches = RepoRuntime::discover_from_path(&cwd)
            .map(|discovered| same_dir(&discovered.authoritative_repo_root(), root))
            .unwrap_or_else(|_| same_dir(&cwd, root));
        if !cwd_matches {
            return Err(unsupported(
                "the shell cwd is outside the assigned repository/worktree",
            ));
        }
        verify_project_placement(probe, &project_id, root)?;
    }

    // Nearest provider ancestor must be Antigravity (`agy` / `Antigravity`).
    let mut executable = None;
    for pid in probe.ancestry() {
        if let Some(path) = probe.executable(pid) {
            if let Some(provider) = provider_for_executable(&path) {
                if provider == SessionProvider::Gemini {
                    executable = Some(path);
                    break;
                }
                return Err(unsupported(
                    "another native provider runtime lies inside the Antigravity shell",
                ));
            }
        }
    }
    let executable = executable.ok_or_else(|| {
        unsupported("no Antigravity/agy executable was found in the process chain")
    })?;

    let conv = match probe.get_conversation(&ls_address, &csrf_token, &session)? {
        ConversationLookup::Found(conv) => conv,
        ConversationLookup::Missing => {
            return Err(unsupported(
                "the claimed conversation was not found in the local Antigravity server",
            ));
        }
    };
    if conv["id"].as_str() != Some(session.as_str()) {
        return Err(unsupported(
            "the returned Antigravity conversation ID does not match",
        ));
    }
    if conv["metadata"]["projectId"].as_str() != Some(project_id.as_str()) {
        return Err(unsupported(
            "the conversation projectId does not match ANTIGRAVITY_PROJECT_ID",
        ));
    }
    if conv["annotations"]["archived"].as_bool() == Some(true) {
        return Err(unsupported(
            "the calling Antigravity conversation is archived",
        ));
    }
    let title = conv["annotations"]["title"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let scope = format!("antigravity\n{app_data_dir}\n{project_id}");
    Ok(Some(Caller {
        session,
        project_id,
        executable,
        app_data_dir: PathBuf::from(app_data_dir),
        title,
        scope,
        ls_address,
        csrf_token,
    }))
}

pub(super) fn system_caller(root: &Path) -> Result<Option<Caller>, String> {
    caller(&SystemProbe, root)
}

pub(super) fn system_contacts_caller() -> Result<Option<Caller>, String> {
    caller_for_contacts(&SystemProbe)
}

fn offer_path(root: &Path, index: u32) -> PathBuf {
    root.join(format!(
        ".ait/team-session-bootstrap/agent-{index}.gemini-activation"
    ))
}

fn host_path(root: &Path, index: u32) -> PathBuf {
    root.join(format!(".ait/team-session-bootstrap/agent-{index}.host"))
}

fn digest(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}

fn agent_state(agent: &Agent) -> JsonValue {
    json!({
        "name": agent.name,
        "session": agent.session,
        "role": agent.role,
        "archived": agent.archived,
        "provider": claude_desktop::provider_name(agent)
    })
}

fn read_agents(repo: &RepoRuntime) -> Result<Vec<Agent>, String> {
    single_team::read(&repo.binary_db_stores::<1>().local_db()).map_err(|e| e.to_string())
}

fn bound_index(agents: &[Agent], caller: &Caller) -> Option<u32> {
    agents
        .iter()
        .position(|a| a.provider == SessionProvider::Gemini && a.session == caller.session)
        .map(|i| i as u32)
}

fn gemini_pm(agents: &[Agent]) -> Option<u32> {
    agents
        .iter()
        .position(|a| {
            !a.archived
                && a.provider == SessionProvider::Gemini
                && !a.session.is_empty()
                && a.role == Some(0)
        })
        .map(|i| i as u32)
}

fn read_offer(root: &Path, index: u32) -> Result<JsonValue, String> {
    let offer = sessions::read_json(&offer_path(root, index))?;
    if !offer.is_null()
        && (offer["version"] != 1
            || offer["provider"] != "gemini"
            || offer["repository"] != json!(root)
            || offer["agent_index"] != index
            || !matches!(offer["kind"].as_str(), Some("current" | "member"))
            || !matches!(
                offer["phase"].as_str(),
                Some("offered" | "acknowledged" | "complete")
            )
            || offer["token"].as_str().is_none_or(str::is_empty))
    {
        return Err("Invalid Gemini activation evidence; preserve it for recovery".into());
    }
    Ok(offer)
}

fn offer_body_matches(
    root: &Path,
    index: u32,
    role: &roles::Role,
    offer: &JsonValue,
) -> Result<bool, String> {
    Ok(offer["role_index"] == role.index
        && offer["revision"] == role.revision
        && offer["role_digest"] == digest(&sessions::context_at(root, index, role)?))
}

fn live_offer(
    repo: &RepoRuntime,
    agents: &[Agent],
    index: u32,
    offer: &JsonValue,
) -> Result<bool, String> {
    if offer.is_null() || offer["phase"] == "complete" {
        return Ok(false);
    }
    let Some(agent) = agents.get(index as usize) else {
        return Ok(false);
    };
    let Some(role_index) = offer["role_index"]
        .as_u64()
        .and_then(|r| u32::try_from(r).ok())
    else {
        return Ok(false);
    };
    let Ok(role) = roles::load(repo, role_index) else {
        return Ok(false);
    };
    if !offer_body_matches(&repo.authoritative_repo_root(), index, &role, offer).unwrap_or(false) {
        return Ok(false);
    }
    let session = offer["session_id"].as_str();
    let committed =
        session.is_some_and(|s| agent.provider == SessionProvider::Gemini && agent.session == s);
    if offer["expected_agent"] != agent_state(agent) && !committed {
        return Ok(false);
    }
    if role_index == 0 && gemini_pm(agents).is_some_and(|i| i != index) {
        return Ok(false);
    }
    let bound_elsewhere = session.is_some_and(|s| {
        agents.iter().enumerate().any(|(i, a)| {
            i as u32 != index && a.provider == SessionProvider::Gemini && a.session == s
        })
    });
    Ok(!bound_elsewhere)
}

fn codex_preparation(repo: &RepoRuntime, index: u32) -> Result<bool, String> {
    let root = repo.authoritative_repo_root();
    let files = ["pending", "assignment", "retired"].iter().any(|kind| {
        root.join(format!(".ait/team-session-bootstrap/agent-{index}.{kind}"))
            .exists()
    });
    Ok(files || (index == 0 && activation::pending(repo)?.is_some()))
}

pub(super) fn held(repo: &RepoRuntime, agents: &[Agent], index: u32) -> Result<bool, String> {
    live_offer(
        repo,
        agents,
        index,
        &read_offer(&repo.authoritative_repo_root(), index)?,
    )
}

pub(super) fn foreign_pm_offer(
    repo: &RepoRuntime,
    agents: &[Agent],
    caller: &Caller,
) -> Result<Option<JsonValue>, String> {
    let root = repo.authoritative_repo_root();
    for index in 0..agents.len() as u32 {
        let offer = read_offer(&root, index)?;
        if offer["kind"] == "current"
            && offer["role_index"] == 0
            && offer["session_id"] != caller.session.as_str()
            && live_offer(repo, agents, index, &offer)?
        {
            return Ok(Some(offer));
        }
    }
    Ok(None)
}

fn pending_role(root: &Path, index: u32) -> Result<(), String> {
    let mut loaded = sessions::loaded_receipt(root, index)?;
    if !loaded.is_null() {
        loaded["phase"] = json!("injecting");
        fence(&sessions::loaded_path(root, index), &loaded.to_string())?;
    }
    Ok(())
}

pub(super) fn bootstrap(repo: &RepoRuntime, caller: &Caller) -> Result<JsonValue, String> {
    bootstrap_with_probe(repo, caller, &SystemProbe)
}

pub(crate) fn bootstrap_with_probe(
    repo: &RepoRuntime,
    caller: &Caller,
    probe: &dyn GeminiProbe,
) -> Result<JsonValue, String> {
    let agents = read_agents(repo)?;
    if let Some(index) = bound_index(&agents, caller) {
        return ensure_with_probe(repo, caller, probe, index, None);
    }
    let root = repo.authoritative_repo_root();
    for index in 0..agents.len() as u32 {
        let prior = read_offer(&root, index)?;
        if prior["kind"] == "current"
            && prior["role_index"] == 0
            && prior["session_id"] == caller.session.as_str()
            && live_offer(repo, &agents, index, &prior)?
        {
            return ensure_with_probe(repo, caller, probe, index, Some(0));
        }
    }
    let index =
        claude_desktop::next_unused(repo, &agents)?.ok_or("No unused Agent identity remains")?;
    ensure_with_probe(repo, caller, probe, index, Some(0))
}

pub(super) fn ensure(
    repo: &RepoRuntime,
    caller: &Caller,
    index: u32,
    requested: Option<u32>,
) -> Result<JsonValue, String> {
    ensure_with_probe(repo, caller, &SystemProbe, index, requested)
}

pub(crate) fn ensure_with_probe(
    repo: &RepoRuntime,
    caller: &Caller,
    probe: &dyn GeminiProbe,
    index: u32,
    requested: Option<u32>,
) -> Result<JsonValue, String> {
    let agents = read_agents(repo)?;
    let target = agents.get(index as usize).cloned().ok_or("Unknown Agent")?;
    if target.archived {
        return Err("Archived Agent cannot be assigned".into());
    }
    let mine = bound_index(&agents, caller);
    if !target.session.is_empty() && target.provider != SessionProvider::Gemini {
        let owner = match target.provider {
            SessionProvider::Codex => "Codex",
            SessionProvider::Claude => "Claude",
            SessionProvider::OpenCode => "OpenCode",
            SessionProvider::Gemini => "Gemini",
        };
        return Err(format!(
            "Agent {index} ({}) belongs to {owner}; Gemini manages only Gemini Agents",
            target.name
        ));
    }
    if !target.session.is_empty() {
        let role_index = target.role.ok_or("Bound Agent has no role")?;
        if requested.is_some_and(|r| r != role_index) {
            return Err(
                "Changing a bound Gemini Agent's role is unsupported; binding retained".into(),
            );
        }
        let role = roles::load(repo, role_index)?;
        if mine == Some(index) {
            return offer_current(repo, caller, probe, index, &target, &role);
        }
        return member_reload(repo, caller, probe, index, &target, &role);
    }
    if codex_preparation(repo, index)? {
        return Err(
            "Agent has unfinished Codex preparation; reconcile it before Gemini assignment".into(),
        );
    }
    if claude_desktop::held(repo, &agents, index)? {
        return Err("A Claude Desktop activation holds this Agent".into());
    }
    if opencode::held(repo, index)? {
        return Err("An original OpenCode activation holds this Agent".into());
    }
    let role_index = requested
        .or_else(|| {
            single_team::BASE_SEATS
                .iter()
                .find(|(id, _)| *id == index)
                .map(|(_, r)| *r)
        })
        .ok_or("Specify --role for a new member")?;
    let role = roles::load(repo, role_index)?;
    if role_index == 2 && !registered(repo)? {
        return Err("Reviewer is pending ait-server registration".into());
    }
    if role_index == 0 {
        if let Some(i) = mine {
            return Err(format!(
                "This Antigravity conversation is already Agent {i}; no adoption attempted"
            ));
        }
        if let Some(i) = gemini_pm(&agents) {
            return Err(format!(
                "Agent {i} is already the Gemini PM; at most one Gemini PM is allowed"
            ));
        }
        return offer_current(repo, caller, probe, index, &target, &role);
    }
    let pm = mine
        .filter(|i| agents[*i as usize].role == Some(0))
        .ok_or("Only the bound Gemini PM creates Gemini members; adopt a PM with --role 0 first")?;
    offer_member(repo, caller, probe, index, &target, &role, pm)
}

fn member_reload(
    repo: &RepoRuntime,
    caller: &Caller,
    probe: &dyn GeminiProbe,
    index: u32,
    target: &Agent,
    role: &roles::Role,
) -> Result<JsonValue, String> {
    let root = repo.authoritative_repo_root();
    let title = sessions::session_title(repo, target, role);
    if fs::read_to_string(host_path(&root, index)).ok().as_deref() == Some(caller.scope.as_str()) {
        let _ = probe.update_title(
            &caller.ls_address,
            &caller.csrf_token,
            &target.session,
            &title,
        );
    }
    let message = format!(
        "AIT Agent Teams: run `ait team session ensure --agent {index}` from {} and follow its output to refresh your role and title.",
        root.display()
    );
    Ok(json!({
        "status": "activation_required",
        "action": "member_reload",
        "provider": "gemini",
        "agent_index": index,
        "name": target.name,
        "session_id": target.session,
        "title": title,
        "role_index": role.index,
        "role_revision_index": role.revision,
        "instructions": "This Gemini (Antigravity) Agent refreshes its own role. Send it the listed message once; its next ensure and acknowledgment confirm delivery.",
        "app_actions": [{
            "tool": "send_message",
            "arguments": {"Recipient": target.session, "Message": message}
        }],
        "work_started": false
    }))
}

fn offer_current(
    repo: &RepoRuntime,
    caller: &Caller,
    probe: &dyn GeminiProbe,
    index: u32,
    target: &Agent,
    role: &roles::Role,
) -> Result<JsonValue, String> {
    let root = repo.authoritative_repo_root();
    let title = sessions::session_title(repo, target, role);
    if caller.title != title {
        probe.update_title(
            &caller.ls_address,
            &caller.csrf_token,
            &caller.session,
            &title,
        )?;
    }
    let bound_here = target.provider == SessionProvider::Gemini
        && target.session == caller.session
        && target.role == Some(role.index);
    let scope_matches =
        fs::read_to_string(host_path(&root, index)).ok().as_deref() == Some(caller.scope.as_str());
    let loaded = bound_here
        && scope_matches
        && sessions::receipt_matches(
            &sessions::loaded_receipt(&root, index)?,
            target,
            index,
            role,
        );
    if loaded {
        return Ok(json!({
            "status": "ready",
            "action": "reused_current",
            "provider": "gemini",
            "agent_index": index,
            "name": target.name,
            "session_id": caller.session,
            "title": title,
            "role_index": role.index,
            "role_revision_index": role.revision,
            "role_reload_status": "complete",
            "work_started": false
        }));
    }
    let delivery = sessions::context(repo, index, role)?;
    let mut saved = json!({
        "version": 1,
        "provider": "gemini",
        "repository": root,
        "agent_index": index,
        "kind": "current",
        "session_id": caller.session,
        "requested_by": caller.session,
        "expected_agent": agent_state(target),
        "host_scope": caller.scope,
        "role_index": role.index,
        "revision": role.revision,
        "role_digest": digest(&delivery),
        "title": title,
        "phase": "offered"
    });
    let token = digest(&saved.to_string());
    saved["token"] = json!(token);
    let prior = read_offer(&root, index)?;
    let prior_live = live_offer(repo, &read_agents(repo)?, index, &prior)?;
    if prior_live && prior["phase"] == "acknowledged" && prior["token"] != token.as_str() {
        return Err(
            "Another Gemini acknowledgment for this Agent is unfinished; finish it first".into(),
        );
    }
    if prior_live && prior["phase"] == "offered" && prior["requested_by"] != caller.session.as_str()
    {
        return Err(
            "Another Antigravity conversation's offer for this Agent is pending; continue there"
                .into(),
        );
    }
    let repeat = prior == saved;
    fence(&offer_path(&root, index), &saved.to_string())?;
    pending_role(&root, index)?;
    sessions::verify(repo, index, target, role)?;
    let acknowledgment = format!("ait team session acknowledge --activation {token}");
    Ok(json!({
        "status": "activation_required",
        "action": if bound_here { "refresh_current" } else { "activate_current" },
        "provider": "gemini",
        "agent_index": index,
        "name": target.name,
        "session_id": caller.session,
        "title": title,
        "role_index": role.index,
        "role_revision_index": role.revision,
        "role_artifact_path": role.path,
        "role_reload_status": "pending",
        "activation_token": token,
        "acknowledgment_command": acknowledgment,
        "instructions": format!(
            "Continue Agent Teams activation in this same Antigravity conversation. {} Run `{acknowledgment}` from {} to confirm the binding and role receipt. Do not start work or another session.",
            if repeat {
                "Reuse the complete role from the preceding identical offer; fetch role_artifact_path and AGENTS.md only if they are missing from context."
            } else {
                "Apply the complete role_instructions below before acknowledging."
            },
            root.display()
        ),
        "app_actions": [],
        "role_instructions": if repeat { JsonValue::Null } else { json!(delivery) },
        "work_started": false
    }))
}

fn offer_member(
    repo: &RepoRuntime,
    caller: &Caller,
    probe: &dyn GeminiProbe,
    index: u32,
    target: &Agent,
    role: &roles::Role,
    pm: u32,
) -> Result<JsonValue, String> {
    let root = repo.authoritative_repo_root();
    let title = sessions::session_title(repo, target, role);
    let delivery = sessions::context(repo, index, role)?;
    let prior = read_offer(&root, index)?;
    let prior_live = live_offer(repo, &read_agents(repo)?, index, &prior)?;
    if prior_live {
        if prior["requested_by"] != caller.session.as_str() {
            return Err(
                "Another Antigravity conversation's offer for this Agent is pending; continue there"
                    .into(),
            );
        }
        if let Some(existing_session) = prior["session_id"].as_str().filter(|s| !s.is_empty()) {
            let token = prior["token"].as_str().unwrap_or_default();
            return Ok(json!({
                "status": "pending",
                "action": "member_pending",
                "provider": "gemini",
                "pm_agent_index": pm,
                "agent_index": index,
                "name": target.name,
                "session_id": existing_session,
                "title": title,
                "role_index": role.index,
                "role_revision_index": role.revision,
                "role_artifact_path": role.path,
                "activation_token": token,
                "acknowledgment_command": format!("ait team session acknowledge --activation {token}"),
                "detail": "Member conversation already created; awaiting acknowledgment in that conversation",
                "work_started": false
            }));
        }
    }
    let mut saved = json!({
        "version": 1,
        "provider": "gemini",
        "repository": root,
        "agent_index": index,
        "kind": "member",
        "session_id": JsonValue::Null,
        "requested_by": caller.session,
        "expected_agent": agent_state(target),
        "host_scope": caller.scope,
        "role_index": role.index,
        "revision": role.revision,
        "role_digest": digest(&delivery),
        "title": title,
        "phase": "offered"
    });
    let token = digest(&saved.to_string());
    saved["token"] = json!(token);
    fence(&offer_path(&root, index), &saved.to_string())?;
    sessions::verify(repo, index, target, role)?;
    let acknowledgment = format!("ait team session acknowledge --activation {token}");
    let prompt = format!(
        "You are joining AIT Agent Teams in {root} as Agent {index}, {name}, with the {role_title} role. First run `{acknowledgment}` from {root}. It verifies this Antigravity conversation, binds it as Gemini and returns your complete role. Apply that role, then wait for your PM's assignment. Do not start other work or another conversation.",
        root = root.display(),
        name = target.name,
        role_title = role.title
    );
    let created_id = probe.create_conversation(
        &caller.ls_address,
        &caller.csrf_token,
        &caller.project_id,
        &title,
        &prompt,
    )?;
    saved["session_id"] = json!(created_id);
    fence(&offer_path(&root, index), &saved.to_string())?;
    Ok(json!({
        "status": "pending",
        "action": "member_created",
        "provider": "gemini",
        "pm_agent_index": pm,
        "agent_index": index,
        "name": target.name,
        "session_id": created_id,
        "title": title,
        "role_index": role.index,
        "role_revision_index": role.revision,
        "role_artifact_path": role.path,
        "activation_token": token,
        "acknowledgment_command": acknowledgment,
        "detail": "Antigravity member conversation created; awaiting acknowledgment in that conversation",
        "work_started": false
    }))
}

fn find_offer(root: &Path, token: &str) -> Result<Option<(u32, JsonValue)>, String> {
    let dir = root.join(".ait/team-session-bootstrap");
    let Ok(entries) = fs::read_dir(&dir) else {
        return Ok(None);
    };
    for entry in entries {
        let name = entry.map_err(|e| e.to_string())?.file_name();
        let Some(index) = name
            .to_str()
            .and_then(|n| n.strip_prefix("agent-"))
            .and_then(|n| n.strip_suffix(".gemini-activation"))
            .and_then(|n| n.parse::<u32>().ok())
        else {
            continue;
        };
        let offer = read_offer(root, index)?;
        if offer["token"] == token {
            return Ok(Some((index, offer)));
        }
    }
    Ok(None)
}

pub(super) fn acknowledge(
    repo: &RepoRuntime,
    caller: &Caller,
    token: &str,
) -> Result<JsonValue, String> {
    acknowledge_with_probe(repo, caller, &SystemProbe, token)
}

pub(crate) fn acknowledge_with_probe(
    repo: &RepoRuntime,
    caller: &Caller,
    probe: &dyn GeminiProbe,
    token: &str,
) -> Result<JsonValue, String> {
    let root = repo.authoritative_repo_root();
    let (index, mut saved) =
        find_offer(&root, token)?.ok_or("No Gemini activation offer matches this token")?;
    if saved["host_scope"] != caller.scope.as_str() {
        return Err("Native Antigravity project/store changed; acknowledgment refused".into());
    }
    let role_index = saved["role_index"]
        .as_u64()
        .and_then(|r| u32::try_from(r).ok())
        .ok_or("Invalid offered role")?;
    let role = roles::load(repo, role_index)?;
    if !offer_body_matches(&root, index, &role, &saved)?
        || fs::read_to_string(root.join(&role.path)).map_err(|e| e.to_string())? != role.body
    {
        return Err(format!(
            "Role or AGENTS.md changed after the offer; run `ait team session ensure --agent {index}` again"
        ));
    }
    let member = saved["kind"] == "member";
    if member {
        if saved["requested_by"] == caller.session.as_str() {
            return Err(
                "The PM cannot acknowledge its own member offer; acknowledge in the new conversation"
                    .into(),
            );
        }
        if saved["session_id"]
            .as_str()
            .is_some_and(|s| s != caller.session)
        {
            return Err(
                "This member activation belongs to another Antigravity conversation".into(),
            );
        }
    } else if saved["session_id"] != caller.session.as_str() {
        return Err("This acknowledgment belongs to another Antigravity conversation".into());
    }
    let agents = read_agents(repo)?;
    if let Some(i) = bound_index(&agents, caller).filter(|i| *i != index) {
        return Err(format!(
            "This Antigravity conversation is already Agent {i}; acknowledgment refused"
        ));
    }
    let before = sessions::current(repo, index)?;
    let title = sessions::session_title(repo, &before, &role);
    if saved["title"] != title.as_str() {
        return Err(format!(
            "Offered title differs from the current repository name; run `ait team session ensure --agent {index}` again"
        ));
    }
    let already = !before.archived
        && before.provider == SessionProvider::Gemini
        && before.session == caller.session
        && before.role == Some(role.index);
    if saved["expected_agent"] != agent_state(&before) && !(saved["phase"] != "offered" && already)
    {
        return Err("Agent binding changed after the offer; acknowledgment refused".into());
    }
    if role.index == 0 && gemini_pm(&agents).is_some_and(|i| i != index) {
        return Err("Another Gemini PM is bound; acknowledgment refused".into());
    }
    if caller.title != title {
        probe.update_title(
            &caller.ls_address,
            &caller.csrf_token,
            &caller.session,
            &title,
        )?;
    }
    let delivery = if member {
        json!(sessions::context(repo, index, &role)?)
    } else {
        JsonValue::Null
    };
    sessions::verify(repo, index, &before, &role)?;
    saved["phase"] = json!("acknowledged");
    saved["session_id"] = json!(caller.session);
    fence(&offer_path(&root, index), &saved.to_string())?;
    fence(&host_path(&root, index), &caller.scope)?;
    single_team::assign_for_executable(
        &repo.binary_db_stores::<1>().local_db(),
        index,
        &before,
        role.index,
        &caller.session,
        &caller.executable,
    )
    .map_err(|e| e.to_string())?;
    let mut expected = before.clone();
    expected.session = caller.session.clone();
    expected.role = Some(role.index);
    expected.provider = SessionProvider::Gemini;
    sessions::verify(repo, index, &expected, &role)?;
    let mut loaded = sessions::loaded_record(&root, index, &caller.session, &role);
    loaded["delivery_method"] = json!(DELIVERY);
    loaded["activation_token"] = json!(token);
    fence(&sessions::loaded_path(&root, index), &loaded.to_string())?;
    saved["phase"] = json!("complete");
    fence(&offer_path(&root, index), &saved.to_string())?;
    Ok(json!({
        "status": "ready",
        "action": "activated",
        "provider": "gemini",
        "agent_index": index,
        "name": before.name,
        "session_id": caller.session,
        "title": title,
        "role_index": role.index,
        "role_revision_index": role.revision,
        "role_reload_status": "complete",
        "delivery_method": DELIVERY,
        "instructions": if member {
            json!("Apply the complete role_instructions below, then wait for your PM's assignment.")
        } else {
            JsonValue::Null
        },
        "role_instructions": delivery,
        "work_started": false
    }))
}

/// Read-only status query against the caller's running Antigravity LS when
/// available. Returns `None` outside Antigravity or when observation fails.
pub(super) fn system_conversation_status(session_id: &str) -> Option<ConversationLookup> {
    let address = std::env::var("ANTIGRAVITY_LS_ADDRESS").ok()?;
    let csrf = std::env::var("ANTIGRAVITY_CSRF_TOKEN").ok()?;
    if !valid_loopback_address(&address) || csrf.is_empty() {
        return None;
    }
    http_get_conversation(&address, &csrf, session_id).ok()
}

struct HostScopeMetadata {
    app_data_dir: PathBuf,
    project_id: Option<String>,
}

fn host_metadata(root: &Path, index: u64) -> Option<HostScopeMetadata> {
    let text =
        fs::read_to_string(root.join(format!(".ait/team-session-bootstrap/agent-{index}.host")))
            .ok()?;
    let mut lines = text.lines().map(|line| line.trim_end_matches('\r'));
    let kind = lines.next()?;
    let app_data_dir = lines.next().filter(|dir| !dir.is_empty())?;
    let project_id = lines
        .next()
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_owned);
    (kind == "antigravity").then(|| HostScopeMetadata {
        app_data_dir: PathBuf::from(app_data_dir),
        project_id,
    })
}

fn host_app_data_dir(root: &Path, index: u64) -> Option<PathBuf> {
    host_metadata(root, index).map(|meta| meta.app_data_dir)
}

fn host_socket_path(root: &Path, index: u64) -> Option<PathBuf> {
    host_app_data_dir(root, index).map(|dir| sidecar::default_socket_path(&dir))
}

/// Adds each bound Gemini (Antigravity) member's title, live run-state
/// observation (when invoked from Antigravity), and the caller's `delivery`.
pub(super) fn project_contacts(
    repo: &RepoRuntime,
    members: &mut [JsonValue],
    caller: &ContactsCaller,
    lookup: impl FnMut(&str) -> Option<ConversationLookup>,
) {
    let fallback_app_data_dir = std::env::var("ANTIGRAVITY_APP_DATA_DIR")
        .ok()
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from);
    project_contacts_with_probes(
        repo,
        members,
        caller,
        lookup,
        sidecar::probe_health,
        sidecar::probe_conversation_status,
        fallback_app_data_dir.as_deref(),
    );
}

#[cfg(test)]
pub(super) fn project_contacts_with_sidecar(
    repo: &RepoRuntime,
    members: &mut [JsonValue],
    caller: &ContactsCaller,
    lookup: impl FnMut(&str) -> Option<ConversationLookup>,
    probe_sidecar: impl FnMut(&Path) -> bool,
) {
    project_contacts_with_probes(
        repo,
        members,
        caller,
        lookup,
        probe_sidecar,
        |_, _| None,
        None,
    );
}

pub(super) fn project_contacts_with_probes(
    repo: &RepoRuntime,
    members: &mut [JsonValue],
    caller: &ContactsCaller,
    mut lookup: impl FnMut(&str) -> Option<ConversationLookup>,
    mut probe_sidecar: impl FnMut(&Path) -> bool,
    mut probe_status: impl FnMut(&Path, &str) -> Option<sidecar::SidecarConversationStatus>,
    fallback_app_data_dir: Option<&Path>,
) {
    let root = repo.authoritative_repo_root();
    let mut probed_sockets: BTreeMap<PathBuf, bool> = BTreeMap::new();
    for member in members {
        let Some(session) = member["session_id"]
            .as_str()
            .filter(|s| !s.is_empty() && member["provider"] == "gemini")
            .map(str::to_owned)
        else {
            continue;
        };
        if let (Some(name), Some(role_title)) =
            (member["name"].as_str(), member["role_title"].as_str())
        {
            member["session_title"] = json!(sessions::title_text(repo, name, role_title));
        }
        let direct_lookup = lookup(&session);
        let direct_missing = direct_lookup.is_none();
        let mut target_unavailable = false;
        if let Some(ref conv_lookup) = direct_lookup {
            let (availability, host_status, _) = classify_conversation_lookup(conv_lookup);
            member["availability"] = json!(availability);
            member["host_status"] = json!(host_status);
            target_unavailable = matches!(availability, "archived" | "missing");
        } else {
            member["availability"] = json!("unknown");
            member["host_status"] = json!("unknown");
        }
        let delivery = match caller {
            ContactsCaller::Gemini { session: own, .. } if *own == session => None,
            ContactsCaller::Other => None,
            _ if target_unavailable => Some(json!({
                "route": "unavailable",
                "detail": "Target Antigravity conversation is archived or missing"
            })),
            ContactsCaller::Gemini {
                project_id: caller_project_id,
                ..
            } => {
                let host = member["agent_index"]
                    .as_u64()
                    .and_then(|idx| host_metadata(&root, idx));
                let same_project = host
                    .as_ref()
                    .and_then(|meta| meta.project_id.as_deref())
                    .is_some_and(|target_project_id| target_project_id == caller_project_id);
                if !same_project {
                    Some(json!({
                        "route": "unavailable",
                        "detail": "Target Antigravity conversation belongs to another project; native agentapi send-message enforces same-project isolation (rpc PermissionDenied)"
                    }))
                } else {
                    let agentapi = host
                        .map(|meta| meta.app_data_dir)
                        .or_else(|| fallback_app_data_dir.map(Path::to_path_buf))
                        .map(|dir| dir.join("bin").join("agentapi"))
                        .filter(|path| path.is_file());
                    if let Some(agentapi_path) = agentapi {
                        Some(json!({
                            "route": "antigravity_agentapi_send",
                            "argv": [
                                agentapi_path.to_string_lossy().as_ref(),
                                "send-message",
                                session,
                                MESSAGE
                            ],
                            "placeholder": MESSAGE,
                            "instructions": "Replace <message> in argv with your literal message argument and execute argv directly."
                        }))
                    } else {
                        Some(json!({
                            "route": "unavailable",
                            "detail": "Antigravity agentapi executable is unavailable"
                        }))
                    }
                }
            }
            ContactsCaller::Codex(_) | ContactsCaller::Claude(_) | ContactsCaller::OpenCode(_) => {
                let healthy_socket = member["agent_index"]
                    .as_u64()
                    .and_then(|idx| host_socket_path(&root, idx))
                    .and_then(|socket_path| {
                        let healthy = *probed_sockets
                            .entry(socket_path.clone())
                            .or_insert_with(|| probe_sidecar(&socket_path));
                        healthy.then_some(socket_path)
                    });
                if let Some(socket_path) = healthy_socket {
                    if direct_missing {
                        if let Some(status) = probe_status(&socket_path, &session) {
                            member["availability"] = json!(status.availability);
                            member["host_status"] = json!(status.host_status);
                            target_unavailable =
                                matches!(status.availability.as_str(), "archived" | "missing");
                        }
                    }
                    if target_unavailable {
                        Some(json!({
                            "route": "unavailable",
                            "detail": "Target Antigravity conversation is archived or missing"
                        }))
                    } else {
                        let socket_str = socket_path.to_string_lossy().into_owned();
                        Some(json!({
                            "route": "antigravity_sidecar_send",
                            "socket_path": socket_str,
                            "method": "POST",
                            "url": "http://localhost/send",
                            "body": {"conversation_id": session, "message": MESSAGE},
                            "argv": [
                                "curl", "-sS", "--fail-with-body",
                                "--unix-socket", socket_str,
                                "-X", "POST", "http://localhost/send",
                                "-H", "Content-Type: application/json",
                                "--data-binary", "@-"
                            ],
                            "placeholder": MESSAGE,
                            "instructions": "Replace <message> in body with your literal message text, serialize body as JSON, and pipe it to stdin of argv."
                        }))
                    }
                } else {
                    Some(json!({
                        "route": "unavailable",
                        "detail": "Antigravity sidecar bridge socket is unavailable; enable Agent Teams from Antigravity Desktop or check sidecar status"
                    }))
                }
            }
        };
        if let Some(delivery) = delivery {
            member["delivery"] = delivery;
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
