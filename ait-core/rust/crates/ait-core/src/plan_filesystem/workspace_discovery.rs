use super::*;

pub fn list_visible_workspace_paths(
    repo_root: &str,
    ignore_rules_text: Option<&str>,
    runtime_root: Option<&str>,
) -> Result<Vec<String>, PlanFilesystemError> {
    Ok(list_visible_workspace_entries(repo_root, ignore_rules_text, runtime_root)?.files)
}

pub fn list_visible_workspace_entries(
    repo_root: &str,
    ignore_rules_text: Option<&str>,
    runtime_root: Option<&str>,
) -> Result<VisibleWorkspaceEntries, PlanFilesystemError> {
    list_workspace_entries_impl(repo_root, ignore_rules_text, runtime_root, false)
}

fn list_workspace_entries_impl(
    repo_root: &str,
    ignore_rules_text: Option<&str>,
    runtime_root: Option<&str>,
    validate_code_names: bool,
) -> Result<VisibleWorkspaceEntries, PlanFilesystemError> {
    let root = canonical_root(repo_root)?;
    let rules = load_workspace_ignore_rules(&root, ignore_rules_text)?;
    let runtime_root = runtime_root
        .map(|value| normalized_runtime_root(&root, value))
        .transpose()?;
    let operational_external_roots = {
        let _range =
            crate::perfetto_range!("ait.core.workspace_discovery.external_projection_roots");
        operational_external_materialization_roots_for_root(&root)
    };
    let projected_external_roots = operational_external_roots
        .iter()
        .map(PathBuf::from)
        .collect::<Vec<_>>();
    let mut output = VisibleWorkspaceEntries {
        files: Vec::new(),
        file_metadata: BTreeMap::new(),
        directories: vec![String::new()],
        operational_external_roots,
    };
    {
        let _range = crate::perfetto_range!("ait.core.workspace_discovery.physical_walk");
        walk_visible_entries(
            &root,
            &root,
            &rules,
            runtime_root.as_deref(),
            &projected_external_roots,
            validate_code_names,
            &mut output,
        )?;
    }
    output.files.sort();
    output.directories.sort();
    output.directories.dedup();
    output.operational_external_roots.sort();
    output.operational_external_roots.dedup();
    Ok(output)
}

/// Ignore rules select new files; they do not delete entries already tracked by
/// the baseline. Probe only the supplied tracked paths inside ignored trees.
pub fn list_workspace_entries_with_tracked_paths(
    repo_root: &str,
    ignore_rules_text: Option<&str>,
    runtime_root: Option<&str>,
    tracked_paths: &[String],
) -> Result<VisibleWorkspaceEntries, PlanFilesystemError> {
    let root = canonical_root(repo_root)?;
    let mut output = list_workspace_entries_impl(repo_root, ignore_rules_text, runtime_root, true)?;
    let runtime_root = runtime_root
        .map(|value| normalized_runtime_root(&root, value))
        .transpose()?;
    let projected_roots = output
        .operational_external_roots
        .iter()
        .map(PathBuf::from)
        .collect::<Vec<_>>();
    for tracked in tracked_paths {
        if output.file_metadata.contains_key(tracked) {
            continue;
        }
        let rel = Path::new(tracked);
        if rel.as_os_str().is_empty()
            || rel.components().any(|c| !matches!(c, Component::Normal(_)))
        {
            return Err(PlanFilesystemError::Invalid(format!(
                "Invalid tracked workspace path: {tracked}"
            )));
        }
        if rel.components().any(|c| {
            IGNORED_DIRS
                .iter()
                .any(|name| c.as_os_str() == OsStr::new(name))
        }) || rel.file_name().is_some_and(|name| {
            IGNORED_FILES
                .iter()
                .any(|ignored| name == OsStr::new(ignored))
        }) || path_is_under_projected_root(rel, &projected_roots)
        {
            continue;
        }
        let path = root.join(rel);
        if runtime_root
            .as_ref()
            .is_some_and(|runtime| path.starts_with(runtime))
        {
            continue;
        }
        // A tracked descendant must not cause us to follow a directory symlink
        // that the ordinary workspace walk would not enter.
        let mut parents = rel
            .ancestors()
            .skip(1)
            .filter(|parent| !parent.as_os_str().is_empty())
            .collect::<Vec<_>>();
        parents.reverse();
        let mut enterable = true;
        for ancestor in parents {
            match fs::symlink_metadata(root.join(ancestor)) {
                Ok(metadata) if metadata.is_dir() => {}
                Ok(_) => {
                    enterable = false;
                    break;
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    enterable = false;
                    break;
                }
                Err(error) => {
                    return Err(io_error_for_path(
                        "inspect tracked workspace ancestor",
                        &root.join(ancestor),
                        error,
                    ))
                }
            }
        }
        if !enterable {
            continue;
        }
        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => {
                return Err(io_error_for_path(
                    "inspect tracked workspace entry",
                    &path,
                    error,
                ))
            }
        };
        reject_unsupported_workspace_entry(&path, &metadata)?;
        if !(metadata.is_file() || metadata.file_type().is_symlink())
            || is_generated_worktree_cargo_config(&root, rel, &path)
        {
            continue;
        }
        output.file_metadata.insert(
            tracked.clone(),
            visible_workspace_file_metadata_from_metadata(&metadata),
        );
        output.files.push(tracked.clone());
    }
    output.files.sort();
    output.files.dedup();
    Ok(output)
}

