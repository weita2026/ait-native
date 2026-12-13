use std::collections::{BTreeMap, VecDeque};
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ait_core::server_operational::{
    NATIVE_JOB_REPOSITORY_CI_UNIX_PATH, NATIVE_JOB_REPOSITORY_CI_WINDOWS_PATH, WorkerJobKey,
};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use sha2::{Digest, Sha256};

use crate::RunnerError;
use crate::control::ExecutionControl;
use crate::environment_contract::names::{
    AIT_RUNNER_ATTEMPT_ROOT, AIT_RUNNER_ISOLATION_PROFILE, AIT_RUNNER_WORKSPACE,
};
use crate::materialize::{
    MaterializationStats, RemoteSnapshotProvider, RemoteSnapshotReference,
    materialize_remote_commit,
};
use crate::protocol::{
    CleanupEvidence, ExecutionEvidence, LEGACY_NATIVE_JOB_CONTRACT, MaterializationEvidence,
    NATIVE_RESULT_CONTRACT, NativeJobRequest, NativeResult, STREAM_TAIL_BYTES, SourceSpec,
    StreamEvidence, SuiteResult, TerminalStatus, TestStatus,
};
use crate::workflow_package::materialize_workflow_package;

mod isolated;

const MAX_SOURCE_ENTRIES: u64 = 1_000_000;
const PROCESS_POLL_INTERVAL: Duration = Duration::from_millis(10);
#[cfg(unix)]
const PROCESS_GROUP_GRACE: Duration = Duration::from_millis(50);
static ATTEMPT_SEQUENCE: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug)]
pub struct ExecutorConfig {
    pub source_root: PathBuf,
    pub attempt_root: PathBuf,
}

#[derive(Clone, Debug)]
pub struct NativeExecutor {
    config: ExecutorConfig,
    isolation: Option<isolated::DockerProfile>,
}

#[derive(Debug)]
pub(crate) struct AttemptRootLease {
    _lock: File,
}

impl Drop for AttemptRootLease {
    fn drop(&mut self) {
        let _ = self._lock.unlock();
    }
}

#[derive(Debug)]
pub struct Preflight {
    source: Option<PathBuf>,
}

#[derive(Debug)]
struct AttemptGuard {
    path: PathBuf,
    cleaned: bool,
}

#[derive(Debug)]
struct ProcessOutcome {
    status: ExitStatus,
    timed_out: bool,
    duration: Duration,
    stdout: StreamEvidence,
    stderr: StreamEvidence,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RunnerPlatform {
    Unix,
    Windows,
}

#[derive(Debug, PartialEq, Eq)]
struct ProcessInvocation {
    program: PathBuf,
    arguments: Vec<OsString>,
    fixed_environment: Vec<(OsString, OsString)>,
}

#[derive(Debug)]
struct StreamCapture {
    byte_count: u64,
    sha256: String,
    tail: Vec<u8>,
}

impl NativeExecutor {
    pub fn new(config: ExecutorConfig) -> Self {
        Self {
            config,
            isolation: None,
        }
    }

    pub fn from_environment(config: ExecutorConfig) -> Result<Self, RunnerError> {
        let isolation = std::env::var_os(AIT_RUNNER_ISOLATION_PROFILE)
            .map(|path| isolated::DockerProfile::read(Path::new(&path)))
            .transpose()?;
        Ok(Self { config, isolation })
    }

    pub fn check_server(&self, server: &str) -> Result<(), RunnerError> {
        if let Some(profile) = &self.isolation {
            profile.check_server(server)?;
        }
        Ok(())
    }

    pub(crate) fn isolation_required(&self) -> bool {
        self.isolation.is_some()
    }

    fn validate_claimed_source(&self, request: &NativeJobRequest) -> Result<(), RunnerError> {
        if self.isolation_required() && matches!(&request.source, SourceSpec::LocalDirectory { .. })
        {
            return Err(RunnerError::InvalidRequest(
                "isolated Server claims cannot use a host-local source".into(),
            ));
        }
        Ok(())
    }

    pub(crate) fn preflight_claimed(
        &self,
        request: &NativeJobRequest,
    ) -> Result<Preflight, RunnerError> {
        self.validate_claimed_source(request)?;
        self.preflight(request)
    }

    pub fn preflight(&self, request: &NativeJobRequest) -> Result<Preflight, RunnerError> {
        request.validate_execution()?;
        let platform = execution_platform(request)?;
        if self.isolation.is_some() && platform != RunnerPlatform::Unix {
            return Err(RunnerError::InvalidRequest(
                "required Docker isolation supports Unix control hosts only".into(),
            ));
        }
        validate_platform_runtime(platform)?;
        let SourceSpec::LocalDirectory { path } = &request.source else {
            return Ok(Preflight { source: None });
        };
        let configured_root = canonical_directory(&self.config.source_root, "canonicalize")?;
        let requested_source = configured_root.join(path);
        let source_metadata = fs::symlink_metadata(&requested_source)
            .map_err(|error| RunnerError::fs("inspect source", &requested_source, error))?;
        if source_metadata.file_type().is_symlink() || !source_metadata.is_dir() {
            return Err(RunnerError::InvalidRequest(format!(
                "source.path `{path}` must identify a regular directory"
            )));
        }
        let source = canonical_directory(&requested_source, "canonicalize source")?;
        if !source.starts_with(&configured_root) {
            return Err(RunnerError::InvalidRequest(format!(
                "source.path `{path}` escapes the configured source root"
            )));
        }
        let working_directory = source.join(&request.command.working_directory);
        let working_directory =
            canonical_directory(&working_directory, "canonicalize working directory")?;
        if !working_directory.starts_with(&source) {
            return Err(RunnerError::InvalidRequest(
                "command.working_directory escapes the selected source".to_string(),
            ));
        }
        let source_entrypoint = working_directory.join(repository_ci_entrypoint(platform));
        validate_repository_ci_entrypoint(&source_entrypoint, platform)?;
        Ok(Preflight {
            source: Some(source),
        })
    }

    pub fn execute(&self, request: &NativeJobRequest) -> Result<NativeResult, RunnerError> {
        self.execute_with_provider(request, None)
    }

    pub(crate) fn acquire_attempt_root_lease(&self) -> Result<AttemptRootLease, RunnerError> {
        let attempt_parent = prepare_attempt_parent(&self.config.attempt_root)?;
        let lock_path = attempt_parent.join(".ait-runner-attempt-root.lock");
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&lock_path)
            .map_err(|error| RunnerError::fs("open attempt root lock", &lock_path, error))?;
        lock.try_lock().map_err(|error| {
            RunnerError::Process(format!(
                "attempt root `{}` is already owned by another runner: {error}",
                attempt_parent.display()
            ))
        })?;
        reclaim_stale_attempts(&attempt_parent)?;
        Ok(AttemptRootLease { _lock: lock })
    }

    pub fn execute_with_provider(
        &self,
        request: &NativeJobRequest,
        provider: Option<&dyn RemoteSnapshotProvider>,
    ) -> Result<NativeResult, RunnerError> {
        self.execute_with_control(request, provider, None, &ExecutionControl::default())
    }

