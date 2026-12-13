use crate::filesystem_permissions::{portable_mode, set_portable_mode, set_portable_symlink_mode};
use crate::remote_repository::{http_config, read_remote_repository_authority};
#[cfg(test)]
use crate::runtime::create_binary_test_commit as create_local_snapshot;
use crate::runtime::{
    RemoteRow, RepoRuntime, REMOTE_SYNC_BINARY_DB_WRITE_LAYOUT, SNAPSHOT_BINARY_DB_WRITE_LAYOUT,
};
use crate::task_worktree_layout;
use crate::workspace_lock::run_locked_workspace_command;
use ait_core::branch_store::BranchStore;
use ait_core::change_json::ChangeJson;
use ait_core::change_store::{list_changes_with_change_store, ChangeStore};
use ait_core::commit_dag::{
    commit_ancestor_closure, commit_ancestor_closure_from_parent_map,
    commit_ancestor_distance_with_cache, commit_descendant_closure, commit_first_parent_chain,
    commit_is_ancestor, commit_merge_bases, topological_commit_order, CommitAncestorDistanceCache,
    CommitDagLimitMode, CommitDagLimits, CommitDagTraversal, CommitParentMode,
};
use ait_core::commit_store::{
    commit_by_id_with_commit_store, normalize_commit_parent_set, CommitRecord, CommitStore,
};
use ait_core::content_store::TreePackStore;
use ait_core::json_support::{json, JsonMap, JsonValue};
use ait_core::local_commit::{
    CommitFileRow, CommitTreeManifestIndex, CommitTreeManifestRow, LocalCommitTreeReadStore,
    LocalCommitWriteStore,
};
use ait_core::object_diff::{
    commit_diff_from_readers, workspace_diff_from_entries, BlobReader, CommitReader,
    WorkspaceDiffEntry,
};
use ait_core::plan_filesystem::{
    is_markdown_artifact_path, list_workspace_entries_with_tracked_paths,
    parse_workspace_ignore_matcher, path_is_projected_out_for_workspace, WorkspaceIgnoreMatcher,
};
use ait_core::plan_http_client::PlanHttpClientConfig;
use ait_core::plan_store::{
    get_plan_revision_by_id_with_plan_store, get_plan_with_plan_store,
    resolve_reconciled_plan_publish_linkage_with_plan_store,
};
use ait_core::plan_sync_execution::execute_plan_sync_command_request_json;
#[cfg(test)]
use ait_core::remote_sync_backend::RemoteSyncSnapshotInventory;
#[cfg(test)]
use ait_core::remote_sync_backend::REMOTE_SYNC_CAPABILITY_SNAPSHOT_DAG_V2;
use ait_core::remote_sync_backend::{
    remote_sync_backend_payload, require_snapshot_dag_remote_capability, RemoteSyncBackendKind,
    RemoteSyncBackendNegotiation, RemoteSyncCapabilities, RemoteSyncInventoryDiff,
    REMOTE_SYNC_CAPABILITY_ZSTD_PACK_BULK, REMOTE_SYNC_CAPABILITY_ZSTD_PACK_BULK_DOWNLOAD,
};
use ait_core::repository_pack_json::{
    ZstdBulkCommitRequest, ZstdBulkCommitResponse, ZstdBulkCommitResponseJson, ZstdBulkLineUpdate,
    ZstdBulkObjectPackRow, ZstdBulkPlanRequest, ZstdBulkPlanResponse, ZstdBulkPlanResponseJson,
    ZstdBulkTreePackRow, ZstdImportManifestPayload, ZstdPullManifestPayload,
    ZstdPullManifestRequest, ZSTD_IMPORT_MANIFEST_CONTRACT_NAME,
    ZSTD_PULL_MANIFEST_REQUEST_CONTRACT_NAME,
};
#[cfg(test)]
use ait_core::repository_pack_json::{
    ZstdBulkCommitRequestJson, ZstdBulkPlanRequestJson, ZstdBulkRemoteLine, ZstdPackUploadResponse,
};
use ait_core::tag_store::TagStore;
use ait_core::task_lifecycle::build_task_audit_verdict_payload;
#[cfg(test)]
use ait_core::task_store::has_tasks_with_task_store;
#[cfg(test)]
use ait_core::task_store::TaskStore;
#[cfg(test)]
use ait_core::task_workflow_http_adapter::TaskWorkflowCommitMetadataReader;
use ait_core::task_workflow_http_adapter::{
    HttpTaskRemote, HttpWorkflowCloseoutRemote, TaskWorkflowAttestationReader,
    TaskWorkflowAttestationWriter, TaskWorkflowBranchCloser, TaskWorkflowBranchDeleter,
    TaskWorkflowBranchHeadUpdater, TaskWorkflowBranchLister, TaskWorkflowBranchReader,
    TaskWorkflowBranchRenamer, TaskWorkflowCommitExistenceReader,
    TaskWorkflowHistoryPromotionPreparer, TaskWorkflowLineagePayloadBuilder,
    TaskWorkflowPatchsetCiRunner, TaskWorkflowPatchsetLister, TaskWorkflowPatchsetPublisher,
    TaskWorkflowPatchsetReader, TaskWorkflowPatchsetSelector, TaskWorkflowPolicyEvaluator,
    TaskWorkflowPolicyReader, TaskWorkflowPolicyWaiverCreator, TaskWorkflowRemoteChangeCloser,
    TaskWorkflowRemoteChangeCreator, TaskWorkflowRemoteChangeDetailReader,
    TaskWorkflowRemoteChangeLister, TaskWorkflowRemoteChangeReader,
    TaskWorkflowRemoteTaskAuditReader, TaskWorkflowRemoteTaskCreator, TaskWorkflowRemoteTaskLister,
    TaskWorkflowRemoteTaskReader, TaskWorkflowRepositoryReader, TaskWorkflowReviewLister,
    TaskWorkflowReviewRecorder, TaskWorkflowReviewRequester, TaskWorkflowZstdPackReader,
    TaskWorkflowZstdPackUploader,
};
use ait_core::task_workflow_remote_traits::{
    TaskWorkflowFinishReader, TaskWorkflowFinishRetryer, TaskWorkflowFinishSubmitter,
    TaskWorkflowPatchsetCiStatusReader, TaskWorkflowRemoteTaskCloser,
};
use ait_core::task_workflow_store::{
    TaskWorkflowChangeCloser, TaskWorkflowChangeCreator, TaskWorkflowChangeLister,
    TaskWorkflowChangePublisher, TaskWorkflowChangeReader, TaskWorkflowTaskCloser,
    TaskWorkflowTaskCreator, TaskWorkflowTaskLister, TaskWorkflowTaskPublisher,
    TaskWorkflowTaskReader,
};
use ait_core::time_identity::build_plan_workflow_id_payload_json;
use ait_core::workflow_closeout_facts::{
    workflow_finished_facts, workflow_ready_facts, workflow_task_finish_full_facts,
    workflow_task_finish_phase_facts,
};
use ait_core::workflow_closeout_read_model::{
    project_workflow_finish_full_read_model, project_workflow_finish_phase_read_model,
    project_workflow_finished_read_model, project_workflow_ready_read_model,
};
use ait_core::workflow_closeout_remote::workflow_remote_action_mutation_receipts;
use ait_core::workflow_closeout_views::{
    workflow_applied_action_summary, workflow_apply_phase_payload,
};
use ait_core::workspace_hash_cache::{
    load_workspace_hash_cache, workspace_file_fingerprint,
    workspace_file_fingerprint_from_visible_metadata, workspace_hash_cache_entry,
    write_workspace_hash_cache, WorkspaceFileFingerprint, WorkspaceHashCacheLoad,
};
use chrono::{DateTime, Duration as ChronoDuration, FixedOffset, SecondsFormat, Utc};
use fs2::FileExt;
#[cfg(target_os = "linux")]
use libc;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
#[cfg(target_os = "macos")]
use std::ffi::CString;
use std::fs::{self, File, OpenOptions};
#[cfg(target_os = "linux")]
use std::os::fd::AsRawFd;
#[cfg(target_os = "macos")]
use std::os::raw::{c_char, c_int};
#[cfg(unix)]
use std::os::unix::ffi::OsStrExt;
#[cfg(target_os = "linux")]
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Component, Path, PathBuf};
use std::thread::sleep;
use std::time::{Duration, Instant};

