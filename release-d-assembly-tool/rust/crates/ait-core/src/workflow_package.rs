//! Released workflow-package/v1 transient archive. Physical DB records and
//! indexes never enter this format; row encodings reuse the bulk transport.
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Cursor, Read, Write};

use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::repository_pack_json::{ZstdBulkCommitRequest, ZstdBulkCommitRequestJson};

mod abandonment;
mod completion;
mod execution;
pub use abandonment::{PackageAbandonment, PackageAbandonmentState};
pub use completion::{
    lookup_package_completion, PackageChangeMapping, PackageChangeMappingExpectation,
    PackageCompletion, PackageCompletionOutcome, PackageMapping, PackageMappingExpectation,
    PackageReadResource, PackageSnapshotOwnerExpectation,
};
pub use execution::{
    package_response_data, PackageAvailability, PackageCiState, PackageExecution,
    PreparedPackageExecution,
};

pub const WORKFLOW_PACKAGE_CONTRACT: &str = "workflow-package/v1";
pub const WORKFLOW_PACKAGE_MEDIA_TYPE: &str = "application/vnd.ait.workflow-package.v1+zstd";
pub const MIXED_WORKFLOW_PACKAGE_CONTRACT: &str = "workflow-package/v2";
pub const MIXED_WORKFLOW_PACKAGE_MEDIA_TYPE: &str = "application/vnd.ait.workflow-package.v2+zstd";

/// Inspect the leading manifest without extracting files. This does not verify
/// the remaining archive inventory or pack bodies; Server validation still owns
/// full package admission. The inspection has a 16 MiB manifest bound.
pub fn inspect_workflow_package_manifest(bytes: &[u8]) -> Result<Value, String> {
    const LIMIT: u64 = 16 * 1024 * 1024;
    let error = |error| format!("Workflow package manifest: {error}");
    let mut decoder = zstd::stream::read::Decoder::new(bytes).map_err(error)?;
    decoder.window_log_max(27).map_err(error)?;
    let mut archive = tar::Archive::new(decoder.single_frame());
    let mut entries = archive.entries().map_err(error)?;
    let mut entry = entries
        .next()
        .ok_or("Workflow package manifest is missing")?
        .map_err(error)?;
    if entry.path_bytes().as_ref() != b"manifest.json" || !entry.header().entry_type().is_file() {
        return Err("Workflow package must begin with its regular manifest.json".into());
    }
    if entry.size() == 0 || entry.size() > LIMIT {
        return Err("Workflow package manifest size is outside inspection bounds".into());
    }
    let mut body = Vec::new();
    entry
        .by_ref()
        .take(LIMIT + 1)
        .read_to_end(&mut body)
        .map_err(error)?;
    let value: Value = serde_json::from_slice(&body).map_err(|error| error.to_string())?;
    match value["contract"].as_str() {
        Some(WORKFLOW_PACKAGE_CONTRACT) if value.get("side_history").is_none() => {}
        Some(MIXED_WORKFLOW_PACKAGE_CONTRACT)
            if value["side_history"]
                .as_array()
                .is_some_and(|groups| !groups.is_empty()) => {}
        _ => return Err("Unsupported or inconsistent workflow package manifest contract".into()),
    }
    Ok(value)
}