    pub(crate) fn execute_claimed(
        &self,
        request: &NativeJobRequest,
        provider: &dyn RemoteSnapshotProvider,
        key: Option<WorkerJobKey>,
        control: &ExecutionControl,
    ) -> Result<NativeResult, RunnerError> {
        self.validate_claimed_source(request)?;
        self.execute_with_control(request, Some(provider), key, control)
    }

    pub(crate) fn execute_with_control(
        &self,
        request: &NativeJobRequest,
        provider: Option<&dyn RemoteSnapshotProvider>,
        key: Option<WorkerJobKey>,
        control: &ExecutionControl,
    ) -> Result<NativeResult, RunnerError> {
        control.check()?;
        let preflight = self.preflight(request)?;
        let attempt_parent = prepare_attempt_parent(&self.config.attempt_root)?;
        if preflight
            .source
            .as_ref()
            .is_some_and(|source| attempt_parent.starts_with(source))
        {
            return Err(RunnerError::InvalidRequest(
                "attempt root must not be nested inside the selected source".to_string(),
            ));
        }
        let mut attempt = AttemptGuard::create(&attempt_parent)?;
        #[cfg(unix)]
        if self.isolation.is_some() {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&attempt.path, fs::Permissions::from_mode(0o700)).map_err(
                |error| RunnerError::fs("restrict isolated attempt", &attempt.path, error),
            )?;
        }
        let run_result =
            self.execute_in_attempt(request, &preflight, &attempt, provider, key, control);
        let run_result =
            if control.is_cancelled() && !matches!(&run_result, Err(RunnerError::Cleanup(_))) {
                Err(RunnerError::Cancelled)
            } else {
                run_result
            };
        let cleanup_result = attempt.cleanup();
        match (run_result, cleanup_result) {
            (Ok(mut result), Ok(())) => {
                let cleanup = CleanupEvidence {
                    attempt_root_removed: true,
                    remaining_owned_paths: 0,
                };
                result.cleanup = cleanup.clone();
                if let Some(suite) = result.suite_results.first_mut() {
                    suite.execution.cleanup = cleanup;
                }
                result.validate_bound()?;
                Ok(result)
            }
            (Err(error), Ok(())) => Err(error),
            (Ok(_), Err(cleanup)) => Err(cleanup),
            (Err(error), Err(cleanup)) => Err(RunnerError::Cleanup(format!(
                "{cleanup}; original execution error: {error}"
            ))),
        }
    }

    fn execute_in_attempt(
        &self,
        request: &NativeJobRequest,
        preflight: &Preflight,
        attempt: &AttemptGuard,
        provider: Option<&dyn RemoteSnapshotProvider>,
        key: Option<WorkerJobKey>,
        control: &ExecutionControl,
    ) -> Result<NativeResult, RunnerError> {
        control.check()?;
        let workspace = attempt.path.join("workspace");
        fs::create_dir(&workspace)
            .map_err(|error| RunnerError::fs("create workspace", &workspace, error))?;
        let (materialization, external_environment) = match (&request.source, &preflight.source) {
            (SourceSpec::LocalDirectory { .. }, Some(source)) => {
                let mut stats = MaterializationStats::default();
                copy_directory_contents(source, &workspace, &mut stats, true)?;
                (stats, BTreeMap::new())
            }
            (
                SourceSpec::RemoteSnapshot {
                    repository_index,
                    repository_name,
                    snapshot_id: commit_id,
                    external_repository_indexes,
                },
                None,
            ) => {
                let provider = provider.ok_or_else(|| {
                    RunnerError::InvalidRequest(
                        "remote commit execution requires an ait-server source provider"
                            .to_string(),
                    )
                })?;
                let materialized = materialize_remote_commit(
                    provider,
                    &RemoteSnapshotReference {
                        repository_index: Some(*repository_index),
                        repository_name: repository_name.clone(),
                        legacy_repo_id: None,
                        snapshot_id: commit_id.clone(),
                        external_repository_indexes: external_repository_indexes.clone(),
                    },
                    &workspace,
                    &attempt.path.join("packs"),
                )?;
                (materialized.stats, materialized.environment)
            }
            (
                source
                @ (SourceSpec::WorkflowPackage { .. } | SourceSpec::WorkflowPackageV2 { .. }),
                None,
            ) => {
                let key = key.ok_or_else(|| {
                    RunnerError::InvalidRequest(
                        "workflow_package requires its original claimed Job context".into(),
                    )
                })?;
                let reference = source.workflow_package_reference(key).ok_or_else(|| {
                    RunnerError::InvalidRequest(
                        "workflow_package Repository does not match the claimed Job".into(),
                    )
                })?;
                let provider = provider.ok_or_else(|| {
                    RunnerError::InvalidRequest(
                        "workflow_package requires a Job-bound source provider".into(),
                    )
                })?;
                let materialized = materialize_workflow_package(
                    provider,
                    &reference,
                    &workspace,
                    &attempt.path.join("package"),
                    &attempt.path.join("packs"),
                    control,
                )?;
                (materialized.stats, materialized.environment)
            }
            (
                SourceSpec::LegacyRemoteSnapshot {
                    repo_name,
                    repo_id,
                    snapshot_id: commit_id,
                },
                None,
            ) => {
                let provider = provider.ok_or_else(|| {
                    RunnerError::InvalidRequest(
                        "remote commit execution requires an ait-server source provider"
                            .to_string(),
                    )
                })?;
                let materialized = materialize_remote_commit(
                    provider,
                    &RemoteSnapshotReference {
                        repository_index: None,
                        repository_name: repo_name.clone(),
                        legacy_repo_id: repo_id.clone(),
                        snapshot_id: commit_id.clone(),
                        external_repository_indexes: BTreeMap::new(),
                    },
                    &workspace,
                    &attempt.path.join("packs"),
                )?;
                (materialized.stats, materialized.environment)
            }
            _ => {
                return Err(RunnerError::Process(
                    "native source preflight state is inconsistent".to_string(),
                ));
            }
        };

        control.check()?;
        let working_directory = workspace.join(&request.command.working_directory);
        let working_directory = canonical_directory(
            &working_directory,
            "canonicalize materialized working directory",
        )?;
        if !working_directory.starts_with(&workspace) {
            return Err(RunnerError::InvalidRequest(
                "materialized working directory escaped its attempt workspace".to_string(),
            ));
        }
        let platform = execution_platform(request)?;
        let entrypoint = working_directory.join(repository_ci_entrypoint(platform));
        validate_repository_ci_entrypoint(&entrypoint, platform)?;

        let logs = attempt.path.join("logs");
        fs::create_dir(&logs)
            .map_err(|error| RunnerError::fs("create attempt logs", &logs, error))?;
        let stdout_path = logs.join("stdout.log");
        let stderr_path = logs.join("stderr.log");
        let empty_environment = BTreeMap::new();
        let requested_environment = if self.isolation.is_some() {
            &empty_environment
        } else {
            &request.command.environment
        };
        let environment = attempt_environment(
            &attempt.path,
            &workspace,
            requested_environment,
            &external_environment,
        )?;
        let invocation = repository_ci_invocation(
            platform,
            &entrypoint,
            &request.command.argv[1..],
            windows_system_root(platform)?.as_deref(),
        )?;
        validate_process_program(&invocation)?;
        let timeout = Duration::from_millis(request.timeout_ms);
        let process = if let Some(profile) = &self.isolation {
            profile.execute(isolated::SandboxInput {
                attempt: &attempt.path,
                workspace: &workspace,
                working_directory: &working_directory,
                invocation: &invocation,
                environment: &environment,
                stdout_path: &stdout_path,
                stderr_path: &stderr_path,
                timeout,
                control,
            })
        } else {
            execute_process(
                &invocation,
                &environment,
                &working_directory,
                &stdout_path,
                &stderr_path,
                timeout,
                control,
            )
        }?;

        let status = if process.timed_out {
            TerminalStatus::TimedOut
        } else if process.status.success() {
            TerminalStatus::Succeeded
        } else {
            TerminalStatus::CommandFailed
        };
        let tests_status = if status == TerminalStatus::Succeeded {
            TestStatus::Pass
        } else {
            TestStatus::Fail
        };
        let cleanup = CleanupEvidence {
            attempt_root_removed: false,
            remaining_owned_paths: 1,
        };
        let summary = match status {
            TerminalStatus::Succeeded => "repository CI entrypoint completed successfully",
            TerminalStatus::CommandFailed => {
                "repository CI entrypoint returned a non-zero exit status"
            }
            TerminalStatus::TimedOut => "repository CI entrypoint exceeded its execution timeout",
        }
        .to_string();
        let duration_ms = process.duration.as_millis().min(u128::from(u64::MAX)) as u64;
        let execution = ExecutionEvidence {
            contract: NATIVE_RESULT_CONTRACT,
            exit_code: process.status.code(),
            signal: exit_signal(&process.status),
            timed_out: process.timed_out,
            duration_ms,
            materialization: MaterializationEvidence {
                source_kind: request.source.source_kind(),
                file_count: materialization.file_count,
                total_bytes: materialization.total_bytes,
            },
            stdout: process.stdout,
            stderr: process.stderr,
            cleanup: cleanup.clone(),
        };
        Ok(NativeResult {
            contract: NATIVE_RESULT_CONTRACT,
            status,
            tests_status,
            suite_result_count: 1,
            suite_results: vec![SuiteResult {
                suite_id: request
                    .suite_id
                    .clone()
                    .unwrap_or_else(|| "repository-ci".to_string()),
                status: tests_status,
                blocking: true,
                mode: "gate",
                plane: "runner",
                runner_kind: "ait-runner/native",
                duration_seconds: process.duration.as_secs_f64(),
                summary,
                execution,
            }],
            cleanup,
        })
    }
}

