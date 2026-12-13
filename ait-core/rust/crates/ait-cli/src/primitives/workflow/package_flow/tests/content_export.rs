use super::*;
use ait_core::pack_substrate::*;
use ait_core::remote_sync_local_store::{ZstdBulkLocalPack, ZstdBulkLocalPlan};
use std::io::Read;

const TIME: &str = "2026-12-08T00:00:00Z";
const ROOT: &str = "TRE-00000000000000000001";
const CHILD: &str = "TRE-00000000000000000002";
const BASE: &str = "TRE-00000000000000000003";
const EXCLUDED_TREE: &str = "TRE-00000000000000000004";

fn blob(data: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    ait_core::content_binary_db::blob_id_from_sha256(&Sha256::digest(data).into())
}

fn full(id: &str, data: &[u8]) -> JsonValue {
    json!({"blob_id":id,"entry_name":format!("blobs/{id}"),"data":data,"entry_type":"full","chain_depth":0})
}

fn pack(path: std::path::PathBuf, id: &str, mut stats: JsonValue) -> ZstdBulkLocalPack {
    stats["pack_id"] = json!(id);
    stats["created_at"] = json!(TIME);
    stats["status"] = json!("ready");
    ZstdBulkLocalPack {
        pack_id: id.into(),
        pack_abs_path: path,
        metadata: stats,
    }
}

fn mixed_plan(
    root: &std::path::Path,
) -> (
    ZstdBulkLocalPlan,
    BTreeMap<String, Vec<u8>>,
    BTreeSet<String>,
) {
    let base_data = b"allowed delta base: aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\n".to_vec();
    let data = b"allowed delta base: aaaaaaaaaaaaaabbbbbbaaaaaaaaaaaaaaaa\n".to_vec();
    let secret = b"UNAPPROVED LOCAL PRIVATE CONTENT MUST NOT TRAVEL\n".to_vec();
    let base = blob(&base_data);
    let selected = blob(&data);
    let excluded = blob(&secret);
    let mut object_packs = BTreeMap::new();
    let mut blob_locators = BTreeMap::new();
    // A selected delta needs a base in a different shared physical pack.
    for (id, members) in [
        (
            "PCK-000000000001",
            json!([full(&base, &base_data), full(&excluded, &secret)]),
        ),
        (
            "PCK-000000000002",
            json!([
                build_git_binary_delta_member(
                    &format!("blobs/{selected}"),
                    &selected,
                    &base,
                    &base_data,
                    &data,
                    1
                ),
                full(&excluded, &secret)
            ]),
        ),
    ] {
        let path = root.join(id);
        let stats = write_pack_archive(path.to_str().unwrap(), id, TIME, &members).unwrap();
        for entry in stats["pack_index"]["entries"].as_array().unwrap() {
            let id = entry["blob_id"].as_str().unwrap().to_string();
            blob_locators.entry(id.clone()).or_insert_with(|| {
                json!({"blob_id":id,
                "sha256":entry["checksum"],"size_bytes":entry["uncompressed_byte_length"],
                "pack_id":stats["pack_index"]["pack_id"],"pack_entry_name":entry["entry_name"],
                "pack_entry_type":entry["entry_type"],"pack_base_blob_id":entry["base_blob_id"],
                "pack_chain_depth":entry["chain_depth"],"storage_kind":"pack_full",
                "storage_path":format!(".ait/objects/packs/{id}.packref"),"created_at":TIME})
            });
        }
        object_packs.insert(id.into(), pack(path, id, stats));
    }
    let tree_rows = json!([
        {"tree_id":ROOT,"entry_count":2},{"tree_id":CHILD,"entry_count":1},
        {"tree_id":BASE,"entry_count":0},{"tree_id":EXCLUDED_TREE,"entry_count":1}]);
    let entries = json!([
        {"tree_id":ROOT,"entry_name":"nested","entry_type":"tree","target_id":CHILD,"mode":"tree"},
        {"tree_id":ROOT,"entry_name":"selected.txt","entry_type":"blob","target_id":selected,"size_bytes":data.len(),"mode":"100644"},
        {"tree_id":CHILD,"entry_name":"base.txt","entry_type":"blob","target_id":base,"size_bytes":base_data.len(),"mode":"100644"},
        {"tree_id":EXCLUDED_TREE,"entry_name":"private.txt","entry_type":"blob","target_id":excluded,"size_bytes":secret.len(),"mode":"100644"}]);
    let id = "TPK-000000000001";
    let path = root.join(id);
    let members = build_tree_pack_members(&tree_rows, &entries).unwrap();
    let stats = write_tree_pack_archive(path.to_str().unwrap(), id, TIME, &members).unwrap();
    let mut tree_locators = BTreeMap::new();
    let mut roots = BTreeMap::new();
    for entry in stats["pack_index"]["trees"].as_array().unwrap() {
        let tree = entry["tree_id"].as_str().unwrap();
        roots.insert(tree.to_string(), entry["entry_ordinal"].clone());
        tree_locators.insert(tree.into(),json!({"tree_id":tree,"entry_count":entry["entry_count"],"tree_pack_id":id,"tree_pack_checksum":entry["checksum"],"created_at":TIME}));
    }
    let snapshots = [("SNP-000000000001",BASE,None),("SNP-000000000002",ROOT,Some("SNP-000000000001"))].into_iter().map(|(snapshot,tree,parent)| {
        (snapshot.into(),json!({"snapshot_id":snapshot,"parent_snapshot_ids":parent.into_iter().collect::<Vec<_>>(),
            "parent_snapshot_id":parent,"primary_parent_snapshot_id":parent,"root_tree_pack_id":id,
            "root_entry_ordinal":roots[tree],"manifest_hash":"ab".repeat(32),"created_at":TIME,
            "message":"Selected source","line_name":"main","snapshot_kind":"line","file_count":if parent.is_some() {2}else{0},
            "total_bytes":if parent.is_some() {base_data.len()+data.len()}else{0}}))
    }).collect();
    (
        ZstdBulkLocalPlan {
            snapshot_order: vec!["SNP-000000000001".into(), "SNP-000000000002".into()],
            snapshots,
            object_packs,
            tree_packs: BTreeMap::from([(id.into(), pack(path, id, stats))]),
            tree_pack_order: vec![id.into()],
            blob_locators,
            tree_locators,
        },
        BTreeMap::from([(base, base_data), (selected, data)]),
        BTreeSet::from([excluded]),
    )
}

