use super::*;

#[path = "branch_commit/branch.rs"]
mod branch;
#[path = "branch_commit/bundle.rs"]
mod bundle;
#[path = "branch_commit/commit.rs"]
mod commit;
#[path = "branch_commit/helpers.rs"]
mod helpers;
#[path = "branch_commit/zstd.rs"]
mod zstd;

pub(super) use helpers::commit_parent_ids;
pub(super) use helpers::now_timestamp_s;
use helpers::{
    decode_optional_sha256, json_u32, json_u64, manifest_hash_text, timestamp_s, timestamp_string,
};

#[derive(Default)]
pub(super) struct BinaryBlobReadSession {
    resolved_blobs: BTreeMap<String, Vec<u8>>,
    ready_pack_ids: BTreeSet<String>,
    pack_archives: BTreeMap<String, PackEntryArchive>,
}