mod branch;
mod branch_merge;
mod change_flow;
mod change_identity;
mod commit;
mod foundation;
mod git_interop;
pub(crate) mod local_plan_ownership;
mod plan_backed_summary;
mod plan_checklist_closeout;
mod plan_markdown_materialization;
mod queue;
mod reconciliation;
mod remote_sync;
mod review_support;
mod runtime_support;
mod sprint_card_retention;
mod stash;
mod status_cache;
mod task;
mod task_start_from;
mod task_target;
mod workflow;
mod workspace;
mod worktree;

pub use branch::{
    branch_archive, branch_cleanup, branch_create, branch_delete, branch_list, branch_rename,
    branch_set_head, branch_show, branch_show_remote, branch_switch,
};
pub use branch::{
    line_archive, line_cleanup, line_create, line_delete, line_list, line_rename, line_set_head,
    line_show, line_show_remote, line_switch, repo_status,
};
pub use branch_merge::branch_merge;
pub(in crate::primitives) use branch_merge::guard_no_active_line_merge;
pub use branch_merge::line_merge;
pub(in crate::primitives) use change_flow::task_close;
pub use change_flow::{
    attest_put, attest_show, change_close, change_create, change_create_revision, change_list,
    change_publish, change_replay, change_revert, change_show, finish_retry, finish_show,
    finish_submit, patchset_ci_status, patchset_list, patchset_publish, patchset_publish_explicit,
    patchset_rerun_ci, patchset_select, patchset_show, policy_eval, policy_show, policy_waive,
    review_code_submit, review_code_submit_with_reviewer, review_code_template, review_record,
    review_request, review_show, review_task_approve, review_task_record, review_team_approve,
    task_abandon,
};
pub(crate) use change_identity::resolve_public_patchset_input;
pub use change_identity::{
    resolve_task_author_change_input, resolve_task_finish_change_input,
    resolve_task_inspect_change_input, resolve_task_remote_change_input,
    resolve_task_remote_revision_input,
};
pub use commit::{
    blob_ensure_bytes, blob_read_bytes, snapshot_ancestry, snapshot_chain, snapshot_diff,
    snapshot_exists, snapshot_is_ancestor_query, snapshot_list, snapshot_merge_base_query,
    snapshot_replay, snapshot_revert, snapshot_show, SnapshotAncestryDirection,
    DEFAULT_PUBLIC_SNAPSHOT_ANCESTRY_LIMIT, DEFAULT_PUBLIC_SNAPSHOT_ANCESTRY_MAX_DEPTH,
};
pub use commit::{
    commit_ancestry, commit_chain, commit_diff, commit_exists, commit_is_ancestor_query,
    commit_list, commit_merge_base_query, commit_replay, commit_revert, commit_show,
    CommitAncestryDirection, DEFAULT_PUBLIC_COMMIT_ANCESTRY_LIMIT,
    DEFAULT_PUBLIC_COMMIT_ANCESTRY_MAX_DEPTH,
};
pub use foundation::ensure_status_manifest;
pub(in crate::primitives) use foundation::TaskStartBootstrapRequest;
pub use git_interop::{
    git_export, git_export_selection, git_import, git_migrate, git_mirror, git_recover, git_restore,
};
pub(crate) use plan_backed_summary::{
    plan_backed_markdown_summary, plan_backed_markdown_text_lines,
    plan_markdown_presync_text_lines, plan_sync_root_path, presync_plan_markdown_drift,
    PLAN_BACKED_MARKDOWN_PAYLOAD_KEY, PLAN_MARKDOWN_PRESYNC_PAYLOAD_KEY,
};
pub(crate) use plan_markdown_materialization::plan_markdown_materialization_text_lines;
pub use queue::queue_summary;
pub use reconciliation::{
    workflow_reconcile_apply, workflow_reconcile_automatic, workflow_reconcile_inventory,
    workflow_reconciliation_cached_summary, AutomaticReconciliationScope,
    AutomaticReconciliationTrigger,
};
pub(crate) use remote_sync::{
    hydrate_remote_commit_boundary_for_repo, remote_sync_commit_content_complete_for_repo,
};
pub use remote_sync::{pull, push, upload_commit_chain, upload_snapshot_chain};
pub use stash::{stash_apply, stash_drop, stash_list, stash_pop, stash_save, stash_show};
pub(in crate::primitives) use task::task_create;
pub use task::{task_audit, task_list, task_show};
pub use task_start_from::task_start_from_with_progress;
pub use task_start_from::task_start_from_with_target_and_edit_root_and_progress;
pub(crate) use task_target::resolve_task_admission_target_branch;
pub(in crate::primitives) use task_target::{
    active_local_task_target_binding, current_worktree_status_binding, local_task_target_binding,
    pin_local_task_target,
};
pub(crate) use workflow::workflow_package_accepted_retry;
pub(crate) use workflow::{read_preview_identity, workflow_package_preview_ready};
#[cfg(test)]
pub(crate) use workflow::{review_message_required_error, review_summary_missing_sections_error};
pub use workflow::{
    task_finish_apply, task_finish_apply_scoped, task_finish_payload, task_finish_payload_scoped,
    validate_workflow_expected_identity, validate_workflow_process_expected_identity,
    workflow_finish_apply_guarded_with_reviewer,
    workflow_finish_apply_guarded_with_target_and_reviewer, workflow_identity_payload,
    workflow_package_abandon, workflow_package_abandon_with_target,
    workflow_package_accepted_retry_with_target, workflow_package_finish,
    workflow_package_finish_with_target, workflow_package_ready,
    workflow_package_ready_with_target, workflow_package_source_requested,
    workflow_package_task_review, workflow_package_task_review_with_target, workflow_ready_apply,
    workflow_ready_apply_guarded_with_ci_wait_hook,
    workflow_ready_apply_guarded_with_target_and_ci_wait_hook,
    workflow_ready_apply_with_ci_wait_hook, workflow_ready_payload, workflow_task_finish_apply,
    workflow_task_finish_apply_guarded, workflow_task_finish_payload, PackageReadyOptions,
};
pub(crate) use workspace::parse_commit_authoring_reference;
pub use workspace::{
    commit_create, commit_create_explicit, commit_create_for_change, commit_create_for_reference,
    commit_create_for_task, resolve_task_scoped_execution_repo, resume_remote_commit_capture,
    run_task_scoped_workspace_command, workflow_workspace_status, workspace_delta,
    workspace_dirty_diff, workspace_restore, workspace_restore_paths,
};
#[cfg(test)]
pub(crate) use workspace::{
    planning_only_artifact_sync_command, render_planning_only_artifact_drift_error,
};
pub use workspace::{
    resume_remote_snapshot_capture, snapshot_create, snapshot_create_explicit,
    snapshot_create_for_change, snapshot_create_for_reference, snapshot_create_for_task,
};
pub(crate) use worktree::task_start_with_target_and_progress;
pub(crate) use worktree::worktree_show;
pub use worktree::{
    task_ensure_main_seed_mirror, task_resolve_main_seed_mirror_location,
    task_resolve_worktree_location, task_start, worktree_abort_rebase, worktree_bind_existing,
    worktree_cleanup, worktree_cleanup_candidates, worktree_continue_rebase, worktree_doctor,
    worktree_get, worktree_list, worktree_preview_rebase, worktree_prune_stale, worktree_rebase,
    worktree_recover_task, worktree_recreate, worktree_remove, worktree_restore,
    worktree_restore_owned_head, worktree_status, worktree_sync, worktree_sync_all,
    worktree_touch_usage,
};

