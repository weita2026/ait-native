//! Opt-in observation of published binaries. No HTTP requests are constructed here.
#![cfg(test)]

use std::fs::{self, File};
use std::io::Read;
use std::net::{SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;
use sha2::{Digest, Sha256};

struct OwnedServer(Child, SocketAddr);

impl OwnedServer {
    fn stop(&mut self) {
        if self.0.try_wait().unwrap().is_none() {
            self.0.kill().expect("stop owned Server child");
        }
        self.0.wait().expect("reap owned Server child");
        TcpListener::bind(self.1).expect("owned listener must be released");
    }
}

impl Drop for OwnedServer {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct Harness {
    cli: PathBuf,
    server: PathBuf,
    root: PathBuf,
    sequence: usize,
}

impl Harness {
    fn command(&mut self, cwd: &Path, program: &Path, args: &[&str], label: &str) -> Output {
        self.sequence += 1;
        let stem = self
            .root
            .join("commands")
            .join(format!("{:03}-{label}", self.sequence));
        let mut command = Command::new(program);
        command.current_dir(cwd).args(args);
        // This fixture must never inherit a daily Server authority or network proxy.
        for name in [
            "AIT_NATIVE_SERVER_DATA",
            "AIT_NATIVE_SERVER_EXCLUDED_REPOSITORY_INDEXES",
            "AIT_NATIVE_SERVER_CI_RAM_ROOT",
            "HTTP_PROXY",
            "HTTPS_PROXY",
            "ALL_PROXY",
            "http_proxy",
            "https_proxy",
            "all_proxy",
        ] {
            command.env_remove(name);
        }
        let mut child = command
            .stdout(File::create(stem.with_extension("stdout")).unwrap())
            .stderr(File::create(stem.with_extension("stderr")).unwrap())
            .spawn()
            .expect("launch native command");
        let deadline = Instant::now() + Duration::from_secs(120);
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break status;
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                panic!("native command timed out: {}", stem.display());
            }
            thread::sleep(Duration::from_millis(50));
        };
        let output = Output {
            status,
            stdout: fs::read(stem.with_extension("stdout")).unwrap(),
            stderr: fs::read(stem.with_extension("stderr")).unwrap(),
        };
        eprintln!(
            "{}: exit={:?}; raw={}",
            label,
            status.code(),
            stem.display()
        );
        output
    }

    fn cli_output(&mut self, cwd: &Path, args: &[&str], label: &str) -> (Output, Value) {
        let output = self.command(cwd, &self.cli.clone(), args, label);
        let value: Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
            panic!("{label}: invalid CLI result: {error}; inspect raw command output")
        });
        assert_eq!(value["contract"], "ait-cli-result/v2", "{label}");
        (output, value)
    }

    fn cli_ok(&mut self, cwd: &Path, args: &[&str], label: &str) -> Value {
        let (output, value) = self.cli_output(cwd, args, label);
        assert!(output.status.success(), "{label}: {value}");
        assert_eq!(value["outcome"], "ok", "{label}");
        value["data"].clone()
    }

    fn initialize_client(&mut self, path: &Path, project: &Value) {
        fs::create_dir_all(path).unwrap();
        self.cli_ok(
            path,
            &["init", "--policy-profile", "prototype"],
            "client-init",
        );
        self.cli_ok(
            path,
            &[
                "config",
                "set",
                "--sprint",
                "off",
                "--agent-teams",
                "disabled",
                "--default-author-mode",
                "ai_only_experimental",
                "--default-model",
                "stock-native-harness",
                "--user-name",
                field(project, "user_name"),
                "--user-email",
                field(project, "user_email"),
                "--id-namespace-prefix",
                field(project, "namespace"),
                "--task-worktree-main-seed-ram-max-bytes",
                "0",
            ],
            "client-config",
        );
    }

    fn start_server(&mut self, project_root: &Path) -> (OwnedServer, String) {
        let data = project_root.join("server-data");
        let initialized = self.command(
            project_root,
            &self.server.clone(),
            &["init", "--data", data.to_str().unwrap()],
            "server-init",
        );
        assert!(
            initialized.status.success(),
            "native Server initialization failed"
        );
        let socket = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = socket.local_addr().unwrap();
        let address_text = address.to_string();
        drop(socket);
        let stdout = project_root.join("server.stdout");
        let stderr = project_root.join("server.stderr");
        let mut command = Command::new(&self.server);
        for name in [
            "AIT_NATIVE_SERVER_DATA",
            "AIT_NATIVE_SERVER_EXCLUDED_REPOSITORY_INDEXES",
            "AIT_NATIVE_SERVER_CI_RAM_ROOT",
        ] {
            command.env_remove(name);
        }
        let child = command
            .current_dir(project_root)
            .args([
                "--data",
                data.to_str().unwrap(),
                "--listen",
                &address_text,
                "--defer-ci-admission",
            ])
            .stdout(File::create(&stdout).unwrap())
            .stderr(File::create(&stderr).unwrap())
            .spawn()
            .expect("launch isolated stock Server");
        let mut owned = OwnedServer(child, address);
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            assert!(
                owned.0.try_wait().unwrap().is_none(),
                "Server exited: {}",
                stderr.display()
            );
            if fs::read_to_string(&stdout)
                .unwrap()
                .contains("registry ready; serving")
            {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "Server readiness timeout: {}",
                stdout.display()
            );
            thread::sleep(Duration::from_millis(50));
        }
        let listener = self.command(
            project_root,
            Path::new("/usr/sbin/lsof"),
            &[
                "-nP",
                "-a",
                "-p",
                &owned.0.id().to_string(),
                &format!("-iTCP:{}", address.port()),
                "-sTCP:LISTEN",
                "-Fpn",
            ],
            "owned-listener",
        );
        assert!(
            listener.status.success(),
            "listener does not belong to owned Child"
        );
        let text = String::from_utf8(listener.stdout).unwrap();
        assert!(text
            .lines()
            .any(|line| line == format!("p{}", owned.0.id())));
        assert!(text.lines().any(|line| line == format!("n{address}")));
        eprintln!(
            "owned Server pid={} address={address} data={}",
            owned.0.id(),
            data.display()
        );
        (owned, format!("http://{address}"))
    }

    fn project(&mut self, project: &Value, url: &str, input: &Value) -> String {
        let name = field(project, "name");
        let root = self.root.join(name);
        let writer = root.join("writer").join(name);
        self.initialize_client(&writer, project);
        let remote = self.cli_ok(
            &writer,
            &["remote", "add", "origin", url, "--default"],
            "writer-remote",
        );
        assert_eq!(remote["repo_name"], name);
        let worktree = root.join("task-edit");
        let task = self.cli_ok(
            &writer,
            &[
                "task",
                "start",
                "--local",
                "--title",
                "Observe stock sync",
                "--intent",
                "Verify isolated native sync without CI",
                "--edit-root",
                worktree.to_str().unwrap(),
            ],
            "writer-task",
        );
        let task_id = field(&task, "task_id");
        let branch = field(&task["binding"], "source_branch");
        assert_eq!(task["worktree"]["path"], worktree.to_str().unwrap());
        fs::write(worktree.join("sync.txt"), field(project, "first")).unwrap();
        let first = self.cli_ok(
            &worktree,
            &["commit", task_id, "--message", "First isolated bytes"],
            "first-commit",
        );
        let first_commit = field(&first, "commit_id").to_owned();
        let first_push = self.cli_ok(
            &worktree,
            &["push", "--remote", "origin", "--branch", branch],
            "first-push",
        );
        assert_eq!(first_push["head_commit_id"], first_commit);
        let repository_index = first_push["remote_repository"]["repository"]["repository_index"]
            .as_u64()
            .expect("native Repository index");
        assert_eq!(
            first_push["remote_repository"]["repository"]["namespace"],
            project["namespace"]
        );
        fs::write(worktree.join("sync.txt"), field(project, "second")).unwrap();
        let second = self.cli_ok(
            &worktree,
            &["commit", task_id, "--message", "Second isolated bytes"],
            "second-commit",
        );
        let second_commit = field(&second, "commit_id");
        assert_ne!(first_commit, second_commit);
        let (repeat, repeat_value) = self.cli_output(
            &worktree,
            &["push", "--remote", "origin", "--branch", branch],
            "second-push",
        );
        assert!(
            !repeat.status.success(),
            "published input behavior changed; update the reviewed fixture"
        );
        assert!(
            repeat_value["error"]["message"]
                .as_str()
                .is_some_and(|message| message.starts_with(field(input, "repeat_push_error"))),
            "unexpected repeat-sync failure: {repeat_value}"
        );
        assert_eq!(repeat_value["error"]["code"], "NATIVE_OPERATION_FAILED");
        eprintln!("{name}: first={first_commit} second={second_commit} branch={branch}; native repeat result={repeat_value}");
        let reader = root.join("reader").join(name);
        self.initialize_client(&reader, project);
        self.cli_ok(
            &reader,
            &["remote", "add", "origin", url, "--default"],
            "reader-remote",
        );
        let (initial_pull, initial_pull_value) = self.cli_output(
            &reader,
            &[
                "pull",
                "--remote",
                "origin",
                "--branch",
                branch,
                "--restore",
            ],
            "reader-pull",
        );
        // Native init creates .aitignore in this exclusively new reader. Retain
        // the ordinary restore refusal, then authorize replacing only that
        // generated file through the existing native --force operation.
        assert!(!initial_pull.status.success());
        assert_eq!(
            initial_pull_value["error"]["message"],
            input["fresh_reader_restore_error"]
        );
        let pull = self.cli_ok(
            &reader,
            &[
                "pull",
                "--remote",
                "origin",
                "--branch",
                branch,
                "--restore",
                "--force",
            ],
            "reader-forced-restore",
        );
        assert_eq!(
            pull["head_commit_id"], first_commit,
            "retained remote head must be exact"
        );
        assert_eq!(
            fs::read(reader.join("sync.txt")).unwrap(),
            field(project, "first").as_bytes()
        );
        let jobs = self.cli_ok(
            &reader,
            &["repo", "jobs", "--remote", "origin", "--limit", "1000"],
            "reader-jobs",
        );
        assert_eq!(
            jobs["jobs"].as_array().expect("native jobs array").len(),
            0,
            "no CI may be enqueued"
        );
        let repository = self.cli_ok(
            &reader,
            &["repo", "show", "--remote", "origin"],
            "reader-repository",
        );
        assert_eq!(
            repository["repository"]["repository_index"].as_u64(),
            Some(repository_index)
        );
        eprintln!("{name}: clean reader exact head and first bytes verified; no repeat-sync success claimed");
        first_commit
    }
}

