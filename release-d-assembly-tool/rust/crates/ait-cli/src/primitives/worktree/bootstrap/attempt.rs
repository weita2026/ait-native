use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PathIdentity(u64, u64);

struct CreatedDirectory {
    identity: PathIdentity,
    // Keep the object alive so a replacement cannot reuse its identity.
    _handle: fs::File,
}

pub(super) struct TaskWorktreeAttempt {
    name: String,
    path: PathBuf,
    alias: Option<PathBuf>,
    directory: Option<CreatedDirectory>,
    alias_identity: Option<PathIdentity>,
    created_at: Option<String>,
    registered: bool,
}

impl TaskWorktreeAttempt {
    pub(super) fn lock(repo: &RepoRuntime, name: &str) -> Result<RepoFileLock, String> {
        let key = format!(
            "{:x}",
            <sha2::Sha256 as sha2::Digest>::digest(name.as_bytes())
        );
        let path = repo
            .authoritative_repo_root()
            .join(".ait/worktree-bootstrap-locks")
            .join(format!("{key}.lock"));
        fs::create_dir_all(path.parent().ok_or("Task worktree lock has no parent")?).map_err(
            |error| {
                format!(
                    "failed to create Task worktree lock parent {}: {error}",
                    path.display()
                )
            },
        )?;
        let file = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&path)
            .map_err(|error| {
                format!(
                    "failed to open Task worktree lock {}: {error}",
                    path.display()
                )
            })?;
        fs2::FileExt::try_lock_exclusive(&file)
            .map_err(|error| format!("Task worktree preparation is busy or cannot acquire its lock {}; preserve the acknowledged Task identity: {error}", path.display()))?;
        Ok(RepoFileLock { file })
    }

    pub(super) fn new(request: &TaskStartBootstrapRequest<'_>) -> Self {
        Self {
            name: request.worktree_name.to_string(),
            path: PathBuf::from(request.worktree_path),
            alias: request.worktree_alias_path.map(PathBuf::from),
            directory: None,
            alias_identity: None,
            created_at: None,
            registered: false,
        }
    }

    pub(super) fn prepare_directory(
        &mut self,
        repo: &RepoRuntime,
        created_at: &str,
    ) -> Result<(), String> {
        self.verify_unregistered(repo)?;
        self.created_at = Some(created_at.to_string());
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).map_err(|error| {
                format!(
                    "failed to create Task worktree parent {}: {error}",
                    parent.display()
                )
            })?;
        }
        match fs::create_dir(&self.path) {
            Ok(()) => {
                let handle = open_identity_handle(&self.path)?;
                self.directory = Some(CreatedDirectory {
                    identity: handle_identity(&handle)?,
                    _handle: handle,
                });
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                let metadata =
                    fs::symlink_metadata(&self.path).map_err(|error| error.to_string())?;
                if !metadata.is_dir()
                    || metadata.file_type().is_symlink()
                    || fs::read_dir(&self.path)
                        .map_err(|error| error.to_string())?
                        .next()
                        .is_some()
                {
                    return Err(format!(
                        "Task worktree path appeared or is no longer empty; preserving {}",
                        self.path.display()
                    ));
                }
                // An allowed pre-existing empty directory is never ours to remove.
            }
            Err(error) => {
                return Err(format!(
                    "failed to create Task worktree {}: {error}",
                    self.path.display()
                ))
            }
        }
        Ok(())
    }

    pub(super) fn record_alias(&mut self) -> Result<(), String> {
        if let Some(alias) = &self.alias {
            self.alias_identity = Some(path_identity(alias)?);
        }
        Ok(())
    }

    pub(super) fn registration_completed(&mut self) {
        self.registered = true;
    }

    fn verify_directory(&self) -> Result<(), String> {
        let proof = self.directory.as_ref().ok_or_else(|| {
            format!(
                "checkout was not created by this attempt; preserving {}",
                self.path.display()
            )
        })?;
        let metadata = fs::symlink_metadata(&self.path).map_err(|error| error.to_string())?;
        if !metadata.is_dir()
            || metadata.file_type().is_symlink()
            || path_identity(&self.path)? != proof.identity
        {
            return Err(format!(
                "checkout identity changed; preserving {}",
                self.path.display()
            ));
        }
        Ok(())
    }

    fn verify_unregistered(&self, repo: &RepoRuntime) -> Result<(), String> {
        let registry = worktree_registry_path(repo, &self.name);
        if self.registered || entry_exists(&registry)? {
            return Err(format!(
                "worktree registration exists or completed; preserving {}",
                registry.display()
            ));
        }
        Ok(())
    }

    pub(super) fn clear_failed_seed_copy(&mut self, repo: &RepoRuntime) -> Result<(), String> {
        self.verify_unregistered(repo)?;
        self.verify_directory()?;
        // No alias or ownership marker has been published at this copy phase.
        if let Some(alias) = &self.alias {
            if entry_exists(alias)? {
                return Err("an alias appeared during seed copy; preserving the checkout".into());
            }
        }
        remove_tree_force(&self.path)?;
        self.directory = None;
        let created_at = self
            .created_at
            .clone()
            .ok_or("Task worktree attempt timestamp is missing")?;
        self.prepare_directory(repo, &created_at)
    }

    fn cleanup(&self, repo: &RepoRuntime) -> Result<(), String> {
        self.verify_unregistered(repo)?;
        self.verify_directory()?;
        let metadata = read_json_value(&self.path.join(WORKTREE_CONFIG_NAME));
        if string_field(&metadata, "created_at") != self.created_at {
            return Err(
                "checkout ownership marker is missing or belongs to another attempt".into(),
            );
        }
        if let Some(alias) = &self.alias {
            if entry_exists(alias)? && self.alias_identity != Some(path_identity(alias)?) {
                return Err(format!(
                    "alias was not created by this attempt or changed; preserving {}",
                    alias.display()
                ));
            }
        }
        cleanup_unregistered_task_worktree_materialization(
            repo,
            &self.name,
            &self.path,
            self.alias.as_deref(),
        )?;
        Ok(())
    }

    pub(super) fn failure(&self, repo: &RepoRuntime, error: String) -> String {
        if self.registered {
            return format!(
                "{error} Registered Task worktree and metadata were preserved: {}",
                self.path.display()
            );
        }
        if self.directory.is_none() {
            return if self.created_at.is_some() {
                format!("{error} No checkout cleanup was performed because new ownership was not established for {}", self.path.display())
            } else {
                error
            };
        }
        match self.cleanup(repo) {
            Ok(()) => error,
            Err(cleanup_error) => {
                format!("{error} Partial Task worktree preserved: {cleanup_error}")
            }
        }
    }
}

