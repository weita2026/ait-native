//! Bound the existing bulk plan to the selected Snapshot content, rather than
//! treating a shared physical container as publication authority.
use super::*;
use ait_core::pack_substrate::*;
use ait_core::remote_sync_local_store::{ZstdBulkLocalPack, ZstdBulkLocalPlan};
use sha2::{Digest, Sha256};
use std::path::Path;

type PackBytes = BTreeMap<String, Vec<u8>>;

fn text<'a>(value: &'a JsonValue, field: &str) -> Result<&'a str, String> {
    value[field]
        .as_str()
        .ok_or_else(|| format!("Package content requires {field}"))
}

fn rows<'a>(value: &'a JsonValue, field: &str) -> Result<&'a [JsonValue], String> {
    value[field]
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| format!("Package content requires {field}"))
}

fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn path_text(path: &Path) -> Result<&str, String> {
    path.to_str().ok_or("Package pack path is not UTF-8".into())
}

fn subset_id(prefix: &str, original: &str, members: &JsonValue) -> Result<String, String> {
    let seed = ait_core::json_support::JsonCodec::encode_serializable_to_vec_with_error_prefix(
        &json!(["workflow-package-content/v1", original, members]),
        ait_core::json_support::JsonEncodeOptions::compact(),
        "Package content identity",
    )
    .map_err(|error| error.to_string())?;
    Ok(format!(
        "{prefix}-{}",
        sha(&seed)[..12].to_ascii_uppercase()
    ))
}

// Copy once before reading indexes or members. The bytes eventually encoded
// cannot race a second read of the governed object store.
fn stage(
    packs: &BTreeMap<String, ZstdBulkLocalPack>,
    directory: &Path,
    tree: bool,
) -> Result<BTreeMap<String, ZstdBulkLocalPack>, String> {
    let mut staged = BTreeMap::new();
    for (id, source) in packs {
        let bytes = fs::read(&source.pack_abs_path).map_err(|error| error.to_string())?;
        let path = directory.join(id);
        fs::write(&path, bytes).map_err(|error| error.to_string())?;
        let format = text(&source.metadata, "pack_format")?;
        let (index, checksum) = if tree {
            (
                read_tree_pack_index_with_format(path_text(&path)?, format)?,
                tree_pack_index_checksum_with_format(path_text(&path)?, format)?,
            )
        } else {
            (
                read_pack_index_with_format(path_text(&path)?, format)?,
                pack_index_checksum_with_format(path_text(&path)?, format)?,
            )
        };
        if text(&index, "pack_id")? != id
            || index != source.metadata["pack_index"]
            || checksum.as_deref() != Some(text(&source.metadata, "pack_index_checksum")?)
        {
            return Err("Package source pack changed during content selection".into());
        }
        staged.insert(
            id.clone(),
            ZstdBulkLocalPack {
                pack_id: id.clone(),
                pack_abs_path: path,
                metadata: source.metadata.clone(),
            },
        );
    }
    Ok(staged)
}

struct Selection<'a> {
    plan: &'a ZstdBulkLocalPlan,
    trees: BTreeMap<String, JsonValue>,
    blobs: BTreeMap<String, Vec<u8>>,
    tree_readers: BTreeMap<String, TreePackEntryArchive>,
    blob_readers: BTreeMap<String, PackEntryArchive>,
    visiting: BTreeSet<String>,
}

