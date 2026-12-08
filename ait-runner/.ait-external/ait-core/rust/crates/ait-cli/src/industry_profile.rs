//! Stable profile identities; the synced repository Markdown owns dispatch.
use crate::runtime::RepoRuntime;
use ait_core::json_support::{json, JsonValue};
use std::{fs, path::Path};

pub(crate) const PROFILES: [&str; 9] = [
    "0_default.md",
    "1_manufacturing.md",
    "2_retail.md",
    "3_software.md",
    "4_finance.md",
    "5_professional-services.md",
    "6_logistics.md",
    "7_media.md",
    "8_research.md",
];
pub(crate) const WORK_ORDER: &str = "docs/company_roles/work-orders.md";

pub(crate) fn profile(id: i64) -> Result<&'static str, String> {
    usize::try_from(id)
        .ok()
        .and_then(|id| PROFILES.get(id).copied())
        .ok_or_else(|| {
            format!(
                "Unknown industry ID {id}; use a stable ID from docs/industries/README.md (0..8)"
            )
        })
}

pub(crate) fn selected(repo: &RepoRuntime) -> Result<i64, String> {
    match repo.config.get("industry") {
        None => Ok(0),
        Some(value) => {
            let id = value.as_i64().ok_or("config.industry must be an integer")?;
            profile(id)?;
            Ok(id)
        }
    }
}

pub(crate) fn prepare(repo: &RepoRuntime, id: i64) -> Result<(), String> {
    profile(id)?;
    crate::agent_teams::deploy_industry_assets(repo)?;
    let paths = PROFILES
        .iter()
        .map(|name| format!("docs/industries/{name}"))
        .chain(
            [
                "docs/industries/README.md",
                "docs/company_roles/README.md",
                WORK_ORDER,
            ]
            .into_iter()
            .map(String::from),
        );
    for path in paths {
        let request = crate::agent_harness::agent_harness_plan_sync_request(repo, &path)?;
        // Native move continuity requires the previous path to be absent during
        // sync. Only our exact compatibility alias is temporarily removed.
        let alias = if let Some(name) = path
            .strip_prefix("docs/industries/")
            .filter(|name| PROFILES.contains(name))
        {
            let legacy = repo
                .authoritative_repo_root()
                .join("docs/industries")
                .join(name.split_once('_').unwrap().1);
            if fs::read_link(&legacy).ok().as_deref() == Some(Path::new(name)) {
                fs::remove_file(&legacy).map_err(|e| e.to_string())?;
                Some((legacy, name.to_string()))
            } else if !legacy.exists() {
                Some((legacy, name.to_string()))
            } else {
                None
            }
        } else {
            None
        };
        let result = ait_core::plan_sync_execution::execute_plan_sync_command_request_json(
            &request.to_string(),
        );
        if let Some((legacy, name)) = alias {
            compatibility_link(Path::new(&name), &legacy)?;
        }
        let result = result?;
        if result["status"] != "ok" {
            return Err(format!(
                "Industry deployment could not sync {path}: {}",
                result["error"]
            ));
        }
    }
    if id != 0 {
        let body = fs::read_to_string(
            repo.authoritative_repo_root()
                .join("docs/industries")
                .join(profile(id)?),
        )
        .map_err(|error| error.to_string())?;
        starter_roles(&body)?;
    }
    Ok(())
}

fn compatibility_link(target: &Path, link: &Path) -> Result<(), String> {
    #[cfg(unix)]
    let result = std::os::unix::fs::symlink(target, link);
    #[cfg(windows)]
    let result = std::os::windows::fs::symlink_file(target, link);
    result.map_err(|error| {
        format!(
            "Cannot preserve legacy industry link {}: {error}",
            link.display()
        )
    })
}