fn field<'a>(value: &'a Value, name: &str) -> &'a str {
    value[name]
        .as_str()
        .unwrap_or_else(|| panic!("native result missing {name}: {value}"))
}

fn required_path(name: &str) -> PathBuf {
    let path =
        PathBuf::from(std::env::var_os(name).unwrap_or_else(|| panic!("set {name} explicitly")));
    assert!(path.is_absolute(), "{name} must be absolute");
    path
}

fn digest(path: &Path) -> String {
    let mut file = File::open(path).unwrap();
    let mut hasher = Sha256::new();
    let mut buffer = [0; 65536];
    loop {
        let length = file.read(&mut buffer).unwrap();
        if length == 0 {
            break;
        }
        hasher.update(&buffer[..length]);
    }
    format!("{:x}", hasher.finalize())
}

#[test]
#[ignore = "requires published macOS binaries and an explicitly fresh isolated runtime root"]
fn published_stock_two_project_native_sync() {
    let input: Value = serde_json::from_str(include_str!(
        "fixtures/public_api_stock/released_inputs.json"
    ))
    .unwrap();
    let mut harness = Harness {
        cli: required_path("STOCK_AIT_CLI"),
        server: required_path("STOCK_AIT_SERVER"),
        root: required_path("STOCK_AIT_RUNTIME"),
        sequence: 0,
    };
    for (name, path) in [("cli", &harness.cli), ("server", &harness.server)] {
        assert_eq!(
            digest(path),
            field(&input[name], "sha256"),
            "published {name} input changed"
        );
    }
    fs::create_dir(&harness.root)
        .expect("runtime root must be new; never reuse existing authority");
    fs::create_dir(harness.root.join("commands")).unwrap();
    for name in ["cli", "server"] {
        let program = if name == "cli" {
            harness.cli.clone()
        } else {
            harness.server.clone()
        };
        let output = harness.command(&harness.root.clone(), &program, &["--version"], name);
        assert!(output.status.success());
        assert!(String::from_utf8_lossy(&output.stdout).contains(field(&input[name], "version")));
    }
    let projects = input["projects"].as_array().unwrap();
    assert_eq!(projects.len(), 2);
    let mut payloads: Vec<_> = projects
        .iter()
        .flat_map(|project| [field(project, "first"), field(project, "second")])
        .collect();
    payloads.sort_unstable();
    payloads.dedup();
    assert_eq!(
        payloads.len(),
        4,
        "all project/revision payloads must differ"
    );
    let mut servers = Vec::new();
    let mut urls = Vec::new();
    for project in projects {
        let root = harness.root.join(field(project, "name"));
        fs::create_dir(&root).unwrap();
        let (server, url) = harness.start_server(&root);
        servers.push(server);
        urls.push(url);
    }
    assert_ne!(urls[0], urls[1]);
    let mut heads = Vec::new();
    for (project, url) in projects.iter().zip(&urls) {
        heads.push(harness.project(project, url, &input));
    }
    assert_ne!(heads[0], heads[1]);
    for (index, project) in projects.iter().enumerate() {
        let reader = harness
            .root
            .join(field(project, "name"))
            .join("reader")
            .join(field(project, "name"));
        assert_eq!(
            fs::read(reader.join("sync.txt")).unwrap(),
            field(&projects[index], "first").as_bytes()
        );
        for other in projects.iter().filter(|other| *other != project) {
            assert_ne!(
                fs::read(reader.join("sync.txt")).unwrap(),
                field(other, "first").as_bytes()
            );
            assert_ne!(
                fs::read(reader.join("sync.txt")).unwrap(),
                field(other, "second").as_bytes()
            );
        }
    }
    for server in &mut servers {
        server.stop();
    }
    eprintln!(
        "owned children stopped; original native outputs retained at {}",
        harness.root.display()
    );
}
