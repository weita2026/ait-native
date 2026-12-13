#![cfg(unix)]

#[path = "support/cli_binary.rs"]
mod cli_binary;
#[path = "support/cli_result.rs"]
mod cli_result;
#[path = "support/native_home.rs"]
mod native_home;
#[path = "support/workflow_repository.rs"]
mod workflow_repository;

use fs2::FileExt;
use serde_json::Value;
use std::fs::{self, OpenOptions};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{symlink, FileTypeExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;

fn attempt(root: &Path, args: &[&str]) -> (bool, Value) {
    let mut command = Command::new(cli_binary::selected(env!("CARGO_BIN_EXE_ait-cli")));
    command
        .current_dir(root)
        .args(args)
        .env("CODEX_HOME", native_home::path())
        .env_remove("AIT_REPO_ROOT");
    let output = command.output().unwrap();
    cli_binary::capture(&command, &output);
    (output.status.success(), cli_result::result(&output))
}

fn cli(root: &Path, args: &[&str]) -> Value {
    let (success, result) = attempt(root, args);
    assert!(success, "{args:?}: {result}");
    assert_eq!(result["outcome"], "ok", "{result}");
    result["data"].clone()
}

struct Fixture {
    temp: PathBuf,
    root: PathBuf,
    edit: PathBuf,
    task: String,
    branch: String,
    start: Value,
}

impl Fixture {
    fn new(explicit: bool) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let parent = temp.path().canonicalize().unwrap();
        let root = parent.join("repo");
        fs::create_dir(&root).unwrap();
        if workflow_repository::has_cli_override() {
            cli(&root, &["init"]);
        } else {
            workflow_repository::initialize(&root).unwrap();
        }
        cli(
            &root,
            &[
                "config",
                "set",
                "--sprint",
                "off",
                "--agent-teams",
                "disabled",
                "--default-author-mode",
                "ai_only_experimental",
                "--task-review",
                "automatic",
                "--user-name",
                "Unsupported entry fixture",
                "--user-email",
                "entry@example.test",
            ],
        );
        let supplied = parent.join("caller-edit");
        let mut args = vec![
            "task",
            "start",
            "--local",
            "--title",
            "Unsupported worktree entries",
            "--intent",
            "Reject unsupported entries without reading them",
        ];
        if explicit {
            args.extend(["--edit-root", supplied.to_str().unwrap()]);
        }
        let start = cli(&root, &args);
        let edit = PathBuf::from(start["worktree"]["path"].as_str().unwrap());
        let task = start["task_id"].as_str().unwrap().to_string();
        let branch = start["binding"]["source_branch"]
            .as_str()
            .unwrap()
            .to_string();
        Self {
            // Retain canonical authority on a failed assertion so any owned
            // worktree can still use native abandonment/recovery.
            temp: temp.keep(),
            root,
            edit,
            task,
            branch,
            start,
        }
    }

    fn branch_record(&self) -> Value {
        cli(&self.root, &["branch", "show", &self.branch])
    }

    fn assert_rejected(&self, args: &[&str], path: &Path, text: &str) {
        let (success, result) = attempt(&self.edit, args);
        assert!(!success, "{result}");
        assert_eq!(result["outcome"], "error", "{result}");
        let message = result["error"]["message"].as_str().unwrap();
        assert!(message.contains(text), "{message}");
        let exact = format!("{path:?}");
        assert!(
            message.contains(&exact) || message.contains(&exact.escape_debug().to_string()),
            "missing original path {exact} in {message}"
        );
    }
}

fn fifo(path: &Path) {
    let path = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
    // Creation only: no descriptor for the FIFO is ever opened.
    assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
}