impl AttemptGuard {
    fn create(parent: &Path) -> Result<Self, RunnerError> {
        let pid = std::process::id();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        for _ in 0..128 {
            let sequence = ATTEMPT_SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let path = parent.join(format!("attempt-{pid}-{now}-{sequence}"));
            match fs::create_dir(&path) {
                Ok(()) => {
                    return Ok(Self {
                        path,
                        cleaned: false,
                    });
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => {
                    return Err(RunnerError::fs("create attempt root", &path, error));
                }
            }
        }
        Err(RunnerError::Process(
            "could not allocate a unique attempt directory".to_string(),
        ))
    }

    fn cleanup(&mut self) -> Result<(), RunnerError> {
        if self.cleaned {
            return Ok(());
        }
        remove_runner_owned_attempt(&self.path)?;
        self.cleaned = true;
        Ok(())
    }
}

impl Drop for AttemptGuard {
    fn drop(&mut self) {
        if !self.cleaned {
            let _ = remove_runner_owned_attempt(&self.path);
        }
    }
}

fn prepare_attempt_parent(path: &Path) -> Result<PathBuf, RunnerError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => {
            if metadata.file_type().is_symlink() || !metadata.is_dir() {
                return Err(RunnerError::InvalidRequest(format!(
                    "attempt root `{}` must be a regular directory",
                    path.display()
                )));
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            fs::create_dir_all(path)
                .map_err(|source| RunnerError::fs("create attempt parent", path, source))?;
        }
        Err(error) => return Err(RunnerError::fs("inspect attempt parent", path, error)),
    }
    canonical_directory(path, "canonicalize attempt parent")
}

fn reclaim_stale_attempts(attempt_parent: &Path) -> Result<(), RunnerError> {
    for entry in fs::read_dir(attempt_parent)
        .map_err(|error| RunnerError::fs("read attempt parent", attempt_parent, error))?
    {
        let entry = entry
            .map_err(|error| RunnerError::fs("read attempt parent entry", attempt_parent, error))?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if !is_runner_attempt_name(name) {
            continue;
        }
        let path = entry.path();
        let metadata = fs::symlink_metadata(&path)
            .map_err(|error| RunnerError::fs("inspect stale attempt", &path, error))?;
        if metadata.file_type().is_symlink() || !metadata.is_dir() {
            return Err(RunnerError::Cleanup(format!(
                "runner-owned stale path `{}` is not a regular directory",
                path.display()
            )));
        }
        remove_runner_owned_attempt(&path)?;
    }
    Ok(())
}

fn remove_runner_owned_attempt(path: &Path) -> Result<(), RunnerError> {
    let name = path.file_name().and_then(|value| value.to_str());
    if !name.is_some_and(is_runner_attempt_name) {
        return Err(RunnerError::Cleanup(format!(
            "refusing to remove non-runner attempt path `{}`",
            path.display()
        )));
    }
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => {
            return Err(RunnerError::fs("inspect runner-owned attempt", path, error));
        }
    };
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err(RunnerError::Cleanup(format!(
            "runner-owned attempt `{}` is not a regular directory",
            path.display()
        )));
    }
    make_runner_owned_tree_removable(path)?;
    match fs::remove_dir_all(path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(RunnerError::Cleanup(format!(
                "could not remove `{}`: {error}",
                path.display()
            )));
        }
    }
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Ok(_) => Err(RunnerError::Cleanup(format!(
            "`{}` still exists after recursive cleanup",
            path.display()
        ))),
        Err(error) => Err(RunnerError::Cleanup(format!(
            "could not verify removal of `{}`: {error}",
            path.display()
        ))),
    }
}

fn make_runner_owned_tree_removable(path: &Path) -> Result<(), RunnerError> {
    let metadata = fs::symlink_metadata(path)
        .map_err(|error| RunnerError::fs("inspect runner-owned cleanup entry", path, error))?;
    if metadata.file_type().is_symlink() {
        return Ok(());
    }
    make_runner_owned_entry_removable(path, &metadata)?;
    if !metadata.is_dir() {
        return Ok(());
    }
    for entry in fs::read_dir(path)
        .map_err(|error| RunnerError::fs("read runner-owned cleanup directory", path, error))?
    {
        let entry = entry
            .map_err(|error| RunnerError::fs("read runner-owned cleanup entry", path, error))?;
        make_runner_owned_tree_removable(&entry.path())?;
    }
    Ok(())
}

#[cfg(unix)]
fn make_runner_owned_entry_removable(
    path: &Path,
    metadata: &fs::Metadata,
) -> Result<(), RunnerError> {
    use std::os::unix::fs::PermissionsExt;
    let required = if metadata.is_dir() { 0o700 } else { 0o200 };
    let mode = metadata.permissions().mode() | required;
    fs::set_permissions(path, fs::Permissions::from_mode(mode))
        .map_err(|error| RunnerError::fs("make runner-owned cleanup entry removable", path, error))
}