#[derive(Clone, Debug)]
pub struct WorkflowPackageManifest {
    pub repository_index: u32,
    pub target_line: String,
    pub base_snapshot_id: String,
    pub revision_snapshot_id: String,
    pub author_mode: String,
    pub summary: Option<String>,
    pub history_entries: Vec<Value>,
    pub side_history: Vec<WorkflowPackageSideHistory>,
    pub content: ZstdBulkCommitRequest,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkflowPackageSideHistory {
    pub local_line_index: u32,
    pub local_line_name: String,
    pub history_entries: Vec<Value>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EncodedWorkflowPackage {
    pub bytes: Vec<u8>,
    pub package_hash: String,
}

impl WorkflowPackageManifest {
    pub fn media_type(&self) -> &'static str {
        if self.side_history.is_empty() {
            WORKFLOW_PACKAGE_MEDIA_TYPE
        } else {
            MIXED_WORKFLOW_PACKAGE_MEDIA_TYPE
        }
    }

    pub fn to_value(&self) -> Result<Value, String> {
        let summary = crate::patchset_summary::require_aggregate_summary(self.summary.as_deref())?;
        for (field, value) in [
            ("target_line", &self.target_line),
            ("author_mode", &self.author_mode),
        ] {
            if value.is_empty() || value.trim() != value {
                return Err(format!("Workflow package requires exact {field}"));
            }
        }
        for id in [&self.base_snapshot_id, &self.revision_snapshot_id] {
            if !id.is_ascii()
                || id.trim() != id
                || crate::content_binary_db::snapshot_hash48_from_id(id).is_err()
            {
                return Err("Workflow package requires existing Snapshot ID syntax".into());
            }
        }
        if self.history_entries.is_empty() {
            return Err("Workflow package requires its main receipt chain".into());
        }
        validate_package_source_count(
            self.history_entries.len()
                + self
                    .side_history
                    .iter()
                    .map(|group| group.history_entries.len())
                    .sum::<usize>(),
        )?;
        validate_history(&self.history_entries, false)?;
        let mut content = self.content.clone();
        if content.contract.is_some()
            || content.generation_key.is_some()
            || content.line_update.is_some()
            || content.capture_binding.is_some()
        {
            return Err("Workflow package content cannot publish metadata or carry capture/generation state".into());
        }
        content.object_packs = unique_rows(content.object_packs, |row| &row.pack_id)?;
        content.tree_packs = unique_rows(content.tree_packs, |row| &row.pack_id)?;
        content.blob_locators = unique_rows(content.blob_locators, |row| &row.blob_id)?;
        content.tree_locators = unique_rows(content.tree_locators, |row| &row.tree_id)?;
        content.snapshots = unique_rows(content.snapshots, |row| &row.snapshot_id)?;
        let mut ordered = Vec::with_capacity(content.snapshots.len());
        let mut remaining = content
            .snapshots
            .into_iter()
            .map(|row| (row.snapshot_id.clone(), row))
            .collect::<BTreeMap<_, _>>();
        while !remaining.is_empty() {
            let next = remaining
                .iter()
                .find(|(_, row)| {
                    row.parent_snapshot_ids
                        .iter()
                        .all(|parent| !remaining.contains_key(parent))
                })
                .map(|(id, _)| id.clone())
                .ok_or("Workflow package Snapshot ancestry contains a cycle")?;
            ordered.push(
                remaining
                    .remove(&next)
                    .expect("selected remaining Snapshot"),
            );
        }
        content.snapshots = ordered;
        let graph = content
            .snapshots
            .iter()
            .map(|row| (row.snapshot_id.as_str(), row.parent_snapshot_ids.as_slice()))
            .collect::<BTreeMap<_, _>>();
        require_package_ancestry(&graph, &self.base_snapshot_id, &self.revision_snapshot_id)?;
        let history = canonical_history(&self.history_entries, &graph)?;
        let mut side = self.side_history.clone();
        if !side.is_empty() {
            validate_mixed_history(self, &graph, &mut side)?;
        }
        let mut content_value = ZstdBulkCommitRequestJson::stateless().encode_value(&content)?;
        content_value["capture_binding"] = Value::Null;
        let mut manifest = json!({
            "contract":WORKFLOW_PACKAGE_CONTRACT,
            "repository_index":self.repository_index,
            "target_line":self.target_line,
            "base_snapshot_id":self.base_snapshot_id,
            "revision_snapshot_id":self.revision_snapshot_id,
            "author_mode":self.author_mode,
            "history_entries":history,
            "content":content_value,
        });
        manifest["summary"] = Value::String(summary.to_string());
        if !side.is_empty() {
            manifest["contract"] = json!(MIXED_WORKFLOW_PACKAGE_CONTRACT);
            manifest["side_history"] = json!(side);
        }
        canonical_json(&manifest)
    }

    pub fn encode(
        &self,
        objects: &BTreeMap<String, Vec<u8>>,
        trees: &BTreeMap<String, Vec<u8>>,
    ) -> Result<EncodedWorkflowPackage, String> {
        validate_pack_names(objects.keys(), true)?;
        validate_pack_names(trees.keys(), false)?;
        let value = self.to_value()?;
        for (field, supplied) in [("object_packs", objects), ("tree_packs", trees)] {
            let declared = value["content"][field]
                .as_array()
                .ok_or("Package pack rows missing")?
                .iter()
                .map(|row| row["pack_id"].as_str().ok_or("Package pack ID missing"))
                .collect::<Result<BTreeSet<_>, _>>()?;
            if declared != supplied.keys().map(String::as_str).collect() {
                return Err(format!(
                    "Workflow package {field} bytes must exactly match declared pack IDs"
                ));
            }
        }
        let manifest = serde_json::to_vec(&value).map_err(|error| error.to_string())?;
        let mut archive = tar::Builder::new(Vec::new());
        append_regular(&mut archive, "manifest.json", &manifest)?;
        for (prefix, packs) in [("objects", objects), ("trees", trees)] {
            for (id, bytes) in packs {
                append_regular(&mut archive, &format!("{prefix}/{id}"), bytes)?;
            }
        }
        let tar_bytes = archive.into_inner().map_err(|error| error.to_string())?;
        let mut encoder =
            zstd::stream::write::Encoder::new(Vec::new(), 3).map_err(|error| error.to_string())?;
        encoder
            .include_contentsize(true)
            .map_err(|error| error.to_string())?;
        encoder
            .include_checksum(false)
            .map_err(|error| error.to_string())?;
        encoder
            .set_pledged_src_size(Some(tar_bytes.len() as u64))
            .map_err(|error| error.to_string())?;
        encoder
            .write_all(&tar_bytes)
            .map_err(|error| error.to_string())?;
        let bytes = encoder.finish().map_err(|error| error.to_string())?;
        let package_hash = format!("{:x}", Sha256::digest(&bytes));
        Ok(EncodedWorkflowPackage {
            bytes,
            package_hash,
        })
    }
}

fn validate_mixed_history(
    manifest: &WorkflowPackageManifest,
    graph: &BTreeMap<&str, &[String]>,
    side: &mut [WorkflowPackageSideHistory],
) -> Result<(), String> {
    if manifest.target_line != "main" {
        return Err("Mixed workflow packages require the existing main integration target".into());
    }
    let introduced = mixed_side_snapshot_introductions(
        graph,
        &manifest.base_snapshot_id,
        &manifest.revision_snapshot_id,
    )?;
    side.sort_by_key(|group| group.local_line_index);
    let mut lines = BTreeSet::new();
    let mut names = BTreeSet::new();
    let mut tasks = BTreeSet::new();
    let mut snapshots = BTreeSet::new();
    for (position, entries) in std::iter::once(&manifest.history_entries)
        .chain(side.iter().map(|group| &group.history_entries))
        .enumerate()
    {
        validate_history(entries, position != 0)?;
        for entry in entries {
            if !tasks.insert(entry["local_task_id"].as_str().expect("validated Task ID"))
                || entry["snapshots"]
                    .as_array()
                    .expect("validated ownership")
                    .iter()
                    .any(|row| {
                        !snapshots
                            .insert(row["snapshot_id"].as_str().expect("validated Snapshot ID"))
                    })
            {
                return Err("Mixed package repeats a Task or an owned Snapshot".into());
            }
        }
    }
    for group in side {
        if group.local_line_name.is_empty()
            || group.local_line_name.trim() != group.local_line_name
            || group.local_line_name == manifest.target_line
            || !names.insert(group.local_line_name.clone())
            || !lines.insert(group.local_line_index)
            || group.history_entries.is_empty()
        {
            return Err("Mixed package requires distinct original side branches and nonempty receipt groups".into());
        }
        if group.history_entries.iter().all(|entry| {
            entry["snapshots"]
                .as_array()
                .expect("validated ownership")
                .is_empty()
        }) {
            return Err(
                "Mixed package requires an admitted advancing side receipt for every branch".into(),
            );
        }
        for entry in &group.history_entries {
            let landed = entry["landed_snapshot_id"]
                .as_str()
                .expect("validated side result");
            let sources = entry["snapshots"].as_array().expect("validated ownership");
            if !sources.is_empty()
                && (introduced.get(landed) != Some(&1)
                    || !sources.iter().any(|row| row["snapshot_id"] == landed))
            {
                return Err(format!("Mixed source {landed} needs one introducing secondary parent and exact receipt-result ownership"));
            }
        }
        group.history_entries = canonical_history(&group.history_entries, graph)?;
    }
    Ok(())
}

/// Count the non-primary edges on the tested first-parent interval that
/// introduce each reachable Snapshot. Multiple introducing edges are ambiguous.
pub fn mixed_side_snapshot_introductions<'a>(
    graph: &BTreeMap<&'a str, &'a [String]>,
    base: &'a str,
    tested: &'a str,
) -> Result<BTreeMap<&'a str, usize>, String> {
    fn ancestors<'a>(graph: &BTreeMap<&'a str, &'a [String]>, head: &'a str) -> BTreeSet<&'a str> {
        let mut seen = BTreeSet::new();
        let mut pending = vec![head];
        while let Some(id) = pending.pop() {
            if seen.insert(id) {
                if let Some(parents) = graph.get(id) {
                    pending.extend(parents.iter().map(String::as_str));
                }
            }
        }
        seen
    }
    let base_history = ancestors(graph, base);
    let mut cursor = tested;
    let mut spine = BTreeSet::new();
    let mut introduced = BTreeMap::new();
    while cursor != base {
        if !spine.insert(cursor) {
            return Err("Mixed package first-parent chain contains a cycle".into());
        }
        let (primary, secondary) = graph
            .get(cursor)
            .and_then(|parents| parents.split_first())
            .ok_or("Mixed package base is missing from the tested first-parent chain")?;
        if !secondary.is_empty() {
            let primary_history = ancestors(graph, primary);
            for parent in secondary {
                if !graph.contains_key(parent.as_str()) {
                    return Err("Mixed package has no evidence for a secondary parent".into());
                }
                for &id in ancestors(graph, parent).difference(&primary_history) {
                    if !base_history.contains(id) && graph.contains_key(id) {
                        *introduced.entry(id).or_insert(0) += 1;
                    }
                }
            }
        }
        cursor = primary;
    }
    Ok(introduced)
}

