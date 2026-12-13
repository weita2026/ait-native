//! Read the optional Runner dependency emitted by the Native source exporter.
use super::*;
use ait_core::external::lockfile::{ExternalLockCodec, TomlExternalLockCodec};
use ait_core::external::manifest::{ExternalManifestCodec, TomlExternalManifestCodec};

const CACHE: &str = "source-cache.evidence.json";
const RETAINED: &str = ".ait-external/ait-core";
const RETAINED_CARGO: &str = ".ait-external/ait-core/rust/crates/ait-core";
const SHARED_CARGO: &str = "../ait-core/rust/crates/ait-core";
const CONTEXT: &str = "Runner Core dependency";

fn require(condition: bool, detail: &str) -> Result<(), String> {
    if condition {
        Ok(())
    } else {
        Err(format!("{CONTEXT}: {detail}."))
    }
}

fn real_directory(path: &Path) -> Result<(), String> {
    let metadata = fs::symlink_metadata(path).map_err(io_error)?;
    require(
        metadata.is_dir() && !metadata.file_type().is_symlink(),
        "source must be a real directory",
    )
}

fn absent(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(io_error(error)),
        Ok(_) => Err(format!(
            "{CONTEXT}: unexpected source or provenance path {}.",
            path.display()
        )),
    }
}

fn read_toml(path: &Path) -> Result<toml::Value, String> {
    let bytes = read_bounded_file(path, MAX_DOSSIER_BYTES, CONTEXT)?;
    parse_toml(&bytes)
}

fn parse_toml(bytes: &[u8]) -> Result<toml::Value, String> {
    let text = std::str::from_utf8(bytes).map_err(|error| error.to_string())?;
    toml::from_str(text).map_err(|error| format!("{CONTEXT}: invalid TOML: {error}"))
}

fn declaration(runner: &Path) -> Result<ait_core::external::manifest::ExternalDeclaration, String> {
    let manifest_bytes = read_bounded_file(
        &runner.join("ait-external.toml"),
        MAX_DOSSIER_BYTES,
        CONTEXT,
    )?;
    let lock_bytes = read_bounded_file(
        &runner.join("ait-external.lock"),
        MAX_DOSSIER_BYTES,
        CONTEXT,
    )?;
    for (table, bytes) in [("external", &manifest_bytes), ("node", &lock_bytes)] {
        let raw = parse_toml(bytes)?;
        for row in raw
            .get(table)
            .and_then(toml::Value::as_array)
            .into_iter()
            .flatten()
            .filter(|row| {
                row.get("name").and_then(toml::Value::as_str) == Some("ait-core")
                    && row
                        .get("parent_path")
                        .and_then(toml::Value::as_str)
                        .unwrap_or("")
                        .is_empty()
            })
        {
            require(
                !(row.get("commit").is_some() && row.get("snapshot").is_some()
                    || row.get("branch").is_some() && row.get("line").is_some()),
                "declaration mixes canonical and legacy fields",
            )?;
            if let Some(commit) = row.get("commit") {
                let value = json!(commit.as_str().ok_or("Runner commit must be a string")?);
                family_commit_id_with_mode(Some(&value), CONTEXT, true)?;
                require(
                    row.get("branch")
                        .and_then(toml::Value::as_str)
                        .is_some_and(|branch| !branch.is_empty()),
                    "canonical declaration is missing its branch",
                )?;
            }
        }
    }
    let manifest = TomlExternalManifestCodec
        .parse_manifest(&manifest_bytes)
        .map_err(|error| error.to_string())?;
    let lock = TomlExternalLockCodec
        .parse_lockfile(&lock_bytes)
        .map_err(|error| error.to_string())?;
    let declared = manifest
        .externals
        .into_iter()
        .filter(|row| row.name == "ait-core")
        .collect::<Vec<_>>();
    let locked = lock
        .nodes
        .iter()
        .filter(|row| row.name == "ait-core" && row.parent_path.is_empty())
        .collect::<Vec<_>>();
    require(
        declared.len() == 1 && locked.len() == 1,
        "must declare exactly one direct Core dependency",
    )?;
    let declared = declared.into_iter().next().unwrap();
    let locked = locked[0];
    require(
        declared.repo_name == "ait-core"
            && declared.repository_index == 0
            && declared.materialize_to == RETAINED
            && declared.license == "Apache-2.0",
        "declaration owner or source path differs",
    )?;
    require(
        declared
            .snapshot
            .strip_prefix("SNP-")
            .is_some_and(|suffix| {
                suffix.len() == 12
                    && suffix
                        .bytes()
                        .all(|byte| byte.is_ascii_digit() || (b'A'..=b'F').contains(&byte))
            }),
        "declaration must pin an exact Core commit",
    )?;
    require(
        declared.repo_name == locked.repo_name
            && declared.repository_index == locked.repository_index
            && declared.materialize_to == locked.materialize_to
            && declared.license == locked.license
            && declared.snapshot == locked.snapshot
            && declared.line == locked.line
            && declared.version == locked.version,
        "manifest and lock identity differ",
    )?;
    Ok(declared)
}

