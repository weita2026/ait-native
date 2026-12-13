use super::*;
use crate::init_surface::{init_repo, InitRequest};
use ait_core::local_commit::LocalCommitReadStore;
use tempfile::TempDir;

fn fixture() -> (TempDir, RepoRuntime, RemoteRow, PathBuf) {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap().join("repo");
    fs::create_dir(&root).unwrap();
    init_repo(&InitRequest {
        root: root.clone(),
        name: Some("capture-pin".into()),
        default_line: "main".into(),
        policy_profile: "prototype".into(),
        default_author_mode: "ai_with_human_review".into(),
        default_model: None,
        repair_existing: false,
    })
    .unwrap();
    fs::write(root.join("code.rs"), "fn baseline() {}\n").unwrap();
    let config_path = root.join(".ait/config.json");
    let mut config = read_json_object_value(&config_path);
    config.insert("repository_index".into(), json!(7));
    config.insert("default_remote".into(), json!("a"));
    config.insert("id_namespace_prefix".into(), json!(""));
    config.insert(
        "remotes".into(),
        json!({
            "a": {"remote_id": 1, "url": "https://a.test", "repo_name": "capture-pin"},
            "b": {"remote_id": 2, "url": "https://b.test///", "repo_name": "capture-pin"},
        }),
    );
    write_json_pretty(&config_path, &JsonValue::Object(config)).unwrap();
    let repo = RepoRuntime::discover_from_path(&root).unwrap();
    ensure_task_start_local_base_commit(&repo, "main").unwrap();
    let remote = repo.remote_row(Some("b")).unwrap();
    let edit = temp.path().canonicalize().unwrap().join("edit");
    (temp, repo, remote, edit)
}

fn start(
    repo: &RepoRuntime,
    remote: Option<&RemoteRow>,
    edit: &Path,
    progress: Option<&mut TaskStartProgressEmitter<'_>>,
) -> Result<JsonValue, String> {
    let base = local_branch_head_commit_id(repo, "main")?;
    task_start_bootstrap_created_records_with_progress(
        repo,
        json!({"task_id": "RT-1", "repo_name": "capture-pin", "status": "active"}),
        None,
        "main",
        remote.is_none(),
        remote,
        remote.and(base.as_deref()),
        Some(edit),
        None,
        progress,
    )
}

fn snapshots(repo: &RepoRuntime) -> JsonValue {
    repo.local_snapshot_operation_store::<1>(&repo.workspace_root())
        .unwrap()
        .list_snapshots()
        .unwrap()
}

fn local_request<'a>(
    task: &'a JsonValue,
    name: &'a str,
    edit: &'a str,
    alias: Option<&'a str>,
) -> TaskStartBootstrapRequest<'a> {
    TaskStartBootstrapRequest {
        task,
        change: None,
        base_line_name: "main",
        verified_remote_base_snapshot_id: None,
        local: true,
        worktree_name: name,
        worktree_path: edit,
        worktree_alias_path: alias,
        worktree_root_source: None,
        worktree_fallback_reason: None,
        worktree_default_line: None,
        worktree_seed_snapshot_id: None,
        worktree_seed_snapshot_total_bytes: None,
        worktree_main_seed_ram_max_bytes: None,
    }
}

#[test]
fn remote_pin_is_ready_before_success_progress_and_exact_retry_reuses_it() {
    let (_temp, repo, remote, edit) = fixture();
    let before = snapshots(&repo);
    let expected = json!({"remote_name": "b", "repository_index": 7});
    let mut ready = false;
    let mut progress = |event: &JsonValue| {
        if event["phase"].as_str() == Some("worktree_ready") {
            let name = event["worktree_name"].as_str().unwrap();
            assert_eq!(
                worktree_show(&repo, Some(name), false).unwrap()["capture_authority"],
                expected
            );
            ready = true;
        }
        Ok(())
    };
    let result = start(&repo, Some(&remote), &edit, Some(&mut progress)).unwrap();
    assert!(ready);
    assert!(result["change"].is_null());
    let name = result["worktree"]["name"].as_str().unwrap();
    let stored = load_worktree_metadata(&repo, name).unwrap();
    assert_eq!(stored["capture_remote_name"], json!("b"));
    assert_eq!(stored["capture_remote_url"], json!("https://b.test"));
    assert_eq!(stored["capture_repository_index"], json!(7));
    let retry = start(&repo, Some(&remote), &edit, None).unwrap();
    assert_eq!(retry["task_id"], result["task_id"]);
    assert_eq!(retry["worktree_reused"], json!(true));
    assert_eq!(snapshots(&repo), before);
}