fn entry_exists(path: &Path) -> Result<bool, String> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
            ) =>
        {
            Ok(false)
        }
        Err(error) => Err(format!(
            "cannot verify Task worktree entry {}; preserving data: {error}",
            path.display()
        )),
    }
}

fn open_identity_handle(path: &Path) -> Result<fs::File, String> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
        };
        options.custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT);
    }
    options.open(path).map_err(|error| {
        format!(
            "failed to verify Task worktree object {}: {error}",
            path.display()
        )
    })
}

fn handle_identity(file: &fs::File) -> Result<PathIdentity, String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let metadata = file.metadata().map_err(|error| error.to_string())?;
        Ok(PathIdentity(metadata.dev(), metadata.ino()))
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{
            GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
        };
        let mut information = std::mem::MaybeUninit::<BY_HANDLE_FILE_INFORMATION>::uninit();
        // The live file owns the handle; success initializes the complete record.
        if unsafe { GetFileInformationByHandle(file.as_raw_handle(), information.as_mut_ptr()) }
            == 0
        {
            return Err(std::io::Error::last_os_error().to_string());
        }
        let information = unsafe { information.assume_init() };
        Ok(PathIdentity(
            u64::from(information.dwVolumeSerialNumber),
            (u64::from(information.nFileIndexHigh) << 32) | u64::from(information.nFileIndexLow),
        ))
    }
}

fn path_identity(path: &Path) -> Result<PathIdentity, String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let metadata = fs::symlink_metadata(path).map_err(|error| error.to_string())?;
        Ok(PathIdentity(metadata.dev(), metadata.ino()))
    }
    #[cfg(windows)]
    {
        handle_identity(&open_identity_handle(path)?)
    }
}
