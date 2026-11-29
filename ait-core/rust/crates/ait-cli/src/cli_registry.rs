//! Executable command identities and native control policies.
//! Coverage is checked against the actual Clap graph at metadata freeze.
use ait_core::json_support::{json, JsonValue};

use crate::cli_result::CliCommandId;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExitPolicy {
    NativeResult,
    SnapshotQuery,
    PlanSync,
    ConfigSet,
    TaskFinish,
    TaskAbandon,
    Workflow,
    GcValidate,
    WorktreeSync,
    ExternalDoctor,
    Team,
    ForwardChild,
}
impl ExitPolicy {
    pub fn id(self) -> &'static str {
        match self {
            Self::NativeResult => "native_result",
            Self::SnapshotQuery => "snapshot_query",
            Self::PlanSync => "plan_sync",
            Self::ConfigSet => "config_saved_then_bootstrap",
            Self::TaskFinish => "task_finish_closeout_hooks",
            Self::TaskAbandon => "abandon_then_cleanup",
            Self::Workflow => "native_workflow_operation",
            Self::GcValidate => "gc_validation",
            Self::WorktreeSync => "worktree_sync",
            Self::ExternalDoctor => "external_doctor",
            Self::Team => "native_team_state",
            Self::ForwardChild => "forward_child_completion",
        }
    }
    pub fn error_exit(self) -> u8 {
        if self == Self::SnapshotQuery {
            2
        } else {
            crate::render::DOMAIN_ERROR_EXIT_CODE
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub struct CommandDescriptor {
    pub id: CliCommandId,
    pub native_producer: &'static str,
    pub policy: ExitPolicy,
}
pub static COMMANDS: &[CommandDescriptor] = &[
    CommandDescriptor {
        id: CliCommandId::AttestPut,
        native_producer: "changes::task_workflow_attest_put",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::AttestShow,
        native_producer: "changes::task_workflow_attest_show",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::AuthBindings,
        native_producer: "auth::task_workflow_auth_bindings",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::AuthGrant,
        native_producer: "auth::task_workflow_auth_grant",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::AuthWhoami,
        native_producer: "auth::task_workflow_auth_whoami",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::BinaryDbAgentPool50,
        native_producer: "binary_db::binary_db_agent_pool_50",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::BinaryDbUpgradeU64Seconds,
        native_producer: "binary_db::binary_db_upgrade_u64_seconds",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::Blame,
        native_producer: "inspection::task_workflow_blame",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::ChangeClose,
        native_producer: "changes::change_close",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::ChangeCreate,
        native_producer: "changes::change_create",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::ChangeList,
        native_producer: "changes::task_workflow_change_list",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::ChangePublish,
        native_producer: "changes::change_publish",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::ChangeReplay,
        native_producer: "changes::change_replay",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::ChangeRevert,
        native_producer: "changes::change_revert",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::ChangeShow,
        native_producer: "changes::change_show",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::ConfigSet,
        native_producer: "operations::configure_repository",
        policy: ExitPolicy::ConfigSet,
    },
    CommandDescriptor {
        id: CliCommandId::ConfigShow,
        native_producer: "repository::task_workflow_config_show",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::ConfigUnset,
        native_producer: "operations::unset_configuration",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::CurrentSourceCacheActivate,
        native_producer: "source_cache::current_source_cache_activate",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::CurrentSourceCacheBinaryFresh,
        native_producer: "source_cache::current_source_cache_binary_fresh",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::CurrentSourceCacheContract,
        native_producer: "source_cache::current_source_native_cache_contract",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::CurrentSourceCacheCoreFingerprint,
        native_producer: "source_cache::current_source_cache_core_fingerprint",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::CurrentSourceCacheCoreMtime,
        native_producer: "source_cache::current_source_cache_core_mtime",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::CurrentSourceCacheExtensionFresh,
        native_producer: "source_cache::current_source_cache_extension_fresh",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::CurrentSourceCacheMarkBuilding,
        native_producer: "source_cache::current_source_cache_mark_building",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::CurrentSourceCachePrune,
        native_producer: "source_cache::current_source_cache_prune",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::CurrentSourceCacheReleaseLease,
        native_producer: "source_cache::current_source_cache_release_lease",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::CurrentSourceCacheRunCli,
        native_producer: "main_app::validated_forwarded_cli_argv",
        policy: ExitPolicy::ForwardChild,
    },
    CommandDescriptor {
        id: CliCommandId::CurrentSourceCacheSeedCanonical,
        native_producer: "source_cache::current_source_cache_seed_canonical",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::CurrentSourceCacheServerFingerprint,
        native_producer: "source_cache::current_source_cache_server_fingerprint",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::CurrentSourceCacheServerMtime,
        native_producer: "source_cache::current_source_cache_server_mtime",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::Diff,
        native_producer: "inspection::workspace_diff",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::DoctorMemoryRoot,
        native_producer: "repository::doctor_memory_root",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::DoctorPlanAuthority,
        native_producer: "repository::doctor_plan_authority",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::DoctorRuntimeRoot,
        native_producer: "repository::task_workflow_doctor_runtime_root",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::ExternalDoctor,
        native_producer: "external::external_doctor",
        policy: ExitPolicy::ExternalDoctor,
    },
    CommandDescriptor {
        id: CliCommandId::ExternalLink,
        native_producer: "external::external_link",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::ExternalStatus,
        native_producer: "external::external_status",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::ExternalUnlink,
        native_producer: "external::external_unlink",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::ExternalUpdate,
        native_producer: "external::external_update",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::GcPrune,
        native_producer: "maintenance::gc_prune",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::GcStats,
        native_producer: "maintenance::gc_stats",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::GcValidate,
        native_producer: "maintenance::gc_validate",
        policy: ExitPolicy::GcValidate,
    },
    CommandDescriptor {
        id: CliCommandId::GitExport,
        native_producer: "git::git_export",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::GitImport,
        native_producer: "git::git_import",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::GitMigrate,
        native_producer: "git::git_migrate",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::GitMirror,
        native_producer: "git::git_mirror",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::GitRecover,
        native_producer: "git::git_recover",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::GitRestore,
        native_producer: "git::git_restore",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::Init,
        native_producer: "operations::initialize_repository",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::BranchArchive,
        native_producer: "lines::task_workflow_line_archive",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::BranchCleanup,
        native_producer: "lines::task_workflow_line_cleanup",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::BranchCreate,
        native_producer: "lines::task_workflow_line_create",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::BranchDelete,
        native_producer: "lines::task_workflow_line_delete",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::BranchList,
        native_producer: "lines::line_inventory",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::BranchMerge,
        native_producer: "lines::line_merge",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::BranchRename,
        native_producer: "lines::task_workflow_line_rename",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::BranchShow,
        native_producer: "lines::line_show",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::BranchSwitch,
        native_producer: "lines::task_workflow_line_switch",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::PatchsetCiStatus,
        native_producer: "changes::task_workflow_patchset_ci_status",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::PatchsetList,
        native_producer: "changes::patchset_list",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::PatchsetPublish,
        native_producer: "changes::patchset_publish",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::PatchsetRerunCi,
        native_producer: "changes::task_workflow_patchset_rerun_ci",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::PatchsetSelect,
        native_producer: "changes::task_workflow_patchset_select",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::PatchsetShow,
        native_producer: "changes::task_workflow_patchset_show",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::PlanCandidates,
        native_producer: "plans::plan_candidates",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::PlanInspect,
        native_producer: "plans::plan_inspect",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::PlanItems,
        native_producer: "plans::plan_items",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::PlanList,
        native_producer: "plans::plan_list",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::PlanRevisions,
        native_producer: "plans::plan_revisions",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::PlanShow,
        native_producer: "plans::plan_show",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::PlanSync,
        native_producer: "plans::plan_sync",
        policy: ExitPolicy::PlanSync,
    },
    CommandDescriptor {
        id: CliCommandId::PolicyEval,
        native_producer: "changes::task_workflow_policy_eval",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::PolicyShow,
        native_producer: "changes::task_workflow_policy_show",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::PolicyWaive,
        native_producer: "changes::task_workflow_policy_waive",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::Pull,
        native_producer: "sync::pull_repository",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::Push,
        native_producer: "sync::push_repository",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::QueueSummary,
        native_producer: "repository::queue_summary",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::ReleaseAdapterBuild,
        native_producer: "release::release_adapter_build",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::ReleaseAdapterCheck,
        native_producer: "release::release_adapter_check",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::ReleaseBuild,
        native_producer: "release::release_build",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::ReleaseCandidateCreate,
        native_producer: "release::release_candidate_create",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::ReleaseCheck,
        native_producer: "release::release_check",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::ReleaseFormula,
        native_producer: "release::release_formula",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::ReleaseNativeBundle,
        native_producer: "release::release_native_bundle",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::ReleaseNativeSource,
        native_producer: "release::release_native_source",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::ReleasePackage,
        native_producer: "release::release_package",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::ReleasePromote,
        native_producer: "release::release_promote",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::ReleasePublish,
        native_producer: "release::release_publish",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::ReleaseShow,
        native_producer: "release::release_show",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::RemoteAdd,
        native_producer: "repository::task_workflow_remote_add",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::RemoteList,
        native_producer: "repository::task_workflow_remote_list",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::RemoteRecoverHead,
        native_producer: "recovery::remote_recover_head",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::RepoCiCapabilities,
        native_producer: "repositories::repository_ci_capabilities",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::RepoJobs,
        native_producer: "repositories::repository_jobs",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::RepoRestore,
        native_producer: "repositories::repository_restore",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::RepoRetire,
        native_producer: "repositories::repository_retire",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::RepoShow,
        native_producer: "repositories::repository_show",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::ReviewCodeSubmit,
        native_producer: "review::review_code_submit",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::ReviewCodeTemplate,
        native_producer: "primitives::review_code_template",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::ReviewShow,
        native_producer: "review::review_show",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::ReviewTaskApprove,
        native_producer: "review::review_task_approve",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::ReviewTaskComment,
        native_producer: "review::review_task_comment",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::ReviewTaskDefer,
        native_producer: "review::review_task_defer",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::ReviewTaskRequestChanges,
        native_producer: "review::review_task_request_changes",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::ReviewTeamApprove,
        native_producer: "review::review_team_approve",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::ReviewTeamComment,
        native_producer: "review::review_team_comment",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::ReviewTeamDefer,
        native_producer: "review::review_team_defer",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::ReviewTeamRequest,
        native_producer: "review::review_team_request",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::ReviewTeamRequestChanges,
        native_producer: "review::review_team_request_changes",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::CommitAncestry,
        native_producer: "snapshots::snapshot_ancestry",
        policy: ExitPolicy::SnapshotQuery,
    },
    CommandDescriptor {
        id: CliCommandId::CommitCreate,
        native_producer: "operations::snapshot_capture",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::CommitDiff,
        native_producer: "workspace::snapshot_diff",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::CommitIsAncestor,
        native_producer: "snapshots::snapshot_is_ancestor",
        policy: ExitPolicy::SnapshotQuery,
    },
    CommandDescriptor {
        id: CliCommandId::CommitList,
        native_producer: "repository::task_workflow_snapshot_list",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::CommitMergeBase,
        native_producer: "snapshots::snapshot_merge_base",
        policy: ExitPolicy::SnapshotQuery,
    },
    CommandDescriptor {
        id: CliCommandId::CommitReplay,
        native_producer: "workspace::snapshot_replay",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::CommitRestoreLines,
        native_producer: "workspace::task_workflow_snapshot_restore_lines",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::CommitRevert,
        native_producer: "workspace::snapshot_revert",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::CommitShow,
        native_producer: "snapshots::inspect_snapshot",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::StashApply,
        native_producer: "stash::stash_apply",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::StashDrop,
        native_producer: "stash::stash_drop",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::StashList,
        native_producer: "stash::task_workflow_stash_list",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::StashPop,
        native_producer: "stash::stash_pop",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::StashSave,
        native_producer: "stash::stash_save",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::StashShow,
        native_producer: "stash::task_workflow_stash_show",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::Status,
        native_producer: "repository::task_workflow_status",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::TagCreate,
        native_producer: "tags::tag_create",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::TagDelete,
        native_producer: "tags::tag_delete",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::TagList,
        native_producer: "tags::tag_list",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::TagShow,
        native_producer: "tags::tag_show",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::TaskAbandon,
        native_producer: "operations::task_abandon",
        policy: ExitPolicy::TaskAbandon,
    },
    CommandDescriptor {
        id: CliCommandId::TaskAudit,
        native_producer: "operations::task_audit",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::TaskFinish,
        native_producer: "operations::task_finish",
        policy: ExitPolicy::TaskFinish,
    },
    CommandDescriptor {
        id: CliCommandId::TaskList,
        native_producer: "repository::task_workflow_task_list",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::TaskQuick,
        native_producer: "operations::task_quick",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::TaskShow,
        native_producer: "repository::task_workflow_task_show",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::TaskStart,
        native_producer: "operations::task_start",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::TeamContacts,
        native_producer: "team::team_contacts",
        policy: ExitPolicy::Team,
    },
    CommandDescriptor {
        id: CliCommandId::TeamSessionAcknowledge,
        native_producer: "team::team_session_acknowledge",
        policy: ExitPolicy::Team,
    },
    CommandDescriptor {
        id: CliCommandId::TeamSessionEnsure,
        native_producer: "team::team_session_ensure",
        policy: ExitPolicy::Team,
    },
    CommandDescriptor {
        id: CliCommandId::WorkflowFinish,
        native_producer: "workflows::workflow_finish",
        policy: ExitPolicy::Workflow,
    },
    CommandDescriptor {
        id: CliCommandId::WorkflowGuide,
        native_producer: "binding_services::workflow_guide",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::WorkflowReady,
        native_producer: "workflows::workflow_ready",
        policy: ExitPolicy::Workflow,
    },
    CommandDescriptor {
        id: CliCommandId::WorkflowReconcile,
        native_producer: "workflows::workflow_reconcile",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::WorktreeCleanup,
        native_producer: "worktree_operations::worktree_cleanup",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::WorktreeCleanupCandidates,
        native_producer: "worktrees::task_workflow_worktree_cleanup_candidates",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::WorktreeDoctor,
        native_producer: "worktrees::task_workflow_worktree_doctor",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::WorktreeList,
        native_producer: "worktrees::task_workflow_worktree_list",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::WorktreePath,
        native_producer: "worktree_operations::worktree_path",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::WorktreePruneStale,
        native_producer: "worktree_operations::worktree_prune_stale",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::WorktreeRebase,
        native_producer: "worktree_operations::worktree_rebase",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::WorktreeRecoverTask,
        native_producer: "worktree_operations::worktree_recover_task",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::WorktreeRecreate,
        native_producer: "worktree_operations::worktree_recreate",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::WorktreeRemove,
        native_producer: "worktree_operations::worktree_remove",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::WorktreeRestore,
        native_producer: "worktree_operations::worktree_restore",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::WorktreeRestoreOwnedHead,
        native_producer: "worktree_operations::worktree_restore_owned_head",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::WorktreeShow,
        native_producer: "worktree_operations::worktree_show",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::WorktreeStatus,
        native_producer: "worktrees::task_workflow_worktree_status",
        policy: ExitPolicy::NativeResult,
    },
    CommandDescriptor {
        id: CliCommandId::WorktreeSync,
        native_producer: "worktree_operations::worktree_sync",
        policy: ExitPolicy::WorktreeSync,
    },
];
pub fn descriptor(command: &str) -> Option<&'static CommandDescriptor> {
    COMMANDS.iter().find(|entry| entry.id.as_str() == command)
}
pub fn request_catalog() -> &'static JsonValue {
    static REQUESTS: std::sync::OnceLock<JsonValue> = std::sync::OnceLock::new();
    REQUESTS.get_or_init(|| {
        ait_core::json_support::JsonCodec::parse_slice_with_error_prefix(
            include_bytes!("../tests/fixtures/native_cli_requests.json"),
            "Native CLI request metadata",
        )
        .expect("Validated frozen native request schemas")
    })
}
pub fn metadata(command: &str) -> Option<JsonValue> {
    metadata_with_requests(command, request_catalog())
}