#[test]
fn local_start_keeps_capture_authority_null() {
    let (_temp, repo, _remote, edit) = fixture();
    let task = task_create(
        &repo,
        "Local capture",
        "Keep Local capture independent",
        true,
        None,
        None,
        None,
        None,
    )
    .unwrap();
    let result = task_start_bootstrap_created_records_with_progress(
        &repo,
        task,
        None,
        "main",
        true,
        None,
        None,
        Some(&edit),
        None,
        None,
    )
    .unwrap();
    let name = result["worktree"]["name"].as_str().unwrap();
    assert_eq!(
        worktree_show(&repo, Some(name), false).unwrap()["capture_authority"],
        JsonValue::Null
    );
}

#[test]
fn local_retry_cannot_adopt_a_remote_bound_worktree() {
    let (_temp, repo, remote, edit) = fixture();
    let result = start(&repo, Some(&remote), &edit, None).unwrap();
    let name = result["worktree"]["name"].as_str().unwrap();
    let before = fs::read(worktree_registry_path(&repo, name)).unwrap();
    assert!(start(&repo, None, &edit, None)
        .unwrap_err()
        .contains("cannot be reused for Local work"));
    assert_eq!(
        fs::read(worktree_registry_path(&repo, name)).unwrap(),
        before
    );
}

#[test]
fn retry_never_retargets_repairs_or_backfills_an_existing_pin() {
    for (field, value) in [
        ("capture_remote_name", json!("a")),
        ("capture_remote_url", json!("https://a.test")),
        ("capture_repository_index", json!(8)),
        ("capture_remote_url", JsonValue::Null),
        ("absent", JsonValue::Null),
    ] {
        let (_temp, repo, remote, edit) = fixture();
        let result = start(&repo, Some(&remote), &edit, None).unwrap();
        let name = result["worktree"]["name"].as_str().unwrap();
        let mut metadata = load_worktree_metadata(&repo, name).unwrap();
        if field == "absent" {
            for key in [
                "capture_remote_name",
                "capture_remote_url",
                "capture_repository_index",
            ] {
                metadata.remove(key);
            }
        } else {
            metadata.insert(field.into(), value);
        }
        save_worktree_metadata(&repo, name, &metadata).unwrap();
        let before = fs::read(worktree_registry_path(&repo, name)).unwrap();
        let error = start(&repo, Some(&remote), &edit, None).unwrap_err();
        assert!(error.contains("Task RT-1"), "{error}");
        assert!(error.contains("cannot be reused"), "{error}");
        assert_eq!(
            fs::read(worktree_registry_path(&repo, name)).unwrap(),
            before
        );
    }
}

#[test]
fn retry_rejects_a_changed_or_missing_configured_remote() {
    for missing in [false, true] {
        let (_temp, repo, remote, edit) = fixture();
        let result = start(&repo, Some(&remote), &edit, None).unwrap();
        let name = result["worktree"]["name"].as_str().unwrap();
        let before = fs::read(worktree_registry_path(&repo, name)).unwrap();
        let path = repo.ait_dir.join("config.json");
        let mut config = read_json_value(&path);
        if missing {
            config["remotes"].as_object_mut().unwrap().remove("b");
        } else {
            config["remotes"]["b"]["url"] = json!("https://changed.test");
        }
        write_json_pretty(&path, &config).unwrap();
        assert!(start(&repo, Some(&remote), &edit, None).is_err());
        assert_eq!(
            fs::read(worktree_registry_path(&repo, name)).unwrap(),
            before
        );
    }
}

#[test]
fn retry_rejects_another_remote_name_even_with_the_same_endpoint_and_index() {
    let (_temp, repo, remote, edit) = fixture();
    let result = start(&repo, Some(&remote), &edit, None).unwrap();
    let name = result["worktree"]["name"].as_str().unwrap();
    let before = fs::read(worktree_registry_path(&repo, name)).unwrap();
    let path = repo.ait_dir.join("config.json");
    let mut config = read_json_value(&path);
    config["remotes"]["a"]["url"] = json!(remote.url);
    write_json_pretty(&path, &config).unwrap();
    let other = repo.remote_row(Some("a")).unwrap();
    let error = start(&repo, Some(&other), &edit, None).unwrap_err();
    assert!(error.contains("cannot be reused"), "{error}");
    assert_eq!(
        fs::read(worktree_registry_path(&repo, name)).unwrap(),
        before
    );
}