#[cfg(not(unix))]
#[expect(
    clippy::permissions_set_readonly_false,
    reason = "This branch clears a non-Unix read-only attribute; Unix uses explicit mode bits."
)]
fn make_runner_owned_entry_removable(
    path: &Path,
    metadata: &fs::Metadata,
) -> Result<(), RunnerError> {
    let mut permissions = metadata.permissions();
    permissions.set_readonly(false);
    fs::set_permissions(path, permissions)
        .map_err(|error| RunnerError::fs("make runner-owned cleanup entry removable", path, error))
}

fn is_runner_attempt_name(name: &str) -> bool {
    let mut parts = name.split('-');
    parts.next() == Some("attempt")
        && parts
            .next()
            .is_some_and(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
        && parts
            .next()
            .is_some_and(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
        && parts
            .next()
            .is_some_and(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
        && parts.next().is_none()
}

fn canonical_directory(path: &Path, operation: &'static str) -> Result<PathBuf, RunnerError> {
    let canonical =
        fs::canonicalize(path).map_err(|error| RunnerError::fs(operation, path, error))?;
    let metadata = fs::metadata(&canonical)
        .map_err(|error| RunnerError::fs("inspect canonical directory", &canonical, error))?;
    if !metadata.is_dir() {
        return Err(RunnerError::InvalidRequest(format!(
            "`{}` is not a directory",
            canonical.display()
        )));
    }
    Ok(canonical)
}

fn runner_platform(os: &str) -> Result<RunnerPlatform, RunnerError> {
    match os {
        "linux" | "macos" => Ok(RunnerPlatform::Unix),
        "windows" => Ok(RunnerPlatform::Windows),
        other => Err(RunnerError::Process(format!(
            "repository CI entrypoint is unsupported on runner operating system `{other}`"
        ))),
    }
}

fn execution_platform(request: &NativeJobRequest) -> Result<RunnerPlatform, RunnerError> {
    let platform = runner_platform(std::env::consts::OS)?;
    if request.contract == LEGACY_NATIVE_JOB_CONTRACT && platform == RunnerPlatform::Windows {
        return Err(RunnerError::InvalidRequest(
            "legacy native-job.v1 execution is unsupported on Windows; use native-job.v3"
                .to_string(),
        ));
    }
    Ok(platform)
}

fn repository_ci_entrypoint(platform: RunnerPlatform) -> &'static str {
    match platform {
        RunnerPlatform::Unix => NATIVE_JOB_REPOSITORY_CI_UNIX_PATH,
        RunnerPlatform::Windows => NATIVE_JOB_REPOSITORY_CI_WINDOWS_PATH,
    }
}

fn validate_repository_ci_entrypoint(
    path: &Path,
    platform: RunnerPlatform,
) -> Result<(), RunnerError> {
    #[cfg(not(unix))]
    let _ = platform;
    let metadata = fs::symlink_metadata(path)
        .map_err(|error| RunnerError::fs("inspect repository CI entrypoint", path, error))?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err(RunnerError::InvalidRequest(format!(
            "`{}` must be a regular, non-symlink file",
            path.display()
        )));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if platform == RunnerPlatform::Unix && metadata.permissions().mode() & 0o111 == 0 {
            return Err(RunnerError::InvalidRequest(format!(
                "`{}` must be executable",
                path.display()
            )));
        }
    }
    Ok(())
}

fn windows_system_root(platform: RunnerPlatform) -> Result<Option<PathBuf>, RunnerError> {
    if platform != RunnerPlatform::Windows {
        return Ok(None);
    }
    let raw = std::env::var_os("SystemRoot")
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            RunnerError::Process(
                "Windows runner process must provide an absolute SystemRoot".to_string(),
            )
        })?;
    let root = PathBuf::from(raw);
    if !root.is_absolute() {
        return Err(RunnerError::Process(
            "Windows runner process SystemRoot must be absolute".to_string(),
        ));
    }
    Ok(Some(root))
}

fn windows_powershell_path(system_root: &Path) -> PathBuf {
    system_root
        .join("System32")
        .join("WindowsPowerShell")
        .join("v1.0")
        .join("powershell.exe")
}

fn validate_platform_runtime(platform: RunnerPlatform) -> Result<(), RunnerError> {
    let Some(system_root) = windows_system_root(platform)? else {
        return Ok(());
    };
    let invocation = repository_ci_invocation(
        platform,
        Path::new(NATIVE_JOB_REPOSITORY_CI_WINDOWS_PATH),
        &[],
        Some(&system_root),
    )?;
    validate_process_program(&invocation)
}

fn repository_ci_invocation(
    platform: RunnerPlatform,
    entrypoint: &Path,
    arguments: &[String],
    system_root: Option<&Path>,
) -> Result<ProcessInvocation, RunnerError> {
    match platform {
        RunnerPlatform::Unix => Ok(ProcessInvocation {
            program: entrypoint.to_path_buf(),
            arguments: arguments.iter().map(OsString::from).collect(),
            fixed_environment: Vec::new(),
        }),
        RunnerPlatform::Windows => {
            let system_root = system_root.ok_or_else(|| {
                RunnerError::Process(
                    "Windows PowerShell resolution requires runner SystemRoot".to_string(),
                )
            })?;
            let mut invocation_arguments = vec![
                OsString::from("-NoLogo"),
                OsString::from("-NoProfile"),
                OsString::from("-NonInteractive"),
                OsString::from("-ExecutionPolicy"),
                OsString::from("Bypass"),
                OsString::from("-File"),
                entrypoint.as_os_str().to_os_string(),
            ];
            invocation_arguments.extend(arguments.iter().map(OsString::from));
            Ok(ProcessInvocation {
                program: windows_powershell_path(system_root),
                arguments: invocation_arguments,
                fixed_environment: vec![(
                    OsString::from("SystemRoot"),
                    system_root.as_os_str().to_os_string(),
                )],
            })
        }
    }
}

fn validate_process_program(invocation: &ProcessInvocation) -> Result<(), RunnerError> {
    let metadata = fs::symlink_metadata(&invocation.program).map_err(|error| {
        RunnerError::fs(
            "inspect repository CI process executable",
            &invocation.program,
            error,
        )
    })?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err(RunnerError::Process(format!(
            "repository CI process executable `{}` must be a regular, non-symlink file",
            invocation.program.display()
        )));
    }
    Ok(())
}