pub(crate) fn metadata_with_requests(command: &str, requests: &JsonValue) -> Option<JsonValue> {
    let entry = descriptor(command)?;
    let forwarder = entry.policy == ExitPolicy::ForwardChild;
    let rust = format!("cli_{}", command.replace(['.', '-'], "_"));
    let mut napi = String::new();
    for (index, part) in rust.split('_').enumerate() {
        if index == 0 {
            napi.push_str(part);
        } else {
            let mut chars = part.chars();
            if let Some(first) = chars.next() {
                napi.extend(first.to_uppercase());
                napi.push_str(chars.as_str());
            }
        }
    }
    let mut value = json!({"rust":if forwarder {None}else{Some(&rust)},"python":if forwarder {None}else{Some(&rust)},"napi":if forwarder {None}else{Some(&napi)},"native_producer":entry.native_producer,"availability":{"rust":true,"node":!forwarder,"python":!forwarder},"data_schema":format!("urn:ait:cli-data:v2:{command}"),"exit_policy":entry.policy.id()});
    if !forwarder {
        for language in ["napi", "python"] {
            let schema = &requests[language][&rust]["request_schema"];
            assert!(
                schema.is_object(),
                "Missing native {language} request schema for {command}"
            );
            value["request_schema"][language] = schema.clone();
        }
    }
    Some(value)
}
