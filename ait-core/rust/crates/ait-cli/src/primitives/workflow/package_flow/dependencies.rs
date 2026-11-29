//! Secondary ancestry retains its existing Remote owner; it is not a new receipt.
use super::*;
use ait_core::change_store::ChangeStore;
use ait_core::repository_pack_json::ZstdBulkSnapshotRow;
use ait_core::task_workflow_http_adapter::TaskWorkflowSnapshotMetadataReader;

pub(super) fn verify<R: TaskWorkflowSnapshotMetadataReader + ?Sized>(
    repo: &RepoRuntime,
    remote: &RemoteRow,
    reader: &mut R,
    entries: &[JsonValue],
    originals: &BTreeMap<String, Vec<(String, SnapshotWorkflowBinding)>>,
    common: &str,
    revision: &str,
) -> Result<BTreeMap<String, ZstdBulkSnapshotRow>, String> {
    let mut members = BTreeSet::new();
    for entry in entries {
        for row in entry["snapshots"]
            .as_array()
            .ok_or("Source inventory is missing")?
        {
            members.insert(required_string_field(row, "snapshot_id")?);
        }
    }
    for rows in originals.values() {
        members.extend(rows.iter().map(|(id, _)| id.clone()));
    }
    let ids =
        local_snapshot_chain_segment(repo, common, revision, "workflow package dependencies")?;
    let tasks = repo.task_store()?;
    let owners = tasks
        .snapshot_ownership_rows(&ids)
        .map_err(|error| error.to_string())?;
    let store = repo.local_snapshot_operation_store::<SNAPSHOT_BINARY_DB_WRITE_LAYOUT>(
        &repo.workspace_root(),
    )?;
    let repo_name = remote.repo_name.clone().unwrap_or_else(|| repo.repo_name());
    let mut verified = BTreeMap::new();
    for id in ids.into_iter().filter(|id| !members.contains(id)) {
        let rows = owners
            .iter()
            .filter(|row| row["snapshot_id"].as_str() == Some(id.as_str()))
            .collect::<Vec<_>>();
        if rows.len() > 1 {
            return Err("Integration dependency has ambiguous fixed ownership".into());
        }
        let expected = if let Some(owner) = rows.first() {
            if owner["ownership_source"].as_str() != Some("durable_snapshot_binding") {
                return Err(
                    "Integration dependency has no exact fixed Local Snapshot owner".into(),
                );
            }
            let task_id = required_string_field(owner, "task_id")?;
            let task = task_local_read_with_task_store(&tasks, &task_id)?;
            if task["published_remote_name"].as_str() != Some(remote.name.as_str()) {
                return Err(format!("UNMAPPED_INTEGRATION_SOURCE: Snapshot {id} belongs to Local Task {task_id} without an exact mapping at this origin; preserve its original target and the pinned integration. No CI or source mapping was created."));
            }
            let remote_task = required_string_field(&task, "published_task_id")?;
            let remote_change = if let Some(change) = string_field(owner, "change_id") {
                let change =
                    ChangeStore::get_change(&repo.change_store()?, &format!("{task_id}/{change}"))
                        .map_err(|error| error.to_string())?;
                Some(required_string_field(&change, "published_change_id")?)
            } else {
                None
            };
            Some((remote_task, remote_change))
        } else {
            None
        };
        let response = reader.get_remote_snapshot(&repo_name, &id, false, None)
            .map_err(|error| format!("UNMAPPED_INTEGRATION_SOURCE: exact Remote owner for dependency {id} is unavailable: {error}"))?;
        let value = ait_core::workflow_package::package_response_data(&response)?;
        let owner = &value["workflow_owner"];
        let remote_task = owner["task_id"].as_str().filter(|id| !id.is_empty());
        if value["repository_index"].as_u64()
            != Some(u64::from(repo.require_repository_index()?.get()))
            || value["repo_name"].as_str() != Some(repo_name.as_str())
            || value["snapshot_id"].as_str() != Some(id.as_str())
            || value["remote_head_history_boundary"].as_bool() != Some(false)
            || owner.as_object().is_none_or(|object| object.len() != 2)
            || remote_task.is_none_or(|task| !is_task_id(task))
            || owner.get("change_ref").is_none()
            || expected.as_ref().is_some_and(|(task, change)| {
                remote_task != Some(task.as_str())
                    || owner["change_ref"].as_str() != change.as_deref()
            })
        {
            return Err(format!("UNMAPPED_INTEGRATION_SOURCE: dependency {id} has no matching fixed Remote Task owner"));
        }
        if let Some(change) = owner["change_ref"].as_str() {
            let valid = change.rsplit_once('/').is_some_and(|(task, child)| {
                task == remote_task.expect("validated")
                    && ChangeJson::stateless()
                        .canonical_change_id(child)
                        .ok()
                        .as_deref()
                        == Some(child)
            });
            if !valid {
                return Err("Integration dependency has a foreign Change owner".into());
            }
        } else if !owner["change_ref"].is_null() {
            return Err("Integration dependency has invalid Change ownership".into());
        }
        let original =
            snapshot_by_id_with_snapshot_store(&store, &id)?.ok_or("Dependency disappeared")?;
        let content = repo.local_content_maintenance_store::<SNAPSHOT_BINARY_DB_WRITE_LAYOUT>()?;
        let boundary = {
            let snapshots = content.snapshots();
            let read = snapshots.begin_read_txn();
            snapshots
                .get_snapshot_view(&read, &id)
                .map_err(|error| error.to_string())?
                .ok_or("Dependency metadata is unavailable")?
                .record
                .is_remote_head_history_boundary()
        };
        let mut decoded = ZstdBulkCommitRequest::from_json_rows(
            None,
            None,
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            vec![value.clone()],
            None,
        )?;
        let row = decoded.snapshots.remove(0);
        if row.manifest_hash.as_deref() != Some(original.manifest_hash.as_str())
            || row.line_name.as_deref() != Some(original.line_name.as_str())
            || (!boundary && row.parent_snapshot_ids != original.parent_snapshot_ids)
            || snapshot_seconds(
                value["created_at"]
                    .as_str()
                    .ok_or("Dependency creation time is missing")?,
            )? != snapshot_seconds(&original.created_at)?
        {
            return Err("Integration dependency conflicts with immutable Snapshot metadata".into());
        }
        verified.insert(id, row);
    }
    Ok(verified)
}