fn evidence(
    bytes: &[u8],
    declared: &ait_core::external::manifest::ExternalDeclaration,
) -> Result<JsonValue, String> {
    let value = parse_slice_value(bytes, "Runner Core provenance must contain valid JSON")?;
    let object = family_object(&value, CONTEXT)?;
    family_known_fields(
        object,
        &[
            "contract",
            "status",
            "repo_name",
            "repository_index",
            "namespace",
            "source_commit",
            "source_snapshot",
            "source_manifest_hash",
            "source_snapshot_created_at",
            "source_branch",
            "source_line",
            "version",
            "license",
            "source_authority",
            "local_selection_authority",
            "materialize_to",
            "shallow_history_boundary",
            "workspace_clean",
            "workspace_external_materialized",
            "remote_coordinates_embedded",
            "adapter_manifest_sha256",
            "family_manifest_sha256",
            "public_publish",
        ],
        CONTEXT,
    )?;
    let pin = family_commit_field(object, CONTEXT, "source_commit", "source_snapshot")?;
    let version = required_string_field(&value, "version")?;
    validate_family_version(
        &version,
        if version.contains("-rc.") {
            "rc"
        } else {
            "stable"
        },
    )?;
    require(
        string_field(&value, "contract").as_deref() == Some("ait.release.source-cache/v1")
            && string_field(&value, "status").as_deref() == Some("ready")
            && string_field(&value, "repo_name").as_deref() == Some("ait-core")
            && value.get("repository_index").and_then(JsonValue::as_u64) == Some(0)
            && string_field(&value, "license").as_deref() == Some("Apache-2.0")
            && string_field(&value, "source_authority").as_deref()
                == Some("ait_remote_snapshot_boundary")
            && value.get("workspace_clean").and_then(JsonValue::as_bool) == Some(true)
            && value
                .get("remote_coordinates_embedded")
                .and_then(JsonValue::as_bool)
                == Some(false)
            && value.get("public_publish").and_then(JsonValue::as_bool) == Some(false)
            && matches!(
                string_field(&value, "materialize_to").as_deref(),
                Some(RETAINED | ".ait-external/ait-runner/.ait-external/ait-core")
            )
            && pin == declared.snapshot
            && declared.version.as_ref().is_none_or(|v| v == &version)
            && valid_sha256_lower(&required_string_field(&value, "source_manifest_hash")?)
            && valid_u64_decimal(&required_string_field(
                &value,
                "source_snapshot_created_at",
            )?),
        "provenance owner, identity or source boundary differs",
    )?;
    Ok(value)
}

struct ExecutableModes {
    #[cfg(windows)]
    root: PathBuf,
    #[cfg(windows)]
    entries: BTreeMap<String, bool>,
}

impl ExecutableModes {
    #[cfg(unix)]
    fn new(_root: &Path) -> Result<Self, String> {
        Ok(Self {})
    }

    #[cfg(windows)]
    fn new(root: &Path) -> Result<Self, String> {
        // NTFS does not preserve the exported Unix execute bit. The Native
        // public-source verifier uses the same exact checkout's index modes.
        let run = |args: &[&str]| -> Result<Vec<u8>, String> {
            let output = Command::new("git")
                .args(["--no-replace-objects", "--literal-pathspecs", "-C"])
                .arg(root)
                .args(args)
                .output()
                .map_err(io_error)?;
            require(
                output.status.success(),
                "public Git executable modes are unavailable",
            )?;
            Ok(output.stdout)
        };
        let top = String::from_utf8(run(&["rev-parse", "--show-toplevel"])?)
            .map_err(|e| e.to_string())?;
        require(
            Path::new(top.trim()).canonicalize().map_err(io_error)?
                == root.canonicalize().map_err(io_error)?,
            "executable modes require the exact public Git checkout",
        )?;
        let raw = run(&[
            "ls-files",
            "--stage",
            "-z",
            "--",
            "ait-core",
            "ait-runner/.ait-external",
            "ait-runner/source-cache.evidence.json",
        ])?;
        let mut entries = BTreeMap::new();
        for row in raw.split(|byte| *byte == 0).filter(|row| !row.is_empty()) {
            let row = std::str::from_utf8(row).map_err(|e| e.to_string())?;
            let (header, path) = row
                .split_once('\t')
                .ok_or("Invalid public dependency index entry")?;
            let fields = header.split_whitespace().collect::<Vec<_>>();
            require(
                fields.len() == 3 && fields[2] == "0" && matches!(fields[0], "100644" | "100755"),
                "public dependency index contains an invalid mode or conflict",
            )?;
            family_relative_path(path, CONTEXT)?;
            require(
                entries
                    .insert(path.to_string(), fields[0] == "100755")
                    .is_none(),
                "duplicate public dependency index path",
            )?;
        }
        Ok(Self {
            root: root.to_path_buf(),
            entries,
        })
    }

