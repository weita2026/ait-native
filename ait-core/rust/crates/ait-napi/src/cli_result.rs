//! Named semantic CLI facades. Requests are decoded in Core before effects.
use crate::JsonInput;
use ait_cli::cli_result::{self as core, requests::*};
use ait_core::json_support::JsonValue;
use napi::{Error, Result};
use napi_derive::napi;

#[napi(object)]
pub struct CliCompletion {
    pub result: JsonValue,
    pub exit_code: u32,
}
impl From<core::CliCompletion> for CliCompletion {
    fn from(value: core::CliCompletion) -> Self {
        Self {
            result: value.result,
            exit_code: u32::from(value.exit_code),
        }
    }
}

macro_rules! facade {
    ($name:ident, $request:ty, $command:ident) => {
        #[napi]
        pub fn $name(root: String, request: JsonInput) -> CliCompletion {
            match <$request>::from_value(&request) {
                Ok(request) => core::$name(&root, request).into(),
                Err(error) => {
                    core::CliCompletion::invalid_request(core::CliCommandId::$command, error).into()
                }
            }
        }
    };
}
facade!(cli_commit_create, CommitCreateRequest, CommitCreate);
facade!(cli_commit_list, CommitListRequest, CommitList);
facade!(cli_commit_show, CommitShowRequest, CommitShow);
facade!(cli_commit_diff, CommitDiffRequest, CommitDiff);
facade!(
    cli_commit_restore_lines,
    CommitRestoreLinesRequest,
    CommitRestoreLines
);
facade!(cli_commit_revert, CommitRevertRequest, CommitRevert);
facade!(cli_commit_replay, CommitReplayRequest, CommitReplay);
facade!(cli_commit_ancestry, CommitAncestryRequest, CommitAncestry);
facade!(
    cli_commit_is_ancestor,
    CommitIsAncestorRequest,
    CommitIsAncestor
);
facade!(
    cli_commit_merge_base,
    CommitMergeBaseRequest,
    CommitMergeBase
);
facade!(cli_branch_list, BranchListRequest, BranchList);
facade!(cli_branch_show, BranchShowRequest, BranchShow);
facade!(cli_branch_create, BranchCreateRequest, BranchCreate);
facade!(cli_branch_switch, BranchSwitchRequest, BranchSwitch);
facade!(cli_branch_archive, BranchArchiveRequest, BranchArchive);
facade!(cli_branch_rename, BranchRenameRequest, BranchRename);
facade!(cli_branch_delete, BranchDeleteRequest, BranchDelete);
facade!(cli_branch_merge, BranchMergeRequest, BranchMerge);
facade!(cli_branch_cleanup, BranchCleanupRequest, BranchCleanup);
facade!(cli_task_start, TaskStartRequest, TaskStart);
facade!(cli_task_quick, TaskQuickRequest, TaskQuick);
facade!(cli_task_list, TaskListRequest, TaskList);
facade!(cli_task_show, TaskReferenceRequest, TaskShow);
facade!(cli_task_audit, TaskReferenceRequest, TaskAudit);
facade!(cli_task_finish, TaskFinishRequest, TaskFinish);
facade!(cli_task_abandon, TaskReferenceRequest, TaskAbandon);
facade!(cli_workflow_ready, WorkflowReadyRequest, WorkflowReady);
facade!(cli_workflow_finish, WorkflowFinishRequest, WorkflowFinish);

facade!(cli_status, EmptyRequest, Status);
facade!(cli_diff, WorkspaceDiffRequest, Diff);
facade!(cli_blame, PublicBlameRequest, Blame);
facade!(cli_pull, PublicPullRequest, Pull);
facade!(cli_push, PublicPushRequest, Push);
facade!(cli_tag_create, PublicTagCreateRequest, TagCreate);
facade!(cli_tag_list, EmptyRequest, TagList);
facade!(cli_tag_show, TagNameRequest, TagShow);
facade!(cli_tag_delete, TagNameRequest, TagDelete);
facade!(cli_stash_save, StashSaveRequest, StashSave);
facade!(cli_stash_list, EmptyRequest, StashList);
facade!(cli_stash_show, StashReferenceRequest, StashShow);
facade!(cli_stash_apply, StashRestoreRequest, StashApply);
facade!(cli_stash_pop, StashRestoreRequest, StashPop);
facade!(cli_stash_drop, StashReferenceRequest, StashDrop);

