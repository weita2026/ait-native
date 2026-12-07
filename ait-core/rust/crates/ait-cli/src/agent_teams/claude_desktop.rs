//! Claude Desktop Agents: native caller evidence, PM adoption and member onboarding.
//!
//! The provider bit decides ownership: a Claude caller manages only Claude-bound
//! Agents and unbound identities. `CODEX_THREAD_ID` keeps precedence, and nothing
//! here opens a Codex host. Desktop app tools are returned as app actions for the
//! calling model; Core never invokes them.
use super::*;
use ait_core::agent_binary_db::{provider_for_executable, SessionProvider};
use sha2::{Digest, Sha256};
use std::path::PathBuf;

/// `delivery_method` of a Claude Desktop loaded-role receipt.
pub(super) const DELIVERY: &str = "claude_desktop_acknowledged";

/// Native observations behind a Claude Desktop caller identity.
pub(crate) trait DesktopProbe {
    fn env(&self, key: &str) -> Option<String>;
    fn current_pid(&self) -> u32;
    fn parent_pid(&self, pid: u32) -> Option<u32>;
    fn executable(&self, pid: u32) -> Option<PathBuf>;
    fn inventory(&self, executable: &Path) -> Result<JsonValue, String>;
    fn home(&self) -> Option<PathBuf>;
}

pub(crate) struct SystemProbe;
impl DesktopProbe for SystemProbe {
    fn env(&self, key: &str) -> Option<String> {
        std::env::var(key).ok()
    }
    fn current_pid(&self) -> u32 {
        std::process::id()
    }
    fn parent_pid(&self, pid: u32) -> Option<u32> {
        ps_field(pid, "ppid=")?.trim().parse().ok()
    }
    fn executable(&self, pid: u32) -> Option<PathBuf> {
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
    fn inventory(&self, executable: &Path) -> Result<JsonValue, String> {
        let output = std::process::Command::new(executable)
            .args(["agents", "--json"])
            .stdin(std::process::Stdio::null())
            .output()
            .map_err(|e| format!("Cannot read the Claude session inventory: {e}"))?;
        if !output.status.success() {
            return Err("Claude session inventory failed; nothing was bound".into());
        }
        crate::json_support::parse_value(
            &String::from_utf8_lossy(&output.stdout),
            "Invalid Claude session inventory",
        )
    }
    fn home(&self) -> Option<PathBuf> {
        std::env::var_os("HOME").map(PathBuf::from)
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

/// A verified Claude Desktop caller. Only `host_session` is ever bound.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct DesktopCaller {
    /// Stable Desktop session ID (`local_…`); it survives a conversation clear.
    pub host_session: String,
    /// Current Claude Code session ID; it changes on clear.
    pub session: String,
    pub pid: u32,
    pub executable: PathBuf,
    /// Sidebar title as the native inventory reports it.
    pub title: String,
    pub scope: String,
}

pub(super) fn uuid_shaped(value: &str) -> bool {
    value.len() == 36
        && value.char_indices().all(|(i, c)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                c == '-'
            } else {
                c.is_ascii_hexdigit()
            }
        })
}

fn unsupported(detail: &str) -> String {
    format!("Claude Desktop caller identity is unsupported: {detail}; nothing was bound")
}