#[cfg(target_os = "linux")]
#[test]
fn raw_filename_and_replacement_character_are_distinct_before_capture() {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;

    let f = Fixture::new(true);
    let before = f.branch_record();
    let invalid = f.edit.join(OsString::from_vec(b"bad-\xff".to_vec()));
    let replacement = f.edit.join("bad-\u{fffd}");
    fs::write(&invalid, b"raw filename bytes\n").unwrap();
    fs::write(&replacement, b"replacement filename bytes\n").unwrap();
    for args in [
        vec!["status"],
        vec!["diff"],
        vec!["commit", &f.task, "--message", "Reject raw filename"],
        vec![
            "task",
            "finish",
            &f.task,
            "--local",
            "--message",
            "Reject raw filename",
        ],
    ] {
        f.assert_rejected(&args, &invalid, "not valid UTF-8");
        assert_eq!(f.branch_record(), before);
        assert_eq!(fs::read(&invalid).unwrap(), b"raw filename bytes\n");
        assert_eq!(
            fs::read(&replacement).unwrap(),
            b"replacement filename bytes\n"
        );
        assert!(!f.root.join("bad-\u{fffd}").exists());
    }
    // An ignore rule for the genuine U+FFFD spelling must not hide raw 0xFF.
    fs::write(f.edit.join(".aitignore"), "bad-\u{fffd}\n").unwrap();
    f.assert_rejected(&["status"], &invalid, "not valid UTF-8");
    f.assert_rejected(
        &["commit", &f.task, "--message", "Reject lossy ignore alias"],
        &invalid,
        "not valid UTF-8",
    );
    assert_eq!(f.branch_record(), before);
    assert_eq!(fs::read(&invalid).unwrap(), b"raw filename bytes\n");
    assert_eq!(
        fs::read(&replacement).unwrap(),
        b"replacement filename bytes\n"
    );
    fs::rename(&invalid, f.temp.join("retained-raw")).unwrap();
    fs::create_dir(&invalid).unwrap();
    f.assert_rejected(&["status"], &invalid, "not valid UTF-8");
    f.assert_rejected(
        &["commit", &f.task, "--message", "Reject raw directory"],
        &invalid,
        "not valid UTF-8",
    );
    assert_eq!(f.branch_record(), before);
    fs::rename(&invalid, f.temp.join("retained-raw-directory")).unwrap();
    fs::write(f.edit.join(".aitignore"), "# no fixture exclusions\n").unwrap();
    cli(
        &f.edit,
        &[
            "commit",
            &f.task,
            "--message",
            "Capture valid replacement character",
        ],
    );
    cli(&f.edit, &["task", "finish", &f.task, "--local"]);
    assert_eq!(
        fs::read(f.root.join("bad-\u{fffd}")).unwrap(),
        b"replacement filename bytes\n"
    );
    assert_eq!(
        fs::read(f.temp.join("retained-raw")).unwrap(),
        b"raw filename bytes\n"
    );
}

#[test]
fn fifo_refuses_capture_and_owned_abandon_retry_preserves_task_and_foreign_files() {
    let f = Fixture::new(false);
    let before = f.branch_record();
    let pipe = f.edit.join("pipe");
    fifo(&pipe);
    fs::write(f.edit.join("control"), b"ordinary control\n").unwrap();
    let foreign = f.temp.join("foreign");
    fs::create_dir(&foreign).unwrap();
    fs::write(foreign.join("keep"), b"foreign bytes\n").unwrap();
    symlink(&foreign, f.edit.join("foreign-link")).unwrap();
    for args in [
        vec!["status"],
        vec!["diff"],
        vec!["commit", &f.task, "--message", "Reject FIFO before capture"],
        vec![
            "task",
            "finish",
            &f.task,
            "--local",
            "--message",
            "Reject FIFO before finish",
        ],
    ] {
        f.assert_rejected(&args, &pipe, "Unsupported workspace entry type (FIFO)");
        assert_eq!(f.branch_record(), before);
        assert!(fs::symlink_metadata(&pipe).unwrap().file_type().is_fifo());
        assert_eq!(
            fs::read(f.edit.join("control")).unwrap(),
            b"ordinary control\n"
        );
        assert_eq!(fs::read(foreign.join("keep")).unwrap(), b"foreign bytes\n");
    }
    let nested = f.edit.join("nested/readonly");
    fs::create_dir_all(&nested).unwrap();
    let nested_fifo = nested.join("pipe");
    fifo(&nested_fifo);
    fs::set_permissions(&nested_fifo, fs::Permissions::from_mode(0o400)).unwrap();
    // The retained name must share the FIFO's filesystem, even when the
    // managed checkout and canonical repository use different volumes.
    let retained_fifo = f.edit.with_file_name(format!(
        "{}-retained-fifo",
        f.start["worktree"]["name"].as_str().unwrap()
    ));
    fs::hard_link(&nested_fifo, &retained_fifo).unwrap();
    fs::set_permissions(&nested, fs::Permissions::from_mode(0o500)).unwrap();
    let retained_before = fs::symlink_metadata(&retained_fifo).unwrap();
    assert!(retained_before.file_type().is_fifo());
    assert_eq!(retained_before.mode() & 0o777, 0o400);
    assert_eq!(retained_before.nlink(), 2);
    let retained_identity = (
        retained_before.dev(),
        retained_before.ino(),
        retained_before.mode(),
    );
    let cache = f
        .root
        .join(".ait/cargo-target/task-workspaces")
        .join(f.start["worktree"]["name"].as_str().unwrap());
    fs::create_dir_all(&cache).unwrap();
    let lease = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(cache.join(".ait-ci-build-lease"))
        .unwrap();
    lease.lock_exclusive().unwrap();
    let (success, partial) = attempt(&f.root, &["task", "abandon", &f.task, "--local"]);
    assert!(!success, "{partial}");
    assert_eq!(partial["outcome"], "partial", "{partial}");
    assert_eq!(partial["data"]["status"], "abandoned", "{partial}");
    assert_eq!(
        partial["data"]["bound_worktree_cleanup"]["status"], "failed",
        "{partial}"
    );
    assert!(fs::symlink_metadata(&pipe).unwrap().file_type().is_fifo());
    let blocked = fs::symlink_metadata(&retained_fifo).unwrap();
    assert_eq!(
        (blocked.dev(), blocked.ino(), blocked.mode()),
        retained_identity
    );
    assert_eq!(blocked.nlink(), 2);
    let closed = cli(&f.root, &["task", "show", &f.task]);
    FileExt::unlock(&lease).unwrap();
    drop(lease);
    let retried = cli(&f.root, &["task", "abandon", &f.task, "--local"]);
    assert_eq!(retried["already_abandoned"], true, "{retried}");
    assert_eq!(
        retried["bound_worktree_cleanup"]["status"], "removed",
        "{retried}"
    );
    assert!(!f.edit.exists());
    let retained_after = fs::symlink_metadata(&retained_fifo).unwrap();
    assert!(retained_after.file_type().is_fifo());
    assert_eq!(
        (
            retained_after.dev(),
            retained_after.ino(),
            retained_after.mode()
        ),
        retained_identity,
        "cleanup changed a retained FIFO inode or permissions"
    );
    assert_eq!(retained_after.nlink(), 1);
    let after = cli(&f.root, &["task", "show", &f.task]);
    for key in [
        "task_id",
        "status",
        "created_at",
        "updated_at",
        "closed_at",
        "local_finish",
    ] {
        assert_eq!(after[key], closed[key], "changed Task field {key}");
    }
    assert_eq!(after["status"], "abandoned");
    assert_eq!(fs::read(foreign.join("keep")).unwrap(), b"foreign bytes\n");
    let repeated = cli(&f.root, &["task", "abandon", &f.task, "--local"]);
    assert_eq!(repeated["already_abandoned"], true);
}