impl Selection<'_> {
    fn enter(&mut self, id: &str) -> Result<(), String> {
        if self.visiting.len() >= 1024 || !self.visiting.insert(id.into()) {
            return Err("Package content dependency cycle or depth limit".into());
        }
        Ok(())
    }

    fn tree(&mut self, id: &str) -> Result<(), String> {
        if self.trees.contains_key(id) {
            return Ok(());
        }
        self.enter(id)?;
        let locator = self
            .plan
            .tree_locators
            .get(id)
            .ok_or("Required Tree locator missing")?;
        let pack = text(locator, "tree_pack_id")?;
        let source = self
            .plan
            .tree_packs
            .get(pack)
            .ok_or("Required Tree pack missing")?;
        if !self.tree_readers.contains_key(pack) {
            self.tree_readers.insert(
                pack.into(),
                TreePackEntryArchive::open_with_format(
                    path_text(&source.pack_abs_path)?,
                    text(&source.metadata, "pack_format")?,
                )?,
            );
        }
        let entry = rows(&source.metadata["pack_index"], "trees")?
            .iter()
            .find(|entry| entry["tree_id"].as_str() == Some(id))
            .ok_or("Required Tree is absent from its physical pack")?;
        if locator["entry_count"] != entry["entry_count"]
            || locator["tree_pack_checksum"] != entry["checksum"]
        {
            return Err("Required Tree locator disagrees with its physical pack".into());
        }
        let count = entry["entry_count"]
            .as_u64()
            .and_then(|value| usize::try_from(value).ok())
            .ok_or("Invalid Tree entry count")?;
        let entries = self
            .tree_readers
            .get_mut(pack)
            .expect("Tree reader")
            .read_tree_by_entry_name(
                id,
                text(entry, "entry_name")?,
                count,
                text(entry, "checksum")?,
            )?;
        for entry in entries.as_array().ok_or("Invalid native Tree rows")? {
            match text(entry, "entry_type")? {
                "tree" => self.tree(text(entry, "target_id")?)?,
                "blob" => {
                    let blob = text(entry, "target_id")?;
                    self.blob(blob)?;
                    if entry["size_bytes"]
                        .as_u64()
                        .is_some_and(|size| size != self.blobs[blob].len() as u64)
                    {
                        return Err("Tree Blob size disagrees with its selected content".into());
                    }
                }
                _ => return Err("Unsupported package Tree entry kind".into()),
            }
        }
        self.trees.insert(id.into(), entries);
        self.visiting.remove(id);
        Ok(())
    }

    fn blob(&mut self, id: &str) -> Result<(), String> {
        if self.blobs.contains_key(id) {
            return Ok(());
        }
        self.enter(id)?;
        let locator = self
            .plan
            .blob_locators
            .get(id)
            .ok_or("Required Blob locator missing")?;
        let pack = text(locator, "pack_id")?;
        let source = self
            .plan
            .object_packs
            .get(pack)
            .ok_or("Required Blob pack missing")?;
        let entry = rows(&source.metadata["pack_index"], "entries")?
            .iter()
            .find(|entry| entry["blob_id"].as_str() == Some(id))
            .ok_or("Required Blob is absent from its physical pack")?;
        for (local, physical) in [
            ("pack_entry_name", "entry_name"),
            ("pack_entry_type", "entry_type"),
            ("pack_base_blob_id", "base_blob_id"),
            ("pack_chain_depth", "chain_depth"),
            ("size_bytes", "uncompressed_byte_length"),
            ("sha256", "checksum"),
        ] {
            if locator[local] != entry[physical] {
                return Err("Required Blob locator disagrees with its physical pack".into());
            }
        }
        if let Some(base) = entry["base_blob_id"].as_str() {
            self.blob(base)?;
        }
        if !self.blob_readers.contains_key(pack) {
            self.blob_readers.insert(
                pack.into(),
                PackEntryArchive::open_with_format(
                    path_text(&source.pack_abs_path)?,
                    text(&source.metadata, "pack_format")?,
                )?,
            );
        }
        let bytes = self
            .blob_readers
            .get_mut(pack)
            .expect("Blob reader")
            .read_entry(
                text(entry, "entry_name")?,
                Some(&self.blobs),
                MAX_DELTA_CHAIN_READ_DEPTH,
            )?;
        let checksum = sha(&bytes);
        if checksum != text(locator, "sha256")?
            || locator["size_bytes"].as_u64() != Some(bytes.len() as u64)
            || id != format!("BLB-{}", &checksum[..20])
        {
            return Err("Selected Blob content identity or size mismatch".into());
        }
        self.blobs.insert(id.into(), bytes);
        self.visiting.remove(id);
        Ok(())
    }
}

fn metadata(
    original: &JsonValue,
    id: &str,
    stats: &JsonValue,
    tree: bool,
) -> Result<JsonValue, String> {
    let count = if tree { "tree_count" } else { "member_count" };
    Ok(
        json!({"pack_id":id,"status":"ready",(count):stats[count],"total_bytes":stats["total_bytes"],
        "pack_path":if tree {default_tree_pack_relative_path(id)} else {default_object_pack_relative_path(id)},
        "pack_format":stats["pack_format"],"pack_index_entry_name":stats["pack_index_entry_name"],
        "pack_index_checksum":stats["pack_index_checksum"],"created_at":text(original,"created_at")?,
        "pack_index":stats["pack_index"]}),
    )
}