#[test]
fn acknowledged_task_setup_failure_preserves_identity_and_foreign_workspace() {
    let (_temp, repo, remote, edit) = fixture();
    fs::create_dir(&edit).unwrap();
    fs::write(edit.join("foreign.txt"), "preserve me").unwrap();
    let before = snapshots(&repo);
    let error = start(&repo, Some(&remote), &edit, None).unwrap_err();
    assert!(error.contains("Task RT-1 was created"), "{error}");
    assert_eq!(
        fs::read_to_string(edit.join("foreign.txt")).unwrap(),
        "preserve me"
    );
    assert_eq!(snapshots(&repo), before);
    assert!(!worktree_registry_path(&repo, "rt-1").exists());
    fs::remove_file(edit.join("foreign.txt")).unwrap();
    let retry = start(&repo, Some(&remote), &edit, None).unwrap();
    assert_eq!(retry["task_id"], json!("RT-1"));
    assert!(retry["change"].is_null());
}

#[test]
fn a_same_task_bootstrap_in_progress_cannot_be_adopted_or_cleaned() {
    let (_temp, repo, remote, edit) = fixture();
    let name = resolve_next_task_worktree_name(&repo, "RT-1").unwrap();
    let held = TaskWorktreeAttempt::lock(&repo, &name).unwrap();
    let error = start(&repo, Some(&remote), &edit, None).unwrap_err();
    assert!(error.contains("cannot acquire its lock"), "{error}");
    assert!(!edit.exists());
    assert!(!worktree_registry_path(&repo, &name).exists());
    drop(held);
    let started = start(&repo, Some(&remote), &edit, None).unwrap();
    assert_eq!(started["task_id"], json!("RT-1"));
    assert_eq!(
        start(&repo, Some(&remote), &edit, None).unwrap()["worktree_reused"],
        true
    );
}

#[test]
fn alias_parent_conflict_removes_only_the_new_owned_checkout() {
    let (_temp, repo, _remote, edit) = fixture();
    let task = task_create(
        &repo,
        "Keep alias conflict identity",
        "Preserve unrelated alias parents",
        true,
        None,
        None,
        None,
        None,
    )
    .unwrap();
    let task_id = task["task_id"].as_str().unwrap();
    let name = resolve_next_task_worktree_name(&repo, task_id).unwrap();
    let parent = edit.parent().unwrap().join("alias-parent");
    fs::write(&parent, "preserve foreign alias parent\n").unwrap();
    let alias = parent.join(&name);
    let snapshots_before = snapshots(&repo);
    let error = task_start_bootstrap(
        &repo,
        local_request(&task, &name, edit.to_str().unwrap(), alias.to_str()),
    )
    .unwrap_err();
    assert!(error.contains("alias parent"), "{error}");
    assert!(!edit.exists());
    assert_eq!(
        fs::read_to_string(parent).unwrap(),
        "preserve foreign alias parent\n"
    );
    assert!(!worktree_registry_path(&repo, &name).exists());
    assert_eq!(snapshots(&repo), snapshots_before);
    assert_eq!(
        ait_core::task_workflow_store::get_task_with_task_workflow_task_store(
            &repo.task_store().unwrap(),
            task_id
        )
        .unwrap(),
        task
    );
}

#[test]
fn a_replacement_checkout_is_preserved_even_with_copied_ownership_text() {
    let (_temp, repo, _remote, edit) = fixture();
    let task = task_create(
        &repo,
        "Preserve replacement",
        "Keep physical ownership distinct",
        true,
        None,
        None,
        None,
        None,
    )
    .unwrap();
    let name = resolve_next_task_worktree_name(&repo, task["task_id"].as_str().unwrap()).unwrap();
    let request = local_request(&task, &name, edit.to_str().unwrap(), None);
    let mut attempt = TaskWorktreeAttempt::new(&request);
    let created_at = system_event_timestamp();
    attempt.prepare_directory(&repo, &created_at).unwrap();
    write_json_pretty(&edit.join(WORKTREE_CONFIG_NAME), &json!({
        "worktree_name":name, "repo_root":repo.authoritative_repo_root().to_string_lossy().to_string(),
        "workspace_root":edit.to_string_lossy().to_string(), "created_at":created_at,
    })).unwrap();
    fs::write(edit.join("owned.txt"), "preserve moved owned checkout\n").unwrap();
    let retained = edit.with_file_name("retained-owned-checkout");
    fs::rename(&edit, &retained).unwrap();
    fs::create_dir(&edit).unwrap();
    fs::copy(
        retained.join(WORKTREE_CONFIG_NAME),
        edit.join(WORKTREE_CONFIG_NAME),
    )
    .unwrap();
    fs::write(edit.join("foreign.txt"), "preserve replacement\n").unwrap();
    let error = attempt.failure(&repo, "fixture preparation failure".into());
    assert!(error.contains("identity changed"), "{error}");
    assert_eq!(
        fs::read_to_string(edit.join("foreign.txt")).unwrap(),
        "preserve replacement\n"
    );
    assert_eq!(
        fs::read_to_string(retained.join("owned.txt")).unwrap(),
        "preserve moved owned checkout\n"
    );
}

