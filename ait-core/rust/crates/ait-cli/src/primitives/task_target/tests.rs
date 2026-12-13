use super::*;
use crate::init_surface::{init_repo, InitRequest};
use tempfile::TempDir;

struct Fixture {
    temp: TempDir,
    repo: RepoRuntime,
    fork: String,
}

impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap().join("repo");
        fs::create_dir(&root).unwrap();
        init_repo(&InitRequest {
            root: root.clone(),
            name: Some("target-fixture".into()),
            default_line: "main".into(),
            policy_profile: "prototype".into(),
            default_author_mode: "ai_only_experimental".into(),
            default_model: None,
            repair_existing: false,
        })
        .unwrap();
        fs::write(root.join("shared.txt"), "base\n").unwrap();
        let repo = RepoRuntime::discover_from_path(&root).unwrap();
        worktree::ensure_task_start_local_base_commit(&repo, "main").unwrap();
        let fork = head(&repo, "main");
        worktree::create_local_branch(&repo, "A", Some(&fork)).unwrap();
        worktree::create_local_branch(&repo, "B", Some(&fork)).unwrap();
        Self { temp, repo, fork }
    }

    fn start(&self, target: Option<&str>, slot: &str) -> (String, RepoRuntime) {
        let card = format!("docs/sprints/{slot}.md");
        let root = self.repo.authoritative_repo_root();
        fs::create_dir_all(root.join("docs/sprints")).unwrap();
        fs::write(root.join(&card), format!("# Target work [plan-ref: target-fixture/{slot}]\n\n- [ ] Complete {slot}. [ref: target/{slot}]\n")).unwrap();
        let edit = self.temp.path().canonicalize().unwrap().join(slot);
        let result = task_start_from_with_target_and_edit_root_and_progress(
            &self.repo,
            &format!("{card}#target/{slot}"),
            "Preserve the selected target",
            true,
            None,
            target,
            Some(&edit),
            None,
            None,
        )
        .unwrap();
        assert_eq!(result["binding"]["target_line"], target.unwrap_or("main"));
        let task = required_string_field(&result, "task_id").unwrap();
        (task, RepoRuntime::discover_from_path(&edit).unwrap())
    }
}

fn head(repo: &RepoRuntime, line: &str) -> String {
    required_string_field(&local_branch_row(repo, line).unwrap(), "head_snapshot_id").unwrap()
}

fn capture(repo: &RepoRuntime, task: &str, path: &str, content: &str) -> String {
    let file = repo.workspace_root().join(path);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, content).unwrap();
    let result = commit_create_for_reference(repo, task, Some("Record selected work")).unwrap();
    assert_eq!(
        result["binding"]["source_snapshot_id"],
        result["snapshot_id"]
    );
    required_string_field(&result, "snapshot_id").unwrap()
}

fn finish(repo: &RepoRuntime, task: &str) -> Result<JsonValue, String> {
    task_finish_apply_scoped(
        repo,
        task,
        true,
        None,
        None,
        None::<fn(&JsonValue) -> Result<(), String>>,
    )
}

fn ancestor(repo: &RepoRuntime, old: &str, new: &str) -> bool {
    worktree::commit_distance_if_ancestor(repo, Some(old), Some(new))
        .unwrap()
        .is_some()
}

#[test]
fn repo_status_reports_only_current_registered_task_change_and_target() {
    let f = Fixture::new();
    let (task, edit) = f.start(Some("A"), "status-a");
    let (_other, _other_edit) = f.start(Some("B"), "status-b");
    let status = repo_status(&edit).unwrap();
    assert_eq!(status["worktree_binding"]["task_id"], task);
    assert!(status["worktree_binding"]["change_id"].is_null());
    assert!(status["worktree_binding"]["change_ref"].is_null());
    assert_eq!(
        status["binding"],
        local_task_target_binding(&edit, &task).unwrap()
    );
    assert_eq!(status["binding"]["target_line"], "A");
    assert_eq!(status["binding"]["binding_source"], "worktree");
    assert!(status.get("tasks").is_none());
    assert!(repo_status(&f.repo)
        .unwrap()
        .get("worktree_binding")
        .is_none());

    let change = change_flow::change_local_create_with_change_store(
        &edit.change_store().unwrap(),
        "target-fixture",
        &task,
        "Status revision",
        &edit.current_line_name().unwrap(),
        None,
        Some(&f.fork),
    )
    .unwrap();
    let change_id = required_string_field(&change, "change_id").unwrap();
    worktree::worktree_bind_existing(
        &edit,
        status["worktree_name"].as_str().unwrap(),
        Some(&task),
        Some(&change_id),
        true,
        Some("A"),
        Some(&f.fork),
        None,
    )
    .unwrap();
    let status = repo_status(&edit).unwrap();
    assert_eq!(status["worktree_binding"]["task_id"], task);
    assert_eq!(status["worktree_binding"]["change_id"], change_id);
    assert_eq!(
        status["worktree_binding"]["change_ref"],
        format!("{task}/{change_id}")
    );
    assert_eq!(status["binding"]["target_line"], "A");
}

