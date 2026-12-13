use crate::runtime::{RepoRuntime, SNAPSHOT_BINARY_DB_WRITE_LAYOUT};
use ait_core::branch_store::{branch_by_name_with_branch_store, BranchStore};
use ait_core::commit_store::{commit_exists_with_commit_store, CommitStore};
use ait_core::json_support::{json, JsonValue};
use ait_core::tag_store::{
    create_tag_with_store, delete_tag_with_store, list_tags_with_store, new_tag_record,
    tag_by_name_with_store, BinaryDbTagStore, TagRecord,
};
use chrono::{SecondsFormat, Utc};

#[derive(Clone, Debug)]
pub struct TagCreateRequest {
    pub name: String,
    pub snapshot_id: Option<String>,
    pub message: String,
}

pub fn tag_create(repo: &RepoRuntime, request: TagCreateRequest) -> Result<JsonValue, String> {
    let (snapshot_id, source_line) = match normalized_text(request.snapshot_id.as_deref()) {
        Some(snapshot_id) => {
            let snapshot_id = crate::commit_identity::native_commit_id(&snapshot_id)?;
            require_commit_exists(repo, &snapshot_id)?;
            (snapshot_id, None)
        }
        None => {
            let (line_name, snapshot_id) = current_branch_head_commit_id(repo)?;
            require_commit_exists(repo, &snapshot_id)?;
            (snapshot_id, Some(line_name))
        }
    };
    let created_at = current_timestamp();
    let record = new_tag_record(&request.name, &snapshot_id, &request.message, &created_at)?;
    let tag_store = tag_store(repo)?;
    let persisted = create_tag_with_store(&tag_store, &record)?;
    let mut payload = tag_record_payload(&persisted);
    if let Some(line_name) = source_line {
        payload["source_line"] = JsonValue::String(line_name);
    }
    Ok(payload)
}

pub fn tag_list(repo: &RepoRuntime) -> Result<JsonValue, String> {
    let tag_store = tag_store(repo)?;
    Ok(JsonValue::Array(
        list_tags_with_store(&tag_store)?
            .into_iter()
            .map(|record| tag_record_payload(&record))
            .collect(),
    ))
}

pub fn tag_show(repo: &RepoRuntime, name: &str) -> Result<JsonValue, String> {
    let tag_store = tag_store(repo)?;
    let record = tag_by_name_with_store(&tag_store, name)?
        .ok_or_else(|| format!("Unknown tag: {}", name.trim()))?;
    Ok(tag_record_payload(&record))
}

pub fn tag_delete(repo: &RepoRuntime, name: &str) -> Result<JsonValue, String> {
    let tag_store = tag_store(repo)?;
    let record = delete_tag_with_store(&tag_store, name)?
        .ok_or_else(|| format!("Unknown tag: {}", name.trim()))?;
    let mut payload = tag_record_payload(&record);
    payload["deleted"] = JsonValue::Bool(true);
    Ok(payload)
}

pub fn resolve_snapshot_ref(repo: &RepoRuntime, value: &str) -> Result<String, String> {
    let value =
        normalized_text(Some(value)).ok_or_else(|| "commit ref must not be empty".to_string())?;
    let commit_store = commit_store(repo)?;
    let native = crate::commit_identity::native_commit_id(&value);
    let direct_lookup_error = match native
        .as_ref()
        .map_err(Clone::clone)
        .and_then(|id| commit_exists_with_commit_store(&commit_store, id))
    {
        Ok(true) => return native,
        Ok(false) => None,
        Err(error) => Some(error),
    };
    let tag_store = tag_store(repo)?;
    let Some(tag) = tag_by_name_with_store(&tag_store, &value)? else {
        if let Some(error) = direct_lookup_error {
            return Err(error);
        }
        return Err(format!("Unknown commit or tag: {value}"));
    };
    if !commit_exists_with_commit_store(&commit_store, &tag.snapshot_id)? {
        return Err(format!(
            "Tag {value} points to unavailable commit {}.",
            crate::commit_identity::public_commit_id(&tag.snapshot_id)
        ));
    }
    Ok(tag.snapshot_id)
}

fn tag_record_payload(record: &TagRecord) -> JsonValue {
    json!({
        "schema": record.schema,
        "name": record.name,
        "snapshot_id": record.snapshot_id,
        "message": record.message,
        "created_at": record.created_at,
    })
}

fn current_branch_head_commit_id(repo: &RepoRuntime) -> Result<(String, String), String> {
    let line_name = repo.current_line_name()?;
    let store = branch_store(repo)?;
    let line = branch_by_name_with_branch_store(&store, &line_name)?
        .ok_or_else(|| format!("Unknown current branch: {line_name}"))?;
    let snapshot_id = line
        .head_snapshot_id
        .ok_or_else(|| format!("Current branch {line_name} does not have a head commit."))?;
    Ok((line_name, snapshot_id))
}

fn require_commit_exists(repo: &RepoRuntime, snapshot_id: &str) -> Result<(), String> {
    let snapshot_id = normalized_text(Some(snapshot_id))
        .ok_or_else(|| "commit_id must not be empty".to_string())?;
    let store = commit_store(repo)?;
    if commit_exists_with_commit_store(&store, &snapshot_id)? {
        Ok(())
    } else {
        Err(format!(
            "Unknown commit: {}",
            crate::commit_identity::public_commit_id(&snapshot_id)
        ))
    }
}

pub(crate) fn tag_store(repo: &RepoRuntime) -> Result<BinaryDbTagStore, String> {
    let root = repo.authoritative_repo_root().join(".ait/refs/tags");
    if root.is_dir()
        && std::fs::read_dir(&root)
            .map_err(|e| e.to_string())?
            .any(|entry| {
                entry.is_ok_and(|entry| entry.path().extension().is_some_and(|ext| ext == "json"))
            })
    {
        return Err("legacy_tag_migration_required: preserve legacy Tag evidence and convert it before native Tag runtime admission".into());
    }
    Ok(BinaryDbTagStore::new(
        repo.binary_db_stores::<1>().content(),
    ))
}

fn branch_store(repo: &RepoRuntime) -> Result<impl BranchStore, String> {
    repo.line_store()
}

fn commit_store(repo: &RepoRuntime) -> Result<impl CommitStore, String> {
    let workspace_root = repo.workspace_root();
    repo.local_snapshot_operation_store::<SNAPSHOT_BINARY_DB_WRITE_LAYOUT>(&workspace_root)
}

fn normalized_text(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToString::to_string)
}

fn current_timestamp() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true)
}
