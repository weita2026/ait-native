//! A local suppression marker, never evidence of a claim, CI or completion.
use super::*;
use sha2::{Digest, Sha256};
#[cfg(unix)]
use std::fs::File;
use std::fs::{self, OpenOptions};

pub(super) struct Reservation(PathBuf);

impl Reservation {
    pub(super) fn release_missing_executable(self) -> Result<(), String> {
        fs::remove_file(self.0).map_err(|error| error.to_string())
    }
}

fn paths(repo: &RepoRuntime, hint: &JsonValue) -> Result<(PathBuf, PathBuf), String> {
    let authority = fs::canonicalize(repo.authoritative_repo_root().join(".ait"))
        .map_err(|error| error.to_string())?;
    let directory = authority.join("runner-once");
    let key = json!({
        "server":hint["server_url"].as_str().ok_or("Missing Server authority")?.trim_end_matches('/'),
        "repository":hint["repository_index"].as_u64().ok_or("Missing Repository index")?,
        "job":hint["worker_job_index"].as_u64().ok_or("Missing Worker Job index")?
    });
    let digest = Sha256::digest(key.to_string().as_bytes());
    let name = digest
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    let path = directory.join(name);
    Ok((directory, path))
}

fn check_directory(directory: &std::path::Path) -> Result<(), String> {
    let metadata = fs::symlink_metadata(directory).map_err(|error| error.to_string())?;
    if !metadata.is_dir() {
        return Err("Local one-shot state is not a private directory".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o077 != 0 {
            return Err("Local one-shot state has shared permissions".into());
        }
    }
    Ok(())
}

/// Guidance must not offer another execution after a consumed attempt.
/// Merely inspecting an untouched Job creates no local state.
pub(super) fn was_dispatched(repo: &RepoRuntime, hint: &JsonValue) -> Result<bool, String> {
    let (directory, path) = paths(repo, hint)?;
    match fs::symlink_metadata(&directory) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error.to_string()),
        Ok(_) => check_directory(&directory)?,
    }
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.to_string()),
    }
}

/// Reserve before launching. An interrupted or ambiguous attempt stays consumed.
/// Scope by authority/Repository/Job, so a changed selector cannot reopen it.
pub(super) fn reserve(repo: &RepoRuntime, hint: &JsonValue) -> Result<Option<Reservation>, String> {
    let (directory, path) = paths(repo, hint)?;
    let builder = fs::DirBuilder::new();
    #[cfg(unix)]
    let builder = {
        use std::os::unix::fs::DirBuilderExt;
        let mut builder = builder;
        builder.mode(0o700);
        builder
    };
    match builder.create(&directory) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error.to_string()),
    }
    check_directory(&directory)?;
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = match options.open(&path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => return Ok(None),
        Err(error) => return Err(error.to_string()),
    };
    file.sync_all().map_err(|error| error.to_string())?;
    #[cfg(unix)]
    File::open(&directory)
        .and_then(|directory| directory.sync_all())
        .map_err(|error| error.to_string())?;
    #[cfg(unix)]
    File::open(
        directory
            .parent()
            .ok_or("Local one-shot state has no parent")?,
    )
    .and_then(|parent| parent.sync_all())
    .map_err(|error| error.to_string())?;
    Ok(Some(Reservation(path)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (tempfile::TempDir, RepoRuntime, JsonValue) {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().to_path_buf();
        let ait_dir = root.join(".ait");
        fs::create_dir(&ait_dir).unwrap();
        let repo = RepoRuntime {
            root,
            ait_dir,
            config: Default::default(),
            worktree_config_path: None,
        };
        let hint = json!({"server_url":"http://127.0.0.1:1234","repository_index":7,"worker_job_index":11});
        (temp, repo, hint)
    }

    #[test]
    fn concurrent_or_interrupted_dispatch_cannot_reserve_the_job_twice() {
        let (_temp, repo, hint) = fixture();
        assert!(!was_dispatched(&repo, &hint).unwrap());
        assert!(!repo.ait_dir.join("runner-once").exists());
        let barrier = std::sync::Barrier::new(2);
        let fresh = std::thread::scope(|scope| {
            let first = scope.spawn(|| {
                barrier.wait();
                reserve(&repo, &hint).unwrap().is_some()
            });
            let second = scope.spawn(|| {
                barrier.wait();
                reserve(&repo, &hint).unwrap().is_some()
            });
            usize::from(first.join().unwrap()) + usize::from(second.join().unwrap())
        });
        assert_eq!(fresh, 1);
        assert!(was_dispatched(&repo, &hint).unwrap());
        assert!(reserve(&repo, &hint).unwrap().is_none());
    }

    #[test]
    fn scope_is_shared_by_worktrees_but_distinguishes_authority_repository_and_job() {
        let (_temp, repo, hint) = fixture();
        assert!(reserve(&repo, &hint).unwrap().is_some());
        let mut worktree = repo.clone();
        worktree.config.insert("repo_root".into(), json!(repo.root));
        worktree.root = repo.root.join("task");
        assert!(reserve(&worktree, &hint).unwrap().is_none());
        let mut changed = hint.clone();
        changed["server_url"] = json!("http://127.0.0.1:1234/");
        assert!(reserve(&repo, &changed).unwrap().is_none());
        for (field, value) in [
            ("server_url", json!("http://127.0.0.1:1235")),
            ("repository_index", json!(8)),
            ("worker_job_index", json!(12)),
        ] {
            let mut changed = hint.clone();
            changed[field] = value;
            assert!(reserve(&repo, &changed).unwrap().is_some());
        }
    }

    #[cfg(unix)]
    #[test]
    fn redirected_attempt_storage_is_rejected_without_writing_its_target() {
        let (_temp, repo, hint) = fixture();
        let outside = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(outside.path(), repo.ait_dir.join("runner-once")).unwrap();
        assert!(was_dispatched(&repo, &hint).is_err());
        assert!(reserve(&repo, &hint).is_err());
        assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0);
    }
}
