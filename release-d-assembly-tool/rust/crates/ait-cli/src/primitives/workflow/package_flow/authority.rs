//! A mapped Task needs positive Remote ownership evidence. Its incoming Local
//! checkpoints are not a claim that every checkpoint was previously published.
use super::*;
use ait_core::finish_json::FinishJson;
use ait_core::plan_http_client::PlanHttpClientError;

pub(super) fn unlanded_mapping(
    response: &JsonValue,
    task_id: &str,
    repository: u32,
    repo_name: &str,
) -> Result<bool, String> {
    let task = ait_core::workflow_package::package_response_data(response)?;
    if task["repository_index"].as_u64() != Some(u64::from(repository))
        || task["repo_name"].as_str() != Some(repo_name)
    {
        return Err("Mapped side Task readback has a different origin".into());
    }
    let receipt =
        FinishJson::stateless().task_successful_receipt(task, task_id, Some(repository))?;
    Ok(receipt.is_none()
        && task["status"].as_str() == Some("active")
        && task.get("current_patchset_id") == Some(&JsonValue::Null))
}

fn same_repository(row: &JsonValue, repository: u32) -> Result<(), String> {
    if row
        .get("repository_index")
        .is_some_and(|value| value.as_u64() != Some(u64::from(repository)))
    {
        return Err("Selected origin returned a different Repository authority".into());
    }
    Ok(())
}

fn canonical_change(reference: &str, task: &str) -> bool {
    reference.rsplit_once('/').is_some_and(|(owner, child)| {
        owner == task
            && child
                .strip_prefix("C-")
                .and_then(|n| n.parse::<u8>().ok())
                .is_some_and(|n| (1..=64).contains(&n) && child == format!("C-{n:02}"))
    })
}

/// Only the declared legacy/canonical missing-Commit replies denote absent incoming
/// content. A missing route/Repository, permission error or transport failure
/// never supplies authority and cannot be silently treated as a new Commit.
pub(super) fn missing_commit(
    error: &PlanHttpClientError,
    repo_name: &str,
    repository: u32,
    id: &str,
) -> bool {
    let PlanHttpClientError::RemoteResponse {
        method,
        status: 404,
        detail,
        ..
    } = error
    else {
        return false;
    };
    if method != "GET" {
        return false;
    }
    let Ok(native) = crate::commit_identity::native_commit_id(id) else {
        return false;
    };
    let public = crate::commit_identity::public_commit_id(&native);
    let repository = repository.to_string();
    [repo_name, repository.as_str()].iter().any(|repo| {
        detail == &format!("Unknown snapshot {native} for repository {repo}")
            || detail == &format!("Unknown Commit {native} for repository {repo}")
            || detail == &format!("Unknown Commit {public} for repository {repo}")
    })
}

fn verify_published_task(
    client: &mut PlanHttpClientManager,
    repo_name: &str,
    repository: u32,
    mapped: &str,
) -> Result<(), String> {
    let value = client
        .get_task(mapped, Some(repo_name))
        .map_err(|error| error.to_string())?;
    let task = ait_core::workflow_package::package_response_data(&value)?;
    same_repository(task, repository)?;
    if task["task_id"].as_str() != Some(mapped) {
        return Err("Selected origin conflicts with the original publication authority".into());
    }
    Ok(())
}

