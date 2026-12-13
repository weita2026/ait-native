use super::*;
use serde::Deserialize;

const CONTROL_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_WALL_TIME: Duration = Duration::from_secs(15 * 60);
const PROFILE_BYTES: u64 = 16 * 1024;
const ARCHIVE_BYTES: u64 = 128 * 1024 * 1024;
const OUTPUT_BYTES: u64 = 1024 * 1024;
const CONTAINER_ROOT: &str = "/ait";
const STARTUP: &str = "set -eu
umask 077
if [ \"$(id -u)\" != 65534 ] ||
   [ \"$(ls /sys/class/net)\" != lo ] ||
   [ -e /var/run/docker.sock ] ||
   [ \"$(cat /sys/fs/cgroup/cpu.max)\" != '100000 100000' ] ||
   [ \"$(cat /sys/fs/cgroup/memory.max)\" != 805306368 ] ||
   [ \"$(cat /sys/fs/cgroup/memory.swap.max)\" != 0 ] ||
   [ \"$(cat /sys/fs/cgroup/pids.max)\" != 64 ]; then
    printf '%s\\n' 'required isolation controls are not active' >&2
    exit 125
fi
mkdir -p /ait/home /ait/workspace /ait/runtime/tmp /ait/runtime/cache /ait/runtime/state /ait/runtime/data /ait/runtime/build
tar -xf - -C /ait/workspace
exec </dev/null
cd \"$1\"
shift
exec env -i \"$@\"";

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct DockerProfile {
    docker: PathBuf,
    socket: PathBuf,
    image_id: String,
    server: Option<String>,
}

pub(super) struct SandboxInput<'a> {
    pub attempt: &'a Path,
    pub workspace: &'a Path,
    pub working_directory: &'a Path,
    pub invocation: &'a ProcessInvocation,
    pub environment: &'a BTreeMap<String, String>,
    pub stdout_path: &'a Path,
    pub stderr_path: &'a Path,
    pub timeout: Duration,
    pub control: &'a ExecutionControl,
}

impl DockerProfile {
    pub(super) fn read(path: &Path) -> Result<Self, RunnerError> {
        if !cfg!(unix) || !path.is_absolute() || !path.is_file() {
            return Err(invalid(
                "requires a Unix control host and an absolute profile file",
            ));
        }
        let file = File::open(path)
            .map_err(|error| RunnerError::fs("open isolation profile", path, error))?;
        let mut bytes = Vec::new();
        file.take(PROFILE_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| RunnerError::fs("read isolation profile", path, error))?;
        if bytes.len() as u64 > PROFILE_BYTES {
            return Err(invalid("profile exceeds its size limit"));
        }
        let mut profile: Self = serde_json::from_slice(&bytes)
            .map_err(|_| invalid("invalid Docker isolation profile"))?;
        if !profile.docker.is_absolute() || !profile.docker.is_file() {
            return Err(invalid("docker must name an absolute executable"));
        }
        if !profile.socket.is_absolute() {
            return Err(invalid("socket must name an absolute local Docker socket"));
        }
        profile.socket = fs::canonicalize(&profile.socket)
            .map_err(|_| invalid("local Docker socket is unavailable"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::FileTypeExt;
            if !fs::metadata(&profile.socket).is_ok_and(|metadata| metadata.file_type().is_socket())
            {
                return Err(invalid("Docker endpoint must be a local Unix socket"));
            }
        }
        if profile.socket.to_str().is_none() {
            return Err(invalid("Docker socket path must be UTF-8"));
        }
        if !profile
            .image_id
            .strip_prefix("sha256:")
            .is_some_and(|hex| hex.len() == 64 && hex.bytes().all(|byte| byte.is_ascii_hexdigit()))
        {
            return Err(invalid(
                "image_id must be an immutable local sha256 image ID",
            ));
        }
        Ok(profile)
    }

    pub(super) fn check_server(&self, server: &str) -> Result<(), RunnerError> {
        if self.server.as_deref() != Some(server) || server.is_empty() {
            return Err(invalid(
                "server must match the dedicated origin in the isolation profile",
            ));
        }
        Ok(())
    }

    pub(super) fn execute(&self, input: SandboxInput<'_>) -> Result<ProcessOutcome, RunnerError> {
        let SandboxInput {
            attempt,
            workspace,
            working_directory,
            invocation,
            environment,
            stdout_path,
            stderr_path,
            timeout,
            control,
        } = input;
        let name = format!("ait-ci-{}", attempt.file_name().unwrap().to_string_lossy());
        let label = format!("org.ait.runner.attempt={name}");
        let archive_path = attempt.join("isolated-source.tar");
        let archive = workspace_archive(workspace, &archive_path, control)?;
        fs::create_dir(attempt.join("docker-config"))
            .map_err(|error| RunnerError::fs("create private Docker config", attempt, error))?;
        self.verify_image(attempt, control)?;
        let mut create = self.docker(attempt);
        create.args([
            "container",
            "create",
            "--name",
            &name,
            "--label",
            &label,
            "--interactive",
            "--pull=never",
            "--network=none",
            "--ipc=none",
            "--cgroupns=private",
            "--read-only",
            "--cap-drop=ALL",
            "--security-opt=no-new-privileges",
            "--user=65534:65534",
            "--cpus=1",
            "--memory=768m",
            "--memory-swap=768m",
            "--pids-limit=64",
            "--tmpfs=/ait:rw,exec,nosuid,nodev,size=256m,mode=1777",
            "--tmpfs=/tmp:rw,nosuid,nodev,noexec,size=16m,mode=1777",
            "--log-driver=none",
            "--env=PATH=/usr/local/bin:/usr/bin:/bin",
            "--entrypoint=/bin/sh",
        ]);
        create
            .arg(&self.image_id)
            .args(["-c", STARTUP, "ait-ci"])
            .arg(guest_path(working_directory, attempt)?)
            .args([
                "PATH=/usr/local/bin:/usr/bin:/bin",
                "HOME=/ait/home",
                "LANG=C",
            ]);
        for (key, value) in environment {
            let value = if key == "PIP_NO_CACHE_DIR" && value == "1" {
                value.clone()
            } else {
                guest_path(Path::new(value), attempt)?
            };
            create.arg(format!("{key}={value}"));
        }
        create
            .arg(guest_path(&invocation.program, attempt)?)
            .args(&invocation.arguments);
        control.check()?;

        let created = management(create, attempt, "create");
        let result = match created {
            Ok(outcome) if !outcome.timed_out && outcome.status.success() => {
                let mut start = self.docker(attempt);
                start.args(["container", "start", "--attach", "--interactive", &name]);
                start.stdin(Stdio::from(archive));
                execute_command(
                    start,
                    stdout_path,
                    stderr_path,
                    timeout.min(MAX_WALL_TIME),
                    control,
                    Some(OUTPUT_BYTES),
                )
            }
            Ok(outcome) if !outcome.timed_out => {
                Err(invalid("Docker refused isolated container creation"))
            }
            _ => Err(RunnerError::Cleanup(
                "isolated container creation acknowledgement is unknown".into(),
            )),
        };
        self.cleanup(attempt, &name, &label)?;
        result
    }

    fn docker(&self, attempt: &Path) -> Command {
        let mut command = Command::new(&self.docker);
        command
            .env_clear()
            .stdin(Stdio::null())
            .arg("--config")
            .arg(attempt.join("docker-config"))
            .arg("--host")
            .arg(format!("unix://{}", self.socket.display()));
        command
    }

    fn verify_image(&self, attempt: &Path, control: &ExecutionControl) -> Result<(), RunnerError> {
        control.check()?;
        let mut inspect = self.docker(attempt);
        inspect
            .args([
                "image",
                "inspect",
                "--format",
                "{{.Os}} {{len .Config.Volumes}}",
            ])
            .arg(&self.image_id);
        let result = management(inspect, attempt, "image")?;
        if !result.status.success()
            || result.timed_out
            || result.stdout.truncated
            || BASE64_STANDARD
                .decode(result.stdout.tail_base64)
                .ok()
                .as_deref()
                != Some(b"linux 0\n")
        {
            return Err(invalid(
                "pinned local image must be Linux with no declared volumes",
            ));
        }
        control.check()
    }

    fn cleanup(&self, attempt: &Path, name: &str, label: &str) -> Result<(), RunnerError> {
        if self.container_exists(attempt, name, label)? {
            let mut remove = self.docker(attempt);
            remove.args(["container", "rm", "--force", "--volumes", name]);
            let removed = management(remove, attempt, "remove")
                .is_ok_and(|outcome| !outcome.timed_out && outcome.status.success());
            if !removed || self.container_exists(attempt, name, label)? {
                return Err(RunnerError::Cleanup(
                    "could not remove the isolated container".into(),
                ));
            }
        }
        Ok(())
    }

    fn container_exists(
        &self,
        attempt: &Path,
        name: &str,
        label: &str,
    ) -> Result<bool, RunnerError> {
        let mut list = self.docker(attempt);
        list.args(["container", "ls", "--all", "--filter"])
            .arg(format!("label={label}"))
            .args(["--format", "{{.Names}}"]);
        let outcome = management(list, attempt, "list")
            .ok()
            .filter(|outcome| !outcome.timed_out && outcome.status.success())
            .ok_or_else(|| {
                RunnerError::Cleanup("could not confirm isolated container state".into())
            })?;
        if outcome.stdout.truncated {
            return Err(RunnerError::Cleanup(
                "unbounded isolated container inventory".into(),
            ));
        }
        let bytes = BASE64_STANDARD
            .decode(outcome.stdout.tail_base64)
            .map_err(|_| RunnerError::Cleanup("invalid isolated container inventory".into()))?;
        match std::str::from_utf8(&bytes).ok().map(str::trim) {
            Some("") => Ok(false),
            Some(found) if found == name => Ok(true),
            _ => Err(RunnerError::Cleanup(
                "isolated container ownership is ambiguous".into(),
            )),
        }
    }
}

fn invalid(message: &str) -> RunnerError {
    RunnerError::InvalidRequest(format!("required Docker isolation: {message}"))
}

fn management(
    command: Command,
    attempt: &Path,
    operation: &str,
) -> Result<ProcessOutcome, RunnerError> {
    execute_command(
        command,
        &attempt.join(format!("docker-{operation}.stdout")),
        &attempt.join(format!("docker-{operation}.stderr")),
        CONTROL_TIMEOUT,
        &ExecutionControl::default(),
        Some(OUTPUT_BYTES),
    )
}

fn guest_path(path: &Path, attempt: &Path) -> Result<String, RunnerError> {
    let relative = path
        .strip_prefix(attempt)
        .map_err(|_| invalid("guest input path is outside the owned attempt"))?;
    let guest = Path::new(CONTAINER_ROOT).join(relative);
    guest
        .to_str()
        .map(str::to_owned)
        .ok_or_else(|| invalid("guest input path must be UTF-8"))
}

fn workspace_archive(
    workspace: &Path,
    path: &Path,
    control: &ExecutionControl,
) -> Result<File, RunnerError> {
    let file = File::create(path)
        .map_err(|error| RunnerError::fs("create isolation input", path, error))?;
    let mut archive = tar::Builder::new(BoundedArchive {
        file,
        remaining: ARCHIVE_BYTES,
        control,
    });
    archive.follow_symlinks(false);
    archive
        .append_dir_all(".", workspace)
        .and_then(|()| archive.finish())
        .map_err(|error| RunnerError::fs("stage verified workspace for isolation", path, error))?;
    File::open(path).map_err(|error| RunnerError::fs("open isolation input", path, error))
}

struct BoundedArchive<'a> {
    file: File,
    remaining: u64,
    control: &'a ExecutionControl,
}

impl Write for BoundedArchive<'_> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.control.check().map_err(std::io::Error::other)?;
        if bytes.len() as u64 > self.remaining {
            return Err(std::io::Error::other(
                "isolated workspace archive limit exceeded",
            ));
        }
        let count = self.file.write(bytes)?;
        self.remaining -= count as u64;
        Ok(count)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush()
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::NATIVE_JOB_CONTRACT;
    use std::os::unix::fs::PermissionsExt;
    use tempfile::TempDir;

    #[test]
    fn isolated_claims_refuse_host_input_before_preflight_but_allow_server_packages() {
        let fixture = TempDir::new().unwrap();
        let source = fixture.path().join("host-source");
        let attempts = fixture.path().join("attempts");
        fs::create_dir_all(source.join("ci")).unwrap();
        let entrypoint = source.join("ci/run.sh");
        fs::write(&entrypoint, "#!/bin/sh\nexit 0\n").unwrap();
        fs::set_permissions(entrypoint, fs::Permissions::from_mode(0o755)).unwrap();
        let canary = source.join("host-canary");
        fs::write(&canary, "stay on the control host").unwrap();
        let executor = NativeExecutor {
            config: ExecutorConfig {
                source_root: source.clone(),
                attempt_root: attempts.clone(),
            },
            isolation: Some(DockerProfile {
                docker: fixture.path().join("unavailable-docker"),
                socket: fixture.path().join("unavailable-socket"),
                image_id: format!("sha256:{}", "a".repeat(64)),
                server: None,
            }),
        };
        let provider = crate::ServerClient::new("http://127.0.0.1:9", None).unwrap();
        let key = WorkerJobKey::new(
            crate::RepositoryIndex::new(4),
            crate::WorkerJobIndex::new(0),
        );
        let mut request = serde_json::from_value::<NativeJobRequest>(serde_json::json!({
            "contract": "ait.runner.native-job.v3",
            "source": {"kind": "local_directory", "path": "not-present"},
            "command": {"argv": ["./ci/run"], "working_directory": ".", "environment": {}},
            "timeout_ms": 5_000
        }))
        .unwrap();
        for (contract, entrypoint, claim_key) in [
            (NATIVE_JOB_CONTRACT, "./ci/run", Some(key)),
            (LEGACY_NATIVE_JOB_CONTRACT, "./ci/run.sh", None),
        ] {
            request.contract = contract.into();
            request.command.argv[0] = entrypoint.into();
            request.source = SourceSpec::local_directory("not-present");
            let error = executor.preflight_claimed(&request).unwrap_err();
            assert!(
                error
                    .to_string()
                    .contains("isolated Server claims cannot use a host-local source")
            );

            request.source = SourceSpec::local_directory(".");
            assert!(executor.preflight(&request).unwrap().source.is_some());
            let error = executor
                .execute_claimed(&request, &provider, claim_key, &ExecutionControl::default())
                .unwrap_err();
            assert!(
                error
                    .to_string()
                    .contains("isolated Server claims cannot use a host-local source")
            );
        }
        assert!(!attempts.exists());
        assert_eq!(
            fs::read_to_string(canary).unwrap(),
            "stay on the control host"
        );

        request.contract = NATIVE_JOB_CONTRACT.into();
        request.command.argv[0] = "./ci/run".into();
        request.source = SourceSpec::WorkflowPackage {
            repository_index: crate::RepositoryIndex::new(4),
            package_hash: "a".repeat(64),
            base_snapshot_id: "SNP-000000000001".into(),
            revision_snapshot_id: "SNP-000000000002".into(),
        };
        assert!(
            executor
                .preflight_claimed(&request)
                .unwrap()
                .source
                .is_none()
        );
    }

    #[test]
    #[ignore = "requires a private disposable Docker daemon and a pinned Linux image"]
    fn cancellation_removes_the_running_container() {
        let path = std::env::var_os(AIT_RUNNER_ISOLATION_PROFILE).expect("private profile");
        let profile = DockerProfile::read(Path::new(&path)).unwrap();
        let fixture = TempDir::new().unwrap();
        let source = fixture.path().join("source");
        let attempts = fixture.path().join("attempts");
        fs::create_dir_all(source.join("ci")).unwrap();
        let entrypoint = source.join("ci/run.sh");
        fs::write(&entrypoint, "#!/bin/sh\nsleep 60 & wait\n").unwrap();
        fs::set_permissions(&entrypoint, fs::Permissions::from_mode(0o755)).unwrap();
        let executor = NativeExecutor {
            config: ExecutorConfig {
                source_root: source,
                attempt_root: attempts.clone(),
            },
            isolation: Some(profile.clone()),
        };
        let request = serde_json::from_value::<NativeJobRequest>(serde_json::json!({
            "contract": "ait.runner.native-job.v3",
            "source": {"kind": "local_directory", "path": "."},
            "command": {"argv": ["./ci/run"], "working_directory": ".", "environment": {}},
            "timeout_ms": 20_000
        }))
        .unwrap();
        let control = ExecutionControl::default();
        thread::scope(|scope| {
            let worker =
                scope.spawn(|| executor.execute_with_control(&request, None, None, &control));
            let mut running = None;
            let deadline = Instant::now() + Duration::from_secs(12);
            while Instant::now() < deadline && !worker.is_finished() {
                if let Ok(entries) = fs::read_dir(&attempts) {
                    for entry in entries.flatten().filter(|entry| entry.path().is_dir()) {
                        let name = format!("ait-ci-{}", entry.file_name().to_string_lossy());
                        let label = format!("org.ait.runner.attempt={name}");
                        let mut list = profile.docker(fixture.path());
                        list.args(["container", "ls", "--filter", "status=running", "--filter"])
                            .arg(format!("label={label}"))
                            .args(["--format", "{{.Names}}"]);
                        if management(list, fixture.path(), "watch").is_ok_and(|outcome| {
                            outcome.status.success()
                                && BASE64_STANDARD
                                    .decode(outcome.stdout.tail_base64)
                                    .is_ok_and(|value| value == format!("{name}\n").as_bytes())
                        }) {
                            running = Some((name, label));
                            break;
                        }
                    }
                }
                if running.is_some() {
                    break;
                }
                thread::sleep(Duration::from_millis(30));
            }
            control.cancel();
            assert!(matches!(
                worker.join().unwrap(),
                Err(RunnerError::Cancelled)
            ));
            let (name, label) = running.expect("observed the exact running container");
            assert!(
                !profile
                    .container_exists(fixture.path(), &name, &label)
                    .unwrap()
            );
            assert_eq!(fs::read_dir(&attempts).unwrap().count(), 0);
        });
    }
}
