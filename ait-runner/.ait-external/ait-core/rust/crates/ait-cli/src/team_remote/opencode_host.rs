//! Official OpenCode session HTTP operations. Discovery never starts a host.
use super::native_session::{
    Acceptance, Capabilities, HostIdentity, NativeSessionHost, Observation, Provider, Reply,
    SessionError, SessionIdentity, SessionState, TurnState,
};
use ait_core::json_support::{json, JsonValue};
use reqwest::blocking::Client;
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};
mod instructions;
mod models;
mod reconciliation;
pub(crate) use models::RoleModel;
pub(crate) use reconciliation::InputState;

fn unknown(detail: impl Into<String>) -> SessionError {
    SessionError::Unknown(detail.into())
}
fn text<'a>(value: &'a JsonValue, key: &str) -> Result<&'a str, SessionError> {
    value[key]
        .as_str()
        .filter(|s| !s.is_empty() && !s.contains(['\n', '\r']))
        .ok_or_else(|| unknown(format!("OpenCode native {key} is unavailable")))
}

/// The provider-owned registration, not an AIT endpoint or credential store.
struct Service {
    file: PathBuf,
    id: String,
    url: reqwest::Url,
    pid: u32,
    password: Option<String>,
    client: Client,
}
impl Service {
    fn read(file: &Path) -> Result<Self, SessionError> {
        let metadata = fs::symlink_metadata(file).map_err(|_| {
            unknown("Original OpenCode service registration is unavailable; no host was started")
        })?;
        if !metadata.is_file() {
            return Err(unknown("OpenCode registration is not a regular file"));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if metadata.uid() != unsafe { libc::geteuid() } || metadata.mode() & 0o077 != 0 {
                return Err(unknown(
                    "OpenCode registration must be private to its native owner",
                ));
            }
        }
        let value = crate::json_support::parse_value(
            &fs::read_to_string(file).map_err(|_| unknown("Cannot read OpenCode registration"))?,
            "Invalid OpenCode registration",
        )
        .map_err(unknown)?;
        let id = text(&value, "id")?.to_owned();
        let url = reqwest::Url::parse(text(&value, "url")?)
            .map_err(|_| unknown("Invalid OpenCode native URL"))?;
        let local = url.host_str().is_some_and(|host| {
            host == "localhost"
                || host
                    .trim_matches(['[', ']'])
                    .parse::<std::net::IpAddr>()
                    .is_ok_and(|ip| ip.is_loopback())
        });
        if !local
            || !matches!(url.scheme(), "http" | "https")
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
            || !matches!(url.path(), "" | "/")
        {
            return Err(unknown(
                "Only the original local OpenCode service is supported",
            ));
        }
        let pid = value["pid"]
            .as_u64()
            .and_then(|p| u32::try_from(p).ok())
            .filter(|p| *p > 1)
            .ok_or_else(|| unknown("Invalid OpenCode native PID"))?;
        let password = value["password"].as_str().map(str::to_owned);
        let client = Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(5))
            .build()
            .map_err(|_| unknown("Cannot initialize native OpenCode HTTP client"))?;
        let service = Self {
            file: fs::canonicalize(file)
                .map_err(|_| unknown("Cannot resolve OpenCode registration"))?,
            id,
            url,
            pid,
            password,
            client,
        };
        let info = service.request("GET", "/api/info", None)?;
        if info["pid"].as_u64() != Some(u64::from(pid))
            || info["version"] != value["version"]
            || info["version"].as_str().is_none_or(str::is_empty)
        {
            return Err(unknown(
                "OpenCode native owner/version differs from its qualified registration",
            ));
        }
        Ok(service)
    }
    fn response(
        &self,
        method: &str,
        path: &str,
        body: Option<&JsonValue>,
    ) -> Result<reqwest::blocking::Response, SessionError> {
        let url = self
            .url
            .join(path)
            .map_err(|_| SessionError::InvalidTarget)?;
        let mut request = self.client.request(
            reqwest::Method::from_bytes(method.as_bytes())
                .map_err(|_| SessionError::InvalidTarget)?,
            url,
        );
        if let Some(password) = &self.password {
            request = request.basic_auth("opencode", Some(password));
        }
        if let Some(body) = body {
            request = request
                .header("Content-Type", "application/json")
                .body(body.to_string());
        }
        // No request retries, redirect, autostart, alternate host or session fallback.
        request.send().map_err(|_| unknown("OpenCode native response is unknown; reconcile the original message ID before retrying"))
    }
    fn request(
        &self,
        method: &str,
        path: &str,
        body: Option<&JsonValue>,
    ) -> Result<JsonValue, SessionError> {
        let (status, value) = Self::json_response(self.response(method, path, body)?)?;
        Self::require_success(status, value)
    }
    fn json_response(
        response: reqwest::blocking::Response,
    ) -> Result<(reqwest::StatusCode, JsonValue), SessionError> {
        use std::io::Read;
        const LIMIT: u64 = 8 * 1024 * 1024;
        let status = response.status();
        let mut bytes = Vec::new();
        response
            .take(LIMIT + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| unknown("OpenCode native response was lost; do not resend"))?;
        if bytes.len() as u64 > LIMIT {
            return Err(unknown(
                "OpenCode native JSON exceeds its bounded read; outcome remains unknown",
            ));
        }
        let body = String::from_utf8(bytes)
            .map_err(|_| unknown("Invalid OpenCode native response encoding"))?;
        if status.is_success() && body.trim().is_empty() {
            return Ok((status, JsonValue::Null));
        }
        let value = crate::json_support::parse_value(&body, "Invalid OpenCode native response")
            .map_err(unknown)?;
        Ok((status, value))
    }
    fn require_success(
        status: reqwest::StatusCode,
        value: JsonValue,
    ) -> Result<JsonValue, SessionError> {
        if !status.is_success() {
            return Err(SessionError::Rejected(format!(
                "OpenCode HTTP {}: {}",
                status.as_u16(),
                value
            )));
        }
        Ok(value)
    }
    fn scope(&self, project: &str) -> String {
        format!("opencode\n{}\n{}\n{project}", self.file.display(), self.id)
    }
}

