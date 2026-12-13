mod backend;
mod local_store;
mod sync;

#[cfg(test)]
pub(super) use backend::RemoteSyncBackend;
#[cfg(test)]
pub(super) use local_store::{
    RemoteSyncLocalInventoryMetadata, RemoteSyncLocalInventorySource,
    RemoteSyncLocalSnapshotParent, RemoteSyncLocalSnapshotSource, RemoteSyncLocalStoreContext,
    RemoteSyncZstdLocalPlanSource, ZstdBulkLocalPack, ZstdBulkLocalPlan,
};
pub use sync::upload_commit_chain as upload_snapshot_chain;
pub(super) use sync::{
    build_zstd_bulk_local_plan, hydrate_remote_commit_chain_with_task_remote_and_capabilities,
    initialize_remote_null_head_branch_with_commit_via_zstd, ordered_object_pack_metadata,
    ordered_tree_pack_metadata, remote_sync_branch_read_with_task_remote,
    set_or_create_local_branch_head, sync_patchset_revision_commit_with_task_remote,
    sync_patchset_revision_snapshot, upload_commit_capture,
};
pub(crate) use sync::{
    hydrate_remote_commit_boundary_for_repo, remote_sync_commit_content_complete_for_repo,
};
pub use sync::{pull, push, upload_commit_chain};

#[cfg(test)]
pub(super) use sync::{
    build_zstd_bulk_local_plan_with_source,
    hydrate_remote_commit_boundary_with_task_remote_and_capabilities,
    local_remote_sync_inventory_for_commits, local_remote_sync_inventory_for_commits_with_source,
    local_repo_commit_ids_topological_with_source, pull_branch_with_task_remote_and_capabilities,
    pull_with_remote_sync_backend, push_branch_to_remote_with_task_remote_and_capabilities,
    push_with_remote_sync_backend, remote_repository_authority_http_config,
    remote_sync_branch_head_with_task_remote, remote_sync_branch_update_with_task_remote,
    remote_sync_commit_metadata_read_with_task_remote,
    remote_sync_present_commit_ids_with_task_remote,
    require_commit_dag_upload_capability_with_source,
    sync_patchset_revision_commit_with_remote_sync_backend,
    upload_commit_chain_to_remote_with_task_remote_and_capabilities,
    upload_commit_chain_with_remote_sync_backend, validate_zstd_object_pack_locator_coverage,
    zstd_bulk_commit_local_plan,
};