#[test]
fn repo_status_preserves_task_reference_when_target_authority_is_unavailable() {
    let f = Fixture::new();
    let (task, edit) = f.start(Some("A"), "status-archived");
    line_archive(&f.repo, "A", None).unwrap();
    let status = repo_status(&edit).unwrap();
    assert_eq!(status["worktree_binding"]["task_id"], task);
    assert!(status["binding"].is_null());
    assert!(status["target_binding_error"]
        .as_str()
        .unwrap()
        .contains("archived or deleted"));
    assert_eq!(status["workspace_status"], "clean");
}

#[test]
fn repo_status_keeps_workspace_facts_when_registered_binding_points_elsewhere() {
    let f = Fixture::new();
    let (_task, edit) = f.start(Some("A"), "status-path");
    let metadata = current_worktree_metadata(&edit).unwrap().unwrap();
    let mut registered = load_worktree_metadata(&edit, &metadata.name).unwrap();
    registered.insert("path".into(), json!(f.repo.workspace_root()));
    save_worktree_metadata(&edit, &metadata.name, &registered).unwrap();
    let status = repo_status(&edit).unwrap();
    assert!(status["worktree_binding"].is_null());
    assert!(status["worktree_binding_error"]
        .as_str()
        .unwrap()
        .contains("workspace path"));
    assert_eq!(status["current_line"], edit.current_line_name().unwrap());
    assert_eq!(status["head_snapshot_id"], f.fork);
    assert_eq!(status["workspace_status"], "clean");
}

#[test]
fn repo_status_never_uses_local_line_identity_for_remote_worktree_binding() {
    let f = Fixture::new();
    let (_task, edit) = f.start(Some("A"), "status-remote");
    let metadata = current_worktree_metadata(&edit).unwrap().unwrap();
    worktree::worktree_bind_existing(
        &edit,
        &metadata.name,
        Some("RCT-9000"),
        None,
        true,
        Some("A"),
        Some(&f.fork),
        None,
    )
    .unwrap();
    let status = repo_status(&edit).unwrap();
    assert_eq!(status["worktree_binding"]["task_id"], "RCT-9000");
    assert_eq!(status["binding"]["target_line"], "A");
    assert!(status["binding"]["target_line_id"].is_null());
    assert!(status["target_binding_error"]
        .as_str()
        .unwrap()
        .contains("Local Branch ID cannot replace"));
    assert_eq!(
        status["binding"]["source_line"],
        edit.current_line_name().unwrap()
    );
}

#[test]
fn omitted_target_uses_main_without_restoring_into_another_current_line() {
    let mut f = Fixture::new();
    line_switch(&f.repo, "B", false, false).unwrap();
    f.repo = RepoRuntime::discover_from_path(&f.repo.authoritative_repo_root()).unwrap();
    let (task, edit) = f.start(None, "default-main");
    let candidate = capture(&edit, &task, "main-only.txt", "main only\n");
    let result = finish(&edit, &task).unwrap();
    assert_eq!(result["target_line"], "main");
    assert_eq!(
        result["repo_root_restore"]["reason"],
        "target_not_current_line"
    );
    assert_eq!(head(&f.repo, "main"), candidate);
    assert_eq!(head(&f.repo, "B"), f.fork);
    let root = RepoRuntime::discover_from_path(&f.repo.authoritative_repo_root()).unwrap();
    assert_eq!(root.current_line_name().unwrap(), "B");
    assert_eq!(root.default_line_name(), "main");
    assert!(!root.workspace_root().join("main-only.txt").exists());
}