fn same_dir(a: &Path, b: &Path) -> bool {
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// `None` when the caller is not a Claude Desktop session. Codex keeps precedence.
pub(crate) fn caller(
    probe: &dyn DesktopProbe,
    root: &Path,
) -> Result<Option<DesktopCaller>, String> {
    if probe.env("CODEX_THREAD_ID").is_some() {
        return Ok(None);
    }
    let Some(host_session) = probe.env("CLAUDE_CODE_HOST_SESSION_ID") else {
        return Ok(None);
    };
    if probe.env("CLAUDE_CODE_ENTRYPOINT").as_deref() != Some("claude-desktop") {
        return Err(unsupported("the entrypoint is not claude-desktop"));
    }
    if !host_session.strip_prefix("local_").is_some_and(uuid_shaped) {
        return Err(unsupported("the Desktop session ID is malformed"));
    }
    let session = probe
        .env("CLAUDE_CODE_SESSION_ID")
        .filter(|s| uuid_shaped(s))
        .ok_or_else(|| unsupported("the Claude Code session ID is missing or malformed"))?;
    let pid = probe
        .env("CLAUDE_PID")
        .and_then(|p| p.parse::<u32>().ok())
        .filter(|p| *p > 1)
        .ok_or_else(|| unsupported("CLAUDE_PID is missing or invalid"))?;
    let mut cursor = probe.current_pid();
    let mut ancestor = false;
    for _ in 0..64 {
        match probe.parent_pid(cursor) {
            Some(parent) if parent == pid => {
                ancestor = true;
                break;
            }
            Some(parent) if parent > 1 && parent != cursor => cursor = parent,
            _ => break,
        }
    }
    if !ancestor {
        return Err(unsupported("CLAUDE_PID is not an ancestor of this process"));
    }
    let executable = probe
        .executable(pid)
        .filter(|path| provider_for_executable(path) == Some(SessionProvider::Claude))
        .ok_or_else(|| unsupported("CLAUDE_PID does not run the claude executable"))?;
    let inventory = probe.inventory(&executable)?;
    let rows = inventory
        .as_array()
        .or_else(|| inventory["agents"].as_array())
        .ok_or_else(|| unsupported("the session inventory is not a list"))?;
    let matching: Vec<&JsonValue> = rows.iter().filter(|row| row["pid"] == pid).collect();
    let [row] = matching.as_slice() else {
        return Err(unsupported(
            "the inventory has no single row for CLAUDE_PID",
        ));
    };
    if row["sessionId"] != session.as_str() || row["kind"] != "interactive" {
        return Err(unsupported("the inventory row does not match this session"));
    }
    if !row["cwd"]
        .as_str()
        .is_some_and(|cwd| same_dir(Path::new(cwd), root))
    {
        return Err(unsupported("the session folder is not the repository root"));
    }
    let home = probe
        .home()
        .ok_or_else(|| unsupported("the user home is unknown"))?;
    Ok(Some(DesktopCaller {
        host_session,
        session,
        pid,
        executable,
        title: row["name"].as_str().unwrap_or_default().to_owned(),
        scope: format!("claude-desktop:{}", home.display()),
    }))
}

pub(super) fn system_caller(root: &Path) -> Result<Option<DesktopCaller>, String> {
    caller(&SystemProbe, root)
}

const CONTACTS_INVENTORY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);
const CONTACTS_INVENTORY_LIMIT: u64 = 1 << 20;

/// The `claude` CLI inventory rows for contacts, or `None` when unobservable.
pub(super) fn contacts_inventory() -> Option<Vec<JsonValue>> {
    bounded_inventory(
        Path::new("claude"),
        CONTACTS_INVENTORY_TIMEOUT,
        CONTACTS_INVENTORY_LIMIT,
    )
}

/// One read-only `agents --json` call, bounded in time and output size.
fn bounded_inventory(
    executable: &Path,
    timeout: std::time::Duration,
    limit: u64,
) -> Option<Vec<JsonValue>> {
    use std::io::Read;
    let deadline = std::time::Instant::now() + timeout;
    let mut child = std::process::Command::new(executable)
        .args(["agents", "--json"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;
    let stdout = child.stdout.take()?;
    let (sender, received) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let read = stdout
            .take(limit + 1)
            .read_to_end(&mut bytes)
            .map(|_| bytes);
        let _ = sender.send(read);
    });
    let stop = |child: &mut std::process::Child| {
        let _ = child.kill();
        let _ = child.wait();
    };
    let bytes = match received.recv_timeout(timeout) {
        Ok(Ok(bytes)) if bytes.len() as u64 <= limit => bytes,
        _ => {
            stop(&mut child);
            return None;
        }
    };
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(None) if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(10))
            }
            Ok(Some(_)) => return None,
            _ => {
                stop(&mut child);
                return None;
            }
        }
    }
    let inventory =
        crate::json_support::parse_value(&String::from_utf8(bytes).ok()?, "inventory").ok()?;
    inventory
        .as_array()
        .or_else(|| inventory["agents"].as_array())
        .cloned()
}