fn export_objects(
    plan: &mut ZstdBulkLocalPlan,
    blobs: &BTreeMap<String, Vec<u8>>,
    directory: &Path,
) -> Result<PackBytes, String> {
    let mut output = BTreeMap::new();
    let mut packs = BTreeMap::new();
    plan.blob_locators.retain(|id, _| blobs.contains_key(id));
    for (old, source) in &plan.object_packs {
        let selected = plan
            .blob_locators
            .iter()
            .filter(|(_, row)| row["pack_id"].as_str() == Some(old))
            .map(|(id, _)| id.clone())
            .collect::<BTreeSet<_>>();
        if selected.is_empty() {
            continue;
        }
        // Even an exact index does not prove byte coverage of its container or
        // decoded chunks. Only verified selected members enter a fresh archive.
        let mut members = Vec::new();
        for id in &selected {
            let locator = &plan.blob_locators[id];
            let data = &blobs[id];
            members.push(if let Some(base) = locator["pack_base_blob_id"].as_str() {
                build_git_binary_delta_member(text(locator,"pack_entry_name")?, id, base, &blobs[base], data,
                    locator["pack_chain_depth"].as_u64().and_then(|value| usize::try_from(value).ok()).ok_or("Invalid delta depth")?)
            } else {
                json!({"blob_id":id,"entry_name":format!("blobs/{id}"),"data":data,"entry_type":"full","chain_depth":0})
            });
        }
        let members = json!(members);
        let id = subset_id("PCK", old, &members)?;
        let path = directory.join(&id);
        let stats = write_pack_archive(
            path_text(&path)?,
            &id,
            CONTENT_ADDRESSED_PACK_INDEX_CREATED_AT,
            &members,
        )?;
        let meta = metadata(&source.metadata, &id, &stats, false)?;
        let actual = read_pack_index(path_text(&path)?)?;
        let actual_ids = rows(&actual, "entries")?
            .iter()
            .map(|row| text(row, "blob_id"))
            .collect::<Result<BTreeSet<_>, _>>()?;
        if actual != meta["pack_index"]
            || actual_ids != selected.iter().map(String::as_str).collect()
        {
            return Err("Exported object pack exceeds the selected content closure".into());
        }
        for blob in &selected {
            plan.blob_locators.get_mut(blob).expect("selected Blob")["pack_id"] = json!(id);
        }
        output.insert(
            id.clone(),
            fs::read(&path).map_err(|error| error.to_string())?,
        );
        packs.insert(
            id.clone(),
            ZstdBulkLocalPack {
                pack_id: id,
                pack_abs_path: path,
                metadata: meta,
            },
        );
    }
    plan.object_packs = packs;
    Ok(output)
}

