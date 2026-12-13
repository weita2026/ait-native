use super::*;

pub fn export_commit_source_manifest_with_store<S>(
    commit_id: &str,
    repo_name: &str,
    storage: &S,
) -> Result<JsonValue, String>
where
    S: CommitStore + LocalCommitTreeReadStore + ?Sized,
{
    let commit_id = require_non_empty(commit_id, "snapshot_id")?;
    let repo_name = require_non_empty(repo_name, "repo_name")?;
    let mut commit_obj = commit_source_manifest_object_from_store(storage, &commit_id, &repo_name)?;
    commit_obj.insert(
        "manifest_path".to_string(),
        JsonValue::String(storage.commit_tree_manifest_path(&commit_id)?),
    );

    let files = storage
        .commit_tree_file_rows(Some(&commit_id))?
        .into_iter()
        .map(|row| {
            json!({
                "path": row.path,
                "blob_id": row.blob_id,
                "size_bytes": row.size_bytes,
                "mode": row.mode,
                "sha256": row.sha256,
            })
        })
        .collect();
    commit_obj.insert("files".to_string(), JsonValue::Array(files));
    Ok(JsonValue::Object(commit_obj))
}

fn commit_source_manifest_object_from_store<S>(
    storage: &S,
    commit_id: &str,
    repo_name: &str,
) -> Result<JsonMap<String, JsonValue>, String>
where
    S: CommitStore + ?Sized,
{
    let commit = storage
        .commit_by_id(commit_id)?
        .ok_or_else(|| format!("Unknown snapshot: {commit_id}"))?;
    commit_source_manifest_object_from_record(commit, repo_name)
}

fn commit_source_manifest_object_from_record(
    commit: CommitRecord,
    repo_name: &str,
) -> Result<JsonMap<String, JsonValue>, String> {
    let commit = json!({
        "snapshot_id": commit.snapshot_id,
        "repo_name": repo_name,
        "parent_snapshot_ids": commit.parent_snapshot_ids,
        "primary_parent_snapshot_id": commit.primary_parent_snapshot_id,
        "parent_snapshot_id": commit.parent_snapshot_id,
        "root_tree_pack_id": commit.root_tree_pack_id,
        "root_entry_ordinal": commit.root_entry_ordinal,
        "manifest_hash": commit.manifest_hash,
        "message": commit.message,
        "line_name": commit.line_name,
        "snapshot_kind": commit.snapshot_kind,
        "file_count": commit.file_count,
        "total_bytes": commit.total_bytes,
        "created_at": commit.created_at,
    });
    commit
        .as_object()
        .cloned()
        .ok_or_else(|| "snapshot source manifest payload must be an object".to_string())
}