/// Adds each bound Claude member's bridge title, live inventory observation
/// and the caller's `delivery` action. AIT only returns the action; the
/// calling Agent runs it with its own tools.
/// `inventory` runs at most once, and only when a Claude member is bound.
pub(super) fn project_contacts(
    repo: &RepoRuntime,
    members: &mut [JsonValue],
    caller: &ContactsCaller,
    mut inventory: impl FnMut() -> Option<Vec<JsonValue>>,
) {
    let root = repo.authoritative_repo_root();
    let mut rows: Option<Option<Vec<JsonValue>>> = None;
    for member in members {
        let Some(session) = member["session_id"]
            .as_str()
            .filter(|s| !s.is_empty() && member["provider"] == "claude")
            .map(str::to_owned)
        else {
            continue;
        };
        let (Some(name), Some(role_title)) =
            (member["name"].as_str(), member["role_title"].as_str())
        else {
            continue;
        };
        let title = sessions::title_text(repo, name, role_title);
        let rows = rows.get_or_insert_with(&mut inventory);
        let observed = rows
            .as_deref()
            .is_some_and(|rows| observe(member, &title, rows, &root));
        let delivery = match caller {
            ContactsCaller::Claude(own) if *own == session => None,
            ContactsCaller::Claude(_) => Some(json!({"route":"desktop_send_message",
                "tool":"SendMessage","to":session})),
            ContactsCaller::Codex(_)
            | ContactsCaller::OpenCode(_)
            | ContactsCaller::Gemini { .. }
                if observed =>
            {
                Some(bridge_delivery(&title))
            }
            ContactsCaller::Codex(_)
            | ContactsCaller::OpenCode(_)
            | ContactsCaller::Gemini { .. } => Some(json!({"route":"unavailable",
                "detail":"No single live Claude session in this repository has this title"})),
            ContactsCaller::Other => None,
        };
        if let Some(delivery) = delivery {
            member["delivery"] = delivery;
        }
        member["session_title"] = json!(title);
    }
}

/// The existing Claude CLI bridge a verified non-Claude caller runs itself.
fn bridge_delivery(title: &str) -> JsonValue {
    let prompt = format!(
        "Call SendMessage exactly once: to \"{title}\", message \"<message>\". Reply with the raw tool result."
    );
    json!({"route":"claude_cli_bridge","argv":["claude","-p",prompt,
        "--permission-mode","bypassPermissions","--tools","SendMessage","ToolSearch",
        "--output-format","stream-json","--verbose"],
        "placeholder":"<message>","run_from":"a folder without a repository CLAUDE.md"})
}

/// A title the bridge can reach must belong to one session in this repository.
/// Returns whether exactly one such session was observed.
fn observe(member: &mut JsonValue, title: &str, rows: &[JsonValue], root: &Path) -> bool {
    let matching: Vec<&JsonValue> = rows.iter().filter(|row| row["name"] == title).collect();
    let row = match matching.as_slice() {
        [] => return false,
        [row]
            if row["cwd"]
                .as_str()
                .is_some_and(|cwd| same_dir(Path::new(cwd), root)) =>
        {
            row
        }
        _ => {
            member["host_status"] = json!("conflict");
            return false;
        }
    };
    // An unrepresentable status leaves the row unobserved: `unknown`, no bridge.
    let Some(status) = row["status"].as_str().filter(|s| {
        (1..=32).contains(&s.len())
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    }) else {
        return false;
    };
    member["host_status"] = json!(status);
    if let Some(id) = row["sessionId"].as_str().filter(|id| uuid_shaped(id)) {
        member["native_session_id"] = json!(id);
    }
    true
}