pub fn operational_external_materialization_roots(
    repo_root: &str,
) -> Result<Vec<String>, PlanFilesystemError> {
    let root = canonical_root(repo_root)?;
    Ok(operational_external_materialization_roots_for_root(&root))
}

pub fn list_visible_markdown_artifact_paths(
    repo_root: &str,
    ignore_rules_text: Option<&str>,
    runtime_root: Option<&str>,
) -> Result<Vec<String>, PlanFilesystemError> {
    let visible = list_visible_workspace_paths(repo_root, ignore_rules_text, runtime_root)?;
    Ok(visible
        .into_iter()
        .filter(|path| is_markdown_artifact_path(path))
        .collect())
}

pub(super) fn workspace_relative_string(
    root: &Path,
    path: &Path,
) -> Result<String, PlanFilesystemError> {
    let normalized = lexical_normalize(path);
    let rel = normalized
        .strip_prefix(root)
        .map_err(|_| {
            PlanFilesystemError::Invalid(format!(
                "Workspace entry escaped repository root: {}",
                path.display()
            ))
        })?
        .to_path_buf();
    let text = rel.to_str().ok_or_else(|| {
        PlanFilesystemError::Invalid(format!("Workspace filename is not valid UTF-8: {path:?}"))
    })?;
    Ok(text.replace('\\', "/"))
}

fn reject_unsupported_workspace_entry(
    path: &Path,
    metadata: &fs::Metadata,
) -> Result<(), PlanFilesystemError> {
    let kind = metadata.file_type();
    if kind.is_file() || kind.is_dir() || kind.is_symlink() {
        return Ok(());
    }
    #[cfg(unix)]
    let description = {
        use std::os::unix::fs::FileTypeExt;
        if kind.is_fifo() {
            "FIFO"
        } else if kind.is_socket() {
            "socket"
        } else if kind.is_block_device() {
            "block device"
        } else if kind.is_char_device() {
            "character device"
        } else {
            "unknown"
        }
    };
    #[cfg(not(unix))]
    let description = "unknown";
    Err(PlanFilesystemError::Invalid(format!(
        "Unsupported workspace entry type ({description}): {path:?}"
    )))
}

fn validate_workspace_tree_names(path: &Path, rel: &Path) -> Result<(), PlanFilesystemError> {
    if rel.to_str().is_none() {
        return Err(PlanFilesystemError::Invalid(format!(
            "Workspace filename is not valid UTF-8: {path:?}"
        )));
    }
    for component in rel.components() {
        if let Component::Normal(name) = component {
            let name = name.to_str().expect("relative path is valid UTF-8");
            if name.len() > u8::MAX as usize || name.contains('\\') {
                return Err(PlanFilesystemError::Invalid(format!(
                    "Workspace filename cannot be represented as a Tree name: {path:?}"
                )));
            }
        }
    }
    Ok(())
}