pub(crate) fn summary(repo: &RepoRuntime) -> Result<JsonValue, String> {
    let id = selected(repo)?;
    let path = format!("docs/industries/{}", profile(id)?);
    if id == 0 {
        return Ok(json!({
            "id":0,
            "source":if repo.config.contains_key("industry") {"repo_config"} else {"built_in"},
            "mode":"existing_ait_workflow",
            "profile_path":path,
            "revision":JsonValue::Null,
            "status":"existing_ait_workflow",
            "dispatch":crate::agent_harness::render_effective_workflow_admission(repo,repo.sprint_enabled()),
            "starter_roles":[],
            "work_order_guidance":WORK_ORDER,
        }));
    }
    let stores = repo.binary_db_stores::<1>();
    let plans = stores.plans();
    let read = plans.begin_read_txn();
    let heads = plans
        .list_plans(&read, None, Some(&path))
        .map_err(|e| e.to_string())?;
    if heads.len() > 1 {
        return Err(format!(
            "Industry profile {path} has ambiguous Plan identity"
        ));
    }
    let revision = heads.first().and_then(|head| head.head_revision.as_ref());
    let mut body = None;
    if let Some(revision) = revision {
        let (record, payload) = plans
            .read_plan_revision(&read, revision.revision_index)
            .map_err(|e| e.to_string())?;
        if !record.is_tombstone() {
            let blobs = stores.content().blobs().clone();
            body = blobs
                .read_blob_bytes_for_id(
                    &blobs.begin_read_txn(),
                    &payload.artifact_blob_id_text().map_err(|e| e.to_string())?,
                )
                .map_err(|e| e.to_string())?
                .map(|bytes| String::from_utf8(bytes).map_err(|_| "Industry profile is not UTF-8"))
                .transpose()?;
        }
    }
    let local = fs::read_to_string(repo.authoritative_repo_root().join(&path)).ok();
    let status = match (&body, &local) {
        (Some(effective), Some(local)) if effective == local => "synced",
        (Some(_), _) => "local_changes_pending_sync",
        _ if id == 0 => "existing_ait_workflow",
        _ => "profile_sync_required",
    };
    const DISPATCH_HEADING: &str = "## Dispatch and Audit\n";
    const LEGACY_DISPATCH_HEADING: &str =
        include_str!("../resources/locales/industry-legacy-dispatch.txt");
    let dispatch = body.as_deref().map(|body| {
        let section = body
            .split_once(DISPATCH_HEADING)
            .or_else(|| body.split_once(LEGACY_DISPATCH_HEADING))
            .map(|(_, section)| section.split("\n## ").next().unwrap_or(section))
            .unwrap_or(body);
        section.trim()
    });
    let starter_roles = body
        .as_deref()
        .map(starter_roles)
        .transpose()?
        .unwrap_or_default();
    Ok(json!({
        "id": id,
        "source": if repo.config.contains_key("industry") { "repo_config" } else { "built_in" },
        "mode": if id == 0 { "existing_ait_workflow" } else { "industry" },
        "profile_path": path,
        "revision": revision.map(|revision| revision.revision_index),
        "status": status,
        "dispatch": dispatch,
        "starter_roles": starter_roles,
        "work_order_guidance": WORK_ORDER,
    }))
}

fn starter_roles(body: &str) -> Result<Vec<JsonValue>, String> {
    const MARKER: &str = "Initial deployment:";
    const LEGACY_MARKER: &str = include_str!("../resources/locales/industry-legacy-starter.txt");
    let mut fence = None;
    let lines = body
        .lines()
        .filter(|line| {
            let line = line.trim_start();
            for marker in ["```", "~~~"] {
                if line.starts_with(marker) {
                    if fence == Some(marker) {
                        fence = None;
                    } else if fence.is_none() {
                        fence = Some(marker);
                    }
                    return false;
                }
            }
            fence.is_none()
        })
        .collect::<Vec<_>>();
    let mut starts = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        for marker in [MARKER, LEGACY_MARKER] {
            let mut offset = 0;
            while let Some(pos) = line[offset..].find(marker) {
                starts.push((index, offset + pos));
                offset += pos + marker.len();
            }
        }
    }
    let error = |detail: &str| {
        format!("Industry starter-role declaration is incomplete: {detail}; use one {MARKER} paragraph or section with direct inline links [name](../roles/<ID>_<title>.md)")
    };
    let (start, start_offset) = match starts.as_slice() {
        [] => return Ok(Vec::new()),
        [start] => *start,
        _ => return Err(error("multiple declarations")),
    };
    let section_heading = lines[start].trim_start().starts_with('#');
    let list_item = |line: &str| {
        ["- ", "* ", "+ "]
            .iter()
            .any(|prefix| line.starts_with(prefix))
            || [". ", ") "].iter().any(|separator| {
                line.split_once(separator)
                    .is_some_and(|(number, _)| number.parse::<u32>().is_ok())
            })
    };
    let mut separated = false;
    let mut in_list = false;
    let mut section = vec![&lines[start][start_offset..]];
    for line in &lines[start + 1..] {
        let trimmed = line.trim_start();
        if trimmed.starts_with('#') || trimmed.starts_with('|') {
            break;
        }
        if trimmed.is_empty() {
            separated = true;
            continue;
        }
        let item = list_item(trimmed);
        let continuation = line.len() != trimmed.len();
        if !section_heading && (separated || in_list) && !item && !continuation {
            break;
        }
        section.push(line);
        in_list |= item;
        separated = false;
    }
    if section
        .iter()
        .any(|line| list_item(line.trim_start()) && !line.contains("]("))
    {
        return Err(error(
            "reference-style or unlinked starter bullets are unsupported",
        ));
    }
    let text = section.join("\n");
    let mut result = Vec::new();
    let mut known = std::collections::BTreeMap::new();
    let mut remaining = text.as_str();
    while let Some((prefix, label)) = remaining.split_once('[') {
        if prefix.contains("../roles/") {
            return Err(error(
                "role paths outside direct inline links are unsupported",
            ));
        }
        let (label, destination) = label
            .split_once(']')
            .ok_or_else(|| error("unclosed role link label"))?;
        if label.contains('[') {
            return Err(error("nested role link labels are unsupported"));
        }
        let destination = destination.strip_prefix('(').ok_or_else(|| {
            error("reference-style, shortcut and bracketed declarations are unsupported")
        })?;
        let (target, rest) = destination
            .split_once(')')
            .ok_or_else(|| error("unclosed role link"))?;
        let target = target
            .strip_prefix("../roles/")
            .ok_or_else(|| error("starter links must directly name repository role files"))?;
        let filename = target.split('#').next().unwrap().replace("%20", " ");
        let (id, _) = filename
            .split_once('_')
            .ok_or_else(|| error("role link has no numeric ID"))?;
        let id = id
            .parse::<u32>()
            .map_err(|_| error("role ID is not a supported integer"))?;
        if !filename.ends_with(".md") || filename.contains(['/', '\\', '%']) {
            return Err(error("unsupported role link destination"));
        }
        if let Some(previous) = known.insert(id, filename.clone()) {
            if previous != filename {
                return Err(error("one role ID names different files"));
            }
        } else {
            result.push(json!({"role_index":id,"filename":filename}));
        }
        remaining = rest;
    }
    if remaining.contains("../roles/") {
        return Err(error(
            "role paths outside direct inline links are unsupported",
        ));
    }
    if result.is_empty() {
        return Err(error("no role links were resolved"));
    }
    Ok(result)
}