fn manifest(plan: &ZstdBulkLocalPlan) -> WorkflowPackageManifest {
    WorkflowPackageManifest {
        repository_index: 0,
        target_line: "main".into(),
        base_snapshot_id: "SNP-000000000001".into(),
        revision_snapshot_id: "SNP-000000000002".into(),
        author_mode: "ai_only_experimental".into(),
        summary: Some("Publish selected content".into()),
        side_history: vec![],
        history_entries: vec![
            json!({"local_task_id":"LCT-1","expected_remote_task_id":null,"changes":[],
            "task":{"title":"Selected","intent":"Publish selected content","plan_id":null,"origin_plan_revision_id":null,"plan_item_ref":null},
            "pre_land_target_snapshot_id":"SNP-000000000001","landed_snapshot_id":"SNP-000000000002","landed_at_s":42,
            "snapshots":[{"snapshot_id":"SNP-000000000002","created_at_s":41,"local_change_ref":null}]}),
        ],
        content: ZstdBulkCommitRequest::from_json_rows(
            None,
            None,
            ordered_object_pack_metadata(plan).unwrap(),
            ordered_tree_pack_metadata(plan).unwrap(),
            plan.blob_locators.values().cloned().collect(),
            plan.tree_locators.values().cloned().collect(),
            plan.snapshots.values().cloned().collect(),
            None,
        )
        .unwrap(),
    }
}

