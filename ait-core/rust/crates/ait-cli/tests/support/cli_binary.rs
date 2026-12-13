//! Private fixture binary selection. Native owns candidate/family verification.
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

pub fn select(cargo_binary: &Path, supplied: Option<&OsStr>) -> Result<PathBuf, String> {
    let Some(supplied) = supplied else {
        return Ok(cargo_binary.to_path_buf());
    };
    let path = PathBuf::from(supplied);
    if !path.is_absolute() {
        return Err("AIT_TEST_CLI_BIN must be a nonempty absolute executable path".into());
    }
    let metadata = std::fs::metadata(&path)
        .map_err(|error| format!("Invalid AIT_TEST_CLI_BIN {}: {error}", path.display()))?;
    if !metadata.is_file() || !executable(&path, &metadata) {
        return Err(format!(
            "AIT_TEST_CLI_BIN is not an executable file: {}",
            path.display()
        ));
    }
    Ok(path)
}

pub fn selected(cargo_binary: impl AsRef<Path>) -> PathBuf {
    select(
        cargo_binary.as_ref(),
        std::env::var_os("AIT_TEST_CLI_BIN").as_deref(),
    )
    .unwrap_or_else(|error| panic!("{error}; supplied input never falls back to Cargo or PATH"))
}

/// Optional observations for the public-output acceptance batch. This records
/// actual subprocess inputs/streams; it supplies no workflow or retry authority.
#[allow(dead_code)]
pub fn capture(command: &std::process::Command, output: &std::process::Output) {
    use sha2::{Digest, Sha256};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Mutex, OnceLock};
    let Some(destination) = std::env::var_os("AIT_CLI_OUTPUT_CAPTURE_DIR") else {
        return;
    };
    let destination = PathBuf::from(destination);
    assert!(
        destination.is_absolute(),
        "capture destination must be absolute"
    );
    std::fs::create_dir_all(&destination).unwrap();
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    static HASHES: OnceLock<Mutex<std::collections::BTreeMap<PathBuf, String>>> = OnceLock::new();
    let binary = PathBuf::from(command.get_program());
    let sha256 = HASHES
        .get_or_init(Mutex::default)
        .lock()
        .unwrap()
        .entry(binary.clone())
        .or_insert_with(|| format!("{:x}", Sha256::digest(std::fs::read(&binary).unwrap())))
        .clone();
    let stem = format!(
        "{}-{}",
        std::process::id(),
        SEQUENCE.fetch_add(1, Ordering::Relaxed)
    );
    let stdout = format!("{stem}.stdout.json");
    let stderr = format!("{stem}.stderr.ndjson");
    std::fs::write(destination.join(&stdout), &output.stdout).unwrap();
    std::fs::write(destination.join(&stderr), &output.stderr).unwrap();
    let value: Option<serde_json::Value> = serde_json::from_slice(&output.stdout).ok();
    let events_valid = std::str::from_utf8(&output.stderr).is_ok_and(|stream| {
        stream.lines().filter(|line| !line.is_empty()).all(|line| {
            serde_json::from_str::<serde_json::Value>(line).is_ok_and(|event| {
                event["contract"] == "ait-cli-event/v1"
                    && event["phase"].is_string()
                    && event["message"].is_string()
            })
        })
    });
    let single_result = value.as_ref().is_some_and(|result| {
        result["contract"] == "ait-cli-result/v2"
            && result["data"].is_object()
            && output.stdout.ends_with(b"\n")
            && output.stdout.iter().filter(|byte| **byte == b'\n').count() == 1
    });
    let observation = serde_json::json!({
        "test_case":std::thread::current().name(),
        "test_binary":std::env::current_exe().unwrap(),
        "candidate":{"path":binary,"sha256":sha256},
        "fixture_root":command.get_current_dir(),
        "argv":command.get_args().map(|arg| arg.to_string_lossy()).collect::<Vec<_>>(),
        "exit_code":output.status.code(),
        "command":value.as_ref().and_then(|v|v.get("command")),
        "outcome":value.as_ref().and_then(|v|v.get("outcome")),
        "error_code":value.as_ref().and_then(|v|v.pointer("/error/code")),
        "stdout_bytes":output.stdout.len(),"stderr_bytes":output.stderr.len(),
        "single_result":single_result,"events_valid":events_valid,
        "stdout":stdout,"stderr":stderr,
    });
    std::fs::write(
        destination.join(format!("{stem}.observation.json")),
        serde_json::to_vec(&observation).unwrap(),
    )
    .unwrap();
}

#[cfg(unix)]
fn executable(_path: &Path, metadata: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    metadata.permissions().mode() & 0o111 != 0
}

#[cfg(windows)]
fn executable(path: &Path, _metadata: &std::fs::Metadata) -> bool {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetBinaryTypeW;
    let path = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect::<Vec<_>>();
    let mut kind = 0;
    // A terminated input and writable u32 remain valid for this synchronous call.
    // SCS_32BIT_BINARY=0 and SCS_64BIT_BINARY=6 are native Windows executables.
    unsafe { GetBinaryTypeW(path.as_ptr(), &mut kind) != 0 && matches!(kind, 0 | 6) }
}

#[cfg(not(any(unix, windows)))]
fn executable(_path: &Path, _metadata: &std::fs::Metadata) -> bool {
    false
}
