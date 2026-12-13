use super::*;
use crate::agent_teams::tests::fixture;
use crate::agent_teams::{codex_pm_seat, preserve_session_state, Owner};
use std::collections::HashMap;

const PM: &str = "local_11111111-1111-4111-8111-111111111111";
const DEV: &str = "local_22222222-2222-4222-8222-222222222222";
const OTHER: &str = "local_33333333-3333-4333-8333-333333333333";

fn assert_compact_team_results(results: &[(&str, &JsonValue)]) {
    let mut failures = Vec::new();
    for (command, native) in results {
        let completion =
            crate::cli_result::complete_native(Some(command), Some((*native).clone()), 0, None);
        let expected = if matches!(
            native["status"].as_str(),
            Some("pending" | "activation_required")
        ) {
            "blocked"
        } else {
            "ok"
        };
        if completion.result["outcome"] != expected {
            failures.push(format!(
                "{command}: outcome={}, error={}",
                completion.result["outcome"], completion.result["error"]
            ));
        } else {
            assert_eq!(&completion.result["data"], *native);
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

struct Probe {
    env: HashMap<&'static str, String>,
    parents: HashMap<u32, u32>,
    executable: Option<PathBuf>,
    inventory: JsonValue,
}
impl Probe {
    fn desktop(root: &Path, title: &str) -> Self {
        let env = HashMap::from([
            ("CLAUDE_CODE_ENTRYPOINT", "claude-desktop".to_string()),
            ("CLAUDE_CODE_HOST_SESSION_ID", PM.to_string()),
            (
                "CLAUDE_CODE_SESSION_ID",
                "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa".into(),
            ),
            ("CLAUDE_PID", "500".into()),
        ]);
        Self {
            env,
            parents: HashMap::from([(900, 800), (800, 500), (500, 1)]),
            executable: Some(PathBuf::from(
                "/Applications/Claude.app/Contents/MacOS/claude",
            )),
            inventory: json!([{"kind":"interactive","pid":500,
                "sessionId":"aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa","name":title,"cwd":root,"status":"busy"}]),
        }
    }
}
impl DesktopProbe for Probe {
    fn env(&self, key: &str) -> Option<String> {
        self.env.get(key).cloned()
    }
    fn current_pid(&self) -> u32 {
        900
    }
    fn parent_pid(&self, pid: u32) -> Option<u32> {
        self.parents.get(&pid).copied()
    }
    fn executable(&self, _: u32) -> Option<PathBuf> {
        self.executable.clone()
    }
    fn inventory(&self, _: &Path) -> Result<JsonValue, String> {
        Ok(self.inventory.clone())
    }
    fn home(&self) -> Option<PathBuf> {
        Some(PathBuf::from("/Users/fixture"))
    }
}

type Mutation = Box<dyn Fn(&mut Probe)>;

fn desktop(host: &str, title: &str) -> DesktopCaller {
    DesktopCaller {
        host_session: host.into(),
        session: "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa".into(),
        pid: 500,
        executable: PathBuf::from("/Applications/Claude.app/Contents/MacOS/claude"),
        title: title.into(),
        scope: "claude-desktop:/Users/fixture".into(),
    }
}

fn token(offer: &JsonValue) -> String {
    offer["activation_token"].as_str().unwrap().to_owned()
}

#[test]
fn caller_identity_requires_complete_consistent_desktop_evidence() {
    let (_temp, repo) = fixture();
    let root = repo.authoritative_repo_root();
    let found = caller(&Probe::desktop(&root, "Existing"), &root)
        .unwrap()
        .unwrap();
    assert_eq!(
        (found.host_session.as_str(), found.title.as_str(), found.pid),
        (PM, "Existing", 500)
    );
    assert_eq!(found.scope, "claude-desktop:/Users/fixture");

    // Bound Claude Desktop caller resolves its own bound name regardless of role index
    // and rejects spoofing; unbound caller falls back to user_name.
    let db = repo.binary_db_stores::<1>().local_db();
    single_team::ensure_pool(&db).unwrap();
    let agents = single_team::read(&db).unwrap();
    single_team::assign_for_executable(
        &db,
        2,
        &agents[2],
        1,
        &found.host_session,
        &found.executable,
    )
    .unwrap();
    let claude_caller = crate::agent_teams::VerifiedCaller::synthetic(
        SessionProvider::Claude,
        found.host_session.clone(),
    );
    assert_eq!(
        crate::reviewer_identity::ActingReviewer::resolve_for_caller(
            &repo,
            None,
            Some(&claude_caller),
        )
        .unwrap()
        .name,
        agents[2].name
    );
    assert!(
        crate::reviewer_identity::ActingReviewer::resolve_for_caller(
            &repo,
            Some("Einstein"),
            Some(&claude_caller),
        )
        .unwrap_err()
        .contains("conflicts")
    );
    let mut claude_fallback_repo = RepoRuntime::discover_from_path(&root).unwrap();
    claude_fallback_repo
        .config
        .insert("user_name".into(), json!("Claude Fallback User"));
    assert_eq!(
        crate::reviewer_identity::ActingReviewer::resolve_for_caller(
            &claude_fallback_repo,
            None,
            Some(&crate::agent_teams::VerifiedCaller::synthetic(
                SessionProvider::Claude,
                DEV,
            )),
        )
        .unwrap()
        .name,
        "Claude Fallback User"
    );

    let mut codex = Probe::desktop(&root, "Existing");
    codex.env.insert("CODEX_THREAD_ID", "codex-thread".into());
    assert_eq!(caller(&codex, &root).unwrap(), None);
    let mut terminal = Probe::desktop(&root, "Existing");
    terminal.env.remove("CLAUDE_CODE_HOST_SESSION_ID");
    assert_eq!(caller(&terminal, &root).unwrap(), None);

    let cases: Vec<(&str, Mutation)> = vec![
        (
            "entrypoint",
            Box::new(|p| {
                p.env.insert("CLAUDE_CODE_ENTRYPOINT", "cli".into());
            }),
        ),
        (
            "Desktop session ID",
            Box::new(|p| {
                p.env
                    .insert("CLAUDE_CODE_HOST_SESSION_ID", "local_not-a-uuid".into());
            }),
        ),
        (
            "Claude Code session ID",
            Box::new(|p| {
                p.env.remove("CLAUDE_CODE_SESSION_ID");
            }),
        ),
        (
            "CLAUDE_PID is missing",
            Box::new(|p| {
                p.env.insert("CLAUDE_PID", "1".into());
            }),
        ),
        (
            "ancestor",
            Box::new(|p| {
                p.parents.insert(800, 700);
            }),
        ),
        (
            "claude executable",
            Box::new(|p| {
                p.executable = Some(PathBuf::from("/usr/local/bin/node"));
            }),
        ),
        (
            "single row",
            Box::new(|p| {
                p.inventory = json!([]);
            }),
        ),
        (
            "does not match",
            Box::new(|p| {
                p.inventory[0]["sessionId"] = json!("bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb");
            }),
        ),
        (
            "repository root",
            Box::new(|p| {
                p.inventory[0]["cwd"] = json!("/tmp");
            }),
        ),
    ];
    for (expected, mutate) in cases {
        let mut probe = Probe::desktop(&root, "Existing");
        mutate(&mut probe);
        let error = caller(&probe, &root).unwrap_err();
        assert!(error.contains(expected), "{expected}: {error}");
        assert!(error.contains("nothing was bound"));
    }
}

#[test]
fn claude_pm_adopts_an_unused_identity_and_acknowledges_after_title_readback() {
    let (_temp, repo) = fixture();
    let pm = desktop(PM, "Existing conversation");
    let offer = ensure(&repo, &pm, 9, Some(0)).unwrap();
    let title = "［Erwin Schrodinger］Project Manager·fixture";
    assert_eq!(offer["status"], "activation_required");
    assert_eq!(offer["action"], "activate_current");
    assert_eq!(offer["title"], title);
    assert_eq!(
        offer["app_actions"],
        json!([{"tool":"mcp__ccd_session_mgmt__set_session_title",
            "arguments":{"session_id":"self","title":title}}])
    );
    assert!(offer["role_instructions"]
        .as_str()
        .unwrap()
        .contains("Role MD"));
    let stale = acknowledge(&repo, &pm, &token(&offer)).unwrap_err();
    assert!(stale.contains("Title readback differs"));
    assert!(sessions::current(&repo, 9).unwrap().session.is_empty());
    let taken = ensure(&repo, &desktop(OTHER, "x"), 9, Some(0)).unwrap_err();
    assert!(taken.contains("offer for this Agent is pending"));
    assert_eq!(
        ensure(&repo, &pm, 9, Some(0)).unwrap()["activation_token"],
        offer["activation_token"]
    );

    let renamed = desktop(PM, title);
    let ready = acknowledge(&repo, &renamed, &token(&offer)).unwrap();
    assert_eq!(ready["status"], "ready");
    let bound = sessions::current(&repo, 9).unwrap();
    assert_eq!(
        (bound.provider, bound.session.as_str(), bound.role),
        (SessionProvider::Claude, PM, Some(0))
    );
    let role = roles::load(&repo, 0).unwrap();
    let receipt = sessions::loaded_receipt(&repo.authoritative_repo_root(), 9).unwrap();
    assert!(sessions::receipt_matches(&receipt, &bound, 9, &role));
    let again = ensure(&repo, &renamed, 9, None).unwrap();
    assert_eq!(again["action"], "reused_current");
    assert_eq!(
        acknowledge(&repo, &renamed, &token(&offer)).unwrap()["status"],
        "ready"
    );
    assert_compact_team_results(&[
        ("team.session.ensure", &offer),
        ("team.session.acknowledge", &ready),
        ("team.session.ensure", &again),
    ]);

    let second = ensure(&repo, &desktop(OTHER, "x"), 10, Some(0)).unwrap_err();
    assert!(second.contains("already the Claude PM"));
    let twice = ensure(&repo, &renamed, 11, Some(0)).unwrap_err();
    assert!(twice.contains("already Agent 9"));
}

#[test]
fn claude_pm_creates_a_member_that_binds_only_in_its_own_session() {
    check_claude_member(3, 1, "［Curie］Developer·fixture");
    check_claude_member(1, 2, "［Einstein］Reviewer·fixture");
}

fn check_claude_member(index: u32, role: u32, member_title: &str) {
    let (_temp, repo) = fixture();
    let title = "［Erwin Schrodinger］Project Manager·fixture";
    let offer = ensure(&repo, &desktop(PM, title), 9, Some(0)).unwrap();
    acknowledge(&repo, &desktop(PM, title), &token(&offer)).unwrap();
    let pm = desktop(PM, title);

    let refused = ensure(&repo, &desktop(DEV, "x"), index, Some(role)).unwrap_err();
    assert!(refused.contains("Only the bound Claude PM"));
    let member = ensure(&repo, &pm, index, Some(role)).unwrap();
    assert_eq!(member["action"], "member_offer");
    let start = &member["app_actions"][0];
    assert_eq!(start["tool"], "mcp__ccd_session__start_session");
    assert_eq!(start["arguments"]["title"], member_title);
    assert!(start["arguments"]["prompt"]
        .as_str()
        .unwrap()
        .contains(&token(&member)));
    assert_eq!(
        ensure(&repo, &pm, index, Some(role)).unwrap()["activation_token"],
        member["activation_token"]
    );

    let own = acknowledge(&repo, &pm, &token(&member)).unwrap_err();
    assert!(own.contains("cannot acknowledge its own member offer"));
    let wrong_title =
        acknowledge(&repo, &desktop(DEV, "New session"), &token(&member)).unwrap_err();
    assert!(wrong_title.contains("Title readback differs"));
    let dev = desktop(DEV, member_title);
    let ready = acknowledge(&repo, &dev, &token(&member)).unwrap();
    assert_eq!(ready["agent_index"], index);
    assert!(ready["role_instructions"]
        .as_str()
        .unwrap()
        .contains("Role MD"));
    let bound = sessions::current(&repo, index).unwrap();
    assert_eq!(bound.role, Some(role));
    assert!(!registered(&repo).unwrap());
    assert_eq!(
        (bound.provider, bound.session.as_str()),
        (SessionProvider::Claude, DEV)
    );
    let late = acknowledge(&repo, &desktop(OTHER, member_title), &token(&member)).unwrap_err();
    assert!(late.contains("already acknowledged"));

    let reload = ensure(&repo, &pm, index, None).unwrap();
    assert_eq!(reload["action"], "member_reload");
    assert_eq!(reload["app_actions"][0]["tool"], "SendMessage");
    assert_eq!(reload["app_actions"][0]["arguments"]["to"], DEV);
    assert_eq!(
        ensure(&repo, &dev, index, None).unwrap()["action"],
        "reused_current"
    );
    let busy = ensure(&repo, &dev, 4, Some(1)).unwrap_err();
    assert!(busy.contains("Only the bound Claude PM"));
    assert_compact_team_results(&[
        ("team.session.ensure", &member),
        ("team.session.acknowledge", &ready),
        ("team.session.ensure", &reload),
    ]);
}

#[test]
fn codex_owned_agents_and_changed_offers_are_never_taken() {
    let (_temp, repo) = fixture();
    let db = repo.binary_db_stores::<1>().local_db();
    let maxwell = sessions::current(&repo, 2).unwrap();
    single_team::assign(&db, 2, &maxwell, 1, "codex-thread").unwrap();
    let pm = desktop(PM, "x");
    let owned = ensure(&repo, &pm, 2, None).unwrap_err();
    assert!(owned.contains("belongs to Codex"));
    assert_eq!(sessions::current(&repo, 2).unwrap().session, "codex-thread");

    let offer = ensure(&repo, &pm, 0, Some(0)).unwrap();
    assert_eq!(offer["title"], "［Newton］Project Manager·fixture");
    let newton = sessions::current(&repo, 0).unwrap();
    single_team::assign(&db, 0, &newton, 0, "codex-newton").unwrap();
    let changed = acknowledge(
        &repo,
        &desktop(PM, "［Newton］Project Manager·fixture"),
        &token(&offer),
    )
    .unwrap_err();
    assert!(changed.contains("binding changed"), "{changed}");
    assert_eq!(sessions::current(&repo, 0).unwrap().session, "codex-newton");
    let unknown = acknowledge(&repo, &pm, "not-a-token").unwrap_err();
    assert!(unknown.contains("No Claude Desktop activation offer"));
}

#[test]
fn contacts_report_provider_and_the_next_unused_identity() {
    let (_temp, repo) = fixture();
    let db = repo.binary_db_stores::<1>().local_db();
    let newton = sessions::current(&repo, 0).unwrap();
    single_team::assign(&db, 0, &newton, 0, "codex-newton").unwrap();
    let title = "［Einstein］Project Manager·fixture";
    let offer = ensure(&repo, &desktop(PM, "x"), 1, Some(0)).unwrap();
    acknowledge(&repo, &desktop(PM, title), &token(&offer)).unwrap();
    let agents = read_agents(&repo).unwrap();
    assert_eq!(next_unused(&repo, &agents).unwrap(), Some(2));
    assert_eq!(provider_name(&agents[0]), json!("codex"));
    assert_eq!(provider_name(&agents[1]), json!("claude"));
    assert_eq!(provider_name(&agents[2]), JsonValue::Null);
}

#[test]
fn contacts_report_the_claude_loaded_revision_only_with_desktop_delivery() {
    let (_temp, repo) = fixture();
    let title = "［Erwin Schrodinger］Project Manager·fixture";
    let offer = ensure(&repo, &desktop(PM, title), 9, Some(0)).unwrap();
    acknowledge(&repo, &desktop(PM, title), &token(&offer)).unwrap();
    let loaded = || {
        crate::agent_teams::directory(&repo).unwrap()["members"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["agent_index"] == 9)
            .unwrap()["loaded_role_revision_index"]
            .clone()
    };
    assert_eq!(loaded(), json!(roles::load(&repo, 0).unwrap().revision));

    let root = repo.authoritative_repo_root();
    let mut receipt = sessions::loaded_receipt(&root, 9).unwrap();
    receipt.as_object_mut().unwrap().remove("delivery_method");
    fence(&sessions::loaded_path(&root, 9), &receipt.to_string()).unwrap();
    assert_eq!(
        sessions::loaded_receipt(&root, 9).unwrap()["phase"],
        "complete"
    );
    assert!(loaded().is_null());
}

fn offer_files(repo: &RepoRuntime) -> Vec<String> {
    let dir = repo
        .authoritative_repo_root()
        .join(".ait/team-session-bootstrap");
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| n.ends_with(".claude-activation"))
        .collect();
    names.sort();
    names
}

#[test]
fn repeated_bootstrap_by_the_same_caller_returns_its_existing_offer() {
    let (_temp, repo) = fixture();
    let first = bootstrap(&repo, &desktop(PM, "Existing conversation")).unwrap();
    assert_eq!(first["agent_index"], 0);
    let again = bootstrap(&repo, &desktop(PM, "Existing conversation")).unwrap();
    let title = "［Newton］Project Manager·fixture";
    let renamed = bootstrap(&repo, &desktop(PM, title)).unwrap();
    for repeat in [&again, &renamed] {
        assert_eq!(repeat["agent_index"], 0);
        assert_eq!(repeat["title"], title);
        assert_eq!(repeat["activation_token"], first["activation_token"]);
    }
    assert_eq!(offer_files(&repo), ["agent-0.claude-activation"]);
    acknowledge(&repo, &desktop(PM, title), &token(&first)).unwrap();
    assert_eq!(
        bootstrap(&repo, &desktop(PM, title)).unwrap()["action"],
        "reused_current"
    );
}

#[test]
fn dead_offers_free_their_identity_while_live_offers_stay_put() {
    let (_temp, repo) = fixture();
    let a = ensure(&repo, &desktop(PM, "a"), 0, Some(0)).unwrap();
    let b = ensure(&repo, &desktop(OTHER, "b"), 1, Some(0)).unwrap();
    let newton = "［Newton］Project Manager·fixture";
    acknowledge(&repo, &desktop(PM, newton), &token(&a)).unwrap();
    let late = acknowledge(
        &repo,
        &desktop(OTHER, "［Einstein］Project Manager·fixture"),
        &token(&b),
    )
    .unwrap_err();
    assert!(late.contains("Another Claude PM"), "{late}");
    let agents = read_agents(&repo).unwrap();
    assert_eq!(next_unused(&repo, &agents).unwrap(), Some(1));
    let member = ensure(&repo, &desktop(PM, newton), 1, Some(1)).unwrap();
    assert_eq!(member["action"], "member_offer");
    assert_eq!(member["title"], "［Einstein］Developer·fixture");
    let gone = acknowledge(&repo, &desktop(OTHER, "x"), &token(&b)).unwrap_err();
    assert!(
        gone.contains("No Claude Desktop activation offer"),
        "{gone}"
    );
    let held = ensure(&repo, &desktop(OTHER, "x"), 1, Some(0)).unwrap_err();
    assert!(held.contains("already the Claude PM"), "{held}");
    let agents = read_agents(&repo).unwrap();
    assert_eq!(next_unused(&repo, &agents).unwrap(), Some(2));
}

fn bind_codex(repo: &RepoRuntime, seats: &[(u32, u32, &str)]) {
    let db = repo.binary_db_stores::<1>().local_db();
    for &(index, role, session) in seats {
        let agent = sessions::current(repo, index).unwrap();
        single_team::assign(&db, index, &agent, role, session).unwrap();
    }
}

#[test]
fn claude_registers_its_own_pm_when_only_codex_agents_exist() {
    let (_temp, repo) = fixture();
    bind_codex(&repo, &[(0, 0, "codex-newton"), (2, 1, "codex-maxwell")]);
    let preserved = preserve_session_state(&repo, &Owner::Codex)
        .unwrap()
        .unwrap();
    assert_eq!(preserved["action"], "bindings_preserved");
    assert_eq!(preserved["session_id"], "codex-newton");
    assert!(preserve_session_state(&repo, &Owner::Any)
        .unwrap()
        .is_some());

    let pm = desktop(PM, "Existing");
    assert!(preserve_session_state(&repo, &Owner::Claude(&pm))
        .unwrap()
        .is_none());
    let offer = bootstrap(&repo, &pm).unwrap();
    let title = "［Einstein］Project Manager·fixture";
    assert_eq!(
        (offer["agent_index"].clone(), offer["title"].clone()),
        (json!(1), json!(title))
    );
    assert_eq!(offer["app_actions"][0]["arguments"]["title"], title);

    let other = preserve_session_state(&repo, &Owner::Claude(&desktop(OTHER, "x")))
        .unwrap()
        .unwrap();
    assert_eq!(other["action"], "preparation_preserved");
    assert_eq!(other["session_id"], PM);
    assert!(preserve_session_state(&repo, &Owner::Claude(&pm))
        .unwrap()
        .is_none());

    acknowledge(&repo, &desktop(PM, title), &token(&offer)).unwrap();
    for caller in [PM, OTHER] {
        let kept = preserve_session_state(&repo, &Owner::Claude(&desktop(caller, title)))
            .unwrap()
            .unwrap();
        assert_eq!(kept["action"], "bindings_preserved");
        assert_eq!(kept["session_id"], PM);
    }
    assert_eq!(sessions::current(&repo, 0).unwrap().session, "codex-newton");
    assert_eq!(
        sessions::current(&repo, 2).unwrap().session,
        "codex-maxwell"
    );
}

#[test]
fn codex_registers_its_own_pm_when_only_claude_agents_exist() {
    let (_temp, repo) = fixture();
    let title = "［Erwin Schrodinger］Project Manager·fixture";
    let offer = ensure(&repo, &desktop(PM, title), 9, Some(0)).unwrap();
    assert!(preserve_session_state(&repo, &Owner::Codex)
        .unwrap()
        .is_none());
    acknowledge(&repo, &desktop(PM, title), &token(&offer)).unwrap();
    assert!(preserve_session_state(&repo, &Owner::Codex)
        .unwrap()
        .is_none());
    codex_pm_seat(&repo).unwrap();
    assert!(preserve_session_state(&repo, &Owner::Any)
        .unwrap()
        .is_some());

    let member = ensure(&repo, &desktop(PM, title), 0, Some(1)).unwrap();
    let held = preserve_session_state(&repo, &Owner::Codex)
        .unwrap()
        .unwrap();
    assert_eq!(held["action"], "preparation_preserved");
    assert!(held["condition"]
        .as_str()
        .unwrap()
        .contains("Claude Desktop activation for Agent 0"));

    acknowledge(
        &repo,
        &desktop(DEV, "［Newton］Developer·fixture"),
        &token(&member),
    )
    .unwrap();
    assert!(preserve_session_state(&repo, &Owner::Codex)
        .unwrap()
        .is_none());
    let blocked = codex_pm_seat(&repo).unwrap_err();
    assert!(
        blocked.contains("Agent 0 (Newton) belongs to Claude"),
        "{blocked}"
    );
}

#[test]
fn codex_delivery_text_is_unchanged_and_needs_no_claude_md() {
    let (_temp, repo) = fixture();
    let root = repo.authoritative_repo_root();
    let role = roles::load(&repo, 1).unwrap();
    let agents = fs::read_to_string(root.join("AGENTS.md")).unwrap();
    // The exact pre-change Codex delivery format.
    let expected = format!("AIT Agent Teams. Repository: {}. Agent index: 2. Role index: {}. PlanRevision: {}.\nApply the complete role and repository guidance supplied below without fetching the same files again. This role supersedes prior role instructions. Preserve this session and existing Task ownership. A new Task alone requires no role reload or session ensure. After compaction re-read applicable AGENTS.md, this complete role MD and the current work order. Loaded-role metadata records delivery, not retained context. No new work is assigned by this delivery.\nRole MD:\n{}\nRepository AGENTS.md (permissions take precedence):\n{agents}", root.display(), role.index, role.revision, role.body);
    assert_eq!(sessions::context(&repo, 2, &role).unwrap(), expected);
    fs::remove_file(root.join("CLAUDE.md")).unwrap();
    assert_eq!(sessions::context(&repo, 2, &role).unwrap(), expected);
}

#[test]
fn claude_delivery_carries_claude_md_instead_of_agents_md() {
    let (_temp, repo) = fixture();
    let root = repo.authoritative_repo_root();
    let agents = format!(
        "{}\nAGENTS-only marker.\n",
        fs::read_to_string(root.join("AGENTS.md")).unwrap()
    );
    fs::write(root.join("AGENTS.md"), &agents).unwrap();
    let claude = format!(
        "{}\nCLAUDE-only marker.\n",
        fs::read_to_string(root.join("CLAUDE.md")).unwrap()
    );
    fs::write(root.join("CLAUDE.md"), &claude).unwrap();

    let title = "［Erwin Schrodinger］Project Manager·fixture";
    let pm = desktop(PM, title);
    let offer = ensure(&repo, &pm, 9, Some(0)).unwrap();
    let repeat = ensure(&repo, &pm, 9, Some(0)).unwrap();
    assert!(repeat["role_instructions"].is_null());
    let retry = repeat["instructions"].as_str().unwrap();
    assert!(retry.contains("fetch role_artifact_path and CLAUDE.md only if"));
    assert!(!retry.contains("AGENTS.md"));
    acknowledge(&repo, &pm, &token(&offer)).unwrap();
    let member = ensure(&repo, &pm, 3, Some(1)).unwrap();
    let ready = acknowledge(
        &repo,
        &desktop(DEV, "［Curie］Developer·fixture"),
        &token(&member),
    )
    .unwrap();

    for (delivered, role) in [
        (&offer["role_instructions"], 0),
        (&ready["role_instructions"], 1),
    ] {
        let delivered = delivered.as_str().unwrap();
        assert!(delivered.contains(&roles::load(&repo, role).unwrap().body));
        assert!(delivered.ends_with(&format!(
            "\nRepository CLAUDE.md (permissions take precedence):\n{claude}"
        )));
        assert!(delivered.contains("After compaction re-read applicable CLAUDE.md"));
        assert!(delivered
            .contains("Where the role text names AGENTS.md, a Claude Agent reads CLAUDE.md."));
        assert!(!delivered.contains("Repository AGENTS.md"));
        assert!(!delivered.contains("AGENTS-only marker."));
    }
}

#[test]
fn missing_claude_md_fails_claude_delivery_and_binds_nothing() {
    let (_temp, repo) = fixture();
    let root = repo.authoritative_repo_root();
    let claude_path = root.join("CLAUDE.md");
    let claude = fs::read_to_string(&claude_path).unwrap();
    let title = "［Erwin Schrodinger］Project Manager·fixture";
    let pm = desktop(PM, title);

    fs::remove_file(&claude_path).unwrap();
    let refused = ensure(&repo, &pm, 9, Some(0)).unwrap_err();
    assert!(
        refused.contains("requires repository CLAUDE.md"),
        "{refused}"
    );
    assert!(!offer_path(&root, 9).exists());
    assert!(sessions::current(&repo, 9).unwrap().session.is_empty());

    fs::write(&claude_path, &claude).unwrap();
    let offer = ensure(&repo, &pm, 9, Some(0)).unwrap();
    acknowledge(&repo, &pm, &token(&offer)).unwrap();
    let member = ensure(&repo, &pm, 3, Some(1)).unwrap();

    fs::remove_file(&claude_path).unwrap();
    let refused = ensure(&repo, &pm, 4, Some(1)).unwrap_err();
    assert!(
        refused.contains("requires repository CLAUDE.md"),
        "{refused}"
    );
    assert!(!offer_path(&root, 4).exists());
    let dev = desktop(DEV, "［Curie］Developer·fixture");
    let refused = acknowledge(&repo, &dev, &token(&member)).unwrap_err();
    assert!(
        refused.contains("requires repository CLAUDE.md"),
        "{refused}"
    );
    assert!(sessions::current(&repo, 3).unwrap().session.is_empty());
    assert!(sessions::loaded_receipt(&root, 3).unwrap().is_null());
    assert_eq!(read_offer(&root, 3).unwrap()["phase"], "offered");

    fs::write(&claude_path, &claude).unwrap();
    let ready = acknowledge(&repo, &dev, &token(&member)).unwrap();
    assert_eq!(ready["status"], "ready");
    assert_eq!(sessions::current(&repo, 3).unwrap().session, DEV);
}

const ROW_SESSION: &str = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";

fn claude_pm_members(repo: &RepoRuntime) -> Vec<JsonValue> {
    let title = "［Erwin Schrodinger］Project Manager·fixture";
    let offer = ensure(repo, &desktop(PM, title), 9, Some(0)).unwrap();
    acknowledge(repo, &desktop(PM, title), &token(&offer)).unwrap();
    crate::agent_teams::directory(repo).unwrap()["members"]
        .as_array()
        .unwrap()
        .clone()
}

fn projected(
    repo: &RepoRuntime,
    members: &[JsonValue],
    rows: Option<Vec<JsonValue>>,
) -> (JsonValue, Vec<JsonValue>, usize) {
    projected_for(repo, members, &ContactsCaller::Other, rows)
}

fn projected_for(
    repo: &RepoRuntime,
    members: &[JsonValue],
    caller: &ContactsCaller,
    rows: Option<Vec<JsonValue>>,
) -> (JsonValue, Vec<JsonValue>, usize) {
    let mut members = members.to_vec();
    let mut calls = 0;
    project_contacts(repo, &mut members, caller, || {
        calls += 1;
        rows.clone()
    });
    let pm = members
        .iter()
        .find(|m| m["agent_index"] == 9)
        .unwrap()
        .clone();
    (pm, members, calls)
}

fn row(name: &str, cwd: &Path, status: &str) -> JsonValue {
    json!({"kind":"interactive","name":name,"cwd":cwd,"status":status,"sessionId":ROW_SESSION})
}

#[test]
fn contacts_add_the_bridge_title_and_one_matching_inventory_row() {
    let (_temp, repo) = fixture();
    let root = repo.authoritative_repo_root();
    let title = "［Erwin Schrodinger］Project Manager·fixture";
    let other = row("［Max Planck］Developer·fixture", &root, "busy");
    let members = claude_pm_members(&repo);
    let (pm, members, calls) = projected(
        &repo,
        &members,
        Some(vec![other, row(title, &root, "idle")]),
    );
    assert_eq!(calls, 1);
    assert_eq!(pm["session_title"], title);
    assert_eq!(pm["host_status"], "idle");
    assert_eq!(pm["native_session_id"], ROW_SESSION);
    assert_eq!(pm["session_id"], PM);
    // Unbound and Codex members gain no bridge fields.
    for member in members.iter().filter(|m| m["agent_index"] != 9) {
        assert!(member.get("session_title").is_none(), "{member}");
        assert!(member.get("native_session_id").is_none(), "{member}");
    }
}

#[test]
fn contacts_never_trust_a_missing_duplicate_or_foreign_title() {
    let (_temp, repo) = fixture();
    let root = repo.authoritative_repo_root();
    let title = "［Erwin Schrodinger］Project Manager·fixture";
    let elsewhere = root.join("rust");
    let members = claude_pm_members(&repo);
    let cases = [
        (Some(vec![]), "unknown"),
        (None, "unknown"),
        (
            Some(vec![row(title, &root, "idle"), row(title, &root, "busy")]),
            "conflict",
        ),
        (Some(vec![row(title, &elsewhere, "idle")]), "conflict"),
        (Some(vec![row(title, &root, "idle; rm -rf /")]), "unknown"),
    ];
    for (rows, status) in cases {
        let (pm, _, calls) = projected(&repo, &members, rows);
        assert_eq!(calls, 1);
        assert_eq!(pm["session_title"], title);
        assert_eq!(pm["host_status"], status);
        assert!(pm.get("native_session_id").is_none(), "{pm}");
    }
}

#[test]
fn contacts_read_no_inventory_without_a_bound_claude_member() {
    let (_temp, repo) = fixture();
    bind_codex(&repo, &[(0, 0, "codex-newton")]);
    let mut members = crate::agent_teams::directory(&repo).unwrap()["members"]
        .as_array()
        .unwrap()
        .clone();
    let before = members.clone();
    for caller in [
        ContactsCaller::Codex("codex-newton".into()),
        ContactsCaller::Claude(PM.into()),
        ContactsCaller::Other,
    ] {
        project_contacts(&repo, &mut members, &caller, || {
            panic!("inventory must not run")
        });
        assert_eq!(members, before);
    }
}

#[cfg(not(unix))]
#[test]
#[ignore = "diagnostic requires Unix process scripts"]
fn contacts_inventory_is_bounded_and_fails_closed() {
    panic!("Unix process diagnostic is unavailable on this platform");
}

#[cfg(unix)]
#[test]
fn contacts_inventory_is_bounded_and_fails_closed() {
    use std::os::unix::fs::PermissionsExt;
    use std::time::Duration;
    let temp = tempfile::TempDir::new().unwrap();
    let script = |name: &str, body: &str| {
        let path = temp.path().join(name);
        fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path
    };
    let quick = Duration::from_secs(5);
    let list = script("list", r#"echo '[{"name":"a"}]'"#);
    assert_eq!(
        bounded_inventory(&list, quick, 1024),
        Some(vec![json!({"name":"a"})])
    );
    let wrapped = script("wrapped", r#"echo '{"agents":[{"name":"b"}]}'"#);
    assert_eq!(
        bounded_inventory(&wrapped, quick, 1024),
        Some(vec![json!({"name":"b"})])
    );
    let failing = [
        (temp.path().join("missing"), quick, 1024),
        (script("slow", "sleep 5"), Duration::from_millis(200), 1024),
        (script("large", r#"echo '[{"name":"a"}]'"#), quick, 4),
        (script("malformed", "echo nope"), quick, 1024),
        (script("object", r#"echo '{"name":"a"}'"#), quick, 1024),
        (script("exit", r#"echo '[]'; exit 3"#), quick, 1024),
    ];
    for (path, timeout, limit) in failing {
        let started = std::time::Instant::now();
        assert_eq!(bounded_inventory(&path, timeout, limit), None, "{path:?}");
        assert!(started.elapsed() < Duration::from_secs(3), "{path:?}");
    }
}

#[test]
fn contacts_caller_comes_from_the_environment_with_codex_precedence() {
    fn env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |key| {
            pairs
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, v)| v.to_string())
        }
    }
    let both = [
        ("CODEX_THREAD_ID", "t"),
        ("CLAUDE_CODE_HOST_SESSION_ID", PM),
    ];
    assert_eq!(
        contacts_caller(env(&both)),
        ContactsCaller::Codex("t".into())
    );
    let claude = [("CODEX_THREAD_ID", ""), ("CLAUDE_CODE_HOST_SESSION_ID", PM)];
    assert_eq!(
        contacts_caller(env(&claude)),
        ContactsCaller::Claude(PM.into())
    );
    let cli = [("CLAUDE_CODE_HOST_SESSION_ID", "aaaaaaaa")];
    assert_eq!(contacts_caller(env(&cli)), ContactsCaller::Other);
    assert_eq!(contacts_caller(env(&[])), ContactsCaller::Other);
}

#[test]
fn contacts_return_the_callers_own_delivery_action_and_never_send() {
    let (_temp, repo) = fixture();
    let root = repo.authoritative_repo_root();
    let title = "［Erwin Schrodinger］Project Manager·fixture";
    let members = claude_pm_members(&repo);
    let live = || Some(vec![row(title, &root, "idle")]);

    let (pm, all, _) = projected_for(&repo, &members, &ContactsCaller::Claude(DEV.into()), live());
    assert_eq!(
        pm["delivery"],
        json!({"route":"desktop_send_message","tool":"SendMessage","to":PM})
    );
    for member in all.iter().filter(|m| m["agent_index"] != 9) {
        assert!(member.get("delivery").is_none(), "{member}");
    }

    let (own, _, _) = projected_for(&repo, &members, &ContactsCaller::Claude(PM.into()), live());
    assert!(own.get("delivery").is_none(), "{own}");

    // A Desktop SendMessage reaches a cleared session that has no inventory row.
    let (cleared, _, _) = projected_for(
        &repo,
        &members,
        &ContactsCaller::Claude(DEV.into()),
        Some(vec![]),
    );
    assert_eq!(cleared["delivery"]["to"], PM);

    let (bridge, _, _) = projected_for(
        &repo,
        &members,
        &ContactsCaller::Codex("codex-newton".into()),
        live(),
    );
    let delivery = &bridge["delivery"];
    let (opencode, _, _) = projected_for(
        &repo,
        &members,
        &ContactsCaller::OpenCode("ses_original".into()),
        live(),
    );
    assert_eq!(opencode["delivery"], *delivery);
    let (missing, _, _) = projected_for(
        &repo,
        &members,
        &ContactsCaller::OpenCode("ses_original".into()),
        Some(vec![]),
    );
    assert_eq!(missing["delivery"]["route"], "unavailable");
    assert_eq!(delivery["route"], "claude_cli_bridge");
    assert_eq!(delivery["placeholder"], "<message>");
    let argv: Vec<&str> = delivery["argv"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a.as_str().unwrap())
        .collect();
    assert_eq!(&argv[..2], ["claude", "-p"]);
    assert!(argv[2].contains(&format!("to \"{title}\", message \"<message>\"")));
    for flag in [
        "bypassPermissions",
        "SendMessage",
        "ToolSearch",
        "stream-json",
    ] {
        assert!(argv.contains(&flag), "{flag}");
    }

    for (rows, status) in [
        (None, "unknown"),
        (Some(vec![]), "unknown"),
        (
            Some(vec![row(title, &root.join("rust"), "idle")]),
            "conflict",
        ),
        (Some(vec![row(title, &root, "idle; rm -rf /")]), "unknown"),
    ] {
        let (pm, _, _) = projected_for(
            &repo,
            &members,
            &ContactsCaller::Codex("codex-newton".into()),
            rows,
        );
        assert_eq!(pm["delivery"]["route"], "unavailable", "{pm}");
        assert_eq!(pm["host_status"], status, "{pm}");
    }

    let (other, _, _) = projected_for(&repo, &members, &ContactsCaller::Other, live());
    assert!(other.get("delivery").is_none(), "{other}");
}