#[test]
fn encoded_package_exports_only_selected_physical_members_and_reads_delta_dependencies() {
    let f = fixture();
    let source = tempfile::tempdir().unwrap();
    let (original, expected, excluded) = mixed_plan(source.path());
    let original_bytes = original
        .object_packs
        .values()
        .chain(original.tree_packs.values())
        .map(|pack| (pack.pack_id.clone(), fs::read(&pack.pack_abs_path).unwrap()))
        .collect::<BTreeMap<_, _>>();
    for retained in [BTreeSet::new(), BTreeSet::from(["SNP-000000000001".into()])] {
        let mut plan = original.clone();
        let (objects, trees) =
            super::super::content::export(&f.repo, &mut plan, &retained).unwrap();
        assert_eq!(
            plan.blob_locators.keys().collect::<BTreeSet<_>>(),
            expected.keys().collect()
        );
        assert!(!plan.tree_locators.contains_key(EXCLUDED_TREE));
        assert_eq!(plan.tree_locators.len(), 3);
        if !retained.is_empty() {
            assert_eq!(
                plan.snapshots["SNP-000000000001"],
                original.snapshots["SNP-000000000001"]
            );
        }
        let encoded = manifest(&plan).encode(&objects, &trees).unwrap();
        let mut repeated = original.clone();
        let (again_objects, again_trees) =
            super::super::content::export(&f.repo, &mut repeated, &retained).unwrap();
        assert_eq!(
            encoded,
            manifest(&repeated)
                .encode(&again_objects, &again_trees)
                .unwrap()
        );
        let destination = tempfile::tempdir().unwrap();
        let mut archive =
            tar::Archive::new(zstd::stream::read::Decoder::new(encoded.bytes.as_slice()).unwrap());
        let mut inventory = BTreeSet::new();
        for entry in archive.entries().unwrap() {
            let mut entry = entry.unwrap();
            let name = entry.path().unwrap().to_string_lossy().into_owned();
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes).unwrap();
            if name == "manifest.json" {
                let embedded = ait_core::json_support::JsonCodec::parse_slice_with_error_prefix(
                    &bytes, "manifest",
                )
                .unwrap();
                assert_eq!(embedded, manifest(&plan).to_value().unwrap());
                let text = String::from_utf8(bytes).unwrap();
                for id in &excluded {
                    assert!(!text.contains(id));
                }
                assert!(!text.contains(EXCLUDED_TREE));
            } else {
                let id = name.rsplit('/').next().unwrap();
                let path = destination.path().join(id);
                fs::write(&path, bytes).unwrap();
                if name.starts_with("objects/") {
                    validate_pack_archive_with_format(
                        path.to_str().unwrap(),
                        PACK_FORMAT_ZSTD_CHUNKED_V1,
                    )
                    .unwrap();
                    let index = read_pack_index(path.to_str().unwrap()).unwrap();
                    assert_eq!(index, plan.object_packs[id].metadata["pack_index"]);
                    for entry in index["entries"].as_array().unwrap() {
                        let blob = entry["blob_id"].as_str().unwrap();
                        assert!(expected.contains_key(blob));
                        assert_eq!(
                            read_pack_entry(
                                path.to_str().unwrap(),
                                entry["entry_name"].as_str().unwrap(),
                                Some(&expected),
                                MAX_DELTA_CHAIN_READ_DEPTH
                            )
                            .unwrap(),
                            expected[blob]
                        );
                    }
                } else {
                    validate_tree_pack_archive_with_format(
                        path.to_str().unwrap(),
                        TREE_PACK_FORMAT_ZSTD_CHUNKED_V1,
                    )
                    .unwrap();
                    let index = read_tree_pack_index(path.to_str().unwrap()).unwrap();
                    assert_eq!(index, plan.tree_packs[id].metadata["pack_index"]);
                    for entry in index["trees"].as_array().unwrap() {
                        let tree = entry["tree_id"].as_str().unwrap();
                        assert!(plan.tree_locators.contains_key(tree));
                        read_tree_pack_tree(path.to_str().unwrap(), tree).unwrap();
                    }
                }
                inventory.insert(name);
            }
        }
        assert_eq!(inventory.len(), objects.len() + trees.len());
        let root = &plan.snapshots["SNP-000000000002"];
        let root = read_tree_pack_tree_by_ordinal(
            destination
                .path()
                .join(root["root_tree_pack_id"].as_str().unwrap())
                .to_str()
                .unwrap(),
            root["root_entry_ordinal"].as_u64().unwrap() as usize,
        )
        .unwrap();
        assert_eq!(root["tree_id"], ROOT);
        assert_eq!(root["rows"].as_array().unwrap().len(), 2);
    }
    for pack in original
        .object_packs
        .values()
        .chain(original.tree_packs.values())
    {
        assert_eq!(
            fs::read(&pack.pack_abs_path).unwrap(),
            original_bytes[&pack.pack_id]
        );
    }
}