fn canonical_history(
    entries: &[Value],
    graph: &BTreeMap<&str, &[String]>,
) -> Result<Vec<Value>, String> {
    let mut previous = None;
    for entry in entries {
        let start = entry["pre_land_target_snapshot_id"]
            .as_str()
            .expect("validated receipt base");
        let end = entry["landed_snapshot_id"]
            .as_str()
            .expect("validated receipt revision");
        if let Some(previous) = previous {
            require_package_ancestry(graph, previous, start)?;
        }
        require_package_ancestry(graph, start, end)?;
        previous = Some(end);
        for change in entry["changes"].as_array().expect("validated Changes") {
            if !graph.contains_key(
                change["change"]["fork_snapshot_id"]
                    .as_str()
                    .expect("validated fork"),
            ) {
                return Err("Package is missing an original Change fork Snapshot".into());
            }
        }
    }
    let mut history = entries.to_vec();
    for entry in &mut history {
        let snapshots = entry["snapshots"]
            .as_array_mut()
            .expect("validated Snapshot inventory");
        let mut remaining = snapshots
            .iter()
            .map(|row| {
                row["snapshot_id"]
                    .as_str()
                    .expect("validated Snapshot")
                    .to_string()
            })
            .collect::<BTreeSet<_>>();
        if remaining.iter().any(|id| !graph.contains_key(id.as_str())) {
            return Err("Package is missing governed Snapshot content".into());
        }
        // Each array has its own canonical domain. Parents outside this
        // entry do not delay its independent roots as global content can.
        let mut order = BTreeMap::new();
        while !remaining.is_empty() {
            let next = remaining
                .iter()
                .find(|id| {
                    graph[id.as_str()]
                        .iter()
                        .all(|parent| !remaining.contains(parent))
                })
                .cloned()
                .ok_or("Workflow package owned Snapshot ancestry contains a cycle")?;
            order.insert(next.clone(), order.len());
            remaining.remove(&next);
        }
        snapshots
            .sort_by_key(|row| order[row["snapshot_id"].as_str().expect("validated Snapshot")]);
    }
    Ok(history)
}

