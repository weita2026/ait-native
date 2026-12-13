use super::*;

#[path = "binary/branch_commit.rs"]
mod branch_commit;
#[path = "binary/commit_export.rs"]
mod commit_export;
#[path = "binary/repository.rs"]
mod repository;
#[path = "binary/serialization.rs"]
mod serialization;
#[path = "binary/workflow_package.rs"]
mod workflow_package;
pub use workflow_package::PreparedWorkflowPackageContent;

use branch_commit::*;
use commit_export::*;
use serialization::*;

pub(in crate::foundation::native_repositories) use serialization::{
    binary_commit_id, binary_created_at_value, binary_json_text,
};

struct BinaryZstdPullCatalogCommit {
    commit_id: String,
    parent_commit_ids: Vec<String>,
    value: JsonValue,
}

struct BinaryZstdPullCatalog {
    revision: [u8; 32],
    manifest_cache: ServerBinaryTreeReadCache,
    commits_by_id: BTreeMap<String, BinaryZstdPullCatalogCommit>,
    object_pack_rows_by_id: BTreeMap<String, JsonValue>,
    tree_pack_rows_by_id: BTreeMap<String, JsonValue>,
    blob_locator_rows_by_index: BTreeMap<u32, JsonValue>,
    tree_locator_rows_by_index: BTreeMap<u32, JsonValue>,
    tree_entries_by_index: BTreeMap<u32, Vec<ServerBinaryTreeEntryView>>,
}

#[derive(Default)]
struct BinaryZstdPullCatalogCache {
    current: Mutex<Option<Arc<BinaryZstdPullCatalog>>>,
    #[cfg(test)]
    build_count: std::sync::atomic::AtomicU64,
}

#[derive(Clone)]
pub struct BinaryDbNativeRepositoryService<D>
where
    D: ServerRemoteBinaryDb,
{
    db: D,
    default_branch: String,
    id_namespace_prefix: String,
    commit_capture_authority: Option<(u32, String)>,
    created_at: String,
    pull_catalog_cache: Arc<BinaryZstdPullCatalogCache>,
}
