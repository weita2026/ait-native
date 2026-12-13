use super::{ExternalError, ExternalResult};
use std::fs;
use std::path::{Component, Path, PathBuf};

pub(super) fn require_non_empty(value: &str, field: &str) -> ExternalResult<()> {
    if value.trim().is_empty() {
        return Err(ExternalError::new(format!("{field} must not be empty")));
    }
    Ok(())
}

pub(super) fn validate_optional_metadata(value: Option<&str>, field: &str) -> ExternalResult<()> {
    if let Some(value) = value {
        require_non_empty(value, field)?;
    }
    Ok(())
}

pub(super) fn validate_repo_relative_path(path: &str, field: &str) -> ExternalResult<()> {
    let path = path.trim();
    require_non_empty(path, field)?;
    let parsed = Path::new(path);
    if parsed.is_absolute() {
        return Err(ExternalError::new(format!(
            "{field} must be repository-relative, got absolute path {path:?}"
        )));
    }

    let mut has_normal = false;
    for component in parsed.components() {
        match component {
            Component::Normal(_) => has_normal = true,
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(ExternalError::new(format!(
                    "{field} must not escape the repository, got {path:?}"
                )));
            }
        }
    }

    if !has_normal {
        return Err(ExternalError::new(format!(
            "{field} must contain a repository-relative path component"
        )));
    }

    Ok(())
}

pub(super) struct DestinationErrors {
    pub path: &'static str,
    pub symlink: &'static str,
    pub stat: &'static str,
}

pub(super) fn safe_destination(
    repo_root: &Path,
    materialize_to: &str,
    errors: &DestinationErrors,
) -> ExternalResult<PathBuf> {
    let relative = normalized_relative_path(materialize_to, "materialize_to", errors.path)?;
    let mut destination = repo_root.to_path_buf();
    for component in relative.components() {
        if let Component::Normal(part) = component {
            destination.push(part);
        }
    }
    ensure_existing_ancestors_are_not_symlinks(repo_root, &destination, materialize_to, errors)?;
    Ok(destination)
}

pub(super) fn normalized_relative_path(
    path: &str,
    field: &str,
    path_code: &str,
) -> ExternalResult<PathBuf> {
    let path = path.trim();
    if path.is_empty() {
        return Err(ExternalError::with_code(
            path_code,
            format!("{field} must not be empty"),
        ));
    }
    let parsed = Path::new(path);
    if parsed.is_absolute() {
        return Err(ExternalError::with_code(
            path_code,
            format!("{field} must be repository-relative, got absolute path {path:?}"),
        ));
    }

    let mut normalized = PathBuf::new();
    let mut has_normal = false;
    for component in parsed.components() {
        match component {
            Component::Normal(part) => {
                has_normal = true;
                normalized.push(part);
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(ExternalError::with_code(
                    path_code,
                    format!("{field} must not escape the repository, got {path:?}"),
                ));
            }
        }
    }
    if !has_normal {
        return Err(ExternalError::with_code(
            path_code,
            format!("{field} must contain a repository-relative path component"),
        ));
    }
    Ok(normalized)
}

fn ensure_existing_ancestors_are_not_symlinks(
    repo_root: &Path,
    destination: &Path,
    display_path: &str,
    errors: &DestinationErrors,
) -> ExternalResult<()> {
    let relative = destination.strip_prefix(repo_root).map_err(|_| {
        ExternalError::with_code(
            errors.path,
            format!("external materialization path {display_path:?} is outside the repository"),
        )
    })?;

    let mut cursor = repo_root.to_path_buf();
    for component in relative.components() {
        let Component::Normal(part) = component else {
            continue;
        };
        cursor.push(part);
        match fs::symlink_metadata(&cursor) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Err(ExternalError::with_code(
                    errors.symlink,
                    format!(
                        "external materialization path {display_path:?} crosses symlink {:?}",
                        cursor
                    ),
                ));
            }
            Ok(_) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(err) => {
                return Err(ExternalError::with_code(
                    errors.stat,
                    format!(
                        "failed to inspect external materialization path {display_path:?}: {err}"
                    ),
                ));
            }
        }
    }
    Ok(())
}