#[test]
fn registry_parent_conflict_cleans_only_this_attempt_and_preserves_the_local_task() {
    let (_temp, repo, _remote, edit) = fixture();
    let task = task_create(
        &repo,
        "Keep acknowledged identity",
        "Recover only proven checkout artifacts",
        true,
        None,
        None,
        None,
        None,
    )
    .unwrap();
    let task_id = task["task_id"].as_str().unwrap();
    let task_count = ait_core::task_workflow_store::list_tasks_with_task_workflow_task_store(
        &repo.task_store().unwrap(),
    )
    .unwrap()
    .len();
    let before = ait_core::task_workflow_store::get_task_with_task_workflow_task_store(
        &repo.task_store().unwrap(),
        task_id,
    )
    .unwrap();
    let snapshots_before = snapshots(&repo);
    let source_before = fs::read(repo.workspace_root().join("code.rs")).unwrap();
    let registry = repo.ait_dir.join("worktrees");
    fs::remove_dir(&registry).unwrap();
    fs::write(&registry, "foreign registry parent\n").unwrap();
    let start_existing = || {
        task_start_bootstrap_created_records_with_progress(
            &repo,
            task.clone(),
            None,
            "main",
            true,
            None,
            None,
            Some(&edit),
            None,
            None,
        )
    };
    let error = start_existing().unwrap_err();
    assert!(error.contains(task_id), "{error}");
    assert!(!edit.exists());
    assert_eq!(
        fs::read_to_string(&registry).unwrap(),
        "foreign registry parent\n"
    );
    assert_eq!(
        ait_core::task_workflow_store::get_task_with_task_workflow_task_store(
            &repo.task_store().unwrap(),
            task_id
        )
        .unwrap(),
        before
    );
    assert_eq!(snapshots(&repo), snapshots_before);
    assert_eq!(
        fs::read(repo.workspace_root().join("code.rs")).unwrap(),
        source_before
    );

    let retained = repo.ait_dir.join("retained-registry-parent");
    fs::rename(&registry, &retained).unwrap();
    let retry = start_existing().unwrap();
    assert_eq!(retry["task_id"], task["task_id"]);
    assert_eq!(
        ait_core::task_workflow_store::list_tasks_with_task_workflow_task_store(
            &repo.task_store().unwrap()
        )
        .unwrap()
        .len(),
        task_count
    );
    assert_eq!(snapshots(&repo), snapshots_before);
    assert_eq!(
        fs::read_to_string(retained).unwrap(),
        "foreign registry parent\n"
    );
}

#[test]
fn preexisting_empty_checkout_is_preserved_when_registration_fails() {
    let (_temp, repo, remote, edit) = fixture();
    fs::create_dir(&edit).unwrap();
    let registry = repo.ait_dir.join("worktrees");
    fs::remove_dir(&registry).unwrap();
    fs::write(&registry, "preserve foreign registry parent\n").unwrap();
    let error = start(&repo, Some(&remote), &edit, None).unwrap_err();
    assert!(
        error.contains("new ownership was not established"),
        "{error}"
    );
    assert_eq!(
        fs::read_to_string(edit.join("code.rs")).unwrap(),
        "fn baseline() {}\n"
    );
    assert!(edit.join(WORKTREE_CONFIG_NAME).is_file());
    assert_eq!(
        fs::read_to_string(registry).unwrap(),
        "preserve foreign registry parent\n"
    );
}

#[test]
fn a_foreign_checkout_appearing_before_ownership_is_preserved() {
    let (_temp, repo, remote, edit) = fixture();
    let mut progress = |event: &JsonValue| {
        if event["phase"].as_str() == Some("materializing_worktree") {
            fs::create_dir(&edit).unwrap();
            fs::write(edit.join("foreign.txt"), "preserve foreign content\n").unwrap();
        }
        Ok(())
    };
    let error = start(&repo, Some(&remote), &edit, Some(&mut progress)).unwrap_err();
    assert!(error.contains("Task RT-1 was created"), "{error}");
    assert_eq!(
        fs::read_to_string(edit.join("foreign.txt")).unwrap(),
        "preserve foreign content\n"
    );
    assert!(!worktree_registry_path(&repo, "rt-1").exists());
}