#[test]
fn interleaved_tasks_finish_only_the_bound_line_and_retry_the_original_receipt() {
    let f = Fixture::new();
    let (a1, ar1) = f.start(Some("A"), "a1");
    let (b1, br1) = f.start(Some("B"), "b1");
    let a_head = capture(&ar1, &a1, "a.txt", "a1\n");
    let b_head = capture(&br1, &b1, "b.txt", "b1\n");
    let b_plan = task_show(&f.repo, &b1, true, None).unwrap()["origin_plan_revision_id"].clone();
    let accepted_a = finish(&ar1, &a1).unwrap();
    assert_eq!(accepted_a["target_line"], "A");
    assert_eq!(accepted_a["binding"]["binding_source"], "local_receipt");
    assert_eq!(accepted_a["binding"]["result_snapshot_id"], a_head);
    assert_eq!(
        accepted_a["repo_root_restore"]["reason"],
        "target_not_default_line"
    );
    assert_eq!(head(&f.repo, "main"), f.fork);
    assert_eq!(head(&f.repo, "A"), a_head);
    assert_eq!(head(&f.repo, "B"), f.fork);
    assert_eq!(
        fs::read_to_string(br1.workspace_root().join("b.txt")).unwrap(),
        "b1\n"
    );
    assert_eq!(
        task_show(&f.repo, &b1, true, None).unwrap()["origin_plan_revision_id"],
        b_plan
    );
    assert!(!ar1.workspace_root().exists());

    let (a2, ar2) = f.start(Some("A"), "a2");
    assert_eq!(
        local_task_target_binding(&ar2, &a2).unwrap()["base_snapshot_id"],
        a_head
    );
    let a2_head = capture(&ar2, &a2, "a2.txt", "a2\n");
    finish(&ar2, &a2).unwrap();
    finish(&br1, &b1).unwrap();
    assert_eq!(head(&f.repo, "B"), b_head);
    let (b2, br2) = f.start(Some("B"), "b2");
    let b2_head = capture(&br2, &b2, "b2.txt", "b2\n");
    finish(&br2, &b2).unwrap();
    let retry = finish(&f.repo, &a1).unwrap();
    assert_eq!(retry["execution_status"], "already_finished");
    assert_eq!(retry["local_finish"], accepted_a["local_finish"]);
    assert_eq!(head(&f.repo, "A"), a2_head);
    assert_eq!(head(&f.repo, "B"), b2_head);
    assert_eq!(head(&f.repo, "main"), f.fork);
}

#[test]
fn only_bound_target_advancement_requires_rebase_and_onto_cannot_retarget() {
    let f = Fixture::new();
    let (a1, ar1) = f.start(Some("A"), "first");
    let (a2, ar2) = f.start(Some("A"), "second");
    capture(&ar1, &a1, "one.txt", "one\n");
    capture(&ar2, &a2, "two.txt", "two\n");
    finish(&ar1, &a1).unwrap();
    let stale = finish(&ar2, &a2).unwrap_err();
    assert!(stale.contains("target history"), "{stale}");
    let before = head(&ar2, &ar2.current_line_name().unwrap());
    let mismatch = worktree_rebase(&ar2, None, Some("B")).unwrap_err();
    assert!(mismatch.contains("cannot retarget"), "{mismatch}");
    assert_eq!(head(&ar2, &ar2.current_line_name().unwrap()), before);
    worktree_rebase(&ar2, None, None).unwrap();
    assert_eq!(
        fs::read_to_string(ar2.workspace_root().join("one.txt")).unwrap(),
        "one\n"
    );
    finish(&ar2, &a2).unwrap();

    let (b, br) = f.start(Some("B"), "unrelated-b");
    let (main, mr) = f.start(None, "ordinary-main");
    let main_head = capture(&mr, &main, "main.txt", "main\n");
    finish(&mr, &main).unwrap();
    let b_head = capture(&br, &b, "branch.txt", "branch\n");
    finish(&br, &b).unwrap();
    assert_eq!(head(&f.repo, "main"), main_head);
    assert_eq!(head(&f.repo, "B"), b_head);
}

#[test]
fn target_identity_survives_rename_and_rejects_archive_or_name_reuse() {
    let f = Fixture::new();
    let (task, edit) = f.start(Some("A"), "rename");
    let original_id = local_task_target_binding(&edit, &task).unwrap()["target_line_id"].clone();
    line_rename(&f.repo, "A", "renamed", None).unwrap();
    worktree::create_local_branch(&f.repo, "A", Some(&f.fork)).unwrap();
    let changed = capture(&edit, &task, "renamed.txt", "kept\n");
    let result = finish(&edit, &task).unwrap();
    assert_eq!(result["target_line"], "renamed");
    assert_eq!(result["binding"]["target_line_id"], original_id);
    assert_eq!(head(&f.repo, "renamed"), changed);
    assert_eq!(head(&f.repo, "A"), f.fork);

    let (archived, ar) = f.start(Some("A"), "archived");
    line_archive(&f.repo, "A", None).unwrap();
    fs::write(ar.workspace_root().join("held.txt"), "held\n").unwrap();
    let old = head(&ar, &ar.current_line_name().unwrap());
    assert!(finish(&ar, &archived)
        .unwrap_err()
        .contains("archived or deleted"));
    assert_eq!(head(&ar, &ar.current_line_name().unwrap()), old);
    assert!(ar.workspace_root().join("held.txt").exists());

    let (reused, rr) = f.start(Some("B"), "reused");
    f.repo
        .line_store()
        .unwrap()
        .delete_line("B", &system_event_timestamp())
        .unwrap();
    worktree::create_local_branch(&f.repo, "B", Some(&f.fork)).unwrap();
    assert!(finish(&rr, &reused)
        .unwrap_err()
        .contains("identity changed"));
    assert_eq!(head(&f.repo, "B"), f.fork);
}