pub(super) fn operational_external_materialization_roots_for_root(root: &Path) -> Vec<String> {
    let repo_name = root
        .file_name()
        .and_then(OsStr::to_str)
        .unwrap_or("repo")
        .to_string();
    let Ok(mut roots) = inspect_operational_external_projection_roots(root, repo_name) else {
        return Vec::new();
    };
    roots = roots
        .into_iter()
        .filter_map(|materialize_to| normalized_external_projection_root(root, &materialize_to))
        .collect::<Vec<_>>();
    roots.sort();
    roots.dedup();
    roots
}

pub(super) fn normalized_external_projection_root(
    root: &Path,
    materialize_to: &str,
) -> Option<String> {
    let normalized = lexical_normalize(&root.join(materialize_to));
    if normalized == *root || !normalized.starts_with(root) {
        return None;
    }
    let rel = normalized.strip_prefix(root).ok()?;
    let text = rel.to_string_lossy().replace('\\', "/");
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

pub(super) fn path_is_under_projected_root(path: &Path, projected_roots: &[PathBuf]) -> bool {
    projected_roots
        .iter()
        .any(|root| path == root || path.starts_with(root))
}

pub(super) fn walk_visible_entries(
    root: &Path,
    dir: &Path,
    rules: &[WorkspaceIgnoreRule],
    runtime_root: Option<&Path>,
    projected_external_roots: &[PathBuf],
    validate_code_names: bool,
    output: &mut VisibleWorkspaceEntries,
) -> Result<(), PlanFilesystemError> {
    let mut entries: Vec<_> = fs::read_dir(dir)
        .map_err(|err| io_error_for_path("scan workspace", dir, err))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| io_error_for_path("scan workspace", dir, err))?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        let file_name = entry.file_name();
        let metadata = fs::symlink_metadata(&path)
            .map_err(|err| io_error_for_path("inspect workspace entry", &path, err))?;
        let is_dir = metadata.file_type().is_dir();
        let is_symlink = metadata.file_type().is_symlink();
        if IGNORED_DIRS
            .iter()
            .any(|value| OsStr::new(value) == file_name)
        {
            continue;
        }
        if is_dir {
            if is_symlink {
                continue;
            }
            if let Some(runtime_root) = runtime_root {
                let normalized = lexical_normalize(&path);
                if normalized.starts_with(runtime_root) {
                    continue;
                }
            }
            let rel = lexical_normalize(&path)
                .strip_prefix(root)
                .map_err(|_| {
                    PlanFilesystemError::Invalid(format!(
                        "Workspace entry escaped repository root: {}",
                        path.display()
                    ))
                })?
                .to_path_buf();
            if path_is_under_projected_root(&rel, projected_external_roots) {
                continue;
            }
            let relative_text = workspace_relative_string(root, &path)?;
            let ignored_dir = workspace_path_is_ignored_for_rules_with_kind(&rel, rules, true);
            if ignored_dir && !ignored_directory_may_contain_negated_match(&rel, rules) {
                continue;
            }
            if !ignored_dir {
                output.directories.push(relative_text);
            }
            walk_visible_entries(
                root,
                &path,
                rules,
                runtime_root,
                projected_external_roots,
                validate_code_names,
                output,
            )?;
            continue;
        }
        if IGNORED_FILES
            .iter()
            .any(|value| OsStr::new(value) == file_name)
        {
            continue;
        }
        let normalized = lexical_normalize(&path);
        if let Some(runtime_root) = runtime_root {
            if normalized.starts_with(runtime_root) {
                continue;
            }
        }
        let rel = normalized
            .strip_prefix(root)
            .map_err(|_| {
                PlanFilesystemError::Invalid(format!(
                    "Workspace entry escaped repository root: {}",
                    path.display()
                ))
            })?
            .to_path_buf();
        if path_is_under_projected_root(&rel, projected_external_roots) {
            continue;
        }
        let relative_text = workspace_relative_string(root, &path)?;
        if workspace_path_is_ignored_for_rules(&rel, rules) {
            continue;
        }
        reject_unsupported_workspace_entry(&path, &metadata)?;
        if is_generated_worktree_cargo_config(root, &rel, &path) {
            continue;
        }
        let rel = relative_text;
        // Plan paths retain their existing physical-name and retention guards.
        // Apply Tree-name restrictions only to files entering code capture.
        if validate_code_names && !is_lineage_only_markdown_artifact_path(&rel) {
            let native_relative = path.strip_prefix(root).map_err(|_| {
                PlanFilesystemError::Invalid(format!(
                    "Workspace entry escaped repository root: {path:?}"
                ))
            })?;
            validate_workspace_tree_names(&path, native_relative)?;
        }
        output.file_metadata.insert(
            rel.clone(),
            visible_workspace_file_metadata_from_metadata(&metadata),
        );
        output.files.push(rel);
    }
    Ok(())
}