use branch::list_remote_names;
use change_identity::*;
use foundation::*;
use remote_sync::{
    hydrate_remote_commit_chain_with_task_remote_and_capabilities, set_or_create_local_branch_head,
    sync_patchset_revision_snapshot,
};
use review_support::*;
use runtime_support::*;
use status_cache::*;
use task::*;
use workspace::*;

pub(crate) fn resolved_remote_commit_ownership_rows(
    repo: &RepoRuntime,
    ids: &[String],
    remote_name: Option<&str>,
) -> Result<Vec<JsonValue>, String> {
    workspace::remote_capture::ownership_rows_for_remote(repo, ids, remote_name)
}

pub(crate) fn resolved_commit_ownership_rows(
    repo: &RepoRuntime,
    snapshot_ids: &[String],
) -> Result<Vec<JsonValue>, String> {
    workspace::snapshot_ownership_rows(repo, snapshot_ids)
}
use worktree::*;

// Binary DB v0 stores the selected publication authority contextually. The
// configured alias remains a transport concern and is intentionally not
// persisted in Local Task or Change records.
const CONTEXTUAL_PUBLICATION_REMOTE_NAME: &str = "origin";

fn contextual_publication_remote_name(selected_remote_name: &str) -> Result<&'static str, String> {
    normalized_text(Some(selected_remote_name))
        .ok_or_else(|| "Publication requires a selected configured Remote.".to_string())?;
    Ok(CONTEXTUAL_PUBLICATION_REMOTE_NAME)
}

#[cfg(test)]
mod tests;
pub(crate) use change_flow::task_abandon_with_closeout;

// Released primitive APIs retain the same Finish operations.
pub use change_flow::{land_retry, land_show, land_submit};
pub use workflow::{
    task_land_apply, task_land_apply_scoped, task_land_payload, task_land_payload_scoped,
    workflow_land_apply, workflow_land_apply_guarded, workflow_land_payload,
};