/// One original native host/project. `.host` retains the existing opaque scope;
/// the password stays only in the provider's own mode-0600 registration.
pub(crate) struct OpenCodeHost {
    service: Service,
    project: String,
}
impl OpenCodeHost {
    pub(crate) fn session(&self, id: &str, root: &Path) -> Result<Option<JsonValue>, SessionError> {
        let (status, value) =
            Service::json_response(self.service.response("GET", &session_path(id)?, None)?)?;
        if status == reqwest::StatusCode::NOT_FOUND && value["_tag"] == "SessionNotFoundError" {
            return Ok(None);
        }
        let value = Service::require_success(status, value)?;
        verify_placement(&value["data"], id, root)?;
        if value["data"]["projectID"] != self.project.as_str() {
            return Err(SessionError::IdentityMismatch);
        }
        Ok(Some(value["data"].clone()))
    }
    pub(crate) fn create_session(
        &self,
        id: &str,
        title: &str,
        root: &Path,
        model: Option<&RoleModel>,
    ) -> Result<(), SessionError> {
        session_path(id)?;
        if title.trim().is_empty() {
            return Err(SessionError::InvalidTarget);
        }
        // No parentID: these are independent role conversations, not native
        // background children that automatically wake their parent on completion.
        let mut body = json!({"id":id,"title":title,"location":{"directory":root}});
        if let Some(model) = model {
            body["model"] = json!(model);
        }
        let result = self.service.request("POST", "/api/session", Some(&body))?;
        verify_placement(&result["data"], id, root)?;
        if result["data"]["projectID"] != self.project.as_str()
            || result["data"]["title"] != title
            || !result["data"]["parentID"].is_null()
        {
            return Err(SessionError::IdentityMismatch);
        }
        self.verify_role_model(id, root, model)?;
        Ok(())
    }
    pub(crate) fn set_title(&self, id: &str, title: &str, root: &Path) -> Result<(), SessionError> {
        let info = self.session(id, root)?.ok_or(SessionError::InvalidTarget)?;
        if title.trim().is_empty() {
            return Err(SessionError::InvalidTarget);
        }
        if info["title"] == title {
            return Ok(());
        }
        // Empty titles invoke native model generation. Never use that path.
        self.service
            .request("PATCH", &session_path(id)?, Some(&json!({"title":title})))?;
        if self
            .session(id, root)?
            .is_none_or(|info| info["title"] != title)
        {
            return Err(unknown(
                "Native session title is unconfirmed; retain the original session",
            ));
        }
        Ok(())
    }
    pub(crate) fn registration() -> Result<PathBuf, SessionError> {
        let state = std::env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))
            .ok_or_else(|| unknown("Native OpenCode state directory is unknown"))?;
        Ok(state.join("opencode/service.json"))
    }
    pub(crate) fn for_caller(
        file: &Path,
        session: &str,
        root: &Path,
    ) -> Result<Self, SessionError> {
        let service = Service::read(file)?;
        let value = service.request("GET", &session_path(session)?, None)?;
        verify_placement(&value["data"], session, root)?;
        let project = text(&value["data"], "projectID")?.to_owned();
        Ok(Self { service, project })
    }
    /// Verified read-only contacts caller without asserting target repository placement.
    pub(crate) fn for_contacts_caller(
        file: &Path,
        session: &str,
    ) -> Result<(Self, PathBuf), SessionError> {
        let service = Service::read(file)?;
        let value = service.request("GET", &session_path(session)?, None)?;
        let caller_dir = verify_session_identity(&value["data"], session)?;
        let project = text(&value["data"], "projectID")?.to_owned();
        Ok((Self { service, project }, caller_dir))
    }
    pub(crate) fn from_scope(scope: &str) -> Result<Self, SessionError> {
        let fields: Vec<_> = scope.split('\n').collect();
        let ["opencode", file, id, project] = fields.as_slice() else {
            return Err(SessionError::IdentityMismatch);
        };
        if id.is_empty() || project.is_empty() {
            return Err(SessionError::IdentityMismatch);
        }
        let service = Service::read(Path::new(file))?;
        if service.id != *id {
            return Err(unknown(
                "Original OpenCode service changed; revalidate explicitly in the original session",
            ));
        }
        Ok(Self {
            service,
            project: (*project).into(),
        })
    }
    pub(crate) fn pid(&self) -> u32 {
        self.service.pid
    }
    pub(crate) fn scope(&self) -> String {
        self.service.scope(&self.project)
    }
    pub(crate) fn project(&self) -> &str {
        &self.project
    }
    pub(crate) fn messages(&self, session: &str) -> Result<Vec<JsonValue>, SessionError> {
        let value = self.service.request(
            "GET",
            &format!("{}/message?limit=100&order=desc", session_path(session)?),
            None,
        )?;
        let mut rows = value["data"]
            .as_array()
            .cloned()
            .ok_or_else(|| unknown("OpenCode native history is unavailable"))?;
        rows.reverse();
        Ok(rows)
    }
    pub(crate) fn shells(
        &self,
        session: &str,
        root: &Path,
    ) -> Result<Vec<JsonValue>, SessionError> {
        self.shells_with_scope(session, Some(root), None)
    }
    pub(crate) fn contacts_shells(
        &self,
        session: &str,
        caller_dir: &Path,
    ) -> Result<Vec<JsonValue>, SessionError> {
        self.shells_with_scope(session, None, Some(caller_dir))
    }
    fn shells_with_scope(
        &self,
        session: &str,
        target_root: Option<&Path>,
        expected_dir: Option<&Path>,
    ) -> Result<Vec<JsonValue>, SessionError> {
        let info = self.service.request("GET", &session_path(session)?, None)?;
        let caller_dir = if let Some(root) = target_root {
            verify_placement(&info["data"], session, root)?;
            PathBuf::from(text(&info["data"]["location"], "directory")?)
        } else {
            verify_session_identity(&info["data"], session)?
        };
        if expected_dir.is_some_and(|dir| caller_dir != dir) {
            return Err(SessionError::IdentityMismatch);
        }
        if info["data"]["projectID"] != self.project.as_str() {
            return Err(SessionError::IdentityMismatch);
        }
        let directory = caller_dir.to_str().ok_or(SessionError::IdentityMismatch)?;
        let mut url = self
            .service
            .url
            .join("/api/shell")
            .map_err(|_| SessionError::InvalidTarget)?;
        url.query_pairs_mut()
            .append_pair("location[directory]", directory);
        let result = self.service.request("GET", url.as_str(), None)?;
        if result["location"]["directory"] != directory {
            return Err(SessionError::IdentityMismatch);
        }
        result["data"]
            .as_array()
            .cloned()
            .ok_or_else(|| unknown("Native OpenCode shell inventory is unavailable"))
    }
    pub(crate) fn prompt(
        &self,
        target: &SessionIdentity,
        id: &str,
        literal: &str,
        resume: Option<bool>,
    ) -> Result<Acceptance, SessionError> {
        self.prompt_with_receipt(target, id, literal, resume, || Ok(()))
    }
    pub(crate) fn prompt_with_receipt(
        &self,
        target: &SessionIdentity,
        id: &str,
        literal: &str,
        resume: Option<bool>,
        record: impl FnOnce() -> Result<(), SessionError>,
    ) -> Result<Acceptance, SessionError> {
        // This is a pre-send observation, not an atomic archive/project predicate.
        self.inspect(target)?;
        record()?;
        let mut body = json!({"id":id,"text":literal,"delivery":"queue"});
        if let Some(resume) = resume {
            body["resume"] = json!(resume);
        }
        let result = self.service.request("POST", &format!("{}/prompt", session_path(&target.session_id)?), Some(&body))
            .map_err(|error| unknown(format!("OpenCode message {id}: {error:?}; reconcile this identity, never blindly resend")))?;
        if result["data"]["id"] != id {
            return Err(unknown(format!(
                "OpenCode message {id} acceptance is inconclusive; do not resend"
            )));
        }
        if result["data"]["payload"]["text"] != literal {
            return Err(SessionError::Rejected(format!("OpenCode message {id} identifies different original text; no new delivery is proven")));
        }
        Ok(Acceptance {
            source: target.clone(),
            native_turn_id: id.into(),
        })
    }
    pub(crate) fn pending(&self, session: &str, id: &str) -> Result<bool, SessionError> {
        let value =
            self.service
                .request("GET", &format!("{}/inbox", session_path(session)?), None)?;
        let rows = value["data"]
            .as_array()
            .ok_or_else(|| unknown("OpenCode inbox is unavailable"))?;
        Ok(rows.iter().any(|row| row["id"] == id))
    }
    fn inspect(&self, target: &SessionIdentity) -> Result<Observation, SessionError> {
        if target.host != self.identity() {
            return Err(SessionError::IdentityMismatch);
        }
        let value = self
            .service
            .request("GET", &session_path(&target.session_id)?, None)?;
        verify_placement(&value["data"], &target.session_id, &target.cwd)?;
        if value["data"]["projectID"] != self.project.as_str() {
            return Err(SessionError::IdentityMismatch);
        }
        let active = self.service.request("GET", "/api/session/active", None)?;
        if !active["data"].is_object() {
            return Err(unknown("OpenCode native activity is unknown"));
        }
        let state = if active["data"].get(&target.session_id).is_some() {
            SessionState::Busy
        } else {
            SessionState::Idle
        };
        Ok(Observation {
            source: target.clone(),
            state,
        })
    }
    pub(crate) fn delivery(
        &self,
        target: &SessionIdentity,
        id: &str,
        executable: &Path,
        model: Option<&RoleModel>,
    ) -> Result<JsonValue, SessionError> {
        self.verify_role_model(&target.session_id, &target.cwd, model)?;
        let mut action = json!({"route":"opencode_native_prompt","argv":[executable,"api","--server",self.service.url.as_str(),"POST",format!("{}/prompt",session_path(&target.session_id)?),"--data",json!({"id":id,"text":"<message>","delivery":"queue"}).to_string()],
            "placeholder":"<message>","native_message_id":id,
            "credential_source":self.service.file,
            "preflight":{"argv":[executable,"api","--server",self.service.url.as_str(),"GET",session_path(&target.session_id)?],"session_id":target.session_id,"project_id":self.project,"repository":target.cwd},
            "instructions":"Use the original native registration password as OPENCODE_PASSWORD without displaying it. Run preflight immediately before sending; refuse missing, archived, changed project or unknown repository/worktree placement. Replace only the native JSON text value with the literal message. This precheck is an observation, not atomic. ACK proves queued only. Retain the native message ID; never blindly repeat an uncertain send."});
        if let Some(model) = model {
            action["preflight"]["model"] = json!(model);
            action["instructions"] = json!(format!(
                "{} Also require preflight data.model to equal the supplied preflight model before sending.",
                action["instructions"].as_str().unwrap()
            ));
        }
        Ok(action)
    }
}