fn copy_directory_contents(
    source: &Path,
    destination: &Path,
    stats: &mut MaterializationStats,
    source_root: bool,
) -> Result<(), RunnerError> {
    let mut entries = fs::read_dir(source)
        .map_err(|error| RunnerError::fs("read source directory", source, error))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| RunnerError::fs("read source directory entry", source, error))?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let name = entry.file_name();
        if source_root
            && matches!(
                name.to_str(),
                Some(".ait" | ".git" | ".ait-worktree.json" | ".ait-worktree-links")
            )
        {
            continue;
        }
        stats.entry_count = stats.entry_count.saturating_add(1);
        if stats.entry_count > MAX_SOURCE_ENTRIES {
            return Err(RunnerError::InvalidRequest(format!(
                "source contains more than {MAX_SOURCE_ENTRIES} filesystem entries"
            )));
        }
        let source_path = entry.path();
        let destination_path = destination.join(&name);
        let metadata = fs::symlink_metadata(&source_path)
            .map_err(|error| RunnerError::fs("inspect source entry", &source_path, error))?;
        if metadata.file_type().is_symlink() {
            return Err(RunnerError::InvalidRequest(format!(
                "source entry `{}` is a symbolic link; local_directory v1 accepts regular files and directories only",
                source_path.display()
            )));
        }
        if metadata.is_dir() {
            fs::create_dir(&destination_path).map_err(|error| {
                RunnerError::fs("create materialized directory", &destination_path, error)
            })?;
            copy_directory_contents(&source_path, &destination_path, stats, false)?;
            make_directory_owner_accessible(&destination_path, &metadata)?;
            continue;
        }
        if !metadata.is_file() {
            return Err(RunnerError::InvalidRequest(format!(
                "source entry `{}` is not a regular file or directory",
                source_path.display()
            )));
        }
        let copied = fs::copy(&source_path, &destination_path)
            .map_err(|error| RunnerError::fs("copy materialized file", &destination_path, error))?;
        make_file_owner_writable(&destination_path, &metadata)?;
        stats.file_count = stats.file_count.saturating_add(1);
        stats.total_bytes = stats.total_bytes.saturating_add(copied);
    }
    Ok(())
}

fn attempt_environment(
    attempt_root: &Path,
    workspace: &Path,
    requested: &BTreeMap<String, String>,
    external: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>, RunnerError> {
    let runtime = attempt_root.join("runtime");
    let tmp = runtime.join("tmp");
    let cache = runtime.join("cache");
    let state = runtime.join("state");
    let data = runtime.join("data");
    let build = runtime.join("build");
    for path in [&tmp, &cache, &state, &data, &build] {
        fs::create_dir_all(path)
            .map_err(|error| RunnerError::fs("create attempt runtime directory", path, error))?;
    }

    let mut environment = requested.clone();
    environment.extend(external.clone());
    for (key, path) in [
        (AIT_RUNNER_ATTEMPT_ROOT, attempt_root.to_path_buf()),
        (AIT_RUNNER_WORKSPACE, workspace.to_path_buf()),
        ("TMPDIR", tmp.clone()),
        ("TMP", tmp.clone()),
        ("TEMP", tmp),
        ("XDG_CACHE_HOME", cache.clone()),
        ("XDG_STATE_HOME", state),
        ("XDG_DATA_HOME", data),
        ("CARGO_HOME", cache.join("cargo-home")),
        ("CARGO_TARGET_DIR", build.join("cargo-target")),
        ("CARGO_BUILD_BUILD_DIR", build.join("cargo-build")),
        ("PIP_CACHE_DIR", cache.join("pip")),
        ("npm_config_cache", cache.join("npm")),
        ("NPM_CONFIG_CACHE", cache.join("npm")),
        ("YARN_CACHE_FOLDER", cache.join("yarn")),
        ("PNPM_STORE_DIR", cache.join("pnpm")),
        ("GRADLE_USER_HOME", cache.join("gradle")),
        ("GOCACHE", cache.join("go-build")),
        ("GOMODCACHE", cache.join("go-mod")),
        ("GOPATH", runtime.join("go-path")),
        ("NUGET_PACKAGES", cache.join("nuget")),
        ("CCACHE_DIR", cache.join("ccache")),
        ("SCCACHE_DIR", cache.join("sccache")),
    ] {
        environment.insert(key.to_string(), path_string(&path, key)?);
    }
    environment.insert("PIP_NO_CACHE_DIR".to_string(), "1".to_string());
    Ok(environment)
}

fn path_string(path: &Path, field: &str) -> Result<String, RunnerError> {
    path.to_str().map(str::to_string).ok_or_else(|| {
        RunnerError::InvalidRequest(format!(
            "attempt-owned path for environment field `{field}` is not valid UTF-8"
        ))
    })
}

#[cfg(unix)]
fn make_directory_owner_accessible(path: &Path, source: &fs::Metadata) -> Result<(), RunnerError> {
    use std::os::unix::fs::PermissionsExt;
    let mode = (source.permissions().mode() & 0o777) | 0o700;
    fs::set_permissions(path, fs::Permissions::from_mode(mode))
        .map_err(|error| RunnerError::fs("set materialized directory permissions", path, error))
}

#[cfg(not(unix))]
fn make_directory_owner_accessible(
    _path: &Path,
    _source: &fs::Metadata,
) -> Result<(), RunnerError> {
    Ok(())
}

#[cfg(unix)]
fn make_file_owner_writable(path: &Path, source: &fs::Metadata) -> Result<(), RunnerError> {
    use std::os::unix::fs::PermissionsExt;
    let mode = (source.permissions().mode() & 0o777) | 0o200;
    fs::set_permissions(path, fs::Permissions::from_mode(mode))
        .map_err(|error| RunnerError::fs("set materialized file permissions", path, error))
}

#[cfg(not(unix))]
#[expect(
    clippy::permissions_set_readonly_false,
    reason = "This branch clears a non-Unix read-only attribute; Unix uses explicit mode bits."
)]
fn make_file_owner_writable(path: &Path, _source: &fs::Metadata) -> Result<(), RunnerError> {
    let mut permissions = fs::metadata(path)
        .map_err(|error| RunnerError::fs("inspect materialized file permissions", path, error))?
        .permissions();
    permissions.set_readonly(false);
    fs::set_permissions(path, permissions)
        .map_err(|error| RunnerError::fs("set materialized file permissions", path, error))
}

#[allow(clippy::too_many_arguments)]
fn execute_process(
    invocation: &ProcessInvocation,
    environment: &std::collections::BTreeMap<String, String>,
    working_directory: &Path,
    stdout_path: &Path,
    stderr_path: &Path,
    timeout: Duration,
    control: &ExecutionControl,
) -> Result<ProcessOutcome, RunnerError> {
    let mut command = Command::new(&invocation.program);
    command
        .args(&invocation.arguments)
        .current_dir(working_directory)
        .envs(environment)
        .stdin(Stdio::null());
    for (key, value) in &invocation.fixed_environment {
        command.env(key, value);
    }
    execute_command(command, stdout_path, stderr_path, timeout, control, None)
}

fn execute_command(
    mut command: Command,
    stdout_path: &Path,
    stderr_path: &Path,
    timeout: Duration,
    control: &ExecutionControl,
    max_output: Option<u64>,
) -> Result<ProcessOutcome, RunnerError> {
    control.check()?;
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    configure_process_group(&mut command);

    let started = Instant::now();
    let mut child = command.spawn().map_err(|error| {
        RunnerError::Process(format!("could not start repository CI entrypoint: {error}"))
    })?;
    let pid = child.id();
    let stdout = child.stdout.take().ok_or_else(|| {
        RunnerError::Process("could not capture repository CI stdout".to_string())
    })?;
    let stderr = child.stderr.take().ok_or_else(|| {
        RunnerError::Process("could not capture repository CI stderr".to_string())
    })?;
    let stdout_path = stdout_path.to_path_buf();
    let stderr_path = stderr_path.to_path_buf();
    let overflow = Arc::new(AtomicBool::new(false));
    let stdout_overflow = Arc::clone(&overflow);
    let stderr_overflow = Arc::clone(&overflow);
    let stdout_thread =
        thread::spawn(move || capture_stream(stdout, &stdout_path, max_output, &stdout_overflow));
    let stderr_thread =
        thread::spawn(move || capture_stream(stderr, &stderr_path, max_output, &stderr_overflow));

    let wait_result = wait_for_process(&mut child, pid, timeout, control, &overflow);
    if wait_result.is_err() {
        terminate_process_group(pid);
        let _ = child.kill();
        let _ = child.wait();
    }
    terminate_descendants(pid);
    let stdout_result = join_capture(stdout_thread, "stdout");
    let stderr_result = join_capture(stderr_thread, "stderr");
    let (status, timed_out) = wait_result?;
    let stdout = stdout_result?;
    let stderr = stderr_result?;
    Ok(ProcessOutcome {
        status,
        timed_out,
        duration: started.elapsed(),
        stdout: stream_evidence(stdout),
        stderr: stream_evidence(stderr),
    })
}