#[test]
fn invalid_required_locator_and_missing_delta_base_fail_content_export() {
    let f = fixture();
    let source = tempfile::tempdir().unwrap();
    let (original, expected, _) = mixed_plan(source.path());
    for missing in [false, true] {
        let mut plan = original.clone();
        if missing {
            plan.blob_locators.remove(expected.keys().next().unwrap());
        } else {
            plan.tree_locators.get_mut(CHILD).unwrap()["tree_pack_checksum"] =
                json!("00".repeat(32));
        }
        assert!(super::super::content::export(&f.repo, &mut plan, &BTreeSet::new()).is_err());
    }
}

// Corrupt only physical coverage while retaining a valid native index and
// valid selected members. These fixtures are never sent to a remote service.
const UNINDEXED: &[u8] = b"UNINDEXED PRIVATE BYTES MUST NOT ENTER THE PACKAGE";
const TRAILER_BYTES: usize = 60;

fn u64_at(bytes: &[u8], offset: usize) -> usize {
    u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap()) as usize
}

fn first_chunk(index: &[u8]) -> usize {
    let mut cursor = 13; // magic, version and kind
    for _ in 0..4 {
        let length = u32::from_le_bytes(index[cursor..cursor + 4].try_into().unwrap()) as usize;
        cursor += 4 + length;
    }
    assert_eq!(
        u32::from_le_bytes(index[cursor..cursor + 4].try_into().unwrap()),
        1
    );
    cursor + 4
}

fn raw_chunk(bytes: &[u8]) -> Vec<u8> {
    let trailer = bytes.len() - TRAILER_BYTES;
    let index = u64_at(bytes, trailer + 12);
    let chunk = index + first_chunk(&bytes[index..trailer]);
    let offset = u64_at(bytes, chunk + 4);
    let length = u64_at(bytes, chunk + 12);
    zstd::bulk::decompress(&bytes[offset..offset + length], u64_at(bytes, chunk + 20)).unwrap()
}

fn add_unindexed(bytes: &[u8], inside_chunk: bool) -> Vec<u8> {
    use sha2::{Digest, Sha256};
    let trailer_offset = bytes.len() - TRAILER_BYTES;
    if !inside_chunk {
        let mut result = bytes[..trailer_offset].to_vec();
        result.extend_from_slice(UNINDEXED);
        result.extend_from_slice(&bytes[trailer_offset..]);
        return result;
    }
    let index_offset = u64_at(bytes, trailer_offset + 12);
    let index_length = u64_at(bytes, trailer_offset + 20);
    let mut index = bytes[index_offset..index_offset + index_length].to_vec();
    let chunk = first_chunk(&index);
    assert_eq!(u64_at(&index, chunk + 4), 0);
    assert_eq!(u64_at(&index, chunk + 12), index_offset);
    let mut raw = raw_chunk(bytes);
    raw.extend_from_slice(UNINDEXED);
    let mut result = zstd::bulk::compress(&raw, 3).unwrap();
    index[chunk + 12..chunk + 20].copy_from_slice(&(result.len() as u64).to_le_bytes());
    index[chunk + 20..chunk + 28].copy_from_slice(&(raw.len() as u64).to_le_bytes());
    index[chunk + 28..chunk + 60].copy_from_slice(&Sha256::digest(&raw));
    let mut trailer = bytes[trailer_offset..].to_vec();
    trailer[12..20].copy_from_slice(&(result.len() as u64).to_le_bytes());
    trailer[28..60].copy_from_slice(&Sha256::digest(&index));
    result.extend(index);
    result.extend(trailer);
    result
}