#[test]
fn a_partial_or_foreign_registration_is_never_overwritten() {
    let (_temp, repo, _remote, edit) = fixture();
    let registry = worktree_registry_path(&repo, "rt-1");
    fs::create_dir_all(registry.parent().unwrap()).unwrap();
    fs::write(&registry, "{\"unproven\":").unwrap();
    let error = write_worktree_registration(
        &repo,
        "rt-1",
        &edit,
        None,
        "feature/rt-1",
        "2026-12-12T00:00:00Z",
        None,
        "RT-1",
        None,
        None,
        None,
        Some("main"),
        Some("main"),
    )
    .unwrap_err();
    assert!(
        error.contains("failed to publish Task worktree registration"),
        "{error}"
    );
    assert_eq!(fs::read_to_string(&registry).unwrap(), "{\"unproven\":");
    assert!(start(&repo, None, &edit, None).is_err());
    assert!(!edit.exists());
    assert_eq!(fs::read_to_string(registry).unwrap(), "{\"unproven\":");
}

#[test]
fn unpublished_registration_stages_claim_neither_ownership_paths_nor_aliases() {
    let (_temp, repo, _remote, edit) = fixture();
    let task = task_create(
        &repo,
        "Ignore unpublished stages",
        "Read only published registrations",
        true,
        None,
        None,
        None,
        None,
    )
    .unwrap();
    let task_id = task["task_id"].as_str().unwrap();
    let alias = edit.with_file_name("alias");
    let registry = repo.ait_dir.join("worktrees");
    let staged = registry.join(".worktree-registration-fixture.tmp");
    let published = registry.join("private-stage.json");
    let mut payload = json!({
        "name": "private-stage", "path": edit, "alias_path": alias,
        "repo_root": repo.authoritative_repo_root(), "bound_task_id": task_id,
    });
    write_json_pretty(&staged, &payload).unwrap();
    let staged_before = fs::read(&staged).unwrap();
    assert!(bound_task_worktree_metadata(&repo, Some(task_id), None)
        .unwrap()
        .is_none());
    preflight_task_worktree_target(&repo, "next", &edit, Some(&alias)).unwrap();

    write_json_pretty(&published, &payload).unwrap();
    assert!(bound_task_worktree_metadata(&repo, Some(task_id), None)
        .unwrap()
        .is_some());
    let error = preflight_task_worktree_target(&repo, "next", &edit, Some(&alias)).unwrap_err();
    assert!(error.contains("path is already registered"), "{error}");
    payload["path"] = json!(edit.with_file_name("other-edit"));
    write_json_pretty(&published, &payload).unwrap();
    let error = preflight_task_worktree_target(&repo, "next", &edit, Some(&alias)).unwrap_err();
    assert!(
        error.contains("alias path is already registered"),
        "{error}"
    );
    assert_eq!(fs::read(staged).unwrap(), staged_before);
    assert!(!edit.exists());
    assert!(!alias.exists());
}

fn owned_registration_attempt(
    repo: &RepoRuntime,
    task: &JsonValue,
    edit: &Path,
) -> (String, TaskWorktreeAttempt) {
    let name = resolve_next_task_worktree_name(repo, task["task_id"].as_str().unwrap()).unwrap();
    let request = local_request(task, &name, edit.to_str().unwrap(), None);
    let mut attempt = TaskWorktreeAttempt::new(&request);
    let created_at = system_event_timestamp();
    attempt.prepare_directory(repo, &created_at).unwrap();
    write_json_pretty(
        &edit.join(WORKTREE_CONFIG_NAME),
        &json!({
            "worktree_name": name,
            "repo_root": repo.authoritative_repo_root(),
            "workspace_root": edit,
            "created_at": created_at,
        }),
    )
    .unwrap();
    fs::write(edit.join("code.rs"), "fn baseline() {}\n").unwrap();
    (name, attempt)
}