#[cfg(unix)]
fn visible_workspace_file_metadata_from_metadata(
    metadata: &fs::Metadata,
) -> VisibleWorkspaceFileMetadata {
    use std::os::unix::fs::MetadataExt;

    VisibleWorkspaceFileMetadata {
        file_kind: if metadata.file_type().is_symlink() {
            "symlink"
        } else if metadata.is_file() {
            "file"
        } else {
            "other"
        }
        .to_string(),
        size_bytes: metadata.len(),
        mode_bits: metadata.mode(),
        modified_ns: unix_time_parts_ns(metadata.mtime(), metadata.mtime_nsec()),
        changed_ns: unix_time_parts_ns(metadata.ctime(), metadata.ctime_nsec()),
        device_id: metadata.dev(),
        file_id: metadata.ino(),
    }
}

#[cfg(not(unix))]
fn visible_workspace_file_metadata_from_metadata(
    metadata: &fs::Metadata,
) -> VisibleWorkspaceFileMetadata {
    VisibleWorkspaceFileMetadata {
        file_kind: if metadata.file_type().is_symlink() {
            "symlink"
        } else if metadata.is_file() {
            "file"
        } else {
            "other"
        }
        .to_string(),
        size_bytes: metadata.len(),
        mode_bits: if metadata.permissions().readonly() {
            0o444
        } else {
            0o644
        },
        modified_ns: metadata
            .modified()
            .ok()
            .and_then(|value| value.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|duration| duration.as_nanos().min(u64::MAX as u128) as u64)
            .unwrap_or_default(),
        changed_ns: 0,
        device_id: 0,
        file_id: 0,
    }
}

#[cfg(unix)]
fn unix_time_parts_ns(seconds: i64, nanos: i64) -> u64 {
    if seconds < 0 || nanos < 0 {
        return 0;
    }
    (seconds as u64)
        .saturating_mul(1_000_000_000)
        .saturating_add(nanos as u64)
}

pub(super) fn worktree_cargo_target_dir(root: &Path) -> PathBuf {
    let ait_dir = root.join(".ait");
    let shared_ait_dir = fs::canonicalize(&ait_dir).unwrap_or(ait_dir);
    let target_root = lexical_normalize(&shared_ait_dir.join(SHARED_CARGO_TARGET_DIRNAME));
    if let Some(name) = managed_worktree_name(root) {
        return target_root
            .join(MANAGED_WORKTREE_CARGO_TARGET_DIRNAME)
            .join(name);
    }
    target_root
}

pub(super) fn worktree_cargo_build_dir(root: &Path) -> PathBuf {
    let ait_dir = root.join(".ait");
    let shared_ait_dir = fs::canonicalize(&ait_dir).unwrap_or(ait_dir);
    let build_root = lexical_normalize(&shared_ait_dir.join(SHARED_CARGO_BUILD_DIRNAME));
    let build_root = fs::canonicalize(&build_root).unwrap_or(build_root);
    if let Some(name) = managed_worktree_name(root) {
        return build_root
            .join(MANAGED_WORKTREE_CARGO_BUILD_DIRNAME)
            .join(name);
    }
    build_root.join(CANONICAL_CARGO_BUILD_DIRNAME)
}

