//! Native member creation reuses the existing pending/assignment/activation files.
use super::*;
use crate::team_remote::native_session::NativeSessionHost;

fn preparation(root: &Path, index: u32, suffix: &str) -> PathBuf {
    root.join(format!(
        ".ait/team-session-bootstrap/agent-{index}.{suffix}"
    ))
}
fn retired_id(root: &Path, index: u32) -> Result<Option<String>, String> {
    match fs::read_to_string(preparation(root, index, "retired")) {
        Ok(id) if !id.is_empty() => Ok(Some(id)),
        Ok(_) => Err("Retired native identity is empty; preserve its preparation".into()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!(
            "Cannot read original retired native identity: {error}"
        )),
    }
}
pub(super) fn has_preparation(root: &Path, index: u32) -> bool {
    ["pending", "assignment", "retired"]
        .iter()
        .any(|suffix| preparation(root, index, suffix).exists())
}
pub(super) fn is_original_candidate(
    repo: &RepoRuntime,
    caller: &Caller,
    index: u32,
    before: &Agent,
) -> Result<bool, String> {
    let root = repo.authoritative_repo_root();
    let saved = read(&root, index)?;
    let previous = retired_id(&root, index)?;
    let replacing = if before.session.is_empty() {
        previous.is_none()
    } else {
        previous.as_deref() == Some(&before.session)
            && caller
                .host
                .session(&before.session, &root)
                .map_err(native_error)?
                .is_none()
    };
    Ok(replacing
        && fs::read_to_string(preparation(&root, index, "pending"))
            .ok()
            .as_deref()
            == Some(&caller.session)
        && fs::read_to_string(host_path(&root, index)).ok().as_deref()
            == Some(&caller.host.scope())
        && saved["session_id"] == caller.session
        && saved["expected_agent"] == state(before)
        && saved["host_scope"] == caller.host.scope())
}
pub(super) fn complete_preparation(root: &Path, index: u32, session: &str) -> Result<(), String> {
    if fs::read_to_string(preparation(root, index, "pending"))
        .ok()
        .as_deref()
        == Some(session)
    {
        let request = sessions::read_json(&preparation(root, index, "assignment"))?;
        let retired = preparation(root, index, "retired");
        if retired.exists() {
            let old = fs::read_to_string(&retired).map_err(|e| e.to_string())?;
            if request["expected_session"].as_str() != Some(&old) {
                return Err("Retired native identity differs from its original preparation".into());
            }
            fs::remove_file(retired).map_err(|e| e.to_string())?;
        }
        for suffix in ["assignment", "pending"] {
            let file = preparation(root, index, suffix);
            if file.exists() {
                fs::remove_file(file).map_err(|e| e.to_string())?;
            }
        }
    }
    Ok(())
}
fn pm(repo: &RepoRuntime, caller: &Caller) -> Result<Agent, String> {
    let agent = sessions::current(repo, 0)?;
    let role = roles::load(repo, 0)?;
    let root = repo.authoritative_repo_root();
    if agent.archived
        || agent.provider != SessionProvider::OpenCode
        || agent.role != Some(0)
        || agent.session != caller.session
        || fs::read_to_string(host_path(&root, 0)).ok().as_deref() != Some(&caller.host.scope())
        || !sessions::receipt_matches(&sessions::loaded_receipt(&root, 0)?, &agent, 0, &role)
        || fs::read_to_string(root.join(&role.path)).map_err(|e| e.to_string())? != role.body
    {
        return Err("Only the original, currently role-loaded OpenCode PM creates or prepares other members".into());
    }
    Ok(agent)
}
pub(super) fn ensure(
    repo: &RepoRuntime,
    caller: &Caller,
    index: u32,
    before: &Agent,
    role: &roles::Role,
) -> Result<JsonValue, String> {
    ensure_with_writer(repo, caller, index, before, role, fence)
}
fn optional_text(path: &Path) -> Result<Option<String>, String> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!(
            "Cannot inspect native preparation {}: {error}",
            path.display()
        )),
    }
}
// Exercise interrupted durable prefixes without a runtime flag or new evidence.
pub(super) fn ensure_with_writer(
    repo: &RepoRuntime,
    caller: &Caller,
    index: u32,
    before: &Agent,
    role: &roles::Role,
    mut write: impl FnMut(&Path, &str) -> Result<(), String>,
) -> Result<JsonValue, String> {
    let pm = pm(repo, caller)?;
    let pm_role = roles::load(repo, 0)?;
    let root = repo.authoritative_repo_root();
    if !before.session.is_empty() {
        if optional_text(&host_path(&root, index))?.as_deref() != Some(&caller.host.scope()) {
            return Err(
                "Member belongs to another original native host/project; binding retained".into(),
            );
        }
        if caller
            .host
            .session(&before.session, &root)
            .map_err(native_error)?
            .is_some()
        {
            if has_preparation(&root, index) {
                return Err("Original native session is present; unfinished replacement cannot be published".into());
            }
            return ensure_bound(repo, index, Some(role.index));
        }
    }
    let agents =
        single_team::read(&repo.binary_db_stores::<1>().local_db()).map_err(|e| e.to_string())?;
    let retired = retired_id(&root, index)?;
    if claude_desktop::held(repo, &agents, index)?
        || gemini::held(repo, &agents, index)?
        || retired
            .as_ref()
            .is_some_and(|id| before.session.is_empty() || id != &before.session)
    {
        return Err("Another native preparation holds this seat".into());
    }
    let raw = sessions::read_json(&path(&root, index))?;
    if !raw.is_null()
        && !raw["host_scope"]
            .as_str()
            .is_some_and(|scope| scope.starts_with("opencode\n"))
    {
        return Err("Another provider's activation holds this seat".into());
    }
    let prior = read(&root, index)?;
    let prior = if prior["phase"] == "complete" {
        JsonValue::Null
    } else {
        prior
    };
    let mut request = sessions::read_json(&preparation(&root, index, "assignment"))?;
    let had_request = !request.is_null();
    let id = if had_request {
        if request["version"] != 1
            || request["expected_session"] != before.session
            || request["role_index"] != role.index
            || request["revision"] != role.revision
            || !matches!(request["phase"].as_str(), Some("created" | "injecting"))
        {
            return Err(
                "Original member preparation changed; preserve its original identity".into(),
            );
        }
        request["session_id"]
            .as_str()
            .filter(|id| !id.is_empty())
            .ok_or("Original native member identity is unknown; do not create another session")?
            .to_owned()
    } else if !prior.is_null() {
        prior["session_id"]
            .as_str()
            .filter(|id| !id.is_empty())
            .ok_or("Incomplete original offer has no native identity")?
            .to_owned()
    } else {
        if has_preparation(&root, index) {
            return Err("Foreign preparation holds this seat; nothing was overwritten".into());
        }
        crate::team_remote::opencode_host::message_id().replacen("msg_", "ses_", 1)
    };
    let saved = offer(repo, index, before, role, &id, &caller.host)?;
    if !prior.is_null() && prior != saved {
        return Err(
            "Original native offer differs from this seat/role/host; nothing was overwritten"
                .into(),
        );
    }
    let old_host = optional_text(&host_path(&root, index))?;
    let old_pending = optional_text(&preparation(&root, index, "pending"))?;
    if old_host
        .as_ref()
        .is_some_and(|scope| scope != &caller.host.scope())
        || old_pending.as_ref().is_some_and(|pending| pending != &id)
    {
        return Err("Original native host or candidate differs; preserve its preparation".into());
    }
    // Neither implementation sends create without assignment. With assignment
    // first, a missing later prefix also proves no send. A complete prefix is
    // a possible send, including a crash immediately before POST.
    let unsent = !had_request
        || (request["phase"] == "created"
            && (prior.is_null()
                || old_host.is_none()
                || old_pending.is_none()
                || (!before.session.is_empty() && retired.is_none())));
    super::super::native_authority::with_role_read_lease(repo, 0, &pm, &pm_role, || {
        super::super::native_authority::with_role_read_lease(repo, index, before, role, || {
            let existing = caller.host.session(&id, &root).map_err(native_error)?;
            let role_model = caller
                .host
                .configured_role_model(&root, role.index)
                .map_err(native_error)?;
            if let Some(info) = &existing {
                if !had_request {
                    return Err("An existing original session holds this offer; continue activation there, without PM creation".into());
                }
                if info["title"] != saved["title"] || !info["parentID"].is_null() {
                    return Err(
                        "Original native creation settings differ; no session was overwritten"
                            .into(),
                    );
                }
            } else if !unsent {
                return Err("Original native creation outcome is unknown; no repeated create or replacement".into());
            }
            if !had_request {
                request = json!({"version":1,"expected_session":before.session,"role_index":role.index,"revision":role.revision,"phase":"created","session_id":id});
                write(
                    &preparation(&root, index, "assignment"),
                    &request.to_string(),
                )?;
            }
            if prior.is_null() {
                write(&path(&root, index), &saved.to_string())?;
            }
            if old_host.is_none() {
                write(&host_path(&root, index), &caller.host.scope())?;
            }
            if old_pending.is_none() {
                write(&preparation(&root, index, "pending"), &id)?;
            }
            if !before.session.is_empty() {
                if retired.is_none() {
                    write(&preparation(&root, index, "retired"), &before.session)?;
                }
                if caller
                    .host
                    .session(&before.session, &root)
                    .map_err(native_error)?
                    .is_some()
                {
                    return Err(
                        "Original native session reappeared; no replacement was created".into(),
                    );
                }
            }
            if existing.is_none() {
                caller
                    .host
                    .create_session(
                        &id,
                        saved["title"].as_str().unwrap(),
                        &root,
                        role_model.as_ref(),
                    )
                    .map_err(native_error)?;
            }
            install_role_instructions(repo, index, role, &caller.host, &id)?;
            if request["phase"] == "injecting" {
                let observed = caller
                    .host
                    .reconcile_input(&id, &format!("msg_{}", saved["token"].as_str().unwrap()))
                    .map_err(native_error)?;
                return Ok(
                    json!({"status":"pending","action":"member_activation_pending","provider":"opencode","agent_index":index,"session_id":id,"role_reload_status":"pending","detail":format!("Original role input is {observed:?}; no repeated prompt. The original member must handle its role and acknowledge."),"work_started":false}),
                );
            }
            let token = saved["token"].as_str().unwrap();
            let instructions=format!("{}\nApply this complete role in this original native session, then run `ait team session acknowledge --activation {token}` from {}. Wait for the PM's assignment after activation; preserve all Task ownership.",sessions::context(repo,index,role)?,root.display());
            request["phase"] = json!("injecting");
            write(
                &preparation(&root, index, "assignment"),
                &request.to_string(),
            )?;
            let target = SessionIdentity {
                host: caller.host.identity(),
                session_id: id.clone(),
                cwd: root.clone(),
            };
            caller
                .host
                .prompt(&target, &format!("msg_{token}"), &instructions, None)
                .map_err(native_error)?;
            Ok(
                json!({"status":"pending","action":"member_created","provider":"opencode","agent_index":index,"name":before.name,"session_id":id,"title":saved["title"],"role_index":role.index,"role_revision_index":role.revision,"role_reload_status":"pending","detail":"Native session created and role prompt queued; actual original-session role processing is pending","work_started":false}),
            )
        })
    })
}