#[test]
fn staged_registration_write_failure_cleans_only_owned_checkout_and_retries() {
    let (_temp, repo, _remote, edit) = fixture();
    let task = task_create(
        &repo,
        "Keep staged failure identity",
        "Publish only complete registrations",
        true,
        None,
        None,
        None,
        None,
    )
    .unwrap();
    let task_id = task["task_id"].as_str().unwrap();
    let store = repo.task_store().unwrap();
    let before =
        ait_core::task_workflow_store::get_task_with_task_workflow_task_store(&store, task_id)
            .unwrap();
    let tasks_before =
        ait_core::task_workflow_store::list_tasks_with_task_workflow_task_store(&store).unwrap();
    let snapshots_before = snapshots(&repo);
    let (name, attempt) = owned_registration_attempt(&repo, &task, &edit);
    let registry = worktree_registry_path(&repo, &name);
    let error =
        publish_new_worktree_registration(&registry, br#"{"name":"complete"}"#, |file, bytes| {
            std::io::Write::write_all(file, &bytes[..4])?;
            assert!(!registry.exists());
            assert!(load_worktree_metadata(&repo, &name).is_err());
            Err(std::io::Error::new(
                std::io::ErrorKind::WriteZero,
                "bounded staged-write fixture",
            ))
        })
        .unwrap_err();
    assert!(error.contains("bounded staged-write fixture"), "{error}");
    assert!(!registry.exists());
    assert_eq!(fs::read_dir(registry.parent().unwrap()).unwrap().count(), 0);
    let error = attempt.failure(&repo, error);
    assert!(
        !error.contains("Partial Task worktree preserved"),
        "{error}"
    );
    assert!(!edit.exists());
    assert_eq!(
        ait_core::task_workflow_store::get_task_with_task_workflow_task_store(&store, task_id)
            .unwrap(),
        before
    );
    assert_eq!(snapshots(&repo), snapshots_before);
    assert_eq!(
        fs::read_to_string(repo.workspace_root().join("code.rs")).unwrap(),
        "fn baseline() {}\n"
    );

    // This exercises the existing internal retry, not a new Local CLI resume.
    let retry = || {
        task_start_bootstrap_created_records_with_progress(
            &repo,
            task.clone(),
            None,
            "main",
            true,
            None,
            None,
            Some(&edit),
            None,
            None,
        )
    };
    assert_eq!(retry().unwrap()["task_id"], task["task_id"]);
    let metadata = load_worktree_metadata(&repo, &name).unwrap();
    assert_eq!(metadata["bound_task_id"], task["task_id"]);
    assert_eq!(
        fs::read_to_string(edit.join("code.rs")).unwrap(),
        "fn baseline() {}\n"
    );
    assert_eq!(retry().unwrap()["worktree_reused"], true);
    assert_eq!(
        ait_core::task_workflow_store::list_tasks_with_task_workflow_task_store(&store).unwrap(),
        tasks_before
    );
    assert_eq!(snapshots(&repo), snapshots_before);
    assert_eq!(fs::read_dir(registry.parent().unwrap()).unwrap().count(), 1);
}

#[test]
fn registration_publication_conflict_preserves_winner_checkout_and_task() {
    let (_temp, repo, _remote, edit) = fixture();
    let task = task_create(
        &repo,
        "Keep publication conflict identity",
        "Preserve a concurrent registration",
        true,
        None,
        None,
        None,
        None,
    )
    .unwrap();
    let store = repo.task_store().unwrap();
    let tasks_before =
        ait_core::task_workflow_store::list_tasks_with_task_workflow_task_store(&store).unwrap();
    let snapshots_before = snapshots(&repo);
    let (name, attempt) = owned_registration_attempt(&repo, &task, &edit);
    let registry = worktree_registry_path(&repo, &name);
    let winner = b"{\"unproven concurrent owner\":";
    let error =
        publish_new_worktree_registration(&registry, br#"{"name":"complete"}"#, |file, bytes| {
            std::io::Write::write_all(file, bytes)?;
            assert!(!registry.exists());
            fs::write(&registry, winner)
        })
        .unwrap_err();
    assert!(
        error.contains("failed to publish Task worktree registration"),
        "{error}"
    );
    assert_eq!(fs::read(&registry).unwrap(), winner);
    assert_eq!(fs::read_dir(registry.parent().unwrap()).unwrap().count(), 1);
    let error = attempt.failure(&repo, error);
    assert!(error.contains("registration exists"), "{error}");
    let checkout_before = fs::read(edit.join("code.rs")).unwrap();
    let marker_before = fs::read(edit.join(WORKTREE_CONFIG_NAME)).unwrap();
    for _ in 0..2 {
        assert!(task_start_bootstrap_created_records_with_progress(
            &repo,
            task.clone(),
            None,
            "main",
            true,
            None,
            None,
            Some(&edit),
            None,
            None,
        )
        .is_err());
        assert_eq!(fs::read(&registry).unwrap(), winner);
        assert_eq!(fs::read(edit.join("code.rs")).unwrap(), checkout_before);
        assert_eq!(
            fs::read(edit.join(WORKTREE_CONFIG_NAME)).unwrap(),
            marker_before
        );
        assert_eq!(
            ait_core::task_workflow_store::list_tasks_with_task_workflow_task_store(&store)
                .unwrap(),
            tasks_before
        );
        assert_eq!(snapshots(&repo), snapshots_before);
    }
    assert_eq!(
        fs::read_to_string(repo.workspace_root().join("code.rs")).unwrap(),
        "fn baseline() {}\n"
    );
}