fn session_path(id: &str) -> Result<String, SessionError> {
    if !id.starts_with("ses_") || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        return Err(SessionError::InvalidTarget);
    }
    Ok(format!("/api/session/{id}"))
}
fn verify_session_identity(info: &JsonValue, session: &str) -> Result<PathBuf, SessionError> {
    if info["id"] != session || !info["time"].is_object() || !info["time"]["archived"].is_null() {
        return Err(SessionError::Rejected(
            "Native OpenCode session is missing, archived or differs".into(),
        ));
    }
    text(info, "projectID")?;
    Ok(PathBuf::from(text(&info["location"], "directory")?))
}
fn verify_placement(info: &JsonValue, session: &str, root: &Path) -> Result<(), SessionError> {
    let directory = verify_session_identity(info, session)?;
    let observed = crate::runtime::RepoRuntime::discover_from_path(&directory)
        .map_err(|_| SessionError::IdentityMismatch)?;
    if observed.authoritative_repo_root() != root {
        return Err(SessionError::IdentityMismatch);
    }
    Ok(())
}

pub(crate) fn message_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    format!(
        "msg_{:x}_{:x}_{:x}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos(),
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}
impl NativeSessionHost for OpenCodeHost {
    fn identity(&self) -> HostIdentity {
        HostIdentity {
            provider: Provider::OpenCode,
            scope: self.scope(),
        }
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            read: true,
            send: true,
            read_reply: true,
            resume: false,
        }
    }
    fn read_native(&mut self, target: &SessionIdentity) -> Result<Observation, SessionError> {
        self.inspect(target)
    }
    fn send_native(
        &mut self,
        target: &SessionIdentity,
        text: &str,
    ) -> Result<Acceptance, SessionError> {
        self.prompt(target, &message_id(), text, None)
    }
    fn read_reply_native(
        &mut self,
        target: &SessionIdentity,
        id: &str,
    ) -> Result<Reply, SessionError> {
        self.inspect(target)?;
        if !id.starts_with("msg_") {
            return Err(SessionError::InvalidTarget);
        }
        // Resolve the original ID before attempting to correlate a recent reply.
        // Promotion alone still proves neither model handling nor a reply.
        let input_state = self.reconcile_input(&target.session_id, id)?;
        if input_state != InputState::Promoted {
            return Ok(Reply {
                source: target.clone(),
                native_turn_id: id.into(),
                state: match input_state {
                    InputState::Queued => TurnState::Queued,
                    InputState::Cancelled => TurnState::Interrupted,
                    _ => TurnState::Unknown,
                },
                text: None,
            });
        }
        let messages = self.messages(&target.session_id)?;
        let input = messages.iter().position(|row| row["id"] == id);
        let reply = input.and_then(|index| {
            messages[index + 1..]
                .iter()
                .take_while(|row| {
                    !matches!(row["type"].as_str(), Some("user" | "synthetic" | "idle"))
                })
                .filter(|row| row["type"] == "assistant")
                .last()
        });
        let output = reply
            .and_then(|row| row["content"].as_array())
            .map(|content| {
                content
                    .iter()
                    .filter(|part| part["type"] == "text")
                    .filter_map(|part| part["text"].as_str())
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .filter(|s| !s.is_empty());
        Ok(Reply {
            source: target.clone(),
            native_turn_id: id.into(),
            state: if reply.is_some_and(|row| !row["error"].is_null()) {
                TurnState::Failed
            } else if reply.is_some_and(|row| row["time"]["completed"].is_null()) {
                TurnState::InProgress
            } else if output.is_some() {
                TurnState::Completed
            } else {
                TurnState::Unknown
            },
            text: output,
        })
    }
}

#[cfg(test)]
pub(crate) mod tests;
