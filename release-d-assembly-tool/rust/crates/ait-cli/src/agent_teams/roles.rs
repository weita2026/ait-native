use super::*;
use std::collections::BTreeMap;
mod industries;
mod refresh;

#[derive(Clone)]
pub(super) struct Role {
    pub index: u32,
    pub title: String,
    pub path: String,
    pub revision: u32,
    pub body: String,
}
use crate::role_templates::current as templates;
pub(super) fn paths(root: &Path) -> Result<BTreeMap<u32, (String, String)>, String> {
    let dir = root.join("docs/roles");
    if !dir.exists() {
        return Ok(BTreeMap::new());
    }
    ait_core::plan_sync_execution::role_index_guard::validate_role_directory(&dir)?;
    let mut paths = BTreeMap::new();
    for entry in fs::read_dir(dir).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        if !entry.path().is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(stem) = name.strip_suffix(".md") else {
            continue;
        };
        let Some((number, title)) = stem.split_once('_') else {
            continue;
        };
        let Ok(index) = number.parse::<u32>() else {
            continue;
        };
        if paths
            .insert(index, (format!("docs/roles/{name}"), title.to_string()))
            .is_some()
        {
            return Err("Duplicate role index".into());
        }
    }
    Ok(paths)
}
pub(super) fn initialize(repo: &RepoRuntime) -> Result<JsonValue, String> {
    refresh::synchronize(repo)
}
pub(super) fn baseline_roles_configured(repo: &RepoRuntime) -> Result<bool, String> {
    roles_configured(repo, &[0, 1, 2, 3])
}
pub(super) fn role_configured(repo: &RepoRuntime, index: u32) -> Result<bool, String> {
    roles_configured(repo, &[index])
}
fn roles_configured(repo: &RepoRuntime, indices: &[u32]) -> Result<bool, String> {
    let known = paths(&repo.authoritative_repo_root())?;
    if !indices.iter().all(|index| known.contains_key(index)) {
        return Ok(false);
    }
    let stores = repo.binary_db_stores::<1>();
    let plans = stores.plans();
    let read = plans.begin_read_txn();
    let blobs = stores.content().blobs().clone();
    let blob_read = blobs.begin_read_txn();
    for index in indices {
        let heads = plans
            .list_plans(&read, None, Some(&known[index].0))
            .map_err(|e| e.to_string())?;
        if heads.len() > 1 {
            return Err("Role Plan identity is ambiguous".into());
        }
        let Some(head_rev) = heads.first().and_then(|head| head.head_revision.as_ref()) else {
            return Ok(false);
        };
        let (record, payload) = plans
            .read_plan_revision(&read, head_rev.revision_index)
            .map_err(|e| e.to_string())?;
        if record.is_tombstone() {
            return Ok(false);
        }
        let blob_id = payload.artifact_blob_id_text().map_err(|e| e.to_string())?;
        let Some(bytes) = blobs
            .read_blob_bytes_for_id(&blob_read, &blob_id)
            .map_err(|e| e.to_string())?
        else {
            return Ok(false);
        };
        if std::str::from_utf8(&bytes).is_err() {
            return Ok(false);
        }
    }
    Ok(true)
}
pub(super) fn load(repo: &RepoRuntime, index: u32) -> Result<Role, String> {
    let (path, title) = paths(&repo.authoritative_repo_root())?
        .remove(&index)
        .ok_or("Role MD is missing")?;
    let stores = repo.binary_db_stores::<1>();
    let plans = stores.plans();
    let read = plans.begin_read_txn();
    let heads = plans
        .list_plans(&read, None, Some(&path))
        .map_err(|e| e.to_string())?;
    if heads.len() != 1 {
        return Err("Role MD must resolve one complete local Plan".into());
    }
    let revision = heads[0]
        .head_revision
        .as_ref()
        .ok_or("Role Plan has no head")?
        .revision_index;
    let (record, payload) = plans
        .read_plan_revision(&read, revision)
        .map_err(|e| e.to_string())?;
    if record.is_tombstone() {
        return Err("Role requires a complete live Markdown revision".into());
    }
    drop(read);
    let blobs = stores.content().blobs().clone();
    let bytes = blobs
        .read_blob_bytes_for_id(
            &blobs.begin_read_txn(),
            &payload.artifact_blob_id_text().map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?
        .ok_or("Role MD content missing")?;
    let body = String::from_utf8(bytes).map_err(|_| "Role MD is not UTF-8")?;
    Ok(Role {
        index,
        title,
        path,
        revision,
        body,
    })
}