fn wait_for_process(
    child: &mut Child,
    pid: u32,
    timeout: Duration,
    control: &ExecutionControl,
    overflow: &AtomicBool,
) -> Result<(ExitStatus, bool), RunnerError> {
    let started = Instant::now();
    loop {
        control.check()?;
        if overflow.load(Ordering::Relaxed) {
            return Err(RunnerError::Process(
                "isolated process output limit exceeded".into(),
            ));
        }
        if let Some(status) = child.try_wait().map_err(|error| {
            RunnerError::Process(format!("could not poll repository CI entrypoint: {error}"))
        })? {
            return Ok((status, false));
        }
        if started.elapsed() >= timeout {
            terminate_process_group(pid);
            let status = child.wait().map_err(|error| {
                RunnerError::Process(format!(
                    "could not reap timed-out repository CI entrypoint: {error}"
                ))
            })?;
            return Ok((status, true));
        }
        thread::sleep(PROCESS_POLL_INTERVAL.min(timeout.saturating_sub(started.elapsed())));
    }
}

fn capture_stream<R: Read>(
    mut reader: R,
    log_path: &Path,
    max_output: Option<u64>,
    overflow: &AtomicBool,
) -> Result<StreamCapture, RunnerError> {
    let mut log = File::create(log_path)
        .map_err(|error| RunnerError::fs("create process log", log_path, error))?;
    let mut digest = Sha256::new();
    let mut tail = VecDeque::with_capacity(STREAM_TAIL_BYTES);
    let mut byte_count = 0u64;
    let mut buffer = [0u8; 16 * 1024];
    loop {
        let read = reader
            .read(&mut buffer)
            .map_err(|error| RunnerError::fs("read process stream", log_path, error))?;
        if read == 0 {
            break;
        }
        if max_output.is_some_and(|max| byte_count.saturating_add(read as u64) > max) {
            overflow.store(true, Ordering::Relaxed);
            return Err(RunnerError::Process(
                "isolated process output limit exceeded".into(),
            ));
        }
        let chunk = &buffer[..read];
        log.write_all(chunk)
            .map_err(|error| RunnerError::fs("write process log", log_path, error))?;
        digest.update(chunk);
        byte_count = byte_count.saturating_add(read as u64);
        for byte in chunk {
            if tail.len() == STREAM_TAIL_BYTES {
                tail.pop_front();
            }
            tail.push_back(*byte);
        }
    }
    log.sync_all()
        .map_err(|error| RunnerError::fs("flush process log", log_path, error))?;
    Ok(StreamCapture {
        byte_count,
        sha256: format!("{:x}", digest.finalize()),
        tail: tail.into_iter().collect(),
    })
}

fn join_capture(
    thread: thread::JoinHandle<Result<StreamCapture, RunnerError>>,
    stream: &str,
) -> Result<StreamCapture, RunnerError> {
    thread
        .join()
        .map_err(|_| RunnerError::Process(format!("{stream} capture thread panicked")))?
}

fn stream_evidence(capture: StreamCapture) -> StreamEvidence {
    StreamEvidence {
        byte_count: capture.byte_count,
        sha256: capture.sha256,
        tail_base64: BASE64_STANDARD.encode(&capture.tail),
        tail_byte_count: capture.tail.len(),
        truncated: capture.byte_count > capture.tail.len() as u64,
    }
}

#[cfg(unix)]
fn configure_process_group(command: &mut Command) {
    use std::os::unix::process::CommandExt;
    command.process_group(0);
}

#[cfg(windows)]
fn configure_process_group(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    command.creation_flags(CREATE_NEW_PROCESS_GROUP);
}

#[cfg(not(any(unix, windows)))]
fn configure_process_group(_command: &mut Command) {}

#[cfg(unix)]
fn terminate_process_group(pid: u32) {
    let process_group = -(pid as i32);
    // SAFETY: kill only targets the process group created for this exact child.
    unsafe {
        libc::kill(process_group, libc::SIGTERM);
    }
    thread::sleep(PROCESS_GROUP_GRACE);
    // SAFETY: same bounded process-group target as above.
    unsafe {
        libc::kill(process_group, libc::SIGKILL);
    }
}

