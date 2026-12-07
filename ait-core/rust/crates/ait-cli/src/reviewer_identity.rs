//! Acting AI identity resolves per operation from the calling Agent binding
//! across all admitted providers, or from configured AIT `user_name` fallback.
use crate::agent_teams::VerifiedCaller;
use crate::runtime::RepoRuntime;
use ait_core::agent_binary_db::single_team;
#[cfg(test)]
use ait_core::agent_binary_db::SessionProvider;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ActingReviewer {
    pub name: String,
}

impl ActingReviewer {
    pub const ACTOR_KIND: &'static str = "bot";

    pub fn resolve(repo: &RepoRuntime, requested: Option<&str>) -> Result<Self, String> {
        let caller = crate::agent_teams::verified_caller_for_repo(repo)?;
        Self::resolve_for_caller(repo, requested, caller.as_ref())
    }

    pub fn resolve_bound_only(
        repo: &RepoRuntime,
        requested: Option<&str>,
    ) -> Result<Option<String>, String> {
        let caller = crate::agent_teams::verified_caller_for_repo(repo)?;
        Self::resolve_bound_for_caller(repo, requested, caller.as_ref())
    }

    fn resolve_bound_for_caller(
        repo: &RepoRuntime,
        requested: Option<&str>,
        caller: Option<&VerifiedCaller>,
    ) -> Result<Option<String>, String> {
        let requested = requested.map(valid_name).transpose()?;
        // Disabled team management does not erase an existing native binding.
        // Reading it creates neither contacts nor sessions.
        let agents = single_team::read(&repo.binary_db_stores::<1>().local_db())
            .map_err(|error| error.to_string())?;
        let Some(caller) = caller else {
            return Ok(None);
        };
        let candidates = agents
            .iter()
            .enumerate()
            .filter(|(_, agent)| {
                agent.provider == caller.provider && agent.session == caller.session_id
            })
            .collect::<Vec<_>>();
        if candidates.is_empty() {
            return Ok(None);
        }
        let [(index, agent)] = candidates.as_slice() else {
            return Err(
                "The calling session does not resolve one unique native Agent binding".into(),
            );
        };
        let index = u32::try_from(*index).map_err(|_| "Calling Agent index is invalid")?;
        if agent.archived {
            return Err(
                "The calling Agent is archived; native review identity is unavailable".into(),
            );
        }
        caller.verify_bound_seat(repo, index, agent)?;
        let name = valid_name(&agent.name)?;
        if name != agent.name {
            return Err(
                "The bound Agent name requires normalization; reconcile the binding before review"
                    .into(),
            );
        }
        if agents.iter().enumerate().any(|(other_index, other)| {
            other_index != index as usize && !other.session.is_empty() && other.name == name
        }) {
            return Err(
                "Calling Agent display identity is ambiguous across native bindings".into(),
            );
        }
        if requested
            .as_ref()
            .is_some_and(|requested| requested != &name)
        {
            return Err(
                "Supplied Reviewer identity conflicts with the calling Agent binding".into(),
            );
        }
        Ok(Some(name))
    }

    pub(crate) fn resolve_for_caller(
        repo: &RepoRuntime,
        requested: Option<&str>,
        caller: Option<&VerifiedCaller>,
    ) -> Result<Self, String> {
        if let Some(name) = Self::resolve_bound_for_caller(repo, requested, caller)? {
            return Ok(Self { name });
        }
        let name = match requested {
            Some(requested) => valid_name(requested)?,
            None => {
                let fallback = repo.task_review_reviewer_identity().ok_or_else(|| {
                    "Acting AI identity requires a bound Agent session, --reviewer <name>, or configured AIT `user_name`".to_string()
                })?;
                valid_name(&fallback)?
            }
        };
        Ok(Self { name })
    }
}