/// Package capacity is independent of Repository Task-key capacity.
pub fn validate_package_source_count(count: usize) -> Result<(), String> {
    if !(1..=64).contains(&count) {
        return Err(
            "Workflow package requires 1..64 source Tasks; do not split or omit history".into(),
        );
    }
    Ok(())
}

fn unique_rows<T: Eq>(rows: Vec<T>, key: impl Fn(&T) -> &String) -> Result<Vec<T>, String> {
    let mut ordered = BTreeMap::new();
    for row in rows {
        let id = key(&row).clone();
        if let Some(previous) = ordered.get(&id) {
            if previous != &row {
                return Err(format!("Conflicting workflow package rows for {id}"));
            }
        } else {
            ordered.insert(id, row);
        }
    }
    Ok(ordered.into_values().collect())
}

fn require_package_ancestry(
    graph: &BTreeMap<&str, &[String]>,
    ancestor: &str,
    descendant: &str,
) -> Result<(), String> {
    if !graph.contains_key(ancestor) || !graph.contains_key(descendant) {
        return Err("Package is missing an original receipt or tested Snapshot endpoint".into());
    }
    let mut pending = vec![descendant];
    let mut seen = BTreeSet::new();
    while let Some(id) = pending.pop() {
        if id == ancestor {
            return Ok(());
        }
        if seen.insert(id) {
            if let Some(parents) = graph.get(id) {
                pending.extend(parents.iter().map(String::as_str));
            }
        }
    }
    Err("Package receipt or tested Snapshot chain cannot resolve its exact ancestry".into())
}