#[test]
fn changed_target_during_setup_cannot_return_ready_or_repin_on_retry() {
    let (_temp, repo, remote, edit) = fixture();
    let mut ready = false;
    let mut progress = |event: &JsonValue| {
        if event["phase"].as_str() == Some("materializing_worktree") {
            let path = repo.ait_dir.join("config.json");
            let mut config = read_json_value(&path);
            config["remotes"]["b"]["url"] = json!("https://changed.test");
            write_json_pretty(&path, &config).unwrap();
        }
        ready |= event["phase"].as_str() == Some("worktree_ready");
        Ok(())
    };
    let error = start(&repo, Some(&remote), &edit, Some(&mut progress)).unwrap_err();
    assert!(error.contains("Task RT-1 was created"), "{error}");
    assert!(!ready);
    assert!(edit.is_dir());
    assert!(worktree_registry_path(&repo, "rt-1").is_file());
    let registry_before = fs::read(worktree_registry_path(&repo, "rt-1")).unwrap();
    let source_before = fs::read(edit.join("code.rs")).unwrap();
    let path = repo.ait_dir.join("config.json");
    let mut config = read_json_value(&path);
    config["remotes"]["b"]["url"] = json!(remote.url);
    write_json_pretty(&path, &config).unwrap();
    assert!(start(&repo, Some(&remote), &edit, None)
        .unwrap_err()
        .contains("supported recovery"));
    assert_eq!(
        fs::read(worktree_registry_path(&repo, "rt-1")).unwrap(),
        registry_before
    );
    assert_eq!(fs::read(edit.join("code.rs")).unwrap(), source_before);
}

#[test]
fn remote_initial_bootstrap_requires_verified_base_and_local_scope_rejects_remote_input() {
    for local in [false, true] {
        let (_temp, repo, remote, edit) = fixture();
        let base = local_branch_head_commit_id(&repo, "main").unwrap().unwrap();
        let before = snapshots(&repo);
        let error = task_start_bootstrap_created_records_with_progress(
            &repo,
            json!({"task_id":"RT-1","repo_name":"capture-pin","status":"active"}),
            None,
            "main",
            local,
            if local { None } else { Some(&remote) },
            if local { Some(base.as_str()) } else { None },
            Some(&edit),
            None,
            None,
        )
        .unwrap_err();
        assert!(
            error.contains(if local {
                "Local Task bootstrap cannot use a Remote base"
            } else {
                "Remote Task bootstrap requires its verified base"
            }),
            "{error}"
        );
        assert!(!edit.exists());
        assert!(!worktree_registry_path(&repo, "rt-1").exists());
        assert!(local_branch_row(&repo, "feature/rt-1").is_err());
        assert_eq!(snapshots(&repo), before);
    }
}

struct RecoveryRemote {
    task: JsonValue,
    change: JsonValue,
}

impl RecoveryRemote {
    fn new(base: &str) -> Self {
        Self {
            task: json!({"task_id":"RT-1","repo_name":"capture-pin","status":"active"}),
            change: json!({"change_id":"RT-1/C-01","task_id":"RT-1","repo_name":"capture-pin","status":"draft","base_line":"main","fork_snapshot_id":base}),
        }
    }
}

impl TaskWorkflowRemoteTaskReader for RecoveryRemote {
    fn get_task(
        &mut self,
        _task: &str,
        _repo: Option<&str>,
    ) -> ait_core::task_workflow_http_adapter::TaskWorkflowHttpClientResult<JsonValue> {
        Ok(self.task.clone())
    }
}

impl TaskWorkflowRemoteChangeReader for RecoveryRemote {
    fn get_change(
        &mut self,
        _change: &str,
        _repo: Option<&str>,
    ) -> ait_core::task_workflow_http_adapter::TaskWorkflowHttpClientResult<JsonValue> {
        Ok(self.change.clone())
    }
}

fn recover(
    repo: &RepoRuntime,
    remote: &mut RecoveryRemote,
    change: &str,
    dry_run: bool,
    runtime: &Path,
) -> Result<JsonValue, String> {
    let debug = json!({"platform":"linux","linux_detected_memory_roots":[runtime]});
    worktree_recover_task_with_task_remote(
        repo,
        remote,
        "b",
        "capture-pin",
        "RT-1",
        change,
        dry_run,
        Some(&debug),
    )
}

fn advance_main(repo: &RepoRuntime) -> String {
    fs::write(repo.workspace_root().join("code.rs"), "fn advanced() {}\n").unwrap();
    let value = repo
        .local_snapshot_operation_store::<1>(&repo.workspace_root())
        .unwrap()
        .create_snapshot("capture-pin", "main", Some("Advance unrelated main"), false)
        .unwrap();
    required_string_field(&value, "snapshot_id").unwrap()
}