/// Preflight all destinations before seed/activation. Never choose between two authorities.
pub(crate) fn validate_profile_paths(root: &Path) -> Result<(), String> {
    let directory = root.join("docs/industries");
    if directory.is_dir() {
        for entry in fs::read_dir(&directory).map_err(|e| e.to_string())? {
            let name = entry.map_err(|e| e.to_string())?.file_name();
            let name = name.to_string_lossy();
            if let Some(id) = name
                .split_once('_')
                .and_then(|(id, _)| id.parse::<usize>().ok())
            {
                if PROFILES.get(id).is_some_and(|expected| *expected != name) {
                    return Err(format!("Industry ID {id} is occupied by {name}; preserve existing numbering and reconcile the catalog before deployment"));
                }
            }
        }
    }
    for name in PROFILES {
        let directory = root.join("docs/industries");
        let numbered = directory.join(name);
        let legacy = directory.join(name.split_once('_').unwrap().1);
        let staged = directory.join(format!(".ait-legacy-{name}"));
        let pending = fs::symlink_metadata(&staged).is_ok();
        if pending && fs::read_link(&staged).ok().as_deref() != Some(Path::new(name)) {
            return Err(format!(
                "Unexpected industry migration staging path {}; preserve it for reconciliation",
                staged.display()
            ));
        }
        if pending && !numbered.exists() && !legacy.exists() {
            return Err(format!("Industry migration source is missing for {name}; preserve the staged link for recovery"));
        }
        for path in [&numbered, &legacy] {
            if fs::symlink_metadata(path).is_ok() && !path.is_file() {
                return Err(format!(
                    "Industry profile is not a readable file: {}",
                    path.display()
                ));
            }
        }
        if numbered.exists()
            && legacy.exists()
            && numbered.canonicalize().map_err(|e| e.to_string())?
                != legacy.canonicalize().map_err(|e| e.to_string())?
            && !(pending && same_inode(&numbered, &legacy)?)
        {
            return Err(format!("Conflicting legacy and numbered industry profiles: {} and {}; preserve both and reconcile explicitly", legacy.display(), numbered.display()));
        }
    }
    Ok(())
}

