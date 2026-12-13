use super::*;
use ait_core::commit_dag::{commit_ancestor_closure, commit_merge_bases_from_parent_map};
use ait_core::repository_pack_json::ZstdBulkSnapshotRow;
use ait_core::task_workflow_http_adapter::TaskWorkflowCommitMetadataReader;

/// A previous package may have exported a shared Tree pack under a new physical
/// identity. Keep canonical Remote Snapshot roots without changing Local roots.
pub(super) fn read_retained_content_rows<R: TaskWorkflowCommitMetadataReader + ?Sized>(
    repo: &RepoRuntime,
    reader: &mut R,
    remote: &RemoteRow,
    plan: &ait_core::remote_sync_local_store::ZstdBulkLocalPlan,
    retained: &BTreeSet<String>,
    rows: &mut BTreeMap<String, ZstdBulkSnapshotRow>,
) -> Result<(), String> {
    let name = remote.repo_name.clone().unwrap_or_else(|| repo.repo_name());
    for (id, local) in &plan.snapshots {
        if !retained.contains(id) || rows.contains_key(id) {
            continue;
        }
        let response = reader
            .get_remote_snapshot(&name, id, false, None)
            .map_err(|error| format!("Retained package Commit metadata is unavailable: {error}"))?;
        let value = ait_core::workflow_package::package_response_data(&response)?;
        if value["snapshot_id"].as_str() != Some(id)
            || value["repository_index"].as_u64()
                != Some(u64::from(repo.require_repository_index()?.get()))
            || value["repo_name"].as_str() != Some(&name)
            || value["remote_head_history_boundary"].as_bool() != Some(false)
        {
            return Err("Retained package Commit has incomplete or mismatched authority".into());
        }
        for field in [
            "manifest_hash",
            "parent_snapshot_ids",
            "message",
            "line_name",
            "snapshot_kind",
            "file_count",
            "total_bytes",
        ] {
            if value.get(field).is_none() || value[field] != local[field] {
                return Err(format!(
                    "Retained package Commit conflicts with immutable {field}"
                ));
            }
        }
        if commit_seconds(
            value["created_at"]
                .as_str()
                .ok_or("Retained Commit creation time missing")?,
        )? != commit_seconds(
            local["created_at"]
                .as_str()
                .ok_or("Local Commit creation time missing")?,
        )? {
            return Err("Retained Commit immutable time differs".into());
        }
        let mut decoded = ZstdBulkCommitRequest::from_json_rows(
            None,
            None,
            vec![],
            vec![],
            vec![],
            vec![],
            vec![value.clone()],
            None,
        )?;
        let row = decoded.snapshots.remove(0);
        if row
            .root_tree_pack_id
            .as_deref()
            .is_none_or(|id| ait_core::content_binary_db::tree_pack_hash48_from_id(id).is_err())
            || row
                .root_entry_ordinal
                .is_none_or(|ordinal| u32::try_from(ordinal).is_err())
        {
            return Err("Retained package Commit requires its exact canonical root".into());
        }
        rows.insert(id.clone(), row);
    }
    Ok(())
}

/// Read-time supplementation, never a replacement for a persisted boundary.
pub(super) struct PackageAncestry {
    pub common: String,
    pub remote_ids: BTreeSet<String>,
    pub remote_rows: BTreeMap<String, ZstdBulkSnapshotRow>,
}

impl PackageAncestry {
    pub fn load<R: TaskWorkflowCommitMetadataReader + ?Sized>(
        repo: &RepoRuntime,
        remote: &mut R,
        repo_name: &str,
        original: &str,
        base: &str,
    ) -> Result<Self, String> {
        let limits = CommitDagLimits {
            max_depth: 65536,
            max_results: 65536,
            ..Default::default()
        };
        let local = repo.local_content_maintenance_store::<SNAPSHOT_BINARY_DB_WRITE_LAYOUT>()?;
        let source = commit_ancestor_closure(
            &local,
            &[original.to_string()],
            &BTreeSet::new(),
            CommitParentMode::AllParents,
            limits,
        )?;
        let mut parents = source.parent_snapshot_ids;
        let mut remote_ids = BTreeSet::new();
        let mut remote_rows = BTreeMap::new();
        let mut pending = vec![base.to_string()];
        let mut queued = BTreeSet::from([base.to_string()]);
        while let Some(id) = pending.pop() {
            if !remote_ids.insert(id.clone()) {
                continue;
            }
            if remote_ids.len() > limits.max_results {
                return Err("Remote ancestry exceeds the bounded package dependency walk".into());
            }
            let known = {
                let read = local.snapshots().begin_read_txn();
                local
                    .snapshots()
                    .get_snapshot_view(&read, &id)
                    .map_err(|error| error.to_string())?
            };
            let actual = match known.as_ref() {
                Some(row) if !row.record.is_remote_head_history_boundary() => {
                    row.parent_snapshot_ids.clone()
                }
                _ => {
                    let response = remote
                        .get_remote_snapshot(repo_name, &id, false, None)
                        .map_err(|error| error.to_string())?;
                    let value = ait_core::workflow_package::package_response_data(&response)?;
                    if value["snapshot_id"].as_str() != Some(id.as_str())
                        || value["repository_index"].as_u64()
                            != Some(u64::from(repo.require_repository_index()?.get()))
                        || value["repo_name"].as_str() != Some(repo_name)
                        || value["remote_head_history_boundary"].as_bool() != Some(false)
                        || !value["parent_snapshot_ids"].is_array()
                    {
                        return Err(
                            "Remote package ancestry has a mismatched or incomplete Commit".into(),
                        );
                    }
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
                    if let Some(known) = &known {
                        if row.manifest_hash.as_deref() != Some(known.manifest_hash.as_str()) {
                            return Err(
                                "Remote ancestry conflicts with immutable local Commit content"
                                    .into(),
                            );
                        }
                    }
                    let actual = row.parent_snapshot_ids.clone();
                    remote_rows.insert(id.clone(), row);
                    actual
                }
            };
            for parent in &actual {
                if queued.insert(parent.clone()) {
                    if queued.len() > limits.max_results {
                        return Err("Remote ancestry exceeds its bounded inventory".into());
                    }
                    pending.push(parent.clone());
                }
            }
            parents.insert(id, actual);
        }
        let bases = commit_merge_bases_from_parent_map(&parents, original, base, limits)?;
        let [common] = bases.as_slice() else {
            return Err("Package publication requires one exact merge base; absent or multiple incomparable bases are unsupported".into());
        };
        let common = common.clone();
        Ok(Self {
            common,
            remote_ids,
            remote_rows,
        })
    }
}