// Capture recognizes both placements regardless of today's RAM capacity. The
// exact current Task namespace is required for logical and resolved roots.
fn task_cargo_build_projection_dirs(root: &Path) -> Vec<PathBuf> {
    let Some(name) = managed_worktree_name(root) else {
        return Vec::new();
    };
    let ait = root.join(".ait");
    let shared = fs::canonicalize(&ait).unwrap_or(ait);
    let primary = lexical_normalize(&shared.join(SHARED_CARGO_BUILD_DIRNAME));
    // Only the primary root has a managed RAM symlink. SSD storage is a
    // physical sibling; an arbitrary SSD symlink target is not a projection.
    let resolved = fs::canonicalize(&primary).unwrap_or_else(|_| primary.clone());
    let mut paths = Vec::new();
    for base in [primary, resolved, shared.join("cargo-build-ssd")] {
        let path = base.join(MANAGED_WORKTREE_CARGO_BUILD_DIRNAME).join(&name);
        if !paths.contains(&path) {
            paths.push(path);
        }
    }
    paths
}

fn managed_worktree_name(root: &Path) -> Option<String> {
    let contents = fs::read_to_string(root.join(WORKTREE_CONFIG_NAME)).ok()?;
    let payload = JsonCodec::parse_value(&contents, "worktree marker").ok()?;
    let name = payload.get("worktree_name")?.as_str()?.trim();
    if name.is_empty() || matches!(name, "." | "..") || name.contains('/') || name.contains('\\') {
        return None;
    }
    Some(name.to_string())
}

pub(super) fn encoded_cargo_path(path: &Path) -> String {
    JsonCodec::encode_value(
        &JsonValue::String(path.to_string_lossy().to_string()),
        JsonEncodeOptions::compact(),
    )
    .unwrap_or_else(|_| format!("\"{}\"", path.display()))
}

pub(super) fn generated_worktree_cargo_config_text(root: &Path) -> String {
    let target_dir = worktree_cargo_target_dir(root);
    let build_dir = worktree_cargo_build_dir(root);
    format!(
        "{GENERATED_CARGO_CONFIG_HEADER}\n[build]\ntarget-dir = {}\nbuild-dir = {}\n",
        encoded_cargo_path(&target_dir),
        encoded_cargo_path(&build_dir),
    )
}