/// Move customized bytes with their stable Plan ref; old links follow one authority.
pub(crate) fn migrate_profile(root: &Path, name: &str) -> Result<(), String> {
    if !PROFILES.contains(&name) {
        return Ok(());
    }
    let directory = root.join("docs/industries");
    let numbered = directory.join(name);
    let legacy = directory.join(name.split_once('_').unwrap().1);
    let staged = directory.join(format!(".ait-legacy-{name}"));
    if !legacy.exists() {
        return Ok(());
    }
    if numbered.exists()
        && numbered.canonicalize().map_err(|error| error.to_string())?
            == legacy.canonicalize().map_err(|error| error.to_string())?
    {
        if fs::read_link(&staged).ok().as_deref() == Some(Path::new(name)) {
            fs::remove_file(staged).map_err(|error| error.to_string())?;
        }
        return Ok(());
    }
    // Stage the compatibility link first; unsupported symlinks leave user bytes intact.
    if fs::symlink_metadata(&staged).is_err() {
        compatibility_link(Path::new(name), &staged)?;
    } else if fs::read_link(&staged).ok().as_deref() != Some(Path::new(name)) {
        return Err(format!(
            "Unexpected industry migration staging path {}",
            staged.display()
        ));
    }
    // A concurrently created destination must win, just like native seed publication.
    if !numbered.exists() {
        fs::hard_link(&legacy, &numbered).map_err(|error| error.to_string())?;
    }
    if !same_inode(&numbered, &legacy)? {
        return Err(
            "Industry documents diverged during migration; preserve both and reconcile explicitly"
                .into(),
        );
    }
    fs::rename(&staged, &legacy).map_err(|error| error.to_string())?;
    Ok(())
}

fn same_inode(left: &Path, right: &Path) -> Result<bool, String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let left = fs::metadata(left).map_err(|error| error.to_string())?;
        let right = fs::metadata(right).map_err(|error| error.to_string())?;
        Ok((left.dev(), left.ino()) == (right.dev(), right.ino()))
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{
            GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
        };
        let identity = |path: &Path| -> Result<_, String> {
            let file = fs::File::open(path).map_err(|error| error.to_string())?;
            let mut information = std::mem::MaybeUninit::<BY_HANDLE_FILE_INFORMATION>::uninit();
            // The open file owns the handle; success initializes the complete record.
            if unsafe { GetFileInformationByHandle(file.as_raw_handle(), information.as_mut_ptr()) }
                == 0
            {
                return Err(std::io::Error::last_os_error().to_string());
            }
            let information = unsafe { information.assume_init() };
            Ok((
                information.dwVolumeSerialNumber,
                information.nFileIndexHigh,
                information.nFileIndexLow,
            ))
        };
        Ok(identity(left)? == identity(right)?)
    }
}

#[cfg(test)]
mod tests {
    use super::starter_roles;

    #[test]
    fn mixed_unsupported_starter_links_never_return_a_partial_role_list() {
        for declaration in [
            "[Process Engineer][engineer]",
            "[Process Engineer][]",
            "[engineer]",
            "Process Engineer",
            "[Process Engineer](../other.md)",
            "<../roles/55_Process%20Engineer.md>",
        ] {
            let body = format!("## Initial deployment:\n\n- [Production Planner](../roles/56_Production%20Planner.md)\n- {declaration}\n\n## Notes\n\n[engineer]: ../roles/55_Process%20Engineer.md\n");
            let error = starter_roles(&body).unwrap_err();
            assert!(error.contains("direct inline links"));
            assert!(error.contains("Initial deployment:"));
        }
    }

    #[test]
    fn optional_dispatcher_before_the_declaration_is_not_a_starter() {
        let body = "[Newton](../roles/0_Project%20Manager.md) is optional. Initial deployment:\n\n- [Production Planner](../roles/56_Production%20Planner.md)\n- [Process Engineer](../roles/55_Process%20Engineer.md)\n";
        let roles = starter_roles(body).unwrap();
        assert_eq!(
            roles
                .iter()
                .map(|role| role["role_index"].as_u64().unwrap())
                .collect::<Vec<_>>(),
            vec![56, 55]
        );
    }

    #[test]
    fn numbered_parenthesis_starters_after_an_inline_role_are_not_omitted() {
        let body = "Initial deployment: [Production Planner](../roles/56_Production%20Planner.md)\n\n1) [Process Engineer](../roles/55_Process%20Engineer.md)\n";
        let roles = starter_roles(body).unwrap();
        assert_eq!(
            roles
                .iter()
                .map(|role| role["role_index"].as_u64().unwrap())
                .collect::<Vec<_>>(),
            vec![56, 55]
        );
    }

    #[test]
    fn legacy_chinese_starter_marker_and_cross_marker_conflicts_still_fail_closed_cleanly() {
        let legacy = crate::test_text::text("industry_legacy_starters");
        let roles = starter_roles(legacy).unwrap();
        assert_eq!(
            roles
                .iter()
                .map(|role| role["role_index"].as_u64().unwrap())
                .collect::<Vec<_>>(),
            vec![56, 55]
        );

        let mixed = crate::test_text::text("industry_conflicting_starters");
        assert!(starter_roles(mixed)
            .unwrap_err()
            .contains("multiple declarations"));
    }
}