#[cfg(windows)]
fn terminate_process_group(pid: u32) {
    let _ = Command::new("taskkill")
        .args(["/PID", &pid.to_string(), "/T", "/F"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

#[cfg(not(any(unix, windows)))]
fn terminate_process_group(_pid: u32) {}

fn terminate_descendants(pid: u32) {
    terminate_process_group(pid);
}

#[cfg(unix)]
fn exit_signal(status: &ExitStatus) -> Option<i32> {
    use std::os::unix::process::ExitStatusExt;
    status.signal()
}

#[cfg(not(unix))]
fn exit_signal(_status: &ExitStatus) -> Option<i32> {
    None
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::fs;

    use tempfile::TempDir;

    use super::*;
    use crate::protocol::{CommandSpec, NATIVE_JOB_CONTRACT, SourceSpec};

    fn make_source(script: &str) -> TempDir {
        let source = tempfile::tempdir().expect("source tempdir");
        let ci = source.path().join("ci");
        fs::create_dir(&ci).expect("ci directory");
        let run = ci.join("run.sh");
        fs::write(&run, script).expect("run.sh");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&run, fs::Permissions::from_mode(0o755)).expect("chmod run.sh");
        }
        source
    }

    fn make_native_source(script: &str, powershell: &str) -> TempDir {
        let source = make_source(script);
        fs::write(source.path().join("ci/run.ps1"), powershell).expect("run.ps1");
        source
    }

    fn request(environment: BTreeMap<String, String>, timeout_ms: u64) -> NativeJobRequest {
        NativeJobRequest {
            contract: NATIVE_JOB_CONTRACT.to_string(),
            label: None,
            source: SourceSpec::local_directory("."),
            command: CommandSpec {
                argv: vec![
                    ait_core::server_operational::NATIVE_JOB_REPOSITORY_CI_ARGV0.to_string(),
                    "patchset".to_string(),
                ],
                working_directory: ".".to_string(),
                environment,
            },
            timeout_ms,
            suite_id: Some("test-suite".to_string()),
        }
    }

    fn executor(source: &TempDir, attempts: &TempDir) -> NativeExecutor {
        NativeExecutor::new(ExecutorConfig {
            source_root: source.path().to_path_buf(),
            attempt_root: attempts.path().to_path_buf(),
        })
    }

    fn make_test_path_readonly(path: &Path, directory: bool) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = if directory { 0o500 } else { 0o400 };
            fs::set_permissions(path, fs::Permissions::from_mode(mode))
                .expect("make test path read-only");
        }
        #[cfg(not(unix))]
        {
            let _ = directory;
            let mut permissions = fs::metadata(path)
                .expect("inspect test path permissions")
                .permissions();
            permissions.set_readonly(true);
            fs::set_permissions(path, permissions).expect("make test path read-only");
        }
    }

    #[test]
    fn serve_attempt_root_lease_reclaims_only_exact_runner_orphans() {
        let source = tempfile::tempdir().expect("source");
        let attempts = tempfile::tempdir().expect("attempts");
        let stale = attempts.path().join("attempt-123-456-7");
        let readonly = stale.join("tmp/main-seed/main-seed");
        fs::create_dir_all(&readonly).expect("stale read-only tree");
        let owned = readonly.join("owned");
        fs::write(&owned, b"owned").expect("owned file");
        make_test_path_readonly(&owned, false);
        make_test_path_readonly(&readonly, true);
        make_test_path_readonly(&stale.join("tmp/main-seed"), true);
        make_test_path_readonly(&stale.join("tmp"), true);
        make_test_path_readonly(&stale, true);
        let unrelated = attempts.path().join("attempt-company-cache");
        fs::create_dir(&unrelated).expect("unrelated directory");
        fs::write(unrelated.join("keep"), b"keep").expect("unrelated file");

        let executor = NativeExecutor::new(ExecutorConfig {
            source_root: source.path().to_path_buf(),
            attempt_root: attempts.path().to_path_buf(),
        });
        let lease = executor.acquire_attempt_root_lease().expect("first lease");
        assert!(!stale.exists());
        assert!(unrelated.join("keep").is_file());
        assert!(executor.acquire_attempt_root_lease().is_err());
        drop(lease);
        executor
            .acquire_attempt_root_lease()
            .expect("lease after prior owner exits");
    }

    #[test]
    fn active_attempt_cleanup_reclaims_readonly_tree_without_following_symlinks() {
        let attempts = tempfile::tempdir().expect("attempts");
        let outside = tempfile::tempdir().expect("outside");
        let sentinel = outside.path().join("sentinel");
        fs::write(&sentinel, b"keep").expect("outside sentinel");
        let mut attempt = AttemptGuard::create(attempts.path()).expect("attempt");
        let attempt_path = attempt.path.clone();
        let readonly = attempt_path.join("tmp/main-seed/main-seed");
        fs::create_dir_all(&readonly).expect("read-only tree");
        let owned = readonly.join("owned");
        fs::write(&owned, b"owned").expect("owned file");
        #[cfg(unix)]
        std::os::unix::fs::symlink(outside.path(), readonly.join("outside-link"))
            .expect("outside symlink");
        make_test_path_readonly(&owned, false);
        make_test_path_readonly(&readonly, true);
        make_test_path_readonly(&attempt_path.join("tmp/main-seed"), true);
        make_test_path_readonly(&attempt_path.join("tmp"), true);
        make_test_path_readonly(&attempt_path, true);

        attempt.cleanup().expect("cleanup read-only attempt");

        assert!(!attempt_path.exists());
        assert_eq!(
            fs::read(&sentinel).expect("outside sentinel retained"),
            b"keep"
        );
    }

    #[test]
    fn attempt_drop_fallback_reclaims_readonly_tree() {
        let attempts = tempfile::tempdir().expect("attempts");
        let attempt_path;
        {
            let attempt = AttemptGuard::create(attempts.path()).expect("attempt");
            attempt_path = attempt.path.clone();
            let readonly = attempt_path.join("tmp/main-seed");
            fs::create_dir_all(&readonly).expect("read-only tree");
            let owned = readonly.join("owned");
            fs::write(&owned, b"owned").expect("owned file");
            make_test_path_readonly(&owned, false);
            make_test_path_readonly(&readonly, true);
            make_test_path_readonly(&attempt_path.join("tmp"), true);
            make_test_path_readonly(&attempt_path, true);
        }

        assert!(!attempt_path.exists());
        assert_attempts_empty(&attempts);
    }

    #[test]
    fn runner_attempt_name_requires_the_exact_generated_shape() {
        assert!(is_runner_attempt_name("attempt-123-456-7"));
        assert!(!is_runner_attempt_name("attempt-123-456"));
        assert!(!is_runner_attempt_name("attempt-123-456-7-extra"));
        assert!(!is_runner_attempt_name("attempt-company-cache"));
        assert!(!is_runner_attempt_name("attempt-12x-456-7"));
    }

    #[test]
    fn operating_system_mapping_is_exact_and_fail_closed() {
        assert_eq!(runner_platform("macos").unwrap(), RunnerPlatform::Unix);
        assert_eq!(runner_platform("linux").unwrap(), RunnerPlatform::Unix);
        assert_eq!(runner_platform("windows").unwrap(), RunnerPlatform::Windows);
        assert!(runner_platform("freebsd").is_err());
        assert_eq!(repository_ci_entrypoint(RunnerPlatform::Unix), "ci/run.sh");
        assert_eq!(
            repository_ci_entrypoint(RunnerPlatform::Windows),
            "ci/run.ps1"
        );
    }

    #[test]
    fn windows_invocation_uses_fixed_powershell_file_argv() {
        let system_root = if cfg!(windows) {
            PathBuf::from(r"C:\Windows")
        } else {
            PathBuf::from("/Windows")
        };
        let entrypoint = system_root.join("workspace").join("ci").join("run.ps1");
        let arguments = vec![
            "patchset".to_string(),
            "argument with spaces".to_string(),
            "$(must-not-execute)".to_string(),
        ];
        let invocation = repository_ci_invocation(
            RunnerPlatform::Windows,
            &entrypoint,
            &arguments,
            Some(&system_root),
        )
        .expect("Windows invocation");
        assert_eq!(invocation.program, windows_powershell_path(&system_root));
        assert_eq!(
            invocation.fixed_environment,
            vec![(
                OsString::from("SystemRoot"),
                system_root.as_os_str().to_os_string(),
            )]
        );
        assert_eq!(
            invocation.arguments,
            vec![
                OsString::from("-NoLogo"),
                OsString::from("-NoProfile"),
                OsString::from("-NonInteractive"),
                OsString::from("-ExecutionPolicy"),
                OsString::from("Bypass"),
                OsString::from("-File"),
                entrypoint.as_os_str().to_os_string(),
                OsString::from("patchset"),
                OsString::from("argument with spaces"),
                OsString::from("$(must-not-execute)"),
            ]
        );
    }

    fn assert_attempts_empty(attempts: &TempDir) {
        assert_eq!(
            fs::read_dir(attempts.path())
                .expect("attempt parent")
                .count(),
            0
        );
    }

    #[test]
    fn success_and_command_failure_are_bounded_and_clean() {
        let success = make_native_source(
            "#!/bin/sh\nset -eu\nprintf 'hello-out'\nprintf 'hello-err' >&2\nexit 0\n",
            "[Console]::Out.Write('hello-out')\n[Console]::Error.Write('hello-err')\nexit 0\n",
        );
        let attempts = tempfile::tempdir().expect("attempts");
        let result = executor(&success, &attempts)
            .execute(&request(BTreeMap::new(), 5_000))
            .expect("successful execution");
        assert_eq!(result.status, TerminalStatus::Succeeded);
        assert_eq!(result.tests_status, TestStatus::Pass);
        assert!(result.cleanup.attempt_root_removed);
        assert!(result.encoded_len().unwrap() <= crate::protocol::MAX_TERMINAL_RESULT_BYTES);
        assert_attempts_empty(&attempts);

        let failure = make_native_source(
            "#!/bin/sh\nset -eu\nprintf 'failed' >&2\nexit 7\n",
            "[Console]::Error.Write('failed')\nexit 7\n",
        );
        let result = executor(&failure, &attempts)
            .execute(&request(BTreeMap::new(), 5_000))
            .expect("command failure is a terminal result");
        assert_eq!(result.status, TerminalStatus::CommandFailed);
        assert_eq!(result.suite_results[0].execution.exit_code, Some(7));
        assert_attempts_empty(&attempts);
    }

    #[cfg(unix)]
    #[test]
    fn successful_command_with_readonly_attempt_output_is_terminal_and_clean() {
        let source = make_source(
            "#!/bin/sh\nset -eu\nreadonly_tree=\"$TMPDIR/.tmp-fixture/main-seed/main-seed\"\nmkdir -p \"$readonly_tree\"\nprintf 'owned' >\"$readonly_tree/plain.txt\"\nchmod -R a-w \"$TMPDIR/.tmp-fixture\"\n",
        );
        let attempts = tempfile::tempdir().expect("attempts");

        let result = executor(&source, &attempts)
            .execute(&request(BTreeMap::new(), 5_000))
            .expect("read-only output must not block terminal success");

        assert_eq!(result.status, TerminalStatus::Succeeded);
        assert_eq!(result.tests_status, TestStatus::Pass);
        assert!(result.cleanup.attempt_root_removed);
        assert_attempts_empty(&attempts);
    }

    #[test]
    fn large_output_is_reduced_to_bounded_digest_and_tail() {
        let source = make_native_source(
            "#!/bin/sh\nset -eu\ni=0\nwhile [ \"$i\" -lt 20000 ]; do\n  printf 'abcdef'\n  i=$((i + 1))\ndone\n",
            "[Console]::Out.Write(('abcdef' * 20000))\n",
        );
        let attempts = tempfile::tempdir().expect("attempts");
        let result = executor(&source, &attempts)
            .execute(&request(BTreeMap::new(), 5_000))
            .expect("large output execution");
        let stdout = &result.suite_results[0].execution.stdout;
        assert_eq!(stdout.byte_count, 120_000);
        assert_eq!(stdout.tail_byte_count, STREAM_TAIL_BYTES);
        assert!(stdout.truncated);
        assert!(result.encoded_len().unwrap() <= crate::protocol::MAX_TERMINAL_RESULT_BYTES);
        assert_attempts_empty(&attempts);
    }

    #[test]
    fn timeout_kills_process_group_and_cleans_attempt() {
        let source = make_native_source(
            "#!/bin/sh\nset -eu\nsleep 30 &\nchild=$!\nprintf '%s' \"$child\" > \"$PID_FILE\"\nwait \"$child\"\n",
            "$child = Start-Process -FilePath \"$env:SystemRoot\\System32\\ping.exe\" -ArgumentList @('-n', '31', '127.0.0.1') -NoNewWindow -PassThru\n[IO.File]::WriteAllText($env:PID_FILE, $child.Id.ToString())\n$child.WaitForExit()\n",
        );
        let attempts = tempfile::tempdir().expect("attempts");
        let pid_file = attempts
            .path()
            .parent()
            .unwrap()
            .join(format!("ait-runner-child-{}", std::process::id()));
        let mut environment = BTreeMap::new();
        environment.insert(
            "PID_FILE".to_string(),
            pid_file.to_string_lossy().to_string(),
        );
        #[cfg(windows)]
        assert!(!pid_file.exists(), "child PID evidence must start absent");
        // Cold Windows PowerShell/Start-Process startup can exceed two seconds.
        // Leave startup time before exercising real descendant timeout cleanup.
        let timeout_ms = if cfg!(windows) { 10_000 } else { 2_000 };
        let result = executor(&source, &attempts)
            .execute(&request(environment, timeout_ms))
            .expect("timeout result");
        assert_eq!(result.status, TerminalStatus::TimedOut);
        assert!(result.suite_results[0].execution.timed_out);
        assert!(result.suite_results[0].execution.duration_ms >= timeout_ms);
        assert_attempts_empty(&attempts);

        #[cfg(unix)]
        {
            let child_pid = fs::read_to_string(&pid_file)
                .expect("child pid")
                .parse::<i32>()
                .expect("numeric pid");
            let mut gone = false;
            for _ in 0..50 {
                // SAFETY: signal zero only probes the exact test child PID.
                let result = unsafe { libc::kill(child_pid, 0) };
                if result == -1
                    && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
                {
                    gone = true;
                    break;
                }
                thread::sleep(Duration::from_millis(10));
            }
            assert!(
                gone,
                "descendant process {child_pid} survived timeout cleanup"
            );
        }
        #[cfg(windows)]
        {
            let child_pid = fs::read_to_string(&pid_file)
                .expect("child pid")
                .parse::<u32>()
                .expect("numeric child pid");
            assert_ne!(child_pid, 0, "child PID evidence must identify a process");
            let tasklist = windows_system_root(RunnerPlatform::Windows)
                .expect("Windows root")
                .expect("Windows root")
                .join("System32/tasklist.exe");
            let output = Command::new(tasklist)
                .args(["/FI", &format!("PID eq {child_pid}"), "/FO", "CSV", "/NH"])
                .output()
                .expect("inspect descendant process");
            assert!(output.status.success());
            assert!(
                !String::from_utf8_lossy(&output.stdout).contains(&format!(",\"{child_pid}\",")),
                "descendant process {child_pid} survived timeout cleanup"
            );
        }
        let _ = fs::remove_file(pid_file);
    }

    #[cfg(unix)]
    #[test]
    fn source_symlink_is_rejected_and_attempt_is_cleaned() {
        use std::os::unix::fs::symlink;

        let source = make_source("#!/bin/sh\nexit 0\n");
        let outside = tempfile::tempdir().expect("outside");
        symlink(outside.path(), source.path().join("escape")).expect("symlink");
        let attempts = tempfile::tempdir().expect("attempts");
        let error = executor(&source, &attempts)
            .execute(&request(BTreeMap::new(), 5_000))
            .expect_err("symlink must fail closed");
        assert!(error.to_string().contains("symbolic link"));
        assert_attempts_empty(&attempts);
    }

    #[cfg(unix)]
    #[test]
    fn repository_ci_entrypoint_symlink_is_rejected_during_preflight() {
        use std::os::unix::fs::symlink;

        let source = make_source("#!/bin/sh\nexit 0\n");
        let outside = tempfile::NamedTempFile::new().expect("outside script");
        let run = source.path().join("ci/run.sh");
        fs::remove_file(&run).expect("remove regular entrypoint");
        symlink(outside.path(), &run).expect("entrypoint symlink");
        let attempts = tempfile::tempdir().expect("attempts");
        let error = executor(&source, &attempts)
            .preflight(&request(BTreeMap::new(), 5_000))
            .expect_err("entrypoint symlink must fail closed");
        assert!(error.to_string().contains("regular, non-symlink"));
        assert_attempts_empty(&attempts);
    }
}