fn is_package_change_id(id: &str) -> bool {
    id.strip_prefix("C-")
        .and_then(|value| value.parse::<u8>().ok())
        .is_some_and(|ordinal| (1..=64).contains(&ordinal) && id == format!("C-{ordinal:02}"))
}

fn validate_history(entries: &[Value], allow_trailing_noop: bool) -> Result<(), String> {
    fn exact<'a>(
        value: &'a Value,
        keys: &[&str],
    ) -> Result<&'a serde_json::Map<String, Value>, String> {
        let object = value
            .as_object()
            .ok_or("Package history row must be an object")?;
        if object.len() != keys.len() || keys.iter().any(|key| !object.contains_key(*key)) {
            return Err("Package history row has missing, legacy or unknown fields".into());
        }
        Ok(object)
    }
    fn text<'a>(value: &'a Value, key: &str) -> Result<&'a str, String> {
        value[key]
            .as_str()
            .filter(|text| !text.is_empty() && text.trim() == *text)
            .ok_or_else(|| format!("Package history requires exact {key}"))
    }
    fn nullable(value: &Value, key: &str) -> Result<(), String> {
        if value[key].is_null() {
            Ok(())
        } else {
            text(value, key).map(|_| ())
        }
    }
    let mut tasks = BTreeSet::new();
    let mut snapshots = BTreeSet::new();
    let mut previous_time = 0;
    for (position, entry) in entries.iter().enumerate() {
        exact(
            entry,
            &[
                "local_task_id",
                "expected_remote_task_id",
                "task",
                "changes",
                "pre_land_target_snapshot_id",
                "landed_snapshot_id",
                "landed_at_s",
                "snapshots",
            ],
        )?;
        let task = text(entry, "local_task_id")?;
        nullable(entry, "expected_remote_task_id")?;
        if !tasks.insert(task) {
            return Err("Package history repeats a Task".into());
        }
        text(entry, "pre_land_target_snapshot_id")?;
        text(entry, "landed_snapshot_id")?;
        let landed_at = entry["landed_at_s"]
            .as_u64()
            .filter(|time| *time > 0 && *time >= previous_time)
            .ok_or("Package history requires real ordered successful receipt times")?;
        previous_time = landed_at;
        let mut changes = BTreeSet::new();
        let mut previous_ordinal = String::new();
        for change in entry["changes"]
            .as_array()
            .ok_or("Package history requires changes array")?
        {
            exact(
                change,
                &[
                    "local_change_id",
                    "local_change_ref",
                    "expected_remote_change_ref",
                    "change",
                ],
            )?;
            let id = text(change, "local_change_id")?;
            if !is_package_change_id(id)
                || id <= previous_ordinal.as_str()
                || text(change, "local_change_ref")? != format!("{task}/{id}")
                || !changes.insert(text(change, "local_change_ref")?)
            {
                return Err(
                    "Package Change history is reordered, duplicated or differently owned".into(),
                );
            }
            previous_ordinal = id.to_string();
            nullable(change, "expected_remote_change_ref")?;
            exact(
                &change["change"],
                &["title", "base_line", "fork_snapshot_id"],
            )?;
            for field in ["title", "base_line", "fork_snapshot_id"] {
                text(&change["change"], field)?;
            }
        }
        let source = entry["snapshots"]
            .as_array()
            .ok_or("Package history requires owned Snapshot inventory")?;
        if source.is_empty()
            && !(changes.is_empty()
                && entry["pre_land_target_snapshot_id"] == entry["landed_snapshot_id"]
                && entries
                    .get(position + 1)
                    .map_or(allow_trailing_noop, |next| {
                        next["pre_land_target_snapshot_id"] == entry["landed_snapshot_id"]
                    })
                && position.checked_sub(1).is_none_or(|previous| {
                    entries[previous]["landed_snapshot_id"] == entry["landed_snapshot_id"]
                }))
        {
            return Err("Package history requires owned Snapshot inventory except for a pure intermediate no-op at its chain anchor".into());
        }
        for snapshot in source {
            exact(
                snapshot,
                &["snapshot_id", "created_at_s", "local_change_ref"],
            )?;
            if !snapshots.insert(text(snapshot, "snapshot_id")?)
                || snapshot["created_at_s"].as_u64().is_none()
            {
                return Err("Package Snapshot history is duplicated or has no domain time".into());
            }
            nullable(snapshot, "local_change_ref")?;
            if let Some(reference) = snapshot["local_change_ref"].as_str() {
                if !changes.contains(reference) {
                    return Err(
                        "Package Snapshot Change owner is absent from its Task history".into(),
                    );
                }
            }
        }
    }
    Ok(())
}