#[test]
fn caller_supplied_fifo_root_is_preserved_on_abandonment() {
    let f = Fixture::new(true);
    let pipe = f.edit.join("pipe");
    fifo(&pipe);
    fs::write(f.edit.join("keep"), b"caller bytes\n").unwrap();
    let (success, partial) = attempt(&f.root, &["task", "abandon", &f.task, "--local"]);
    assert!(!success, "{partial}");
    assert_eq!(partial["outcome"], "partial", "{partial}");
    assert_eq!(partial["data"]["status"], "abandoned", "{partial}");
    assert_eq!(
        partial["data"]["bound_worktree_cleanup"]["status"], "failed",
        "{partial}"
    );
    assert!(fs::symlink_metadata(&pipe).unwrap().file_type().is_fifo());
    assert_eq!(fs::read(f.edit.join("keep")).unwrap(), b"caller bytes\n");
    // No automatic deletion is authorized for this caller-provided root,
    // including teardown of its FIFO by the test harness.
    let retained = f.temp;
    eprintln!("Retained caller-owned FIFO fixture: {}", retained.display());
}

#[test]
fn ignored_new_fifo_is_skipped_but_tracked_fifo_is_not_reported_as_deleted() {
    let f = Fixture::new(false);
    let tracked = f.edit.join("tracked");
    fs::write(&tracked, b"tracked regular file\n").unwrap();
    cli(
        &f.edit,
        &["commit", &f.task, "--message", "Seed tracked regular file"],
    );
    let before = f.branch_record();
    fs::write(f.edit.join(".aitignore"), "ignored\ntracked\n").unwrap();
    fifo(&f.edit.join("ignored"));
    cli(&f.edit, &["status"]);
    fs::remove_file(&tracked).unwrap();
    fifo(&tracked);
    for args in [
        vec!["status"],
        vec!["commit", &f.task, "--message", "Reject tracked FIFO"],
    ] {
        f.assert_rejected(&args, &tracked, "Unsupported workspace entry type (FIFO)");
        assert_eq!(f.branch_record(), before);
        assert!(fs::symlink_metadata(&tracked)
            .unwrap()
            .file_type()
            .is_fifo());
    }
    let abandoned = cli(&f.root, &["task", "abandon", &f.task, "--local"]);
    assert_eq!(abandoned["bound_worktree_cleanup"]["status"], "removed");
    assert!(!f.edit.exists());
}
