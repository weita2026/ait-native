//! Retain authored Markdown that ordinary code snapshots intentionally exclude.
use super::*;
use crate::primitives::workspace::plan_markdown_head_groups;
use ait_core::object_diff::artifact_blob_id;
use ait_core::plan_filesystem::{list_visible_markdown_artifact_paths, PlanFilesystemError};

pub(in crate::primitives) fn guard_uncollected_markdown(
    repo: &RepoRuntime,
    workspace: &Path,
    operation: &str,
) -> Result<(), String> {
    let paths = uncollected_markdown_paths(repo, workspace, operation)?;
    if paths.is_empty() {
        return Ok(());
    }
    let listed = paths
        .iter()
        .map(|path| format!("{path:?}"))
        .collect::<Vec<_>>()
        .join(", ");
    Err(format!(
        "Refusing {operation}: uncollected Markdown would be lost: {listed}. The worktree is retained. Preserve these files outside the worktree or run `ait plan sync <path> --local` for each listed file before retrying."
    ))
}

fn uncollected_markdown_paths(
    repo: &RepoRuntime,
    workspace: &Path,
    operation: &str,
) -> Result<Vec<String>, String> {
    let workspace = match workspace.canonicalize() {
        Ok(workspace) => workspace,
        // Closeout may resume after the physical checkout was already removed.
        // No remaining Markdown content can be discarded in that phase.
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => {
            return Err(format!(
                "Cannot inspect Markdown before removing {}: {error}",
                workspace.display()
            ))
        }
    };
    let root = repo
        .authoritative_repo_root()
        .canonicalize()
        .map_err(|error| error.to_string())?;
    if workspace == root {
        return Ok(Vec::new());
    }
    let heads = plan_markdown_head_groups(repo)?;
    let mut paths = list_visible_markdown_artifact_paths(&workspace.to_string_lossy(), None, None)
        .map_err(|error| match error {
            PlanFilesystemError::Invalid(message)
            | PlanFilesystemError::NotFound(message)
            | PlanFilesystemError::MissingEntry(message)
            | PlanFilesystemError::Io(message) => message,
        })?
        .into_iter()
        .collect::<BTreeSet<_>>();
    // A later ignore rule cannot hide already Plan-backed authored content.
    paths.extend(heads.keys().cloned());
    guard_physical_markdown_names(&workspace, &paths, operation)?;
    let stores = repo.binary_db_stores::<1>();
    let content = stores.content();
    let blobs = content.blobs();
    let read = blobs.begin_read_txn();
    let mut uncollected = Vec::new();
    for relative in paths {
        let path = workspace.join(&relative);
        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(format!("Cannot inspect Markdown {relative}: {error}")),
        };
        // Deleting a link does not discard its target. In particular docs/
        // resolves outside this worktree and stays canonical.
        if !metadata.is_file() || metadata.file_type().is_symlink() {
            continue;
        }
        let resolved = path
            .canonicalize()
            .map_err(|error| format!("Cannot resolve Markdown {relative}: {error}"))?;
        if !resolved.starts_with(&workspace) {
            continue;
        }
        let bytes = fs::read(&path).map_err(|error| {
            format!("Cannot read Markdown {relative} before worktree removal: {error}")
        })?;
        let canonical = root.join(&relative);
        // Only an independent physical root copy proves retention. A root
        // link back into the worktree would disappear with its target.
        let retained_at_root = canonical.canonicalize().ok().as_ref() == Some(&canonical)
            && fs::symlink_metadata(&canonical).is_ok_and(|metadata| metadata.is_file())
            && fs::read(&canonical).is_ok_and(|root_bytes| root_bytes == bytes);
        if retained_at_root {
            continue;
        }
        let Ok(markdown) = std::str::from_utf8(&bytes) else {
            uncollected.push(relative);
            continue;
        };
        let blob_id = artifact_blob_id(markdown);
        let recorded = heads.get(&relative).is_some_and(|heads| {
            heads
                .iter()
                .any(|head| head.artifact_blob_id.as_deref() == Some(blob_id.as_str()))
        });
        if recorded
            && blobs
                .read_blob_bytes_for_id(&read, &blob_id)
                .map_err(|error| format!("Cannot verify retained Markdown {relative}: {error}"))?
                .as_deref()
                == Some(bytes.as_slice())
        {
            continue;
        }
        uncollected.push(relative);
    }
    Ok(uncollected)
}

// Discovery uses portable Plan paths. Before reopening those strings, verify
// that the selected physical names round-trip without aliasing another path.
// Keep Plan and Snapshot normalization unchanged; unsupported names retain the
// checkout so the author can preserve or rename the actual filesystem entry.
fn guard_physical_markdown_names(
    workspace: &Path,
    paths: &BTreeSet<String>,
    operation: &str,
) -> Result<(), String> {
    // Path::ancestors normalizes dots and repeated separators. Those may be
    // literal filename bytes after portable projection, so keep exact prefixes.
    let mut directories = BTreeSet::new();
    for path in paths {
        let mut remainder = path.as_str();
        while let Some((directory, _)) = remainder.rsplit_once('/') {
            directories.insert(directory.to_string());
            remainder = directory;
        }
    }
    let mut pending = vec![PathBuf::new()];
    let mut unsupported = BTreeSet::new();
    while let Some(directory) = pending.pop() {
        let entries = fs::read_dir(workspace.join(&directory)).map_err(|error| {
            format!("Cannot inspect physical Markdown in {directory:?}: {error}")
        })?;
        for entry in entries {
            let entry = entry.map_err(|error| error.to_string())?;
            let relative = directory.join(entry.file_name());
            let key = relative.to_string_lossy().replace('\\', "/");
            let kind = entry.file_type().map_err(|error| {
                format!("Cannot inspect physical Markdown {relative:?}: {error}")
            })?;
            if kind.is_dir() && directories.contains(&key) {
                pending.push(relative);
            } else if kind.is_file() && paths.contains(&key) && Path::new(&key) != relative {
                unsupported.insert(relative);
            }
        }
    }
    if unsupported.is_empty() {
        return Ok(());
    }
    let listed = unsupported
        .iter()
        .map(|path| format!("{path:?}"))
        .collect::<Vec<_>>()
        .join(", ");
    Err(format!(
        "Refusing {operation}: uncollected Markdown has physical names that cannot be represented losslessly by Plan paths: {listed}. The worktree is retained. Preserve these files outside the worktree or rename them before retrying."
    ))
}