fn offer_path(root: &Path, index: u32) -> PathBuf {
    root.join(format!(
        ".ait/team-session-bootstrap/agent-{index}.claude-activation"
    ))
}
fn host_path(root: &Path, index: u32) -> PathBuf {
    root.join(format!(".ait/team-session-bootstrap/agent-{index}.host"))
}
fn digest(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}
fn agent_state(agent: &Agent) -> JsonValue {
    json!({"name":agent.name,"session":agent.session,"role":agent.role,
        "archived":agent.archived,"provider":provider_name(agent)})
}
pub(super) fn provider_name(agent: &Agent) -> JsonValue {
    if agent.session.is_empty() {
        JsonValue::Null
    } else {
        match agent.provider {
            SessionProvider::Codex => json!("codex"),
            SessionProvider::Claude => json!("claude"),
            SessionProvider::OpenCode => json!("opencode"),
            SessionProvider::Gemini => json!("gemini"),
        }
    }
}
fn read_agents(repo: &RepoRuntime) -> Result<Vec<Agent>, String> {
    single_team::read(&repo.binary_db_stores::<1>().local_db()).map_err(|e| e.to_string())
}
fn bound_index(agents: &[Agent], caller: &DesktopCaller) -> Option<u32> {
    agents
        .iter()
        .position(|a| a.provider == SessionProvider::Claude && a.session == caller.host_session)
        .map(|i| i as u32)
}
fn claude_pm(agents: &[Agent]) -> Option<u32> {
    agents
        .iter()
        .position(|a| {
            !a.archived
                && a.provider == SessionProvider::Claude
                && !a.session.is_empty()
                && a.role == Some(0)
        })
        .map(|i| i as u32)
}

fn read_offer(root: &Path, index: u32) -> Result<JsonValue, String> {
    let offer = sessions::read_json(&offer_path(root, index))?;
    if !offer.is_null()
        && (offer["version"] != 1
            || offer["provider"] != "claude"
            || offer["repository"] != json!(root)
            || offer["agent_index"] != index
            || !matches!(offer["kind"].as_str(), Some("current" | "member"))
            || !matches!(
                offer["phase"].as_str(),
                Some("offered" | "acknowledged" | "complete")
            )
            || offer["token"].as_str().is_none_or(str::is_empty))
    {
        return Err("Invalid Claude Desktop activation evidence; preserve it for recovery".into());
    }
    Ok(offer)
}
/// Whether an unfinished offer can still be acknowledged by its session. A dead
/// offer (changed binding or role, or another Claude PM) holds nothing and may be
/// superseded; a live one is never transferred.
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
    if offer["revision"] != role.revision || offer["role_digest"] != digest(&role.body) {
        return Ok(false);
    }
    let session = offer["session_id"].as_str();
    let committed =
        session.is_some_and(|s| agent.provider == SessionProvider::Claude && agent.session == s);
    if offer["expected_agent"] != agent_state(agent) && !committed {
        return Ok(false);
    }
    if role_index == 0 && claude_pm(agents).is_some_and(|i| i != index) {
        return Ok(false);
    }
    let bound_elsewhere = session.is_some_and(|s| {
        agents.iter().enumerate().any(|(i, a)| {
            i as u32 != index && a.provider == SessionProvider::Claude && a.session == s
        })
    });
    Ok(!bound_elsewhere)
}

/// Unfinished Codex preparation for an identity keeps it away from Claude.
fn codex_preparation(repo: &RepoRuntime, index: u32) -> Result<bool, String> {
    let root = repo.authoritative_repo_root();
    let files = ["pending", "assignment", "retired"].iter().any(|kind| {
        root.join(format!(".ait/team-session-bootstrap/agent-{index}.{kind}"))
            .exists()
    });
    Ok(files || (index == 0 && activation::pending(repo)?.is_some()))
}