pub(super) fn verify_published_source_authority(
    repo: &RepoRuntime,
    remote: &RemoteRow,
    entries: &[JsonValue],
    originals: &BTreeMap<String, Vec<(String, SnapshotWorkflowBinding)>>,
) -> Result<(), String> {
    require_package_origin(remote)?;
    let repo_name = remote.repo_name.clone().unwrap_or_else(|| repo.repo_name());
    let repository = repo.require_repository_index()?.get();
    let mut client = package_client(repo, remote, &repo_name)?;
    let snapshots = repo.local_snapshot_operation_store::<SNAPSHOT_BINARY_DB_WRITE_LAYOUT>(
        &repo.workspace_root(),
    )?;
    for (position, entry) in entries.iter().enumerate() {
        let Some(mapped) = string_field(&entry["task"], "published_task_id") else {
            continue;
        };
        let task = required_string_field(entry, "local_task_id")?;
        let anchors = originals
            .get(&task)
            .ok_or("Published Task has no original Commit authority; keep publication held")?;
        verify_published_task(&mut client, &repo_name, repository, &mapped)?;
        if anchors.is_empty() {
            if intermediate_noop(entry, entries.get(position + 1)) {
                // Its own verified Remote Task is the mapping witness. The
                // anchor's Snapshot owner remains the authoring Task.
                continue;
            }
            return Err(
                "Published Task has no original Commit authority; keep publication held".into(),
            );
        }
        let changes = repo
            .task_store()?
            .changes_for_task(&task)
            .map_err(|e| e.to_string())?;
        let mut resolved = BTreeMap::new();
        for change in &changes {
            if let Some(reference) = string_field(change, "published_change_id") {
                if !canonical_change(&reference, &mapped) {
                    return Err("Published Change has a foreign Task owner".into());
                }
                let value = client
                    .get_change(&reference, Some(&repo_name))
                    .map_err(|e| e.to_string())?;
                let row = ait_core::workflow_package::package_response_data(&value)?;
                same_repository(row, repository)?;
                if row["task_id"].as_str() != Some(mapped.as_str())
                    || row["change_ref"].as_str() != Some(reference.as_str())
                    || row["fork_snapshot_id"] != change["fork_snapshot_id"]
                    || row["title"] != change["title"]
                {
                    return Err("Selected origin has conflicting original Change mappings".into());
                }
                resolved.insert(required_string_field(change, "change_id")?, reference);
            }
        }
        let mut any_witness = false;
        for (id, owner) in anchors {
            let value = match client.get_remote_snapshot(&repo_name, id, false, None) {
                Ok(value) => value,
                Err(error) if missing_commit(&error, &repo_name, repository, id) => continue,
                Err(error) => {
                    return Err(format!(
                        "Established origin source authority is unavailable: {error}"
                    ))
                }
            };
            let row = ait_core::workflow_package::package_response_data(&value)?;
            if row["repository_index"].as_u64() != Some(u64::from(repository))
                || row["snapshot_id"].as_str() != Some(id.as_str())
            {
                return Err("Selected origin conflicts with the original publication authority; do not retarget existing mappings".into());
            }
            let remote_owner = row
                .get("workflow_owner")
                .ok_or("Remote Commit lacks its typed owner projection")?;
            if !remote_owner.is_null()
                && (remote_owner["task_id"].as_str() != Some(mapped.as_str())
                    || remote_owner
                        .as_object()
                        .is_none_or(|owner| owner.len() != 2))
            {
                return Err("Selected origin conflicts with the original publication authority; do not retarget existing mappings".into());
            }
            let original = commit_by_id_with_commit_store(&snapshots, id)?
                .ok_or("Original publication Commit is unavailable")?;
            let parents = row["parent_snapshot_ids"]
                .as_array()
                .ok_or("Origin Commit lacks immutable ordered parents")?
                .iter()
                .map(|id| {
                    id.as_str()
                        .map(str::to_string)
                        .ok_or("Origin Commit has an invalid parent")
                })
                .collect::<Result<Vec<_>, _>>()?;
            if row["manifest_hash"].as_str() != Some(original.manifest_hash.as_str())
                || row["line_name"].as_str() != Some(original.line_name.as_str())
                || parents != original.parent_snapshot_ids
                || commit_seconds(
                    row["created_at"]
                        .as_str()
                        .ok_or("Origin Commit lacks its immutable creation time")?,
                )? != commit_seconds(&original.created_at)?
            {
                return Err("Selected origin conflicts with immutable original Commit data".into());
            }
            // Existing content may still await its first workflow binding.
            // Server preflight validates that incoming claim. It is never a
            // positive witness for this Task's existing publication mapping.
            if remote_owner.is_null() {
                continue;
            }
            let remote_change = remote_owner
                .get("change_ref")
                .ok_or("Original Remote Commit lacks exact Change ownership")?;
            if owner.change_id.is_empty() {
                if !remote_change.is_null() {
                    return Err("Published Task-only Commit has another Change owner".into());
                }
            } else {
                let reference = remote_change
                    .as_str()
                    .filter(|id| canonical_change(id, &mapped))
                    .ok_or("Published Commit lacks its exact Remote Change owner")?;
                let change = changes
                    .iter()
                    .find(|change| change["change_id"].as_str() == Some(owner.change_id.as_str()))
                    .ok_or("Original Change is absent")?;
                if string_field(change, "published_change_id").is_some_and(|id| id != reference)
                    || resolved
                        .insert(owner.change_id.clone(), reference.to_string())
                        .is_some_and(|old| old != reference)
                {
                    return Err("Selected origin has conflicting original Change mappings".into());
                }
            }
            any_witness = true;
        }
        if !any_witness {
            return Err(
                "No eligible exact Remote source ownership witness; keep publication held".into(),
            );
        }
        if resolved.values().collect::<BTreeSet<_>>().len() != resolved.len() {
            return Err("Distinct source Changes collide in the selected origin".into());
        }
    }
    Ok(())
}