#[test]
fn integration_keeps_the_selected_source_frozen_and_preserves_advanced_main() {
    let f = Fixture::new();
    let (a, ar) = f.start(Some("A"), "source-a");
    let a_head = capture(&ar, &a, "shared.txt", "A\n");
    finish(&ar, &a).unwrap();
    let (b, br) = f.start(Some("B"), "source-b");
    let b_head = capture(&br, &b, "shared.txt", "B\n");
    finish(&br, &b).unwrap();
    let (main, mr) = f.start(None, "main-advance");
    fs::write(mr.workspace_root().join("accepted-main.txt"), "preserve\n").unwrap();
    let main_head = capture(&mr, &main, "shared.txt", "main\n");
    finish(&mr, &main).unwrap();

    let (later, lr) = f.start(Some("A"), "later-a");
    let later_head = capture(&lr, &later, "later-a.txt", "later\n");
    finish(&lr, &later).unwrap();
    worktree::create_local_branch(&f.repo, "pinned-A", Some(&a_head)).unwrap();
    let (ia, iar) = f.start(None, "integrate-a");
    line_merge(&iar, Some("pinned-A"), None, false, false).unwrap();
    fs::write(iar.workspace_root().join("shared.txt"), "main+A\n").unwrap();
    line_merge(&iar, None, Some("Integrate frozen A"), true, false).unwrap();
    assert!(!iar.workspace_root().join("later-a.txt").exists());
    assert_eq!(
        fs::read_to_string(iar.workspace_root().join("accepted-main.txt")).unwrap(),
        "preserve\n"
    );
    let accepted_a = finish(&iar, &ia).unwrap();
    let integrated_a = accepted_a["landed_snapshot_id"].as_str().unwrap();
    assert!(ancestor(&f.repo, &main_head, integrated_a));
    assert!(ancestor(&f.repo, &a_head, integrated_a));
    assert!(!ancestor(&f.repo, &b_head, integrated_a));
    assert!(!ancestor(&f.repo, &later_head, integrated_a));
    assert_eq!(head(&f.repo, "A"), later_head);

    let (ib, ibr) = f.start(None, "integrate-b");
    line_merge(&ibr, Some("B"), None, false, false).unwrap();
    fs::write(ibr.workspace_root().join("shared.txt"), "main+A+B\n").unwrap();
    line_merge(
        &ibr,
        None,
        Some("Integrate B onto advanced main"),
        true,
        false,
    )
    .unwrap();
    let accepted_b = finish(&ibr, &ib).unwrap();
    let integrated_b = accepted_b["landed_snapshot_id"].as_str().unwrap();
    assert!(ancestor(&f.repo, integrated_a, integrated_b));
    assert!(ancestor(&f.repo, &b_head, integrated_b));
    assert!(!ancestor(&f.repo, &later_head, integrated_b));
    assert_eq!(head(&f.repo, "B"), b_head);
    assert_eq!(local_branch_row(&f.repo, "A").unwrap()["status"], "active");
    assert_eq!(local_branch_row(&f.repo, "B").unwrap()["status"], "active");
}

#[test]
fn invalid_and_remote_non_main_admission_do_not_create_work() {
    let f = Fixture::new();
    let before = task_list(&f.repo, true, None).unwrap();
    for target in ["missing", "", " A", "A "] {
        assert!(resolve_task_admission_target_branch(&f.repo, Some(target), true).is_err());
    }
    let result = crate::binding_services::start_task_with_target(
        &f.repo,
        &crate::binding_services::TaskStartRequest {
            title: None,
            source: Some("docs/sprints/never.md#never/task".into()),
            intent: "Use the supported package route".into(),
            local: false,
            remote_name: Some("origin".into()),
            edit_root: None,
        },
        Some("A"),
        None,
    );
    assert!(result
        .unwrap_err()
        .contains("Remote-created Tasks target main"));
    assert_eq!(task_list(&f.repo, true, None).unwrap(), before);
    assert!(!f
        .repo
        .authoritative_repo_root()
        .join("docs/sprints/never.md")
        .exists());
}
