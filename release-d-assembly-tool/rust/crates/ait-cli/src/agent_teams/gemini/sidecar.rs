//! Native Antigravity Desktop Sidecar (`ait-antigravity-sidecar`) and
//! machine-shared Sidecar configuration/health probing.
//!
//! Runs a minimal HTTP/1.1 server over a private (`0600`) Unix domain socket
//! forwarding validated `POST /send` requests to `agentapi send-message`.
//! Never persists, logs, or returns `ANTIGRAVITY_CSRF_TOKEN` or
//! `ANTIGRAVITY_LS_ADDRESS`.

use ait_core::file_io::{FileIoDurabilityStore, FilesystemFileIoStore};
use ait_core::json_support::{json, JsonValue};
use clap::{error::ErrorKind, Parser};
use std::ffi::OsStr;
use std::fs;
use std::io::Write;
#[cfg(unix)]
use std::io::{self, Read};
use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::time::{Duration, Instant};

use crate::agent_teams::claude_desktop::uuid_shaped;
use crate::filesystem_permissions::set_portable_mode;
#[cfg(unix)]
use crate::json_support::parse_slice_value;
use crate::json_support::{encode_value_pretty_with_newline_error_string, parse_value};

pub(crate) const SIDECAR_ID: &str = "ait-contacts-bridge";
const SIDECAR_BINARY: &str = "ait-antigravity-sidecar";
#[cfg(unix)]
const HEALTH_PROBE_TIMEOUT: Duration = Duration::from_secs(1);

/// Status metadata returned by Sidecar `GET /status?conversation_id=<UUID>`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct SidecarConversationStatus {
    pub availability: String,
    pub host_status: String,
    pub active: bool,
}

#[derive(Debug, Parser)]
#[command(
    name = "ait-antigravity-sidecar",
    version,
    about = "Antigravity Desktop contacts forwarding sidecar for AIT Agent Teams"
)]
struct SidecarArgs {}

/// Entrypoint for the `ait-antigravity-sidecar` binary.
pub fn entry() -> u8 {
    match SidecarArgs::try_parse() {
        Ok(_) => {}
        Err(error) => {
            let kind = error.kind();
            let _ = error.print();
            return if matches!(kind, ErrorKind::DisplayHelp | ErrorKind::DisplayVersion) {
                0
            } else {
                2
            };
        }
    }

    #[cfg(not(unix))]
    {
        eprintln!("ait-antigravity-sidecar: Unix domain sockets are unsupported on this platform");
        1
    }

    #[cfg(unix)]
    {
        if let Err(error) = unix_server::run_from_env() {
            eprintln!("ait-antigravity-sidecar: {error}");
            return 1;
        }
        0
    }
}

/// Default Unix socket path derived from `ANTIGRAVITY_APP_DATA_DIR`.
pub(crate) fn default_socket_path(app_data_dir: &Path) -> PathBuf {
    app_data_dir
        .join("sidecar_data")
        .join(SIDECAR_ID)
        .join("data")
        .join("bridge.sock")
}

/// Resolve the socket path from `ANTIGRAVITY_EXECUTABLE_DATA_DIR`, falling back
/// to `<ANTIGRAVITY_APP_DATA_DIR>/sidecar_data/ait-contacts-bridge/data/bridge.sock`.
#[cfg(any(unix, test))]
pub(crate) fn resolve_socket_path(env: impl Fn(&str) -> Option<String>) -> Result<PathBuf, String> {
    if let Some(exec_dir) = env("ANTIGRAVITY_EXECUTABLE_DATA_DIR").filter(|v| !v.is_empty()) {
        return Ok(PathBuf::from(exec_dir).join("bridge.sock"));
    }
    if let Some(app_dir) = env("ANTIGRAVITY_APP_DATA_DIR").filter(|v| !v.is_empty()) {
        return Ok(default_socket_path(Path::new(&app_dir)));
    }
    Err("Neither ANTIGRAVITY_EXECUTABLE_DATA_DIR nor ANTIGRAVITY_APP_DATA_DIR is set".into())
}

/// Resolve `agentapi` at `<ANTIGRAVITY_APP_DATA_DIR>/bin/agentapi`, falling back
/// to `agentapi` on `PATH`.
#[cfg(any(unix, test))]
pub(crate) fn resolve_agentapi_path(env: impl Fn(&str) -> Option<String>) -> PathBuf {
    if let Some(app_dir) = env("ANTIGRAVITY_APP_DATA_DIR").filter(|v| !v.is_empty()) {
        let bundled = Path::new(&app_dir).join("bin").join("agentapi");
        if bundled.is_file() {
            return bundled;
        }
    }
    PathBuf::from("agentapi")
}

fn is_antigravity_cli_path(path: &Path) -> bool {
    path.file_stem()
        .and_then(|s| s.to_str())
        .is_some_and(|s| s.eq_ignore_ascii_case("antigravity-cli"))
        || path
            .file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.eq_ignore_ascii_case("antigravity-cli"))
}

/// True when the verified Gemini caller is Antigravity Desktop (not `antigravity-cli`)
/// and its `app_data_dir` contains `bin/agentapi`.
pub(crate) fn is_antigravity_desktop(caller: &super::Caller) -> bool {
    !is_antigravity_cli_path(&caller.executable)
        && !is_antigravity_cli_path(&caller.app_data_dir)
        && caller.app_data_dir.join("bin").join("agentapi").is_file()
}

fn sidecar_filename() -> String {
    format!("{SIDECAR_BINARY}{}", std::env::consts::EXE_SUFFIX)
}

fn resolve_sidecar_binary(
    current_exe: Option<&Path>,
    path_env: Option<&OsStr>,
) -> Result<PathBuf, String> {
    let filename = sidecar_filename();
    if let Some(parent) = current_exe.and_then(Path::parent) {
        let sibling = parent.join(&filename);
        if sibling.is_file() {
            return Ok(sibling);
        }
    }
    if let Some(paths) = path_env {
        for dir in std::env::split_paths(paths) {
            let candidate = dir.join(&filename);
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }
    Err(format!(
        "Cannot locate {filename} next to the running ait executable or on PATH"
    ))
}

fn write_atomic_private(path: &Path, contents: &[u8]) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| format!("Missing parent directory for {}", path.display()))?;
    fs::create_dir_all(parent).map_err(|e| format!("Cannot create {}: {e}", parent.display()))?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)
        .map_err(|e| format!("Cannot stage {}: {e}", path.display()))?;
    temp.write_all(contents)
        .map_err(|e| format!("Cannot write {}: {e}", path.display()))?;
    temp.as_file()
        .sync_all()
        .map_err(|e| format!("Cannot sync {}: {e}", path.display()))?;
    set_portable_mode(temp.path(), 0o600)
        .map_err(|e| format!("Cannot set 0600 permissions on {}: {e}", path.display()))?;
    temp.persist(path)
        .map_err(|e| format!("Cannot install {}: {}", path.display(), e.error))?;
    FilesystemFileIoStore
        .sync_dir(parent)
        .map_err(|e| format!("Cannot sync {}: {e}", parent.display()))?;
    Ok(())
}