    #[cfg(unix)]
    fn executable(&self, _path: &Path, metadata: &fs::Metadata) -> Result<bool, String> {
        use std::os::unix::fs::PermissionsExt;
        Ok(metadata.permissions().mode() & 0o100 != 0)
    }

    #[cfg(windows)]
    fn executable(&self, path: &Path, _metadata: &fs::Metadata) -> Result<bool, String> {
        let relative = receipt_relative_path(&self.root, path)?;
        self.entries
            .get(&relative)
            .copied()
            .ok_or_else(|| format!("{CONTEXT}: no public Git mode for {relative}."))
    }
}

fn tree_digest(root: &Path, modes: &ExecutableModes) -> Result<String, String> {
    fn walk(
        root: &Path,
        directory: &Path,
        depth: usize,
        count: &mut usize,
        rows: &mut BTreeMap<String, String>,
        modes: &ExecutableModes,
    ) -> Result<(), String> {
        require(depth <= 64, "source tree exceeds verification bounds")?;
        for entry in fs::read_dir(directory).map_err(io_error)? {
            *count += 1;
            require(*count <= 100_000, "source tree exceeds verification bounds")?;
            let path = entry.map_err(io_error)?.path();
            let metadata = fs::symlink_metadata(&path).map_err(io_error)?;
            require(
                !metadata.file_type().is_symlink(),
                "source tree contains a symbolic link",
            )?;
            let relative = receipt_relative_path(root, &path)?;
            if relative == CACHE {
                continue;
            }
            let name = path
                .file_name()
                .and_then(OsStr::to_str)
                .ok_or("Runner source path is not UTF-8")?;
            require(
                ![
                    ".ait",
                    ".ait-external",
                    ".ait-runtime",
                    ".ait-worktree-links",
                    ".git",
                    ".ait-external-marker.json",
                    ".gitmodules",
                ]
                .contains(&name),
                "source tree contains operational state",
            )?;
            if metadata.is_dir() {
                walk(root, &path, depth + 1, count, rows, modes)?;
            } else {
                require(metadata.is_file(), "source tree contains a special file")?;
                let (size, hash) = hash_regular_file(&path, CONTEXT)?;
                let executable = u8::from(modes.executable(&path, &metadata)?);
                rows.insert(
                    relative.clone(),
                    format!("{size}\t{hash}\t{executable}\t{relative}\n"),
                );
            }
        }
        Ok(())
    }
    real_directory(root)?;
    let mut rows = BTreeMap::new();
    walk(root, root, 0, &mut 0, &mut rows, modes)?;
    let mut hash = Sha256::new();
    for row in rows.values() {
        hash.update(row.as_bytes());
    }
    Ok(format!("{:x}", hash.finalize()))
}

fn validate_build_layout(main: &Path, source: &Path) -> Result<(), String> {
    fn retired(root: &Path) -> Result<bool, String> {
        let path = root.join("rust/Cargo.lock");
        let lock = match fs::symlink_metadata(&path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(io_error(error)),
            Ok(_) => Some(read_toml(&path)?),
        };
        let names = lock
            .as_ref()
            .and_then(|lock| lock.get("package").and_then(toml::Value::as_array))
            .into_iter()
            .flatten()
            .filter_map(|package| package.get("name").and_then(toml::Value::as_str))
            .collect::<BTreeSet<_>>();
        let count = ["ait-agent-core", "ait-agent-worker"]
            .into_iter()
            .filter(|name| names.contains(name))
            .count();
        require(
            count != 1,
            "Core Cargo lock contains a partial retired agent build",
        )?;
        if count == 0 {
            for path in [
                "rust/crates/ait-agent-core",
                "rust/crates/ait-agent-worker",
                "rust/crates/ait-cli/src/bin/ait-agent.rs",
                "rust/crates/ait-cli/src/agent_surface",
                "rust/crates/ait-cli/tests/agent_cli.rs",
            ] {
                absent(&root.join(path))?;
            }
        }
        Ok(count == 2)
    }
    let cargo = read_toml(&source.join("rust/crates/ait-core/Cargo.toml"))?;
    require(
        cargo
            .get("package")
            .and_then(|p| p.get("name"))
            .and_then(toml::Value::as_str)
            == Some("ait-core"),
        "Cargo dependency does not name the Core package",
    )?;
    if !retired(main)? {
        require(!retired(source)?, "source retains retired agent packages")?;
    }
    Ok(())
}