fn assert_unindexed_excluded(tree: bool, inside_chunk: bool) {
    let f = fixture();
    let source = tempfile::tempdir().unwrap();
    let (mut plan, expected, _) = mixed_plan(source.path());
    let (objects, trees) =
        super::super::content::export(&f.repo, &mut plan, &BTreeSet::new()).unwrap();
    // Start with packs whose indexed membership equals the exact closure.
    for (is_tree, packs, bytes) in [
        (false, &mut plan.object_packs, objects),
        (true, &mut plan.tree_packs, trees),
    ] {
        for (id, pack) in packs {
            let path = source.path().join(id);
            let clean = &bytes[id];
            let body = if is_tree == tree {
                add_unindexed(clean, inside_chunk)
            } else {
                clean.clone()
            };
            fs::write(&path, &body).unwrap();
            pack.pack_abs_path = path;
            let (index, checksum) = if is_tree {
                (
                    read_tree_pack_index(pack.pack_abs_path.to_str().unwrap()).unwrap(),
                    tree_pack_index_checksum_with_format(
                        pack.pack_abs_path.to_str().unwrap(),
                        TREE_PACK_FORMAT_ZSTD_CHUNKED_V1,
                    )
                    .unwrap(),
                )
            } else {
                (
                    read_pack_index(pack.pack_abs_path.to_str().unwrap()).unwrap(),
                    pack_index_checksum_with_format(
                        pack.pack_abs_path.to_str().unwrap(),
                        PACK_FORMAT_ZSTD_CHUNKED_V1,
                    )
                    .unwrap(),
                )
            };
            assert_eq!(index, pack.metadata["pack_index"]);
            pack.metadata["pack_index_checksum"] = json!(checksum.unwrap());
        }
    }
    let retained = BTreeSet::from(["SNP-000000000001".into()]);
    let original_base = plan.snapshots["SNP-000000000001"].clone();
    let (objects, trees) = super::super::content::export(&f.repo, &mut plan, &retained).unwrap();
    assert_eq!(plan.snapshots["SNP-000000000001"], original_base);
    let encoded = manifest(&plan).encode(&objects, &trees).unwrap();
    let destination = tempfile::tempdir().unwrap();
    let mut archive =
        tar::Archive::new(zstd::stream::read::Decoder::new(encoded.bytes.as_slice()).unwrap());
    for entry in archive.entries().unwrap() {
        let mut entry = entry.unwrap();
        let name = entry.path().unwrap().to_string_lossy().into_owned();
        if name == "manifest.json" {
            continue;
        }
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).unwrap();
        assert!(
            !bytes.windows(UNINDEXED.len()).any(|part| part == UNINDEXED),
            "unindexed container bytes in {name}"
        );
        assert!(
            !raw_chunk(&bytes)
                .windows(UNINDEXED.len())
                .any(|part| part == UNINDEXED),
            "unindexed decoded chunk bytes in {name}"
        );
        let path = destination.path().join(name.rsplit('/').next().unwrap());
        fs::write(&path, &bytes).unwrap();
        if name.starts_with("objects/") {
            let index = read_pack_index(path.to_str().unwrap()).unwrap();
            for member in index["entries"].as_array().unwrap() {
                let id = member["blob_id"].as_str().unwrap();
                assert_eq!(
                    read_pack_entry(
                        path.to_str().unwrap(),
                        member["entry_name"].as_str().unwrap(),
                        Some(&expected),
                        MAX_DELTA_CHAIN_READ_DEPTH
                    )
                    .unwrap(),
                    expected[id]
                );
            }
        } else {
            let index = read_tree_pack_index(path.to_str().unwrap()).unwrap();
            for member in index["trees"].as_array().unwrap() {
                read_tree_pack_tree(path.to_str().unwrap(), member["tree_id"].as_str().unwrap())
                    .unwrap();
            }
        }
    }
}

#[test]
fn unindexed_object_container_bytes_do_not_enter_encoded_package() {
    assert_unindexed_excluded(false, false);
}
#[test]
fn unindexed_tree_container_bytes_do_not_enter_encoded_package() {
    assert_unindexed_excluded(true, false);
}
#[test]
fn unindexed_object_chunk_bytes_do_not_enter_encoded_package() {
    assert_unindexed_excluded(false, true);
}
#[test]
fn unindexed_tree_chunk_bytes_do_not_enter_encoded_package() {
    assert_unindexed_excluded(true, true);
}