fn canonical_json(value: &Value) -> Result<Value, String> {
    match value {
        Value::Object(object) => {
            let sorted = object.iter().collect::<BTreeMap<_, _>>();
            sorted
                .into_iter()
                .map(|(key, value)| Ok((key.clone(), canonical_json(value)?)))
                .collect::<Result<serde_json::Map<_, _>, String>>()
                .map(Value::Object)
        }
        Value::Array(values) => values
            .iter()
            .map(canonical_json)
            .collect::<Result<Vec<_>, _>>()
            .map(Value::Array),
        Value::Number(number) if !number.is_i64() && !number.is_u64() => {
            Err("Workflow package numbers must be integers".into())
        }
        _ => Ok(value.clone()),
    }
}

fn validate_pack_names<'a>(
    names: impl Iterator<Item = &'a String>,
    objects: bool,
) -> Result<(), String> {
    for name in names {
        if !name.is_ascii() || name.trim() != name {
            return Err("Invalid workflow package pack filename".into());
        }
        if objects {
            crate::content_binary_db::object_pack_hash48_from_id(name)
        } else {
            crate::content_binary_db::tree_pack_hash48_from_id(name)
        }
        .map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn append_regular(
    archive: &mut tar::Builder<Vec<u8>>,
    path: &str,
    bytes: &[u8],
) -> Result<(), String> {
    let mut header = tar::Header::new_ustar();
    header.set_entry_type(tar::EntryType::Regular);
    header.set_mode(0o644);
    header.set_uid(0);
    header.set_gid(0);
    header.set_mtime(0);
    header.set_size(bytes.len() as u64);
    header.set_cksum();
    archive
        .append_data(&mut header, path, Cursor::new(bytes))
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests;