struct DependencyRecord {
    layout: String,
    content: String,
    receipt_digest: String,
}

fn dependency_record(mapping: &JsonValue) -> Result<Option<DependencyRecord>, String> {
    let Some(row) = mapping["subtrees"].as_array().and_then(|rows| {
        rows.iter()
            .find(|row| row["source_repository"] == "ait-runner")
    }) else {
        return Ok(None);
    };
    // The optional record was not emitted in historical source mappings. Their
    // existing receipt-bound admission remains unchanged.
    let Some(record) = row.get("core_dependency") else {
        return Ok(None);
    };
    let object = family_object(record, CONTEXT)?;
    family_known_fields(
        object,
        &["layout", "content_sha256", "source_cache_evidence_sha256"],
        CONTEXT,
    )?;
    let layout = required_string_field(record, "layout")?;
    let content = required_string_field(record, "content_sha256")?;
    let receipt_digest = required_string_field(record, "source_cache_evidence_sha256")?;
    require(
        matches!(layout.as_str(), "shared" | "retained")
            && valid_sha256_lower(&content)
            && valid_sha256_lower(&receipt_digest),
        "invalid layout or lowercase SHA-256",
    )?;
    Ok(Some(DependencyRecord {
        layout,
        content,
        receipt_digest,
    }))
}

// A pinned published receipt archive contains the mapping, not a second source
// checkout. Validate its metadata here; live source admission verifies bytes below.
pub(super) fn validate_mapping(mapping: &JsonValue) -> Result<(), String> {
    dependency_record(mapping).map(|_| ())
}

pub(super) fn validate(
    root: &Path,
    mapping: &JsonValue,
    subtrees: &BTreeMap<String, PublicGitSubtreeAuthority>,
) -> Result<(), String> {
    let Some(DependencyRecord {
        layout,
        content,
        receipt_digest,
    }) = dependency_record(mapping)?
    else {
        return Ok(());
    };
    let runner = root.join("ait-runner");
    real_directory(&runner)?;
    let main = root.join("ait-core");
    real_directory(&main)?;
    let shared = layout == "shared";
    let source = if shared {
        main.clone()
    } else {
        runner.join(RETAINED)
    };
    let receipt = if shared {
        runner.join(CACHE)
    } else {
        source.join(CACHE)
    };
    if shared {
        absent(&runner.join(".ait-external"))?;
        absent(&main.join(CACHE))?;
    } else {
        let container = runner.join(".ait-external");
        real_directory(&container)?;
        let entries = fs::read_dir(&container)
            .map_err(io_error)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(io_error)?;
        require(
            entries.len() == 1 && entries[0].file_name() == "ait-core",
            "dependency container contains undeclared content",
        )?;
        absent(&runner.join(CACHE))?;
    }
    real_directory(&source)?;
    let declared = declaration(&runner)?;
    let cargo = read_toml(&runner.join("Cargo.toml"))?;
    let cargo_path = cargo
        .get("dependencies")
        .and_then(|d| d.get("ait-core"))
        .and_then(|d| d.get("path"))
        .and_then(toml::Value::as_str);
    require(
        cargo_path == Some(if shared { SHARED_CARGO } else { RETAINED_CARGO }),
        "Cargo path differs from recorded layout",
    )?;
    let bytes = read_bounded_file(&receipt, MAX_DOSSIER_BYTES, CONTEXT)?;
    require(
        sha256_hex(&bytes) == receipt_digest,
        "provenance SHA-256 differs",
    )?;
    let evidence = evidence(&bytes, &declared)?;
    let modes = ExecutableModes::new(root)?;
    require(
        !modes.executable(&receipt, &fs::symlink_metadata(&receipt).map_err(io_error)?)?,
        "provenance must not be executable",
    )?;
    let top = subtrees
        .get("ait-core")
        .ok_or("Runner dependency requires a selected Core subtree")?;
    if shared || declared.snapshot == top.source_snapshot {
        require(
            declared.snapshot == top.source_snapshot
                && top.path == "ait-core"
                && string_field(&evidence, "source_manifest_hash").as_deref()
                    == Some(top.source_manifest_hash.as_str())
                && string_field(&evidence, "source_snapshot_created_at").as_deref()
                    == Some(top.source_snapshot_created_at.as_str()),
            "provenance differs from the selected Core identity",
        )?;
    }
    require(
        tree_digest(&source, &modes)? == content,
        "source bytes or executable modes differ",
    )?;
    validate_build_layout(&main, &source)
}

#[cfg(test)]
mod tests;