#[test]
fn recovery_without_retained_base_rejects_preview_and_apply_after_owned_removal() {
    let (temp, repo, pin, edit) = fixture();
    let base = local_branch_head_commit_id(&repo, "main").unwrap().unwrap();
    let started = start(&repo, Some(&pin), &edit, None).unwrap();
    let name = started["worktree"]["name"].as_str().unwrap();
    let mut remote = RecoveryRemote::new(&base);
    for preview in [true, false] {
        assert_eq!(
            recover(&repo, &mut remote, "", preview, temp.path()).unwrap()["status"],
            "already_registered"
        );
    }
    worktree_remove(&repo, &[name.into()], false, true, false, false).unwrap();
    assert!(!edit.exists());
    assert!(!worktree_registry_path(&repo, name).exists());
    let advanced = advance_main(&repo);
    assert_ne!(advanced, base);
    let feature = task_feature_branch_name("RT-1").unwrap();
    set_local_branch_head(&repo, &feature, Some(&advanced)).unwrap();
    let lines = list_local_branches(&repo).unwrap();
    let preview = recover(&repo, &mut remote, "", true, temp.path()).unwrap_err();
    let apply = recover(&repo, &mut remote, "", false, temp.path()).unwrap_err();
    assert_eq!(preview, apply);
    assert!(preview.contains("verified original base Commit"));
    assert_eq!(list_local_branches(&repo).unwrap(), lines);
    assert!(!edit.exists());
    assert!(!worktree_registry_path(&repo, name).exists());
}

#[test]
fn recovery_revision_keeps_exact_fork_after_main_advances_and_reuses_registration() {
    let (temp, repo, pin, edit) = fixture();
    let base = local_branch_head_commit_id(&repo, "main").unwrap().unwrap();
    let started = start(&repo, Some(&pin), &edit, None).unwrap();
    let name = started["worktree"]["name"].as_str().unwrap();
    worktree_remove(&repo, &[name.into()], false, true, false, false).unwrap();
    assert_ne!(advance_main(&repo), base);
    let mut remote = RecoveryRemote::new(&base);
    let planned = recover(&repo, &mut remote, "RT-1/C-01", true, temp.path()).unwrap();
    assert_eq!(planned["fork_snapshot_id"], base);
    let planned_path = PathBuf::from(planned["path"].as_str().unwrap());
    assert!(!planned_path.exists());
    let recovered = recover(&repo, &mut remote, "RT-1/C-01", false, temp.path()).unwrap();
    assert_eq!(recovered["status"], "recovered");
    assert_eq!(
        fs::read_to_string(planned_path.join("code.rs")).unwrap(),
        "fn baseline() {}\n"
    );
    let metadata = load_worktree_metadata(&repo, name).unwrap();
    assert_eq!(metadata["fork_snapshot_id"], base);
    assert_eq!(metadata["bound_task_id"], "RT-1");
    assert_eq!(
        local_branch_head_commit_id(&repo, &task_feature_branch_name("RT-1").unwrap())
            .unwrap()
            .as_deref(),
        Some(base.as_str())
    );
    pin_remote_capture_authority(&repo, name, &pin).unwrap();
    assert_eq!(
        recover(&repo, &mut remote, "RT-1/C-01", false, temp.path()).unwrap()["status"],
        "already_registered"
    );
}

#[test]
fn recovery_rejects_missing_revision_base_and_unrelated_authority_without_materialization() {
    let (temp, repo, _pin, edit) = fixture();
    let base = local_branch_head_commit_id(&repo, "main").unwrap().unwrap();
    let original = RecoveryRemote::new(&base);
    let mut cases = Vec::new();
    let mut missing = original.change.clone();
    missing.as_object_mut().unwrap().remove("fork_snapshot_id");
    cases.push((original.task.clone(), missing));
    let mut unavailable = original.change.clone();
    unavailable["fork_snapshot_id"] = json!("SNP-FFFFFFFFFFFF");
    cases.push((original.task.clone(), unavailable));
    for field in ["task_id", "repo_name"] {
        let mut task = original.task.clone();
        task[field] = json!("unrelated");
        cases.push((task, original.change.clone()));
        let mut change = original.change.clone();
        change[field] = json!("unrelated");
        cases.push((original.task.clone(), change));
    }
    let lines = list_local_branches(&repo).unwrap();
    for (task, change) in cases {
        let mut remote = RecoveryRemote { task, change };
        let preview = recover(&repo, &mut remote, "RT-1/C-01", true, temp.path()).unwrap_err();
        let apply = recover(&repo, &mut remote, "RT-1/C-01", false, temp.path()).unwrap_err();
        assert_eq!(preview, apply);
        assert_eq!(list_local_branches(&repo).unwrap(), lines);
        assert!(!edit.exists());
        assert!(!worktree_registry_path(&repo, "rt-1").exists());
    }
}