fn install_sidecar_config(home_root: &Path, sidecar_bin: &Path) -> Result<(), String> {
    let config_dir = home_root.join(".gemini").join("config");
    let sidecar_dir = config_dir.join("sidecars").join(SIDECAR_ID);
    let sidecar_path = sidecar_dir.join("sidecar.json");
    let sidecar_doc = json!({
        "display_name": "AIT Contacts Bridge",
        "description": "Local Unix socket bridge for AIT Agent Teams contacts delivery in Antigravity Desktop.",
        "command": sidecar_bin.to_string_lossy().as_ref(),
        "args": [],
        "restart_policy": "always",
    });
    let encoded_sidecar = encode_value_pretty_with_newline_error_string(&sidecar_doc)?;
    let existing_sidecar = fs::read_to_string(&sidecar_path).ok();
    if existing_sidecar.as_deref() != Some(encoded_sidecar.as_str()) {
        write_atomic_private(&sidecar_path, encoded_sidecar.as_bytes())?;
    } else {
        let _ = set_portable_mode(&sidecar_path, 0o600);
    }

    let config_path = config_dir.join("config.json");
    let mut root_obj = if config_path.exists() {
        let existing_text = fs::read_to_string(&config_path)
            .map_err(|e| format!("Cannot read {}: {e}", config_path.display()))?;
        let parsed = parse_value(
            &existing_text,
            &format!("Invalid {}", config_path.display()),
        )?;
        match parsed {
            JsonValue::Object(map) => map,
            _ => {
                return Err(format!(
                    "{} must contain a top-level JSON object",
                    config_path.display()
                ))
            }
        }
    } else {
        Default::default()
    };

    let already_enabled = root_obj
        .get("sidecars")
        .and_then(JsonValue::as_object)
        .and_then(|s| s.get(SIDECAR_ID))
        .and_then(JsonValue::as_object)
        .and_then(|entry| entry.get("enabled"))
        .and_then(JsonValue::as_bool)
        == Some(true);

    if !already_enabled {
        let sidecars_val = root_obj.entry("sidecars").or_insert_with(|| json!({}));
        if sidecars_val.is_null() {
            *sidecars_val = json!({});
        }
        let sidecars = sidecars_val.as_object_mut().ok_or_else(|| {
            format!(
                "{} field 'sidecars' must be a JSON object",
                config_path.display()
            )
        })?;
        let entry_val = sidecars.entry(SIDECAR_ID).or_insert_with(|| json!({}));
        if entry_val.is_null() {
            *entry_val = json!({});
        }
        let entry = entry_val.as_object_mut().ok_or_else(|| {
            format!(
                "{} sidecars['{SIDECAR_ID}'] must be a JSON object",
                config_path.display()
            )
        })?;
        entry.insert("enabled".into(), json!(true));
        let encoded_config =
            encode_value_pretty_with_newline_error_string(&JsonValue::Object(root_obj))?;
        write_atomic_private(&config_path, encoded_config.as_bytes())?;
    } else {
        set_portable_mode(&config_path, 0o600).map_err(|e| {
            format!(
                "Cannot set 0600 permissions on {}: {e}",
                config_path.display()
            )
        })?;
    }

    Ok(())
}

/// Automatically install/enable the Antigravity Desktop sidecar when `caller`
/// is verified as Antigravity Desktop, then probe `bridge.sock`.
pub(crate) fn setup_for_caller(caller: &super::Caller) -> Option<JsonValue> {
    let home = std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    setup_for_caller_in_home(caller, home.as_deref(), &super::SystemProbe)
}

pub(crate) fn setup_for_caller_in_home(
    caller: &super::Caller,
    home_root: Option<&Path>,
    probe: &dyn super::GeminiProbe,
) -> Option<JsonValue> {
    if !is_antigravity_desktop(caller) {
        return None;
    }
    let current_exe = probe.current_exe();
    let path_env = probe.path_env();
    Some(install_and_probe(
        &caller.app_data_dir,
        home_root,
        current_exe.as_deref(),
        path_env.as_deref(),
        probe_health,
    ))
}

pub(crate) fn install_and_probe(
    app_data_dir: &Path,
    home_root: Option<&Path>,
    current_exe: Option<&Path>,
    path_env: Option<&OsStr>,
    probe: impl FnOnce(&Path) -> bool,
) -> JsonValue {
    let socket_path = default_socket_path(app_data_dir);
    let socket_str = socket_path.to_string_lossy().into_owned();
    let result = (|| -> Result<(), String> {
        let home = home_root
            .ok_or_else(|| "HOME is not set; cannot write ~/.gemini/config".to_string())?;
        let sidecar_bin = resolve_sidecar_binary(current_exe, path_env)?;
        install_sidecar_config(home, &sidecar_bin)
    })();

    if let Err(detail) = result {
        return json!({
            "id": SIDECAR_ID,
            "socket_path": socket_str,
            "status": "error",
            "detail": detail,
        });
    }

    let status = if probe(&socket_path) {
        "ready"
    } else {
        "configured_pending_load"
    };
    json!({
        "id": SIDECAR_ID,
        "socket_path": socket_str,
        "status": status,
    })
}

/// Bounded read-only `GET /health` check over the Sidecar Unix socket.
pub(crate) fn probe_health(socket_path: &Path) -> bool {
    #[cfg(not(unix))]
    {
        let _ = socket_path;
        false
    }
    #[cfg(unix)]
    {
        unix_server::probe_health_unix(socket_path, HEALTH_PROBE_TIMEOUT)
    }
}

/// Bounded read-only `GET /status?conversation_id=<UUID>` query over the Sidecar Unix socket.
pub(crate) fn probe_conversation_status(
    socket_path: &Path,
    conversation_id: &str,
) -> Option<SidecarConversationStatus> {
    if !uuid_shaped(conversation_id) {
        return None;
    }
    #[cfg(not(unix))]
    {
        let _ = socket_path;
        None
    }
    #[cfg(unix)]
    {
        unix_server::probe_conversation_status_unix(
            socket_path,
            conversation_id,
            HEALTH_PROBE_TIMEOUT,
        )
    }
}

#[cfg(unix)]
mod unix_server {
    use super::*;
    use std::collections::BTreeMap;
    use std::os::fd::AsRawFd;
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::process::{Command, Stdio};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    const MAX_BODY_BYTES: usize = 1024 * 1024;
    const MAX_HEADER_BYTES: usize = 64 * 1024;
    const AGENTAPI_OUTPUT_LIMIT: usize = 1024 * 1024;
    const AGENTAPI_TIMEOUT: Duration = Duration::from_secs(30);
    const STATUS_LS_TIMEOUT: Duration = Duration::from_secs(3);

    static SHUTDOWN_REQUESTED: AtomicBool = AtomicBool::new(false);

    pub(crate) type StatusLookupFn =
        Arc<dyn Fn(&str) -> Result<super::super::ConversationLookup, String> + Send + Sync>;

    #[derive(Clone)]
    pub(crate) struct ServerConfig {
        pub(crate) agentapi_path: PathBuf,
        pub(crate) agentapi_timeout: Duration,
        pub(crate) ls_ready: Arc<dyn Fn() -> bool + Send + Sync>,
        pub(crate) get_status: StatusLookupFn,
        pub(crate) redact_secrets: Arc<dyn Fn() -> Vec<String> + Send + Sync>,
    }

    struct SocketGuard {
        path: PathBuf,
    }