fn export_trees(
    plan: &mut ZstdBulkLocalPlan,
    trees: &BTreeMap<String, JsonValue>,
    roots: &BTreeMap<String, String>,
    retained: &BTreeSet<String>,
    directory: &Path,
) -> Result<PackBytes, String> {
    let mut output = BTreeMap::new();
    let mut packs = BTreeMap::new();
    let mut remap = BTreeMap::new();
    let mut locations = BTreeMap::new();
    plan.tree_locators.retain(|id, _| trees.contains_key(id));
    for (old, source) in &plan.tree_packs {
        let selected = plan
            .tree_locators
            .iter()
            .filter(|(_, row)| row["tree_pack_id"].as_str() == Some(old))
            .map(|(id, _)| id.clone())
            .collect::<BTreeSet<_>>();
        if selected.is_empty() {
            continue;
        }
        let tree_rows = selected.iter().map(|id| json!({"tree_id":id,"entry_count":trees[id].as_array().expect("Tree rows").len()})).collect::<Vec<_>>();
        let entries = selected
            .iter()
            .flat_map(|id| trees[id].as_array().expect("Tree rows").iter().cloned())
            .collect::<Vec<_>>();
        let members = build_tree_pack_members(&json!(tree_rows), &json!(entries))?;
        let id = subset_id("TPK", old, &members)?;
        let path = directory.join(&id);
        let stats = write_tree_pack_archive(
            path_text(&path)?,
            &id,
            CONTENT_ADDRESSED_PACK_INDEX_CREATED_AT,
            &members,
        )?;
        let meta = metadata(&source.metadata, &id, &stats, true)?;
        let actual = read_tree_pack_index(path_text(&path)?)?;
        let entries = rows(&actual, "trees")?;
        let actual_ids = entries
            .iter()
            .map(|row| text(row, "tree_id"))
            .collect::<Result<BTreeSet<_>, _>>()?;
        if actual != meta["pack_index"]
            || actual_ids != selected.iter().map(String::as_str).collect()
        {
            return Err("Exported Tree pack exceeds the selected content closure".into());
        }
        for entry in entries {
            let tree = text(entry, "tree_id")?;
            locations.insert(
                tree.to_string(),
                (id.clone(), entry["entry_ordinal"].clone()),
            );
            let locator = plan.tree_locators.get_mut(tree).expect("selected Tree");
            locator["tree_pack_id"] = json!(id);
            locator["tree_pack_checksum"] = entry["checksum"].clone();
        }
        remap.insert(old.clone(), id.clone());
        output.insert(
            id.clone(),
            fs::read(&path).map_err(|error| error.to_string())?,
        );
        packs.insert(
            id.clone(),
            ZstdBulkLocalPack {
                pack_id: id,
                pack_abs_path: path,
                metadata: meta,
            },
        );
    }
    for (snapshot, root) in roots {
        // Canonical Remote Snapshots bind immutable physical roots. Their
        // existing packs remain available through the retained-base reader.
        if !retained.contains(snapshot) {
            let (pack, ordinal) = locations.get(root).ok_or("Exported Commit root missing")?;
            let row = plan.snapshots.get_mut(snapshot).expect("selected Commit");
            row["root_tree_pack_id"] = json!(pack);
            row["root_entry_ordinal"] = ordinal.clone();
        }
    }
    plan.tree_pack_order = plan
        .tree_pack_order
        .iter()
        .filter_map(|id| remap.get(id).cloned())
        .collect();
    plan.tree_packs = packs;
    Ok(output)
}

pub(super) fn export(
    repo: &RepoRuntime,
    plan: &mut ZstdBulkLocalPlan,
    retained: &BTreeSet<String>,
) -> Result<(PackBytes, PackBytes), String> {
    let temporary = fs::canonicalize(std::env::temp_dir()).map_err(|error| error.to_string())?;
    for root in [repo.authoritative_repo_root(), repo.workspace_root()] {
        if temporary.starts_with(fs::canonicalize(root).map_err(|error| error.to_string())?) {
            return Err(
                "Package content export requires private storage outside the governed checkout"
                    .into(),
            );
        }
    }
    let directory = tempfile::Builder::new()
        .prefix("ait-package-content-")
        .tempdir_in(temporary)
        .map_err(|error| error.to_string())?;
    set_portable_mode(directory.path(), 0o700).map_err(|error| error.to_string())?;
    plan.object_packs = stage(&plan.object_packs, directory.path(), false)?;
    plan.tree_packs = stage(&plan.tree_packs, directory.path(), true)?;
    let mut roots = BTreeMap::new();
    let mut selection = Selection {
        plan,
        trees: BTreeMap::new(),
        blobs: BTreeMap::new(),
        tree_readers: BTreeMap::new(),
        blob_readers: BTreeMap::new(),
        visiting: BTreeSet::new(),
    };
    for (id, row) in &plan.snapshots {
        let pack = plan
            .tree_packs
            .get(text(row, "root_tree_pack_id")?)
            .ok_or("Selected Commit root pack missing")?;
        let ordinal = row["root_entry_ordinal"]
            .as_u64()
            .and_then(|value| usize::try_from(value).ok())
            .ok_or("Invalid Commit root ordinal")?;
        let root = read_tree_pack_tree_by_ordinal(path_text(&pack.pack_abs_path)?, ordinal)?;
        let tree = text(&root, "tree_id")?;
        roots.insert(id.clone(), tree.to_string());
        selection.tree(tree)?;
    }
    let Selection { trees, blobs, .. } = selection;
    let objects = export_objects(plan, &blobs, directory.path())?;
    let trees = export_trees(plan, &trees, &roots, retained, directory.path())?;
    Ok((objects, trees))
}
