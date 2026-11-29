//! Reuse existing member/role/native evidence for guarded mutations. No new store.
use super::*;
use crate::team_remote::native_session::{MemberSession, SessionError, SessionIdentity};
use ait_core::binary_db::BinaryDbReadTxn;

/// Role preparation already holds the facade's config/operation exclusion.
/// Hold the same Binary authority lease while checking the current role and
/// making the native call, without requiring the new role to be loaded first.
pub(super) fn with_role_read_lease<T>(
    repo: &RepoRuntime,
    index: u32,
    expected: &Agent,
    role: &roles::Role,
    mutate: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    let db = repo.binary_db_stores::<1>().local_db();
    let authority = BinaryDbReadTxn::new(&db);
    authority.read_lock_paths().map_err(|e| e.to_string())?;
    sessions::verify(repo, index, expected, role)?;
    if fs::read_to_string(repo.authoritative_repo_root().join(&role.path))
        .map_err(|e| e.to_string())?
        != role.body
    {
        return Err("Role Markdown differs from its current Plan head".into());
    }
    let result = mutate();
    drop(authority);
    result
}

pub(crate) fn with_native_member_authority<T>(
    repository_root: &Path,
    expected: &MemberSession,
    mutate: impl FnOnce() -> Result<T, SessionError>,
) -> Result<T, SessionError> {
    let repo = RepoRuntime::discover_from_path(repository_root).map_err(SessionError::Unknown)?;
    let _configuration =
        crate::config_surface::lock_root_config(&repo, false).map_err(SessionError::Unknown)?;
    let repo = RepoRuntime::discover_from_path(&repo.authoritative_repo_root())
        .map_err(SessionError::Unknown)?;
    let root = repo.authoritative_repo_root();
    if !enabled(&repo) || root != expected.session.cwd {
        return Err(SessionError::AuthorityMismatch);
    }
    // Existing operation exclusion protects role evidence. The existing Binary
    // read lease keeps Agent and Plan authority stable until the native call
    // returns. Acquire after native preflight, then validate fresh authority so
    // a binding/role/revision changed during inspection cannot be dispatched.
    let (_operation_path, _operation) = operation_lock(&root).map_err(SessionError::Unknown)?;
    let db = repo.binary_db_stores::<1>().local_db();
    let authority = BinaryDbReadTxn::new(&db);
    authority
        .read_lock_paths()
        .map_err(|e| SessionError::Unknown(e.to_string()))?;
    let agent = sessions::current(&repo, expected.agent_index)
        .map_err(|_| SessionError::AuthorityMismatch)?;
    if agent.archived || agent.role != Some(expected.role_index) {
        return Err(SessionError::AuthorityMismatch);
    }
    let scope = fs::read_to_string(root.join(format!(
        ".ait/team-session-bootstrap/agent-{}.host",
        expected.agent_index
    )))
    .map_err(|_| SessionError::AuthorityMismatch)?;
    let source = SessionIdentity::from_agent(&agent, scope, root.clone())?;
    if source != expected.session {
        return Err(SessionError::AuthorityMismatch);
    }
    let role =
        roles::load(&repo, expected.role_index).map_err(|_| SessionError::AuthorityMismatch)?;
    if role.revision != expected.role_revision_index
        || fs::read_to_string(root.join(&role.path)).map_err(|_| SessionError::AuthorityMismatch)?
            != role.body
    {
        return Err(SessionError::AuthorityMismatch);
    }
    let loaded = sessions::loaded_receipt(&root, expected.agent_index)
        .map_err(|_| SessionError::AuthorityMismatch)?;
    if !sessions::receipt_matches(&loaded, &agent, expected.agent_index, &role) {
        return Err(SessionError::AuthorityMismatch);
    }
    let result = mutate();
    drop(authority);
    result
}