    impl Drop for SocketGuard {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.path);
        }
    }

    extern "C" fn handle_shutdown_signal(_sig: libc::c_int) {
        SHUTDOWN_REQUESTED.store(true, Ordering::SeqCst);
    }

    fn install_signal_handlers() {
        // SAFETY: installs an async-signal-safe handler storing a single AtomicBool.
        unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = handle_shutdown_signal as *const () as libc::sighandler_t;
            libc::sigemptyset(&mut action.sa_mask);
            action.sa_flags = 0;
            libc::sigaction(libc::SIGTERM, &action, std::ptr::null_mut());
            libc::sigaction(libc::SIGINT, &action, std::ptr::null_mut());
        }
    }

    pub(super) fn run_from_env() -> Result<(), String> {
        let socket_path = resolve_socket_path(|k| std::env::var(k).ok())?;
        let agentapi_path = resolve_agentapi_path(|k| std::env::var(k).ok());
        let config = ServerConfig {
            agentapi_path,
            agentapi_timeout: AGENTAPI_TIMEOUT,
            ls_ready: Arc::new(|| {
                std::env::var("ANTIGRAVITY_LS_ADDRESS")
                    .ok()
                    .is_some_and(|v| !v.is_empty())
                    && std::env::var("ANTIGRAVITY_CSRF_TOKEN")
                        .ok()
                        .is_some_and(|v| !v.is_empty())
            }),
            get_status: Arc::new(|conversation_id| {
                let address = std::env::var("ANTIGRAVITY_LS_ADDRESS")
                    .ok()
                    .filter(|v| !v.is_empty())
                    .ok_or_else(|| "ANTIGRAVITY_LS_ADDRESS is missing".to_string())?;
                let csrf = std::env::var("ANTIGRAVITY_CSRF_TOKEN")
                    .ok()
                    .filter(|v| !v.is_empty())
                    .ok_or_else(|| "ANTIGRAVITY_CSRF_TOKEN is missing".to_string())?;
                super::super::http_get_conversation_with_timeout(
                    &address,
                    &csrf,
                    conversation_id,
                    STATUS_LS_TIMEOUT,
                )
            }),
            redact_secrets: Arc::new(|| {
                ["ANTIGRAVITY_CSRF_TOKEN", "ANTIGRAVITY_LS_ADDRESS"]
                    .into_iter()
                    .filter_map(|k| std::env::var(k).ok())
                    .filter(|v| !v.is_empty())
                    .collect()
            }),
        };
        SHUTDOWN_REQUESTED.store(false, Ordering::SeqCst);
        install_signal_handlers();
        let stop = Arc::new(AtomicBool::new(false));
        let listener = bind_unix_socket(&socket_path)?;
        serve_listener_until(&socket_path, listener, config, &stop, || {
            SHUTDOWN_REQUESTED.load(Ordering::Acquire)
        })
    }

    pub(crate) fn bind_unix_socket(socket_path: &Path) -> Result<UnixListener, String> {
        let data_dir = socket_path
            .parent()
            .ok_or_else(|| format!("Invalid socket path: {}", socket_path.display()))?;
        fs::create_dir_all(data_dir)
            .map_err(|e| format!("Cannot create {}: {e}", data_dir.display()))?;
        set_portable_mode(data_dir, 0o700)
            .map_err(|e| format!("Cannot set 0700 permissions on {}: {e}", data_dir.display()))?;
        match fs::symlink_metadata(socket_path) {
            Ok(meta) => {
                if meta.is_dir() {
                    return Err(format!(
                        "Socket path is a directory: {}",
                        socket_path.display()
                    ));
                }
                fs::remove_file(socket_path).map_err(|e| {
                    format!("Cannot remove stale socket {}: {e}", socket_path.display())
                })?;
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(format!(
                    "Cannot inspect socket path {}: {error}",
                    socket_path.display()
                ))
            }
        }
        let listener = UnixListener::bind(socket_path)
            .map_err(|e| format!("Cannot bind Unix socket {}: {e}", socket_path.display()))?;
        set_portable_mode(socket_path, 0o600).map_err(|e| {
            format!(
                "Cannot set 0600 permissions on {}: {e}",
                socket_path.display()
            )
        })?;
        listener
            .set_nonblocking(true)
            .map_err(|e| format!("Cannot configure non-blocking listener: {e}"))?;
        Ok(listener)
    }

    pub(crate) fn serve_listener_until(
        socket_path: &Path,
        listener: UnixListener,
        config: ServerConfig,
        stop_flag: &AtomicBool,
        external_stop: impl Fn() -> bool,
    ) -> Result<(), String> {
        let _guard = SocketGuard {
            path: socket_path.to_path_buf(),
        };
        let raw_fd = listener.as_raw_fd();
        while !stop_flag.load(Ordering::Acquire) && !external_stop() {
            let mut pfd = libc::pollfd {
                fd: raw_fd,
                events: libc::POLLIN,
                revents: 0,
            };
            // SAFETY: `pfd` points to one valid `pollfd` for the live listener fd.
            let polled = unsafe { libc::poll(&mut pfd, 1, 150) };
            if polled < 0 {
                let err = io::Error::last_os_error();
                if err.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(format!("poll failed on Unix listener: {err}"));
            }
            if polled == 0 {
                continue;
            }
            loop {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let cfg = config.clone();
                        std::thread::spawn(move || {
                            handle_connection(stream, &cfg);
                        });
                    }
                    Err(err) if err.kind() == io::ErrorKind::WouldBlock => break,
                    Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
        }
        Ok(())
    }

    enum HttpError {
        Closed,
        Response(u16, &'static str, JsonValue),
    }

    struct HttpRequest {
        method: String,
        path: String,
        query: Option<String>,
        headers: BTreeMap<String, String>,
        leftover: Vec<u8>,
    }

    fn read_retry_eintr(stream: &mut UnixStream, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            match stream.read(buf) {
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                other => return other,
            }
        }
    }

    fn find_header_end(buf: &[u8]) -> Option<(usize, usize)> {
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            return Some((pos, 4));
        }
        buf.windows(2)
            .position(|w| w == b"\n\n")
            .map(|pos| (pos, 2))
    }

    fn read_http_head(stream: &mut UnixStream) -> Result<HttpRequest, HttpError> {
        let mut buf = Vec::with_capacity(1024);
        let mut chunk = [0u8; 2048];
        let (header_end, sep_len) = loop {
            if let Some(found) = find_header_end(&buf) {
                break found;
            }
            if buf.len() >= MAX_HEADER_BYTES {
                return Err(HttpError::Response(
                    400,
                    "Bad Request",
                    json!({"status": "error", "detail": "HTTP headers exceed limit"}),
                ));
            }
            let n = match read_retry_eintr(stream, &mut chunk) {
                Ok(0) => {
                    if buf.is_empty() {
                        return Err(HttpError::Closed);
                    }
                    return Err(HttpError::Response(
                        400,
                        "Bad Request",
                        json!({"status": "error", "detail": "Incomplete HTTP request"}),
                    ));
                }
                Ok(n) => n,
                Err(_) => return Err(HttpError::Closed),
            };
            buf.extend_from_slice(&chunk[..n]);
        };

        let head_str = std::str::from_utf8(&buf[..header_end]).map_err(|_| {
            HttpError::Response(
                400,
                "Bad Request",
                json!({"status": "error", "detail": "HTTP headers must be UTF-8"}),
            )
        })?;
        let mut lines = head_str.lines();
        let request_line = lines.next().ok_or_else(|| {
            HttpError::Response(
                400,
                "Bad Request",
                json!({"status": "error", "detail": "Missing HTTP request line"}),
            )
        })?;
        let parts: Vec<&str> = request_line.split_whitespace().collect();
        if parts.len() != 3 || !parts[2].starts_with("HTTP/1.") {
            return Err(HttpError::Response(
                400,
                "Bad Request",
                json!({"status": "error", "detail": "Malformed HTTP/1.1 request line"}),
            ));
        }
        let method = parts[0].to_string();
        let (path, query) = match parts[1].split_once('?') {
            Some((path, query)) => (path.to_string(), Some(query.to_string())),
            None => (parts[1].to_string(), None),
        };
        let mut headers = BTreeMap::new();
        for line in lines {
            let line = line.trim_end_matches('\r');
            if line.is_empty() {
                continue;
            }
            if let Some((name, val)) = line.split_once(':') {
                headers.insert(name.trim().to_ascii_lowercase(), val.trim().to_string());
            } else {
                return Err(HttpError::Response(
                    400,
                    "Bad Request",
                    json!({"status": "error", "detail": "Malformed HTTP header"}),
                ));
            }
        }
        Ok(HttpRequest {
            method,
            path,
            query,
            headers,
            leftover: buf[header_end + sep_len..].to_vec(),
        })
    }

    fn read_chunk_line(
        raw: &mut Vec<u8>,
        pos: &mut usize,
        stream: &mut UnixStream,
    ) -> Result<String, HttpError> {
        let mut tmp = [0u8; 4096];
        loop {
            if let Some(rel) = raw[*pos..].windows(2).position(|w| w == b"\r\n") {
                let line = std::str::from_utf8(&raw[*pos..*pos + rel])
                    .map_err(|_| {
                        HttpError::Response(
                            400,
                            "Bad Request",
                            json!({"status": "error", "detail": "Invalid chunk header"}),
                        )
                    })?
                    .to_string();
                *pos += rel + 2;
                return Ok(line);
            }
            if raw.len() - *pos > MAX_HEADER_BYTES {
                return Err(HttpError::Response(
                    400,
                    "Bad Request",
                    json!({"status": "error", "detail": "Chunk header too large"}),
                ));
            }
            let n = read_retry_eintr(stream, &mut tmp).map_err(|_| {
                HttpError::Response(
                    400,
                    "Bad Request",
                    json!({"status": "error", "detail": "Failed reading chunked body"}),
                )
            })?;
            if n == 0 {
                return Err(HttpError::Response(
                    400,
                    "Bad Request",
                    json!({"status": "error", "detail": "Unexpected EOF in chunked body"}),
                ));
            }
            raw.extend_from_slice(&tmp[..n]);
        }
    }

    fn read_chunked_body(stream: &mut UnixStream, leftover: Vec<u8>) -> Result<Vec<u8>, HttpError> {
        let mut raw = leftover;
        let mut out = Vec::new();
        let mut pos = 0usize;
        let mut tmp = [0u8; 4096];

        loop {
            let size_line = read_chunk_line(&mut raw, &mut pos, stream)?;
            let size_hex = size_line.split(';').next().unwrap_or("").trim();
            let size = usize::from_str_radix(size_hex, 16).map_err(|_| {
                HttpError::Response(
                    400,
                    "Bad Request",
                    json!({"status": "error", "detail": "Invalid chunk size"}),
                )
            })?;
            if size == 0 {
                break;
            }
            if out.len().saturating_add(size) > MAX_BODY_BYTES {
                return Err(HttpError::Response(
                    413,
                    "Payload Too Large",
                    json!({"status": "error", "detail": "Request body exceeds 1 MiB limit"}),
                ));
            }
            let needed = size + 2;
            while raw.len() - pos < needed {
                let n = read_retry_eintr(stream, &mut tmp).map_err(|_| {
                    HttpError::Response(
                        400,
                        "Bad Request",
                        json!({"status": "error", "detail": "Failed reading chunk data"}),
                    )
                })?;
                if n == 0 {
                    return Err(HttpError::Response(
                        400,
                        "Bad Request",
                        json!({"status": "error", "detail": "Unexpected EOF in chunk data"}),
                    ));
                }
                raw.extend_from_slice(&tmp[..n]);
            }
            out.extend_from_slice(&raw[pos..pos + size]);
            if &raw[pos + size..pos + size + 2] != b"\r\n" {
                return Err(HttpError::Response(
                    400,
                    "Bad Request",
                    json!({"status": "error", "detail": "Malformed chunk terminator"}),
                ));
            }
            pos += needed;
        }
        Ok(out)
    }

    fn read_http_body(stream: &mut UnixStream, req: &HttpRequest) -> Result<Vec<u8>, HttpError> {
        let is_chunked = req
            .headers
            .get("transfer-encoding")
            .is_some_and(|v| v.to_ascii_lowercase().contains("chunked"));
        let content_length = match req.headers.get("content-length") {
            Some(raw) => {
                let len = raw.parse::<usize>().map_err(|_| {
                    HttpError::Response(
                        400,
                        "Bad Request",
                        json!({"status": "error", "detail": "Invalid Content-Length"}),
                    )
                })?;
                if len > MAX_BODY_BYTES {
                    return Err(HttpError::Response(
                        413,
                        "Payload Too Large",
                        json!({"status": "error", "detail": "Request body exceeds 1 MiB limit"}),
                    ));
                }
                Some(len)
            }
            None => None,
        };

        if req
            .headers
            .get("expect")
            .is_some_and(|v| v.eq_ignore_ascii_case("100-continue"))
        {
            let _ = stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n");
            let _ = stream.flush();
        }

        if is_chunked {
            return read_chunked_body(stream, req.leftover.clone());
        }
        let Some(len) = content_length else {
            if req.leftover.len() > MAX_BODY_BYTES {
                return Err(HttpError::Response(
                    413,
                    "Payload Too Large",
                    json!({"status": "error", "detail": "Request body exceeds 1 MiB limit"}),
                ));
            }
            return Ok(req.leftover.clone());
        };

        let mut body = Vec::with_capacity(len);
        let take = len.min(req.leftover.len());
        body.extend_from_slice(&req.leftover[..take]);
        while body.len() < len {
            let mut buf = [0u8; 8192];
            let max_read = buf.len().min(len - body.len());
            let n = read_retry_eintr(stream, &mut buf[..max_read]).map_err(|_| {
                HttpError::Response(
                    400,
                    "Bad Request",
                    json!({"status": "error", "detail": "Failed reading request body"}),
                )
            })?;
            if n == 0 {
                return Err(HttpError::Response(
                    400,
                    "Bad Request",
                    json!({"status": "error", "detail": "Truncated request body"}),
                ));
            }
            body.extend_from_slice(&buf[..n]);
        }
        Ok(body)
    }

    fn write_json_response(
        stream: &mut UnixStream,
        status: u16,
        reason: &str,
        extra_headers: &[(&str, &str)],
        body: &JsonValue,
    ) {
        let payload = body.to_string();
        let mut head = format!(
            "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
            payload.len()
        );
        for (name, val) in extra_headers {
            head.push_str(&format!("{name}: {val}\r\n"));
        }
        head.push_str("\r\n");
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.write_all(payload.as_bytes());
        let _ = stream.flush();
    }

    fn read_pipe_bounded(
        pipe: impl Read + Send + 'static,
        limit: usize,
    ) -> std::thread::JoinHandle<Vec<u8>> {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = pipe.take(limit as u64).read_to_end(&mut bytes);
            bytes
        })
    }

    fn redact_detail(mut text: String, secrets: &[String]) -> String {
        for secret in secrets {
            if !secret.is_empty() && text.contains(secret.as_str()) {
                text = text.replace(secret.as_str(), "[REDACTED]");
            }
        }
        text
    }

    fn run_agentapi_send(
        config: &ServerConfig,
        conversation_id: &str,
        message: &str,
    ) -> Result<JsonValue, String> {
        let mut child = Command::new(&config.agentapi_path)
            .args(["send-message", conversation_id, message])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("Cannot execute {}: {e}", config.agentapi_path.display()))?;

        let stdout_handle = child
            .stdout
            .take()
            .map(|p| read_pipe_bounded(p, AGENTAPI_OUTPUT_LIMIT));
        let stderr_handle = child
            .stderr
            .take()
            .map(|p| read_pipe_bounded(p, AGENTAPI_OUTPUT_LIMIT));

        let deadline = Instant::now() + config.agentapi_timeout;
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Ok(None) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("agentapi send-message timed out".into());
                }
                Err(err) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("agentapi wait failed: {err}"));
                }
            }
        };

        let stdout = stdout_handle
            .and_then(|h| h.join().ok())
            .unwrap_or_default();
        let stderr = stderr_handle
            .and_then(|h| h.join().ok())
            .unwrap_or_default();
        let stdout_text = String::from_utf8_lossy(&stdout).trim().to_string();
        let stderr_text = String::from_utf8_lossy(&stderr).trim().to_string();

        if status.success() {
            let native_response = if stdout_text.is_empty() {
                json!("")
            } else if let Ok(parsed) = parse_value(&stdout_text, "agentapi output") {
                parsed
            } else {
                json!(stdout_text)
            };
            return Ok(native_response);
        }

        let secrets = (config.redact_secrets)();
        let detail = if !stderr_text.is_empty() {
            format!(
                "agentapi send-message exited with {}: {}",
                status
                    .code()
                    .map_or_else(|| "signal".into(), |c| c.to_string()),
                redact_detail(stderr_text, &secrets)
            )
        } else if !stdout_text.is_empty() {
            format!(
                "agentapi send-message exited with {}: {}",
                status
                    .code()
                    .map_or_else(|| "signal".into(), |c| c.to_string()),
                redact_detail(stdout_text, &secrets)
            )
        } else {
            format!(
                "agentapi send-message exited with {}",
                status
                    .code()
                    .map_or_else(|| "signal".into(), |c| c.to_string())
            )
        };
        Err(detail)
    }

    fn query_param(query: Option<&str>, key: &str) -> Option<String> {
        let query = query?;
        let mut found = None;
        for pair in query.split('&').filter(|part| !part.is_empty()) {
            let (k, v) = pair.split_once('=')?;
            if k == key {
                if found.is_some() {
                    return None;
                }
                found = Some(v.to_string());
            }
        }
        found
    }

    fn handle_connection(mut stream: UnixStream, config: &ServerConfig) {
        // Accepted sockets on macOS/BSD inherit O_NONBLOCK from a non-blocking
        // listener; restore blocking mode before configuring I/O timeouts.
        let _ = stream.set_nonblocking(false);
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));

        let req = match read_http_head(&mut stream) {
            Ok(req) => req,
            Err(HttpError::Closed) => return,
            Err(HttpError::Response(code, reason, body)) => {
                write_json_response(&mut stream, code, reason, &[], &body);
                return;
            }
        };

        match req.path.as_str() {
            "/health" => {
                if req.method != "GET" {
                    write_json_response(
                        &mut stream,
                        405,
                        "Method Not Allowed",
                        &[("Allow", "GET")],
                        &json!({"status": "error", "detail": "Method not allowed"}),
                    );
                    return;
                }
                if (config.ls_ready)() {
                    write_json_response(
                        &mut stream,
                        200,
                        "OK",
                        &[],
                        &json!({
                            "status": "ok",
                            "service": SIDECAR_BINARY,
                            "ls_ready": true
                        }),
                    );
                } else {
                    write_json_response(
                        &mut stream,
                        503,
                        "Service Unavailable",
                        &[],
                        &json!({
                            "status": "unavailable",
                            "ls_ready": false
                        }),
                    );
                }
            }
            "/status" => {
                if req.method != "GET" {
                    write_json_response(
                        &mut stream,
                        405,
                        "Method Not Allowed",
                        &[("Allow", "GET")],
                        &json!({"status": "error", "detail": "Method not allowed"}),
                    );
                    return;
                }
                let Some(conversation_id) = query_param(req.query.as_deref(), "conversation_id")
                    .filter(|id| uuid_shaped(id))
                else {
                    write_json_response(
                        &mut stream,
                        400,
                        "Bad Request",
                        &[],
                        &json!({"status": "error", "detail": "conversation_id must be a valid UUID"}),
                    );
                    return;
                };
                if !(config.ls_ready)() {
                    write_json_response(
                        &mut stream,
                        503,
                        "Service Unavailable",
                        &[],
                        &json!({"status": "unavailable", "ls_ready": false}),
                    );
                    return;
                }
                match (config.get_status)(&conversation_id) {
                    Ok(lookup) => {
                        let (availability, host_status, active) =
                            super::super::classify_conversation_lookup(&lookup);
                        write_json_response(
                            &mut stream,
                            200,
                            "OK",
                            &[],
                            &json!({
                                "status": "ok",
                                "conversation_id": conversation_id,
                                "availability": availability,
                                "host_status": host_status,
                                "active": active
                            }),
                        );
                    }
                    Err(err) => {
                        let secrets = (config.redact_secrets)();
                        write_json_response(
                            &mut stream,
                            502,
                            "Bad Gateway",
                            &[],
                            &json!({"status": "error", "detail": redact_detail(err, &secrets)}),
                        );
                    }
                }
            }
            "/send" => {
                if req.method != "POST" {
                    write_json_response(
                        &mut stream,
                        405,
                        "Method Not Allowed",
                        &[("Allow", "POST")],
                        &json!({"status": "error", "detail": "Method not allowed"}),
                    );
                    return;
                }
                let body = match read_http_body(&mut stream, &req) {
                    Ok(body) => body,
                    Err(HttpError::Closed) => return,
                    Err(HttpError::Response(code, reason, body)) => {
                        write_json_response(&mut stream, code, reason, &[], &body);
                        return;
                    }
                };
                let parsed = match parse_slice_value(&body, "Invalid JSON") {
                    Ok(val) => val,
                    Err(_) => {
                        write_json_response(
                            &mut stream,
                            400,
                            "Bad Request",
                            &[],
                            &json!({"status": "error", "detail": "Request body must be valid JSON"}),
                        );
                        return;
                    }
                };
                let Some(conversation_id) = parsed["conversation_id"]
                    .as_str()
                    .filter(|id| uuid_shaped(id))
                else {
                    write_json_response(
                        &mut stream,
                        400,
                        "Bad Request",
                        &[],
                        &json!({"status": "error", "detail": "conversation_id must be a valid UUID"}),
                    );
                    return;
                };
                let Some(message) = parsed["message"].as_str().filter(|m| !m.is_empty()) else {
                    write_json_response(
                        &mut stream,
                        400,
                        "Bad Request",
                        &[],
                        &json!({"status": "error", "detail": "message must be a non-empty string"}),
                    );
                    return;
                };
                match run_agentapi_send(config, conversation_id, message) {
                    Ok(native_response) => {
                        write_json_response(
                            &mut stream,
                            200,
                            "OK",
                            &[],
                            &json!({
                                "status": "ok",
                                "conversation_id": conversation_id,
                                "native_response": native_response
                            }),
                        );
                    }
                    Err(detail) => {
                        write_json_response(
                            &mut stream,
                            502,
                            "Bad Gateway",
                            &[],
                            &json!({"status": "error", "detail": detail}),
                        );
                    }
                }
            }
            _ => {
                write_json_response(
                    &mut stream,
                    404,
                    "Not Found",
                    &[],
                    &json!({"status": "error", "detail": "Not found"}),
                );
            }
        }
    }

    fn unix_get_json(
        socket_path: &Path,
        target: &str,
        timeout: Duration,
    ) -> Option<(u16, JsonValue)> {
        let mut stream = UnixStream::connect(socket_path).ok()?;
        let _ = stream.set_nonblocking(false);
        let _ = stream.set_read_timeout(Some(timeout));
        let _ = stream.set_write_timeout(Some(timeout));
        let req = format!("GET {target} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
        stream.write_all(req.as_bytes()).ok()?;
        stream.flush().ok()?;
        let mut response = Vec::new();
        let mut chunk = [0u8; 2048];
        loop {
            if response.len() >= MAX_HEADER_BYTES {
                return None;
            }
            match read_retry_eintr(&mut stream, &mut chunk) {
                Ok(0) => break,
                Ok(n) => {
                    let room = MAX_HEADER_BYTES - response.len();
                    response.extend_from_slice(&chunk[..n.min(room)]);
                }
                Err(_) => return None,
            }
        }
        let (header_end, sep_len) = find_header_end(&response)?;
        let head = std::str::from_utf8(&response[..header_end]).ok()?;
        let status_line = head.lines().next()?;
        let code = status_line.split_whitespace().nth(1)?.parse::<u16>().ok()?;
        let body = parse_slice_value(&response[header_end + sep_len..], "sidecar response").ok()?;
        Some((code, body))
    }

    pub(super) fn probe_health_unix(socket_path: &Path, timeout: Duration) -> bool {
        let Some((200, body)) = unix_get_json(socket_path, "/health", timeout) else {
            return false;
        };
        body["status"] == "ok" && body["ls_ready"] == json!(true)
    }

    pub(super) fn probe_conversation_status_unix(
        socket_path: &Path,
        conversation_id: &str,
        timeout: Duration,
    ) -> Option<SidecarConversationStatus> {
        let target = format!("/status?conversation_id={conversation_id}");
        let (200, body) = unix_get_json(socket_path, &target, timeout)? else {
            return None;
        };
        if body["status"] != "ok" {
            return None;
        }
        Some(SidecarConversationStatus {
            availability: body["availability"].as_str()?.to_string(),
            host_status: body["host_status"].as_str()?.to_string(),
            active: body["active"].as_bool()?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use crate::filesystem_permissions::portable_mode;
    use std::collections::BTreeMap;
    #[cfg(unix)]
    use std::os::unix::net::UnixStream;
    #[cfg(unix)]
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    };

    #[cfg(unix)]
    const CONV_ID: &str = "11111111-1111-4111-8111-111111111111";

    #[test]
    fn socket_and_agentapi_resolution_prefer_explicit_env_with_fallbacks() {
        let env_exec = BTreeMap::from([
            ("ANTIGRAVITY_EXECUTABLE_DATA_DIR", "/tmp/exec-data"),
            ("ANTIGRAVITY_APP_DATA_DIR", "/tmp/app-data"),
        ]);
        assert_eq!(
            resolve_socket_path(|k| env_exec.get(k).map(|v| (*v).into())).unwrap(),
            PathBuf::from("/tmp/exec-data/bridge.sock")
        );

        let env_app = BTreeMap::from([("ANTIGRAVITY_APP_DATA_DIR", "/tmp/app-data")]);
        assert_eq!(
            resolve_socket_path(|k| env_app.get(k).map(|v| (*v).into())).unwrap(),
            PathBuf::from("/tmp/app-data/sidecar_data/ait-contacts-bridge/data/bridge.sock")
        );
        assert!(resolve_socket_path(|_| None).is_err());

        let temp = tempfile::tempdir().unwrap();
        let bundled = temp.path().join("bin/agentapi");
        fs::create_dir_all(bundled.parent().unwrap()).unwrap();
        fs::write(&bundled, "#!/bin/sh\n").unwrap();
        let app_str = temp.path().to_string_lossy().into_owned();
        assert_eq!(
            resolve_agentapi_path(|k| (k == "ANTIGRAVITY_APP_DATA_DIR").then(|| app_str.clone())),
            bundled
        );
        assert_eq!(resolve_agentapi_path(|_| None), PathBuf::from("agentapi"));
    }

    #[test]
    fn sidecar_installer_preserves_existing_config_keys_and_0600_mode_idempotently() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().join("home");
        let app_data = temp.path().join("agy-data");
        let bin_dir = temp.path().join("bin");
        fs::create_dir_all(app_data.join("bin")).unwrap();
        fs::create_dir_all(&bin_dir).unwrap();
        let ait_exe = bin_dir.join("ait");
        let sidecar_exe = bin_dir.join(sidecar_filename());
        fs::write(&ait_exe, "ait").unwrap();
        fs::write(&sidecar_exe, "sidecar").unwrap();

        let config_dir = home.join(".gemini/config");
        fs::create_dir_all(&config_dir).unwrap();
        let config_path = config_dir.join("config.json");
        fs::write(
            &config_path,
            json!({
                "theme": "dark",
                "sidecars": {
                    "other-sidecar": {"enabled": false}
                }
            })
            .to_string(),
        )
        .unwrap();
        set_portable_mode(&config_path, 0o600).unwrap();

        let first = install_and_probe(&app_data, Some(&home), Some(&ait_exe), None, |_| false);
        assert_eq!(first["id"], SIDECAR_ID);
        assert_eq!(first["status"], "configured_pending_load");
        assert!(first.get("detail").is_none());

        let sidecar_json = parse_value(
            &fs::read_to_string(config_dir.join("sidecars/ait-contacts-bridge/sidecar.json"))
                .unwrap(),
            "sidecar.json",
        )
        .unwrap();
        assert_eq!(
            sidecar_json["command"],
            sidecar_exe.to_string_lossy().as_ref()
        );
        assert_eq!(sidecar_json["args"], json!([]));
        assert_eq!(sidecar_json["restart_policy"], "always");
        assert!(sidecar_json["display_name"].as_str().is_some());
        assert!(sidecar_json["description"].as_str().is_some());

        let updated_config =
            parse_value(&fs::read_to_string(&config_path).unwrap(), "config.json").unwrap();
        assert_eq!(updated_config["theme"], "dark");
        assert_eq!(
            updated_config["sidecars"]["other-sidecar"]["enabled"],
            false
        );
        assert_eq!(
            updated_config["sidecars"]["ait-contacts-bridge"]["enabled"],
            true
        );
        #[cfg(unix)]
        assert_eq!(
            portable_mode(&fs::metadata(&config_path).unwrap(), 0o600),
            0o600
        );

        // Idempotent retry when socket is healthy.
        let second = install_and_probe(&app_data, Some(&home), Some(&ait_exe), None, |_| true);
        assert_eq!(second["status"], "ready");
        assert_eq!(
            parse_value(&fs::read_to_string(&config_path).unwrap(), "config.json").unwrap(),
            updated_config
        );

        // Corrupt config.json is preserved untouched and reported in sidecar.detail.
        let corrupt = home.join("corrupt-home");
        let corrupt_cfg_dir = corrupt.join(".gemini/config");
        fs::create_dir_all(&corrupt_cfg_dir).unwrap();
        let corrupt_cfg = corrupt_cfg_dir.join("config.json");
        fs::write(&corrupt_cfg, "{not valid json").unwrap();
        let failed = install_and_probe(&app_data, Some(&corrupt), Some(&ait_exe), None, |_| false);
        assert_eq!(failed["status"], "error");
        assert!(failed["detail"].as_str().is_some_and(|d| !d.is_empty()));
        assert_eq!(fs::read_to_string(&corrupt_cfg).unwrap(), "{not valid json");
    }

    #[cfg(unix)]
    fn http_unix_request(socket: &Path, raw: &[u8]) -> (u16, JsonValue) {
        let mut stream = UnixStream::connect(socket).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        stream.write_all(raw).unwrap();
        stream.flush().unwrap();
        let mut resp = Vec::new();
        stream.read_to_end(&mut resp).unwrap();
        let (head_end, sep) = unix_server_find_header_end(&resp).unwrap();
        let head = std::str::from_utf8(&resp[..head_end]).unwrap();
        let code = head
            .lines()
            .next()
            .unwrap()
            .split_whitespace()
            .nth(1)
            .unwrap()
            .parse::<u16>()
            .unwrap();
        let body = parse_slice_value(&resp[head_end + sep..], "resp").unwrap();
        (code, body)
    }

    #[cfg(unix)]
    fn unix_server_find_header_end(buf: &[u8]) -> Option<(usize, usize)> {
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            return Some((pos, 4));
        }
        buf.windows(2)
            .position(|w| w == b"\n\n")
            .map(|pos| (pos, 2))
    }

    #[cfg(unix)]
    fn short_socket_tempdir() -> tempfile::TempDir {
        // Runner sets long per-attempt TMPDIR paths that exceed SUN_LEN (~104 bytes on macOS).
        // Allocate a private 0700 directory under /tmp so the socket path stays short while
        // preserving concurrent test isolation and deterministic TempDir cleanup.
        let short_root = Path::new("/tmp");
        if short_root.is_dir() {
            if let Ok(dir) = tempfile::Builder::new()
                .prefix("ags")
                .tempdir_in(short_root)
            {
                return dir;
            }
        }
        tempfile::Builder::new().prefix("ags").tempdir().unwrap()
    }

    // Keep diagnostic names discoverable on every host. Routine CI excludes
    // them by exact name; unsupported manual invocations must never pass.
    #[cfg(not(unix))]
    #[test]
    #[ignore = "diagnostic requires Unix sockets"]
    fn unix_socket_server_handles_health_send_errors_and_permissions() {
        panic!("Unix-socket diagnostic is unavailable on this platform");
    }

    #[cfg(not(unix))]
    #[test]
    #[ignore = "diagnostic requires Unix sockets"]
    fn unix_socket_server_handles_concurrent_delayed_writes_without_nonblocking_closes() {
        panic!("Unix-socket diagnostic is unavailable on this platform");
    }

    #[cfg(unix)]
    #[test]
    fn unix_socket_server_handles_health_send_errors_and_permissions() {
        use std::os::unix::fs::PermissionsExt;

        let temp = tempfile::Builder::new().prefix("ags").tempdir().unwrap();
        let sock_temp = short_socket_tempdir();
        let data_dir = sock_temp.path().join("d");
        let sock_path = data_dir.join("bridge.sock");
        let log_path = temp.path().join("agentapi.log");
        let agentapi = temp.path().join("fake-agentapi.sh");
        fs::write(
            &agentapi,
            format!(
                "#!/bin/sh\nprintf 'ARG1:%s\\nARG2:%s\\nEND\\n' \"$2\" \"$3\" > \"{}\"\nprintf '{{\"queued\":true,\"id\":\"msg-1\"}}\\n'\n",
                log_path.display()
            ),
        )
        .unwrap();
        let mut perms = fs::metadata(&agentapi).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&agentapi, perms).unwrap();

        let ls_ready = Arc::new(AtomicBool::new(false));
        let stop = Arc::new(AtomicBool::new(false));
        let listener = unix_server::bind_unix_socket(&sock_path).unwrap();
        assert_eq!(
            portable_mode(&fs::metadata(&data_dir).unwrap(), 0o700),
            0o700
        );
        assert_eq!(
            portable_mode(&fs::metadata(&sock_path).unwrap(), 0o600),
            0o600
        );

        let ls_ready_srv = ls_ready.clone();
        let stop_srv = stop.clone();
        let sock_srv = sock_path.clone();
        let status_map = Arc::new(std::sync::Mutex::new(BTreeMap::from([(
            CONV_ID.to_string(),
            Ok(super::super::ConversationLookup::Found(json!({
                "id": CONV_ID,
                "annotations": {"archived": false},
                "state": {"runState": "RUN_STATE_IDLE"}
            }))),
        )])));
        let status_map_srv = status_map.clone();
        let config = unix_server::ServerConfig {
            agentapi_path: agentapi.clone(),
            agentapi_timeout: Duration::from_secs(5),
            ls_ready: Arc::new(move || ls_ready_srv.load(Ordering::Acquire)),
            get_status: Arc::new(move |id| {
                status_map_srv
                    .lock()
                    .unwrap()
                    .get(id)
                    .cloned()
                    .unwrap_or(Ok(super::super::ConversationLookup::Missing))
            }),
            redact_secrets: Arc::new(|| vec!["super-secret-csrf".into()]),
        };
        let handle = std::thread::spawn(move || {
            unix_server::serve_listener_until(&sock_srv, listener, config, &stop_srv, || false)
                .unwrap();
        });

        // 503 when LS env is not ready; probe_health and probe_conversation_status return false/None.
        let (code, body) = http_unix_request(
            &sock_path,
            b"GET /health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
        );
        assert_eq!(code, 503);
        assert_eq!(body["ls_ready"], false);
        assert!(!probe_health(&sock_path));
        let status_req = format!(
            "GET /status?conversation_id={CONV_ID} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"
        );
        let (code, _) = http_unix_request(&sock_path, status_req.as_bytes());
        assert_eq!(code, 503);
        assert!(probe_conversation_status(&sock_path, CONV_ID).is_none());

        // 200 when LS env is ready; probe_health returns true.
        ls_ready.store(true, Ordering::Release);
        let (code, body) = http_unix_request(
            &sock_path,
            b"GET /health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
        );
        assert_eq!(code, 200);
        assert_eq!(body["status"], "ok");
        assert_eq!(body["ls_ready"], true);
        assert!(probe_health(&sock_path));

        // GET /status?conversation_id=<UUID> validation, states, and 405/400/502 handling.
        let (code, _) = http_unix_request(
            &sock_path,
            b"POST /status?conversation_id=11111111-1111-4111-8111-111111111111 HTTP/1.1\r\nHost: localhost\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        );
        assert_eq!(code, 405);
        for bad_target in [
            "/status",
            "/status?conversation_id=not-a-uuid",
            "/status?other=1",
        ] {
            let req = format!(
                "GET {bad_target} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"
            );
            let (code, _) = http_unix_request(&sock_path, req.as_bytes());
            assert_eq!(code, 400, "{bad_target}");
        }
        for (state, lookup_val, expected_avail, expected_host, expected_active) in [
            (
                "idle",
                Ok(super::super::ConversationLookup::Found(json!({
                    "id": CONV_ID,
                    "annotations": {"archived": false},
                    "state": {"runState": "RUN_STATE_IDLE"}
                }))),
                "idle",
                "idle",
                true,
            ),
            (
                "running",
                Ok(super::super::ConversationLookup::Found(json!({
                    "id": CONV_ID,
                    "annotations": {"archived": false},
                    "state": {"runState": "RUN_STATE_RUNNING"}
                }))),
                "busy",
                "running",
                true,
            ),
            (
                "archived",
                Ok(super::super::ConversationLookup::Found(json!({
                    "id": CONV_ID,
                    "annotations": {"archived": true},
                    "state": {"runState": "RUN_STATE_IDLE"}
                }))),
                "archived",
                "archived",
                false,
            ),
            (
                "missing",
                Ok(super::super::ConversationLookup::Missing),
                "missing",
                "missing",
                false,
            ),
        ] {
            status_map
                .lock()
                .unwrap()
                .insert(CONV_ID.to_string(), lookup_val);
            let (code, body) = http_unix_request(&sock_path, status_req.as_bytes());
            assert_eq!(code, 200, "{state}: {body}");
            assert_eq!(body["status"], "ok", "{state}");
            assert_eq!(body["conversation_id"], CONV_ID, "{state}");
            assert_eq!(body["availability"], expected_avail, "{state}");
            assert_eq!(body["host_status"], expected_host, "{state}");
            assert_eq!(body["active"], expected_active, "{state}");
            let probed = probe_conversation_status(&sock_path, CONV_ID).unwrap();
            assert_eq!(
                probed,
                SidecarConversationStatus {
                    availability: expected_avail.into(),
                    host_status: expected_host.into(),
                    active: expected_active,
                }
            );
        }
        status_map.lock().unwrap().insert(
            CONV_ID.to_string(),
            Err("upstream failed super-secret-csrf".into()),
        );
        let (code, body) = http_unix_request(&sock_path, status_req.as_bytes());
        assert_eq!(code, 502);
        assert!(body["detail"].as_str().unwrap().contains("[REDACTED]"));
        assert!(!body["detail"]
            .as_str()
            .unwrap()
            .contains("super-secret-csrf"));
        assert!(probe_conversation_status(&sock_path, CONV_ID).is_none());

        // 404 and 405 checks.
        let (code, _) = http_unix_request(
            &sock_path,
            b"GET /unknown HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
        );
        assert_eq!(code, 404);
        let (code, _) = http_unix_request(
            &sock_path,
            b"POST /health HTTP/1.1\r\nHost: localhost\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        );
        assert_eq!(code, 405);
        let (code, _) = http_unix_request(
            &sock_path,
            b"GET /send HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
        );
        assert_eq!(code, 405);

        // 400 on invalid UUID or empty message.
        for bad_payload in [
            json!({"conversation_id": "not-a-uuid", "message": "hi"}),
            json!({"conversation_id": CONV_ID, "message": ""}),
        ] {
            let payload_str = bad_payload.to_string();
            let req = format!(
                "POST /send HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                payload_str.len(),
                payload_str
            );
            let (code, _) = http_unix_request(&sock_path, req.as_bytes());
            assert_eq!(code, 400);
        }

        // 200 on valid /send preserving quotes, shell metacharacters, and newlines.
        let message = "Line 1 \"quoted\" 'single'\nLine 2 $(echo literal) `backtick`";
        let good_payload = json!({"conversation_id": CONV_ID, "message": message}).to_string();
        let req = format!(
            "POST /send HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            good_payload.len(),
            good_payload
        );
        let (code, body) = http_unix_request(&sock_path, req.as_bytes());
        assert_eq!(code, 200, "{body}");
        assert_eq!(body["status"], "ok");
        assert_eq!(body["conversation_id"], CONV_ID);
        assert_eq!(
            body["native_response"],
            json!({"queued": true, "id": "msg-1"})
        );
        let recorded = fs::read_to_string(&log_path).unwrap();
        assert_eq!(recorded, format!("ARG1:{CONV_ID}\nARG2:{message}\nEND\n"));

        // Non-zero exit from agentapi returns 502 and redacts any secret.
        fs::write(
            &agentapi,
            "#!/bin/sh\necho 'boom super-secret-csrf' >&2\nexit 7\n",
        )
        .unwrap();
        let (code, body) = http_unix_request(&sock_path, req.as_bytes());
        assert_eq!(code, 502);
        assert_eq!(body["status"], "error");
        let detail = body["detail"].as_str().unwrap();
        assert!(detail.contains("[REDACTED]"));
        assert!(!detail.contains("super-secret-csrf"));

        stop.store(true, Ordering::Release);
        handle.join().unwrap();
        assert!(!sock_path.exists());
    }

    #[cfg(unix)]
    #[test]
    fn unix_socket_server_handles_concurrent_delayed_writes_without_nonblocking_closes() {
        use std::os::unix::fs::PermissionsExt;

        let temp = tempfile::Builder::new().prefix("agsr").tempdir().unwrap();
        let sock_temp = short_socket_tempdir();
        let sock_path = sock_temp.path().join("d/bridge.sock");
        let agentapi = temp.path().join("fake-agentapi.sh");
        fs::write(&agentapi, "#!/bin/sh\nprintf '{\"ok\":true}\\n'\n").unwrap();
        let mut perms = fs::metadata(&agentapi).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&agentapi, perms).unwrap();

        let listener = unix_server::bind_unix_socket(&sock_path).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_srv = stop.clone();
        let sock_srv = sock_path.clone();
        let config = unix_server::ServerConfig {
            agentapi_path: agentapi,
            agentapi_timeout: Duration::from_secs(5),
            ls_ready: Arc::new(|| true),
            get_status: Arc::new(|_| Ok(super::super::ConversationLookup::Missing)),
            redact_secrets: Arc::new(Vec::new),
        };
        let handle = std::thread::spawn(move || {
            unix_server::serve_listener_until(&sock_srv, listener, config, &stop_srv, || false)
                .unwrap();
        });

        let mut workers = Vec::new();
        for idx in 0..36 {
            let sock = sock_path.clone();
            workers.push(std::thread::spawn(move || {
                let mut stream = UnixStream::connect(&sock).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                // Sleep after connect() so the server worker calls read() before the client writes.
                std::thread::sleep(Duration::from_millis(20));
                if idx % 2 == 0 {
                    stream
                        .write_all(
                            b"GET /health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
                        )
                        .unwrap();
                } else {
                    let payload =
                        json!({"conversation_id": CONV_ID, "message": format!("msg-{idx}")})
                            .to_string();
                    let req = format!(
                        "POST /send HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        payload.len(),
                        payload
                    );
                    stream.write_all(req.as_bytes()).unwrap();
                }
                stream.flush().unwrap();
                let mut resp = Vec::new();
                stream.read_to_end(&mut resp).unwrap();
                let (head_end, sep) = unix_server_find_header_end(&resp).expect("complete HTTP response");
                let head = std::str::from_utf8(&resp[..head_end]).unwrap();
                assert!(head.starts_with("HTTP/1.1 200 OK"), "{head}");
                let body = parse_slice_value(&resp[head_end + sep..], "resp").unwrap();
                assert_eq!(body["status"], "ok");
            }));
        }
        for worker in workers {
            worker.join().unwrap();
        }

        stop.store(true, Ordering::Release);
        handle.join().unwrap();
    }
}