fn matches_generated_worktree_cargo_config_text(root: &Path, contents: &str) -> bool {
    if contents == generated_worktree_cargo_config_text(root) {
        return true;
    }
    let lines = contents.lines().collect::<Vec<_>>();
    if lines.len() < 3
        || ![
            GENERATED_CARGO_CONFIG_HEADER,
            SHARED_FINAL_ARTIFACT_GENERATED_CARGO_CONFIG_HEADER,
            REPOSITORY_SHARED_GENERATED_CARGO_CONFIG_HEADER,
            WORKTREE_LOCAL_GENERATED_CARGO_CONFIG_HEADER,
            LEGACY_GENERATED_CARGO_CONFIG_HEADER,
        ]
        .contains(&lines[0])
        || lines[1] != "[build]"
    {
        return false;
    }
    let trailing_section_start = lines
        .iter()
        .enumerate()
        .skip(2)
        .find_map(|(index, line)| {
            let trimmed = line.trim();
            (trimmed.starts_with('[') && trimmed.ends_with(']')).then_some(index)
        })
        .unwrap_or(lines.len());
    let mut build_section_end = trailing_section_start;
    while build_section_end > 2 && lines[build_section_end - 1].trim().is_empty() {
        build_section_end -= 1;
    }

    let target_dir = worktree_cargo_target_dir(root);
    let ait_dir = root.join(".ait");
    let shared_ait_dir = fs::canonicalize(&ait_dir).unwrap_or(ait_dir);
    let repository_shared_target_dir =
        lexical_normalize(&shared_ait_dir.join(SHARED_CARGO_TARGET_DIRNAME));
    let target_lines = [
        format!("target-dir = {}", encoded_cargo_path(&target_dir)),
        format!(
            "target-dir = {}",
            encoded_cargo_path(&repository_shared_target_dir)
        ),
        format!("target-dir = \".ait/{SHARED_CARGO_TARGET_DIRNAME}\""),
    ];
    let repository_shared_build_dir = {
        let candidate = shared_ait_dir.join(SHARED_CARGO_BUILD_DIRNAME);
        fs::canonicalize(&candidate).unwrap_or(candidate)
    };
    let repository_canonical_build_dir =
        repository_shared_build_dir.join(CANONICAL_CARGO_BUILD_DIRNAME);
    let mut build_lines = vec![
        format!(
            "build-dir = {}",
            encoded_cargo_path(&worktree_cargo_build_dir(root))
        ),
        format!(
            "build-dir = {}",
            encoded_cargo_path(&repository_shared_build_dir)
        ),
        format!(
            "build-dir = {}",
            encoded_cargo_path(&lexical_normalize(&root.join("rust/target")))
        ),
        format!(
            "build-dir = {}",
            encoded_cargo_path(&lexical_normalize(&root.join("target")))
        ),
        format!("build-dir = \".ait/{SHARED_CARGO_BUILD_DIRNAME}\""),
        format!(
            "build-dir = \".ait/{SHARED_CARGO_BUILD_DIRNAME}/{CANONICAL_CARGO_BUILD_DIRNAME}\""
        ),
        format!(
            "build-dir = {}",
            encoded_cargo_path(&repository_canonical_build_dir)
        ),
        format!(
            "build-dir = \".ait/{SHARED_CARGO_BUILD_DIRNAME}/workspaces/{CARGO_WORKSPACE_PATH_HASH_TEMPLATE}\""
        ),
        "build-dir = \"rust/target\"".to_string(),
        "build-dir = \"target\"".to_string(),
    ];
    for path in task_cargo_build_projection_dirs(root) {
        let line = format!("build-dir = {}", encoded_cargo_path(&path));
        if !build_lines.contains(&line) {
            build_lines.push(line);
        }
    }
    let body = &lines[2..build_section_end];
    if body
        .iter()
        .filter(|line| target_lines.iter().any(|candidate| candidate == **line))
        .count()
        != 1
        || body
            .iter()
            .filter(|line| build_lines.iter().any(|candidate| candidate == **line))
            .count()
            > 1
    {
        return false;
    }
    let non_paths = body
        .iter()
        .filter(|line| {
            !target_lines.iter().any(|candidate| candidate == **line)
                && !build_lines.iter().any(|candidate| candidate == **line)
        })
        .collect::<Vec<_>>();
    if non_paths.len() > 1 {
        return false;
    }
    non_paths.first().is_none_or(|line| {
        line.split_once('=').is_some_and(|(key, value)| {
            key.trim() == "jobs"
                && !value.trim().is_empty()
                && value.trim().chars().all(|ch| ch.is_ascii_digit())
        })
    })
}

pub(crate) fn is_generated_worktree_cargo_config(root: &Path, rel: &Path, path: &Path) -> bool {
    is_generated_worktree_cargo_config_with_file_io_store(&FilesystemFileIoStore, root, rel, path)
}

pub(super) fn is_generated_worktree_cargo_config_with_file_io_store<S>(
    store: &S,
    root: &Path,
    rel: &Path,
    path: &Path,
) -> bool
where
    S: FileIoStore + ?Sized,
{
    if !store.path_exists(&root.join(WORKTREE_CONFIG_NAME)) {
        return false;
    }
    if rel.to_string_lossy().replace('\\', "/") != WORKTREE_CARGO_CONFIG_RELATIVE_PATH {
        return false;
    }
    let Ok(contents) = store.read_to_string(path) else {
        return false;
    };
    matches_generated_worktree_cargo_config_text(root, &contents)
}