facade!(cli_worktree_status, WorktreeStatusRequest, WorktreeStatus);
facade!(
    cli_worktree_restore,
    PublicWorktreeRestoreRequest,
    WorktreeRestore
);
facade!(cli_worktree_show, WorktreeNameRequest, WorktreeShow);
facade!(cli_worktree_path, WorktreeNameRequest, WorktreePath);
facade!(cli_worktree_doctor, WorktreeRefreshRequest, WorktreeDoctor);
facade!(
    cli_worktree_cleanup_candidates,
    WorktreeCleanupCandidatesRequest,
    WorktreeCleanupCandidates
);
facade!(
    cli_worktree_cleanup,
    PublicWorktreeCleanupRequest,
    WorktreeCleanup
);
facade!(
    cli_worktree_prune_stale,
    WorktreePruneRequest,
    WorktreePruneStale
);
facade!(cli_worktree_list, WorktreeRefreshRequest, WorktreeList);
facade!(cli_worktree_sync, PublicWorktreeSyncRequest, WorktreeSync);
facade!(
    cli_worktree_recreate,
    WorktreeNamePreviewRequest,
    WorktreeRecreate
);
facade!(
    cli_worktree_recover_task,
    WorktreeRecoverTaskRequest,
    WorktreeRecoverTask
);
facade!(
    cli_worktree_restore_owned_head,
    WorktreeNamePreviewRequest,
    WorktreeRestoreOwnedHead
);
facade!(
    cli_worktree_rebase,
    PublicWorktreeRebaseRequest,
    WorktreeRebase
);
facade!(
    cli_worktree_remove,
    PublicWorktreeRemoveRequest,
    WorktreeRemove
);

facade!(cli_external_status, EmptyRequest, ExternalStatus);
facade!(
    cli_external_update,
    PublicExternalUpdateRequest,
    ExternalUpdate
);
facade!(cli_external_unlink, TagNameRequest, ExternalUnlink);

facade!(cli_change_create, PublicChangeCreateRequest, ChangeCreate);
facade!(cli_change_list, TaskListRequest, ChangeList);
facade!(cli_change_show, ChangeReferenceRequest, ChangeShow);
facade!(cli_change_revert, ChangeMutationRequest, ChangeRevert);
facade!(cli_change_replay, ChangeReplayRequest, ChangeReplay);
facade!(cli_change_close, ChangeReferenceRequest, ChangeClose);
facade!(cli_change_publish, ChangePublishRequest, ChangePublish);
facade!(
    cli_patchset_publish,
    PatchsetPublishRequest,
    PatchsetPublish
);
facade!(cli_patchset_list, ChangePublishRequest, PatchsetList);
facade!(cli_patchset_show, PatchsetReferenceRequest, PatchsetShow);
facade!(
    cli_patchset_select,
    PatchsetReferenceRequest,
    PatchsetSelect
);
facade!(
    cli_patchset_ci_status,
    PatchsetReferenceRequest,
    PatchsetCiStatus
);
facade!(
    cli_patchset_rerun_ci,
    PatchsetReferenceRequest,
    PatchsetRerunCi
);

facade!(cli_queue_summary, RemoteOnlyRequest, QueueSummary);

#[napi]
pub fn cli_format_result(result: JsonInput, options: Option<JsonInput>) -> Result<String> {
    let options = options
        .map(|options| CliTextOptions::from_value(&options))
        .transpose()
        .map_err(Error::from_reason)?
        .unwrap_or_default();
    core::cli_format_result_with_options(&result, &options).map_err(Error::from_reason)
}

#[napi]
pub fn cli_command_inventory() -> JsonValue {
    core::cli_command_inventory()
}