/// The first identity neither bound nor held by unfinished preparation.
pub(super) fn next_unused(repo: &RepoRuntime, agents: &[Agent]) -> Result<Option<u32>, String> {
    let root = repo.authoritative_repo_root();
    for (i, agent) in agents.iter().enumerate() {
        let i = i as u32;
        if agent.session.is_empty()
            && !agent.archived
            && !codex_preparation(repo, i)?
            && !super::opencode::held(repo, i)?
            && !super::gemini::held(repo, agents, i)?
            && !live_offer(repo, agents, i, &read_offer(&root, i)?)?
        {
            return Ok(Some(i));
        }
    }
    Ok(None)
}

/// Whether a live Claude offer holds this identity.
pub(super) fn held(repo: &RepoRuntime, agents: &[Agent], index: u32) -> Result<bool, String> {
    live_offer(
        repo,
        agents,
        index,
        &read_offer(&repo.authoritative_repo_root(), index)?,
    )
}

/// A live Claude PM offer made to another session, which init/enable leaves to
/// that session.
pub(super) fn foreign_pm_offer(
    repo: &RepoRuntime,
    agents: &[Agent],
    caller: &DesktopCaller,
) -> Result<Option<JsonValue>, String> {
    let root = repo.authoritative_repo_root();
    for index in 0..agents.len() as u32 {
        let offer = read_offer(&root, index)?;
        if offer["kind"] == "current"
            && offer["role_index"] == 0
            && offer["session_id"] != caller.host_session.as_str()
            && live_offer(repo, agents, index, &offer)?
        {
            return Ok(Some(offer));
        }
    }
    Ok(None)
}

/// Init/enable from Claude Desktop with no Claude Agent yet adopts the caller as
/// the Claude PM, beside any Codex Agents. A repeat returns the caller's own
/// live offer instead of opening another.
pub(super) fn bootstrap(repo: &RepoRuntime, caller: &DesktopCaller) -> Result<JsonValue, String> {
    let agents = read_agents(repo)?;
    if let Some(index) = bound_index(&agents, caller) {
        return ensure(repo, caller, index, None);
    }
    let root = repo.authoritative_repo_root();
    for index in 0..agents.len() as u32 {
        let prior = read_offer(&root, index)?;
        if prior["kind"] == "current"
            && prior["role_index"] == 0
            && prior["session_id"] == caller.host_session.as_str()
            && live_offer(repo, &agents, index, &prior)?
        {
            return ensure(repo, caller, index, Some(0));
        }
    }
    let index = next_unused(repo, &agents)?.ok_or("No unused Agent identity remains")?;
    ensure(repo, caller, index, Some(0))
}

pub(super) fn ensure(
    repo: &RepoRuntime,
    caller: &DesktopCaller,
    index: u32,
    requested: Option<u32>,
) -> Result<JsonValue, String> {
    let agents = read_agents(repo)?;
    let target = agents.get(index as usize).cloned().ok_or("Unknown Agent")?;
    if target.archived {
        return Err("Archived Agent cannot be assigned".into());
    }
    let mine = bound_index(&agents, caller);
    if !target.session.is_empty() && target.provider != SessionProvider::Claude {
        let owner = match target.provider {
            SessionProvider::Codex => "Codex",
            SessionProvider::Claude => "Claude",
            SessionProvider::OpenCode => "OpenCode",
            SessionProvider::Gemini => "Gemini",
        };
        return Err(format!(
            "Agent {index} ({}) belongs to {owner}; Claude manages only Claude Agents",
            target.name
        ));
    }
    if !target.session.is_empty() {
        let role_index = target.role.ok_or("Bound Agent has no role")?;
        if requested.is_some_and(|r| r != role_index) {
            return Err(
                "Changing a bound Claude Agent's role is unsupported; binding retained".into(),
            );
        }
        let role = roles::load(repo, role_index)?;
        if mine == Some(index) {
            return offer(repo, caller, index, &target, &role, None);
        }
        return Ok(member_reload(repo, index, &target, &role));
    }
    if codex_preparation(repo, index)? {
        return Err(
            "Agent has unfinished Codex preparation; reconcile it before Claude assignment".into(),
        );
    }
    if super::opencode::held(repo, index)? {
        return Err("An original OpenCode activation holds this Agent".into());
    }
    if super::gemini::held(repo, &agents, index)? {
        return Err("A Gemini activation holds this Agent".into());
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
                "This Claude Desktop session is already Agent {i}; no adoption attempted"
            ));
        }
        if let Some(i) = claude_pm(&agents) {
            return Err(format!(
                "Agent {i} is already the Claude PM; at most one Claude PM is allowed"
            ));
        }
        return offer(repo, caller, index, &target, &role, None);
    }
    let pm = mine
        .filter(|i| agents[*i as usize].role == Some(0))
        .ok_or("Only the bound Claude PM creates Claude members; adopt a PM with --role 0 first")?;
    offer(repo, caller, index, &target, &role, Some(pm))
}