fn valid_name(value: &str) -> Result<String, String> {
    let name = value.trim();
    if name.is_empty() || name.len() > u8::MAX as usize || name.chars().any(char::is_control) {
        return Err(
            "Reviewer name must contain 1 to 255 UTF-8 bytes without control characters".into(),
        );
    }
    Ok(name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::init_surface::{init_repo, InitRequest};
    use ait_core::json_support::json;
    use std::fs;

    fn fixture() -> (tempfile::TempDir, RepoRuntime) {
        let temp = tempfile::TempDir::new().unwrap();
        init_repo(&InitRequest {
            root: temp.path().to_path_buf(),
            name: None,
            default_line: "main".into(),
            policy_profile: "prototype".into(),
            default_author_mode: "ai_with_human_review".into(),
            default_model: None,
            repair_existing: false,
        })
        .unwrap();
        let repo = RepoRuntime::discover_from_path(temp.path()).unwrap();
        (temp, repo)
    }

    fn archive_fixture_agent(db: &ait_core::binary_db::LocalBinaryDbFs, index: u32) {
        use ait_core::agent_binary_db::agents_file;
        use ait_core::binary_db::{BinaryDbCommandScope, BinaryDbWriteTxn};
        let file = agents_file();
        let mut write = BinaryDbWriteTxn::begin(db, BinaryDbCommandScope::General).unwrap();
        let mut bytes = file.layout_id().to_le_bytes().to_vec();
        for key in 0..write.record_count(file.clone()).unwrap() {
            let mut row = write.read_record(file.clone(), key).unwrap();
            if key == index {
                row[0] = 128;
            }
            bytes.extend(row);
        }
        write
            .commit_with_atomic_file_replacement(file, &bytes, "archived-reviewer-fixture")
            .unwrap();
    }

    #[test]
    fn same_text_codex_and_opencode_bindings_respect_provider_role_and_archive_in_both_orders() {
        for (codex, opencode) in [(1, 5), (5, 1)] {
            for (foreign_role, foreign_archived, codex_role, codex_archived, error) in [
                (2, false, 2, false, None),
                (1, false, 2, false, None),
                (2, true, 2, false, None),
                (2, false, 1, false, None),
                (2, false, 0, false, None),
                (2, false, 56, false, None),
                (2, false, 2, true, Some("archived")),
            ] {
                let (_temp, mut repo) = fixture();
                let db = repo.binary_db_stores::<1>().local_db();
                single_team::ensure_pool(&db).unwrap();
                for (key, role, executable) in [
                    (codex, codex_role, "codex"),
                    (opencode, foreign_role, "opencode"),
                ] {
                    let agents = single_team::read(&db).unwrap();
                    single_team::assign_for_executable(
                        &db,
                        key,
                        &agents[key as usize],
                        role,
                        "same-native-id",
                        std::path::Path::new(executable),
                    )
                    .unwrap();
                }
                if foreign_archived {
                    archive_fixture_agent(&db, opencode);
                }
                if codex_archived {
                    archive_fixture_agent(&db, codex);
                }
                let agents = single_team::read(&db).unwrap();
                let expected = &agents[codex as usize].name;
                let foreign = &agents[opencode as usize].name;
                let caller = VerifiedCaller::synthetic(SessionProvider::Codex, "same-native-id");
                for enabled in [false, true] {
                    repo.config.insert("agent_teams".into(), json!(enabled));
                    for requested in [None, Some(expected.as_str())] {
                        let result =
                            ActingReviewer::resolve_for_caller(&repo, requested, Some(&caller));
                        if let Some(error) = error {
                            assert!(result.unwrap_err().contains(error));
                        } else {
                            assert_eq!(result.unwrap().name, *expected);
                        }
                    }
                    if error.is_none() {
                        assert!(ActingReviewer::resolve_for_caller(
                            &repo,
                            Some(foreign),
                            Some(&caller),
                        )
                        .unwrap_err()
                        .contains("conflicts"));
                    }
                }
            }
        }
    }

    #[test]
    fn foreign_only_session_text_never_becomes_a_codex_binding_or_blocks_fallback_and_explicit() {
        for (role, archived) in [(2, false), (1, false), (2, true)] {
            let (_temp, mut repo) = fixture();
            let db = repo.binary_db_stores::<1>().local_db();
            single_team::ensure_pool(&db).unwrap();
            let agents = single_team::read(&db).unwrap();
            single_team::assign_for_executable(
                &db,
                1,
                &agents[1],
                role,
                "foreign-only-id",
                std::path::Path::new("opencode"),
            )
            .unwrap();
            if archived {
                archive_fixture_agent(&db, 1);
            }
            let codex_caller = VerifiedCaller::synthetic(SessionProvider::Codex, "foreign-only-id");
            for enabled in [false, true] {
                repo.config.insert("agent_teams".into(), json!(enabled));
                repo.config.remove("user_name");
                let missing = ActingReviewer::resolve_for_caller(&repo, None, Some(&codex_caller))
                    .unwrap_err();
                assert!(missing.contains("--reviewer"), "{missing}");
                assert!(missing.contains("user_name"), "{missing}");
                assert_eq!(
                    ActingReviewer::resolve_for_caller(
                        &repo,
                        Some("External Reviewer"),
                        Some(&codex_caller),
                    )
                    .unwrap()
                    .name,
                    "External Reviewer"
                );
                repo.config
                    .insert("user_name".into(), json!("Fallback Account"));
                let fallback =
                    ActingReviewer::resolve_for_caller(&repo, None, Some(&codex_caller)).unwrap();
                assert_eq!(fallback.name, "Fallback Account");
            }
        }
    }

    #[test]
    fn unbound_caller_falls_back_to_user_name_and_never_mutates_config_or_roster() {
        let (_temp, mut repo) = fixture();
        let config_path = repo.authoritative_repo_root().join(".ait/config.json");
        for enabled in [false, true] {
            repo.config.insert("agent_teams".into(), json!(enabled));
            repo.config.remove("user_name");
            repo.config.remove("user_email");
            let reviewer =
                ActingReviewer::resolve_for_caller(&repo, Some("Einstein"), None).unwrap();
            assert_eq!(reviewer.name, "Einstein");
            assert_eq!(ActingReviewer::ACTOR_KIND, "bot");

            let missing = ActingReviewer::resolve_for_caller(&repo, None, None).unwrap_err();
            assert!(missing.contains("--reviewer"), "{missing}");
            assert!(missing.contains("user_name"), "{missing}");

            repo.config
                .insert("user_name".into(), json!("Human Approver"));
            repo.config
                .insert("user_email".into(), json!("human@example.com"));
            let before_bytes = fs::read(&config_path).unwrap();
            let fallback = ActingReviewer::resolve_for_caller(&repo, None, None).unwrap();
            assert_eq!(fallback.name, "Human Approver");
            assert_eq!(ActingReviewer::ACTOR_KIND, "bot");
            assert_eq!(
                ActingReviewer::resolve_for_caller(&repo, Some("Einstein"), None)
                    .unwrap()
                    .name,
                "Einstein"
            );
            assert_eq!(fs::read(&config_path).unwrap(), before_bytes);
            assert!(single_team::read(&repo.binary_db_stores::<1>().local_db())
                .unwrap()
                .is_empty());
        }
    }

    #[test]
    fn four_provider_bound_callers_resolve_own_name_across_roles_and_reject_spoofing() {
        let (_temp, mut repo) = fixture();
        repo.config
            .insert("user_name".into(), json!("Account Fallback"));
        let config_path = repo.authoritative_repo_root().join(".ait/config.json");
        let config_before = fs::read(&config_path).unwrap();
        let db = repo.binary_db_stores::<1>().local_db();
        single_team::ensure_pool(&db).unwrap();

        let bindings = [
            (0_u32, 0_u32, "codex", SessionProvider::Codex, "codex-pm"),
            (
                2,
                1,
                "claude",
                SessionProvider::Claude,
                "local_11111111-1111-4111-8111-111111111111",
            ),
            (3, 56, "opencode", SessionProvider::OpenCode, "ses_planner"),
            (
                4,
                2,
                "agy",
                SessionProvider::Gemini,
                "22222222-2222-4222-8222-222222222222",
            ),
        ];
        for (index, role, executable, _provider, session) in bindings {
            let agents = single_team::read(&db).unwrap();
            single_team::assign_for_executable(
                &db,
                index,
                &agents[index as usize],
                role,
                session,
                std::path::Path::new(executable),
            )
            .unwrap();
        }
        let roster_before = single_team::read(&db).unwrap();

        for (index, _role, _exe, provider, session) in bindings {
            let expected = &roster_before[index as usize].name;
            let caller = VerifiedCaller::synthetic(provider, session);
            for enabled in [false, true] {
                repo.config.insert("agent_teams".into(), json!(enabled));
                assert_eq!(
                    ActingReviewer::resolve_for_caller(&repo, None, Some(&caller))
                        .unwrap()
                        .name,
                    *expected
                );
                assert_eq!(
                    ActingReviewer::resolve_for_caller(&repo, Some(expected), Some(&caller))
                        .unwrap()
                        .name,
                    *expected
                );
                assert!(ActingReviewer::resolve_for_caller(
                    &repo,
                    Some("Someone Else"),
                    Some(&caller),
                )
                .unwrap_err()
                .contains("conflicts"));
            }
            let unbound_provider = VerifiedCaller::synthetic(provider, "unbound-session-id");
            assert_eq!(
                ActingReviewer::resolve_for_caller(&repo, None, Some(&unbound_provider))
                    .unwrap()
                    .name,
                "Account Fallback"
            );
        }

        // Unassigned-role active binding (role = None) also resolves its own name.
        single_team::assign_for_executable(
            &db,
            5,
            &roster_before[5],
            0,
            "33333333-3333-4333-8333-333333333333",
            std::path::Path::new("agy"),
        )
        .unwrap();
        let file = ait_core::agent_binary_db::agents_file();
        let mut write = ait_core::binary_db::BinaryDbWriteTxn::begin(
            &db,
            ait_core::binary_db::BinaryDbCommandScope::General,
        )
        .unwrap();
        let mut bytes = file.layout_id().to_le_bytes().to_vec();
        for key in 0..write.record_count(file.clone()).unwrap() {
            let mut row = write.read_record(file.clone(), key).unwrap();
            if key == 5 {
                row[12..16].fill(0);
            }
            bytes.extend(row);
        }
        write
            .commit_with_atomic_file_replacement(file, &bytes, "unassigned-role-binding")
            .unwrap();
        let updated_roster = single_team::read(&db).unwrap();
        assert_eq!(updated_roster[5].role, None);
        let unassigned_caller = VerifiedCaller::synthetic(
            SessionProvider::Gemini,
            "33333333-3333-4333-8333-333333333333",
        );
        assert_eq!(
            ActingReviewer::resolve_for_caller(&repo, None, Some(&unassigned_caller))
                .unwrap()
                .name,
            updated_roster[5].name
        );

        assert_eq!(fs::read(&config_path).unwrap(), config_before);
        for name in [
            "".to_string(),
            "  ".to_string(),
            "A\nB".to_string(),
            "x".repeat(256),
        ] {
            assert!(ActingReviewer::resolve_for_caller(&repo, Some(&name), None).is_err());
            repo.config.insert("user_name".into(), json!(name));
            assert!(ActingReviewer::resolve_for_caller(&repo, None, None).is_err());
        }
    }

    #[test]
    fn interleaved_bound_reviewers_preserve_identity_and_never_write_human_config() {
        let (_temp, mut repo) = fixture();
        let path = repo.authoritative_repo_root().join(".ait/config.json");
        let before = fs::read(&path).unwrap();
        let db = repo.binary_db_stores::<1>().local_db();
        single_team::ensure_pool(&db).unwrap();
        for (index, role, session) in [
            (1, 2, "einstein-session"),
            (5, 2, "faraday-session"),
            (4, 1, "developer-session"),
        ] {
            let agents = single_team::read(&db).unwrap();
            single_team::assign(&db, index, &agents[index as usize], role, session).unwrap();
        }
        let agents = single_team::read(&db).unwrap();
        let developer_name = agents[4].name.clone();
        for enabled in [false, true] {
            repo.config.insert("agent_teams".into(), json!(enabled));
            let config = repo.config.clone();
            for (session, expected) in [
                ("einstein-session", "Einstein"),
                ("faraday-session", "Faraday"),
                ("developer-session", developer_name.as_str()),
                ("einstein-session", "Einstein"),
            ] {
                let caller = VerifiedCaller::synthetic(SessionProvider::Codex, session);
                assert_eq!(
                    ActingReviewer::resolve_for_caller(&repo, None, Some(&caller))
                        .unwrap()
                        .name,
                    expected
                );
                assert_eq!(
                    ActingReviewer::resolve_for_caller(&repo, Some(expected), Some(&caller))
                        .unwrap()
                        .name,
                    expected
                );
            }
            assert_eq!(repo.config, config);
        }
        assert_eq!(fs::read(path).unwrap(), before);
        let einstein = VerifiedCaller::synthetic(SessionProvider::Codex, "einstein-session");
        assert!(
            ActingReviewer::resolve_for_caller(&repo, Some("Faraday"), Some(&einstein))
                .unwrap_err()
                .contains("conflicts")
        );
        let developer = VerifiedCaller::synthetic(SessionProvider::Codex, "developer-session");
        assert!(
            ActingReviewer::resolve_for_caller(&repo, Some("Einstein"), Some(&developer))
                .unwrap_err()
                .contains("conflicts")
        );
    }
}
