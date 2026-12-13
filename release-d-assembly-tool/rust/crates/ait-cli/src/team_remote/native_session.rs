//! Typed calls to an existing native session. No routing store or message protocol.
//!
//! Guarded mutations verify current member/role authority; callers retain
//! responsibility for human authorization.
//! An address is an expectation to verify, never a new binding or ownership proof.
//! Preparation and role delivery remain in `SessionHost`; these calls never create,
//! fork, replace, interrupt or retry a session. App-only tools are not Core APIs.
use std::path::{Path, PathBuf};

pub use ait_core::agent_binary_db::{provider_for_executable, SessionProvider as Provider};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HostIdentity {
    pub provider: Provider,
    /// Provider-native store/host scope, verified independently of the session ID.
    pub scope: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SessionIdentity {
    pub host: HostIdentity,
    pub session_id: String,
    pub cwd: PathBuf,
}
impl SessionIdentity {
    /// Resolve the stored provider without creating a binding or authenticating it.
    pub fn from_agent(
        agent: &ait_core::agent_binary_db::Agent,
        scope: String,
        cwd: PathBuf,
    ) -> Result<Self, SessionError> {
        if agent.archived {
            return Err(SessionError::InvalidTarget);
        }
        let target = Self {
            host: HostIdentity {
                provider: agent.provider,
                scope,
            },
            session_id: agent.session.clone(),
            cwd,
        };
        target.validate()?;
        Ok(target)
    }
    fn validate(&self) -> Result<(), SessionError> {
        if self.host.scope.trim().is_empty()
            || self.session_id.trim().is_empty()
            || !self.cwd.is_absolute()
        {
            return Err(SessionError::InvalidTarget);
        }
        Ok(())
    }
    fn matches(&self, observed: &Self) -> Result<(), SessionError> {
        observed.validate()?;
        if self != observed {
            return Err(SessionError::IdentityMismatch);
        }
        Ok(())
    }
}

/// Expected member and loaded role revision for a mutating operation. These are
/// checked against existing repository authority at the actual mutation entry.
/// Read-only native inspection uses `SessionIdentity` without this work authority.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MemberSession {
    pub session: SessionIdentity,
    pub agent_index: u32,
    pub role_index: u32,
    pub role_revision_index: u32,
}
impl MemberSession {
    pub fn from_agent(
        agent_index: u32,
        agent: &ait_core::agent_binary_db::Agent,
        role_revision_index: u32,
        scope: String,
        cwd: PathBuf,
    ) -> Result<Self, SessionError> {
        Ok(Self {
            role_index: agent.role.ok_or(SessionError::AuthorityMismatch)?,
            session: SessionIdentity::from_agent(agent, scope, cwd)?,
            agent_index,
            role_revision_index,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Operation {
    Connect,
    Read,
    Send,
    ReadReply,
    Resume,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Capabilities {
    pub read: bool,
    pub send: bool,
    pub read_reply: bool,
    pub resume: bool,
}
impl Capabilities {
    fn supports(self, operation: Operation) -> bool {
        match operation {
            Operation::Connect => false,
            Operation::Read => self.read,
            Operation::Send => self.send,
            Operation::ReadReply => self.read_reply,
            Operation::Resume => self.resume,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SessionState {
    Idle,
    Busy,
    /// A private reader cannot infer the original writer's state from this.
    NotLoaded,
    Stopped,
    Archived,
    Unknown,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Observation {
    pub source: SessionIdentity,
    pub state: SessionState,
}

/// Native acceptance only. Read the same native turn to establish completion.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Acceptance {
    pub source: SessionIdentity,
    pub native_turn_id: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TurnState {
    Queued,
    InProgress,
    Completed,
    Failed,
    Interrupted,
    Unknown,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Reply {
    pub source: SessionIdentity,
    pub native_turn_id: String,
    pub state: TurnState,
    pub text: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SessionError {
    UnsupportedExecutable(PathBuf),
    Unsupported {
        provider: Provider,
        operation: Operation,
    },
    InvalidTarget,
    IdentityMismatch,
    AuthorityMismatch,
    Busy,
    Rejected(String),
    /// Includes lost ACK, unavailable ownership and inconclusive native reads.
    /// Reconcile with the original host; do not blindly resend or replace.
    Unknown(String),
}

/// Direct provider-native operations, with no AIT serialization or persistence.
/// Use the checked functions below. Provider prechecks are observations, not an
/// atomic writer/archive/project lease. OpenCode uses its official native queue;
/// stronger absent guarantees remain unsupported. Return Unknown for uncertain delivery and
/// never create, fork, steal a writer, or retry input as a fallback.
pub trait NativeSessionHost {
    fn identity(&self) -> HostIdentity;
    fn capabilities(&self) -> Capabilities;
    fn read_native(&mut self, target: &SessionIdentity) -> Result<Observation, SessionError>;
    fn send_native(
        &mut self,
        _target: &SessionIdentity,
        _text: &str,
    ) -> Result<Acceptance, SessionError> {
        Err(self.unsupported(Operation::Send))
    }
    fn read_reply_native(
        &mut self,
        _target: &SessionIdentity,
        _native_turn_id: &str,
    ) -> Result<Reply, SessionError> {
        Err(self.unsupported(Operation::ReadReply))
    }
    fn resume_native(&mut self, _target: &SessionIdentity) -> Result<Observation, SessionError> {
        Err(self.unsupported(Operation::Resume))
    }
    fn unsupported(&self, operation: Operation) -> SessionError {
        SessionError::Unsupported {
            provider: self.identity().provider,
            operation,
        }
    }
}

/// Executable-name selection. Deferred providers perform no process I/O.
/// Codex reuses the existing read-only native app-server boundary. It does not
/// expose the desktop App's send/read-chat tools through Core.
pub fn connect(executable: &Path) -> Result<Box<dyn NativeSessionHost>, SessionError> {
    let provider = provider_for_executable(executable)
        .ok_or_else(|| SessionError::UnsupportedExecutable(executable.to_owned()))?;
    match provider {
        Provider::Codex => {
            let host = super::session_host::CodexSessionHost::connect_with_executable(executable)
                .map_err(SessionError::Unknown)?;
            if host.identity().scope.is_empty() {
                return Err(SessionError::Unknown(
                    "Native host scope is unavailable".into(),
                ));
            }
            Ok(Box::new(host))
        }
        Provider::OpenCode => crate::agent_teams::opencode_host_for_caller()
            .map(|host| Box::new(host) as Box<dyn NativeSessionHost>)
            .map_err(SessionError::Unknown),
        Provider::Claude | Provider::Gemini => Err(SessionError::Unsupported {
            provider,
            operation: Operation::Connect,
        }),
    }
}

fn check(
    host: &dyn NativeSessionHost,
    target: &SessionIdentity,
    operation: Operation,
) -> Result<(), SessionError> {
    target.validate()?;
    if target.host != host.identity() {
        return Err(SessionError::IdentityMismatch);
    }
    if !host.capabilities().supports(operation) {
        return Err(host.unsupported(operation));
    }
    Ok(())
}

pub fn read(
    host: &mut dyn NativeSessionHost,
    target: &SessionIdentity,
) -> Result<Observation, SessionError> {
    check(host, target, Operation::Read)?;
    let observed = host.read_native(target)?;
    target.matches(&observed.source)?;
    Ok(observed)
}

fn ready(observed: &Observation, allow_stopped: bool) -> Result<(), SessionError> {
    match observed.state {
        SessionState::Idle => Ok(()),
        SessionState::Stopped if allow_stopped => Ok(()),
        SessionState::Busy => Err(SessionError::Busy),
        SessionState::Archived => Err(SessionError::Rejected("Native session is archived".into())),
        _ => Err(SessionError::Unknown(
            "Original writer is not verified ready".into(),
        )),
    }
}

pub fn send(
    repository_root: &Path,
    host: &mut dyn NativeSessionHost,
    member: &MemberSession,
    text: &str,
) -> Result<Acceptance, SessionError> {
    let target = &member.session;
    check(host, target, Operation::Send)?;
    let observed = read(host, target)?;
    if !(target.host.provider == Provider::OpenCode && observed.state == SessionState::Busy) {
        ready(&observed, false)?;
    }
    let accepted =
        crate::agent_teams::with_native_member_authority(repository_root, member, || {
            check(host, target, Operation::Send)?;
            host.send_native(target, text)
        })?;
    target.matches(&accepted.source).map_err(|_| {
        SessionError::Unknown("Native acceptance source differs; reconcile before retrying".into())
    })?;
    if accepted.native_turn_id.trim().is_empty() {
        return Err(SessionError::Unknown(
            "Native acceptance has no turn identity".into(),
        ));
    }
    Ok(accepted)
}

pub fn read_reply(
    host: &mut dyn NativeSessionHost,
    target: &SessionIdentity,
    native_turn_id: &str,
) -> Result<Reply, SessionError> {
    check(host, target, Operation::ReadReply)?;
    if native_turn_id.trim().is_empty() {
        return Err(SessionError::InvalidTarget);
    }
    let reply = host.read_reply_native(target, native_turn_id)?;
    target.matches(&reply.source)?;
    if reply.native_turn_id != native_turn_id {
        return Err(SessionError::IdentityMismatch);
    }
    Ok(reply)
}

pub fn resume(
    repository_root: &Path,
    host: &mut dyn NativeSessionHost,
    member: &MemberSession,
) -> Result<Observation, SessionError> {
    let target = &member.session;
    check(host, target, Operation::Resume)?;
    ready(&read(host, target)?, true)?;
    let resumed =
        crate::agent_teams::with_native_member_authority(repository_root, member, || {
            check(host, target, Operation::Resume)?;
            host.resume_native(target)
        })?;
    target.matches(&resumed.source).map_err(|_| {
        SessionError::Unknown("Native resume source differs; reconcile original writer".into())
    })?;
    if resumed.state != SessionState::Idle {
        return Err(SessionError::Unknown(
            "Original writer readiness after resume is unknown".into(),
        ));
    }
    Ok(resumed)
}

#[cfg(test)]
mod tests;