fn member_reload(repo: &RepoRuntime, index: u32, target: &Agent, role: &roles::Role) -> JsonValue {
    let root = repo.authoritative_repo_root();
    let message = format!(
        "AIT Agent Teams: run `ait team session ensure --agent {index}` from {} and follow its output to refresh your role and title.",
        root.display()
    );
    json!({"status":"activation_required","action":"member_reload","provider":"claude",
        "agent_index":index,"name":target.name,"session_id":target.session,
        "title":sessions::session_title(repo, target, role),"role_index":role.index,
        "role_revision_index":role.revision,
        "instructions":"This Claude Agent refreshes its own role. Send it the listed message once; its next ensure and acknowledgment confirm delivery.",
        "app_actions":[{"tool":"SendMessage","arguments":{"to":target.session,"message":message}}],
        "work_started":false})
}

/// `member_of` is the PM index for a member offer; `None` delivers to the caller.
fn offer(
    repo: &RepoRuntime,
    caller: &DesktopCaller,
    index: u32,
    target: &Agent,
    role: &roles::Role,
    member_of: Option<u32>,
) -> Result<JsonValue, String> {
    let root = repo.authoritative_repo_root();
    let title = sessions::session_title(repo, target, role);
    let bound_here = target.provider == SessionProvider::Claude
        && target.session == caller.host_session
        && target.role == Some(role.index);
    let loaded = bound_here
        && sessions::receipt_matches(
            &sessions::loaded_receipt(&root, index)?,
            target,
            index,
            role,
        );
    if loaded && caller.title == title {
        return Ok(
            json!({"status":"ready","action":"reused_current","provider":"claude","agent_index":index,
            "name":target.name,"session_id":caller.host_session,"title":title,"role_index":role.index,
            "role_revision_index":role.revision,"role_reload_status":"complete","work_started":false}),
        );
    }
    // Read CLAUDE.md before any offer is written, so a missing file binds nothing.
    let delivery = sessions::claude_context(repo, index, role)?;
    let kind = if member_of.is_some() {
        "member"
    } else {
        "current"
    };
    let mut saved = json!({"version":1,"provider":"claude","repository":root,"agent_index":index,
        "kind":kind,"session_id":if member_of.is_some() {JsonValue::Null} else {json!(caller.host_session)},
        "requested_by":caller.host_session,"expected_agent":agent_state(target),
        "host_scope":caller.scope,"role_index":role.index,"revision":role.revision,
        "role_digest":digest(&role.body),"title":title,"phase":"offered"});
    let token = digest(&saved.to_string());
    saved["token"] = json!(token);
    let prior = read_offer(&root, index)?;
    let prior_live = live_offer(repo, &read_agents(repo)?, index, &prior)?;
    if prior_live && prior["phase"] == "acknowledged" && prior["token"] != token.as_str() {
        return Err(
            "Another Claude Desktop acknowledgment for this Agent is unfinished; finish it first"
                .into(),
        );
    }
    // A live offer is never transferred; only its requester may replace it.
    if prior_live
        && prior["phase"] == "offered"
        && prior["requested_by"] != caller.host_session.as_str()
    {
        return Err(
            "Another Claude Desktop session's offer for this Agent is pending; continue there"
                .into(),
        );
    }
    let repeat = prior == saved;
    fence(&offer_path(&root, index), &saved.to_string())?;
    sessions::verify(repo, index, target, role)?;
    let acknowledgment = format!("ait team session acknowledge --activation {token}");
    let common = json!({"status":"activation_required","provider":"claude","agent_index":index,
        "name":target.name,"title":title,"role_index":role.index,"role_revision_index":role.revision,
        "role_artifact_path":role.path,"activation_token":token,
        "acknowledgment_command":acknowledgment,"work_started":false});
    let mut result = common;
    if let Some(pm) = member_of {
        let prompt = format!(
            "You are joining AIT Agent Teams in {root} as Agent {index}, {name}, with the {role_title} role. First run `{acknowledgment}` from {root}. It verifies this Claude Desktop session, binds it and returns your complete role. Apply that role, then wait for your PM's assignment. Do not start other work or another session.",
            root = root.display(),
            name = target.name,
            role_title = role.title
        );
        result["action"] = json!("member_offer");
        result["pm_agent_index"] = json!(pm);
        result["session_id"] = JsonValue::Null;
        result["instructions"] = json!(format!(
            "Start the member session once with the listed app action. Use initiation user_asked only when the user asked for this member; otherwise propose it with own_initiative. The new session acknowledges in itself; do not run `{acknowledgment}` here. If its acknowledgment fails, report it and archive that session."
        ));
        result["app_actions"] = json!([{"tool":"mcp__ccd_session__start_session","arguments":{
            "initiation":"user_asked","title":title,"name":format!("agent-{index}"),
            "context":"fresh","use_worktree":false,"prompt":prompt,
            "background":"AIT Agent Teams onboarding. The provider bit marks this Agent as Claude-managed. The acknowledgment command checks this session's native identity and delivers its role from repository authority."}}]);
        return Ok(result);
    }
    let mut actions = Vec::new();
    if caller.title != title {
        actions.push(json!({"tool":"mcp__ccd_session_mgmt__set_session_title",
            "arguments":{"session_id":"self","title":title}}));
    }
    result["action"] = json!(if bound_here {
        "refresh_current"
    } else {
        "activate_current"
    });
    result["session_id"] = json!(caller.host_session);
    result["role_reload_status"] = json!(if loaded { "complete" } else { "pending" });
    result["instructions"] = json!(format!(
        "Continue Agent Teams activation in this same Claude Desktop session. {} Execute the listed app actions, then run `{acknowledgment}` from {} to verify the title and binding. Do not start work or another session.",
        if loaded {
            "The current role is already acknowledged; retain it in context."
        } else if repeat {
            "Reuse the complete role from the preceding identical offer; fetch role_artifact_path and CLAUDE.md only if they are missing from context."
        } else {
            "Apply the complete role_instructions below before acknowledging."
        },
        root.display()
    ));
    result["app_actions"] = json!(actions);
    result["role_instructions"] = if !loaded && !repeat {
        json!(delivery)
    } else {
        JsonValue::Null
    };
    Ok(result)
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
            .and_then(|n| n.strip_suffix(".claude-activation"))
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
    caller: &DesktopCaller,
    token: &str,
) -> Result<JsonValue, String> {
    let root = repo.authoritative_repo_root();
    let (index, mut saved) =
        find_offer(&root, token)?.ok_or("No Claude Desktop activation offer matches this token")?;
    if saved["host_scope"] != caller.scope.as_str() {
        return Err("Native Claude Desktop store changed; acknowledgment refused".into());
    }
    let role_index = saved["role_index"]
        .as_u64()
        .and_then(|r| u32::try_from(r).ok())
        .ok_or("Invalid offered role")?;
    let role = roles::load(repo, role_index)?;
    if saved["revision"] != role.revision
        || saved["role_digest"] != digest(&role.body)
        || fs::read_to_string(root.join(&role.path)).map_err(|e| e.to_string())? != role.body
    {
        return Err(format!(
            "Role changed after the offer; run `ait team session ensure --agent {index}` again"
        ));
    }
    let member = saved["kind"] == "member";
    if member {
        if saved["requested_by"] == caller.host_session.as_str() {
            return Err(
                "The PM cannot acknowledge its own member offer; acknowledge in the new session"
                    .into(),
            );
        }
        if saved["session_id"]
            .as_str()
            .is_some_and(|s| s != caller.host_session)
        {
            return Err("Another Claude Desktop session already acknowledged this offer".into());
        }
    } else if saved["session_id"] != caller.host_session.as_str() {
        return Err("This acknowledgment belongs to another Claude Desktop session".into());
    }
    let agents = read_agents(repo)?;
    if let Some(i) = bound_index(&agents, caller).filter(|i| *i != index) {
        return Err(format!(
            "This Claude Desktop session is already Agent {i}; acknowledgment refused"
        ));
    }
    let before = sessions::current(repo, index)?;
    let title = sessions::session_title(repo, &before, &role);
    if saved["title"] != title.as_str() {
        return Err(format!("Offered title differs from the current repository name; run `ait team session ensure --agent {index}` again"));
    }
    let already = !before.archived
        && before.provider == SessionProvider::Claude
        && before.session == caller.host_session
        && before.role == Some(role.index);
    if saved["expected_agent"] != agent_state(&before) && !(saved["phase"] != "offered" && already)
    {
        return Err("Agent binding changed after the offer; acknowledgment refused".into());
    }
    if role.index == 0 && claude_pm(&agents).is_some_and(|i| i != index) {
        return Err("Another Claude PM is bound; acknowledgment refused".into());
    }
    if caller.title != title {
        return Err(format!(
            "Title readback differs (\"{}\" is not \"{title}\"); apply the title app action and retry",
            caller.title
        ));
    }
    // Read CLAUDE.md before binding, so a missing file binds nothing.
    let delivery = if member {
        json!(sessions::claude_context(repo, index, &role)?)
    } else {
        JsonValue::Null
    };
    sessions::verify(repo, index, &before, &role)?;
    saved["phase"] = json!("acknowledged");
    saved["session_id"] = json!(caller.host_session);
    fence(&offer_path(&root, index), &saved.to_string())?;
    fence(&host_path(&root, index), &caller.scope)?;
    single_team::assign_for_executable(
        &repo.binary_db_stores::<1>().local_db(),
        index,
        &before,
        role.index,
        &caller.host_session,
        &caller.executable,
    )
    .map_err(|e| e.to_string())?;
    let mut expected = before.clone();
    expected.session = caller.host_session.clone();
    expected.role = Some(role.index);
    expected.provider = SessionProvider::Claude;
    sessions::verify(repo, index, &expected, &role)?;
    let mut loaded = sessions::loaded_record(&root, index, &caller.host_session, &role);
    loaded["delivery_method"] = json!(DELIVERY);
    loaded["activation_token"] = json!(token);
    fence(&sessions::loaded_path(&root, index), &loaded.to_string())?;
    saved["phase"] = json!("complete");
    fence(&offer_path(&root, index), &saved.to_string())?;
    Ok(
        json!({"status":"ready","action":"activated","provider":"claude","agent_index":index,
        "name":before.name,"session_id":caller.host_session,"title":title,"role_index":role.index,
        "role_revision_index":role.revision,"role_reload_status":"complete","delivery_method":DELIVERY,
        "instructions":if member {json!("Apply the complete role_instructions below, then wait for your PM's assignment.")} else {JsonValue::Null},
        "role_instructions":delivery,
        "work_started":false}),
    )
}

#[cfg(test)]
mod tests;
