#[path = "support/cli_binary.rs"]
mod cli_binary;
#[path = "support/cli_result.rs"]
mod cli_result;
#[path = "support/native_home.rs"]
mod native_home;
#[path = "support/sprint_card.rs"]
mod sprint_card;
#[path = "support/workflow_repository.rs"]
mod workflow_repository;

use serde_json::{json, Value};
use std::fs;
use std::path::Path;
use std::process::{Command, Output};

fn run(root: &Path, args: &[&str]) -> Output {
    let mut command = Command::new(cli_binary::selected(env!("CARGO_BIN_EXE_ait-cli")));
    command
        .current_dir(root)
        .args(args)
        .env("CODEX_HOME", native_home::path())
        .env_remove("AIT_REPO_ROOT");
    let output = command.output().unwrap();
    cli_binary::capture(&command, &output);
    output
}

fn data(root: &Path, args: &[&str]) -> Value {
    let output = run(root, args);
    assert!(
        output.status.success(),
        "{args:?}: {} {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let result = cli_result::result(&output);
    assert_eq!(result["outcome"], "ok", "{result}");
    result["data"].clone()
}

fn initialize(root: &Path) {
    fs::create_dir(root).unwrap();
    if workflow_repository::has_cli_override() {
        data(root, &["init"]);
    } else {
        workflow_repository::initialize(root).unwrap();
    }
    data(
        root,
        &[
            "config",
            "set",
            "--sprint",
            "off",
            "--agent-teams",
            "disabled",
            "--default-author-mode",
            "ai_only_experimental",
        ],
    );
    fs::write(root.join("code.txt"), "preserve source\n").unwrap();
}

#[test]
fn unpublished_registration_stages_do_not_claim_an_explicit_edit_root() {
    for extension in ["tmp", "json"] {
        let temp = tempfile::tempdir().unwrap();
        let parent = temp.path().canonicalize().unwrap();
        let root = parent.join("repo");
        initialize(&root);
        data(&root, &["config", "set", "--sprint", "on"]);
        let source = sprint_card::write(
            &root,
            "registration-stage",
            "Registration publication fixture",
        );
        let edit = parent.join("edit");
        let registry = root.join(".ait/worktrees");
        let record = registry.join(if extension == "tmp" {
            ".worktree-registration-fixture.tmp"
        } else {
            "private-stage.json"
        });
        let bytes = serde_json::to_vec(&json!({
            "name": "private-stage", "path": edit, "repo_root": root,
            "alias_path": parent.join("alias"),
        }))
        .unwrap();
        fs::write(&record, &bytes).unwrap();
        let output = run(
            &root,
            &[
                "task",
                "start",
                "--from",
                &source,
                "--intent",
                "Verify published registration selection",
                "--local",
                "--edit-root",
                edit.to_str().unwrap(),
            ],
        );
        if extension == "tmp" {
            assert!(
                output.status.success(),
                "{} {}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            let result = cli_result::result(&output);
            let started = &result["data"];
            assert_eq!(result["outcome"], "ok");
            assert_eq!(
                Path::new(started["worktree"]["path"].as_str().unwrap())
                    .canonicalize()
                    .unwrap(),
                edit.canonicalize().unwrap()
            );
            let name = started["worktree"]["name"].as_str().unwrap();
            let published: Value =
                serde_json::from_slice(&fs::read(registry.join(format!("{name}.json"))).unwrap())
                    .unwrap();
            assert_eq!(published["bound_task_id"], started["task_id"]);
            data(&root, &["worktree", "show", name]);
            assert_eq!(
                fs::read_to_string(edit.join("code.txt")).unwrap(),
                "preserve source\n"
            );
        } else {
            assert!(!output.status.success());
            let diagnostic = format!(
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            assert!(diagnostic.contains("private-stage"), "{diagnostic}");
            assert!(
                diagnostic.contains("cannot be replayed")
                    || diagnostic.contains("already registered"),
                "{diagnostic}"
            );
            assert!(!edit.exists());
        }
        assert_eq!(fs::read(&record).unwrap(), bytes);
        assert_eq!(
            fs::read_to_string(root.join("code.txt")).unwrap(),
            "preserve source\n"
        );
    }
}

#[test]
fn ordinary_edit_root_conflict_is_rejected_before_creating_a_task() {
    let temp = tempfile::tempdir().unwrap();
    let parent = temp.path().canonicalize().unwrap();
    let root = parent.join("repo");
    initialize(&root);
    let edit = parent.join("foreign-edit");
    fs::create_dir(&edit).unwrap();
    fs::write(edit.join("foreign.txt"), "preserve foreign\n").unwrap();
    let before = data(&root, &["task", "list", "--local", "--all"]);
    let failed = run(
        &root,
        &[
            "task",
            "start",
            "--local",
            "--title",
            "Reject foreign checkout",
            "--intent",
            "Keep unrelated files",
            "--edit-root",
            edit.to_str().unwrap(),
        ],
    );
    assert!(!failed.status.success());
    assert_eq!(data(&root, &["task", "list", "--local", "--all"]), before);
    assert_eq!(
        fs::read_to_string(edit.join("foreign.txt")).unwrap(),
        "preserve foreign\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("code.txt")).unwrap(),
        "preserve source\n"
    );
}

#[test]
fn alias_parent_conflict_preserves_the_acknowledged_task_and_guarded_recovery() {
    let temp = tempfile::tempdir().unwrap();
    let parent = temp.path().canonicalize().unwrap();
    let root = parent.join("repo");
    initialize(&root);
    let managed = parent.join("managed");
    let alias_parent = parent.join("alias-parent");
    // Keep this fixture's managed checkout and seed beside its private repository.
    let config_path = root.join(".ait/config.json");
    let mut config: Value = serde_json::from_slice(&fs::read(&config_path).unwrap()).unwrap();
    config["task_worktree"] = json!({"ephemeral_root": managed, "alias_root": alias_parent});
    fs::write(config_path, serde_json::to_vec(&config).unwrap()).unwrap();
    let before = data(&root, &["task", "list", "--local", "--all"]);
    fs::write(&alias_parent, "preserve alias parent\n").unwrap();
    let failed = run(
        &root,
        &[
            "task",
            "start",
            "--local",
            "--title",
            "Preserve acknowledged Task",
            "--intent",
            "Clean only owned checkout artifacts",
        ],
    );
    assert!(!failed.status.success());
    let after = data(&root, &["task", "list", "--local", "--all"]);
    let before_tasks = before["items"].as_array().unwrap();
    let tasks = after["items"].as_array().unwrap();
    assert_eq!(tasks.len(), before_tasks.len() + 1);
    let task = tasks
        .iter()
        .find(|row| {
            !before_tasks
                .iter()
                .any(|old| old["task_id"] == row["task_id"])
        })
        .unwrap();
    let task_id = task["task_id"].as_str().unwrap();
    let diagnostic = format!(
        "{}{}",
        String::from_utf8_lossy(&failed.stdout),
        String::from_utf8_lossy(&failed.stderr)
    );
    assert!(diagnostic.contains(task_id), "{diagnostic}");
    assert!(diagnostic.contains("alias parent"), "{diagnostic}");
    let name = task_id.to_ascii_lowercase();
    let edit = managed.join(&name);
    let registry = root.join(".ait/worktrees").join(format!("{name}.json"));
    assert!(!edit.exists());
    assert!(!registry.exists());
    assert_eq!(
        fs::read_to_string(&alias_parent).unwrap(),
        "preserve alias parent\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("code.txt")).unwrap(),
        "preserve source\n"
    );

    // recover-task remains a Remote/fork-authority operation, not a Local retry shortcut.
    let rejected = run(&root, &["worktree", "recover-task", task_id, "--dry-run"]);
    assert!(!rejected.status.success());
    let diagnostic = format!(
        "{}{}",
        String::from_utf8_lossy(&rejected.stdout),
        String::from_utf8_lossy(&rejected.stderr)
    );
    assert!(
        diagnostic.to_ascii_lowercase().contains("remote"),
        "{diagnostic}"
    );
    assert_eq!(data(&root, &["task", "list", "--local", "--all"]), after);
    assert!(!edit.exists());
    assert!(!registry.exists());
    assert_eq!(
        fs::read_to_string(alias_parent).unwrap(),
        "preserve alias parent\n"
    );
}

#[test]
fn explicit_edit_root_materializes_small_source_and_preserves_registration_on_refusal() {
    let temp = tempfile::tempdir().unwrap();
    let parent = temp.path().canonicalize().unwrap();
    let root = parent.join("repo");
    initialize(&root);
    fs::create_dir(root.join("nested")).unwrap();
    fs::write(root.join("nested/input.txt"), "small nested source\n").unwrap();
    fs::write(root.join("other.txt"), "small root source\n").unwrap();
    let edit = parent.join("disk-edit");
    let started = data(
        &root,
        &[
            "task",
            "start",
            "--local",
            "--title",
            "Bounded explicit materialization",
            "--intent",
            "Verify existing explicit placement and guarded retry",
            "--edit-root",
            edit.to_str().unwrap(),
        ],
    );
    let task = started["task_id"].as_str().unwrap();
    let worktree = &started["worktree"];
    let name = worktree["name"].as_str().unwrap();
    assert_eq!(worktree["root_source"], "explicit");
    assert_eq!(
        Path::new(worktree["path"].as_str().unwrap())
            .canonicalize()
            .unwrap(),
        edit.canonicalize().unwrap()
    );
    assert!(worktree["materialization_source"].is_string());
    eprintln!(
        "bounded explicit fixture materialization_source={} copy_strategy={}",
        worktree["materialization_source"], worktree["copy_strategy"]
    );
    for (path, expected) in [
        ("code.txt", "preserve source\n"),
        ("nested/input.txt", "small nested source\n"),
        ("other.txt", "small root source\n"),
    ] {
        assert_eq!(fs::read_to_string(edit.join(path)).unwrap(), expected);
    }
    let registry = root.join(".ait/worktrees").join(format!("{name}.json"));
    let registered = fs::read(&registry).unwrap();
    let before = data(&root, &["task", "show", task, "--local"]);
    let rejected = run(&root, &["worktree", "recover-task", task, "--dry-run"]);
    assert!(!rejected.status.success());
    let diagnostic = format!(
        "{}{}",
        String::from_utf8_lossy(&rejected.stdout),
        String::from_utf8_lossy(&rejected.stderr)
    );
    assert!(diagnostic.to_ascii_lowercase().contains("remote"));
    assert_eq!(data(&root, &["task", "show", task, "--local"]), before);
    assert_eq!(fs::read(registry).unwrap(), registered);
    assert_eq!(
        fs::read_to_string(edit.join("nested/input.txt")).unwrap(),
        "small nested source\n"
    );
}
