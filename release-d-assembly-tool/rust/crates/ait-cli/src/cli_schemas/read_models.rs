//! Actionable inventories keep their native counts, selection and evidence.
use super::{closed, fields, object};
use ait_core::json_support::JsonValue;

pub(super) fn augment(defs: &mut JsonValue) {
    defs["GuideCommand"] = closed("label command", "label:s command:s detail:s");
    defs["GuideTopic"] = closed("topic summary command", "topic:s summary:s command:s");
    defs["GuideScopeContracts"] = closed(
        "local remote",
        "local:TaskFinishContract remote:TaskFinishContract",
    );
    defs["WorkflowGuide"] = closed("", "topic:s summary:s when_to_use:[s] commands:[GuideCommand] avoid:[s] contract_version:s scope_contracts:GuideScopeContracts topics:[GuideTopic]");
    defs["PlanLinkedTask"] = object(
        "",
        "task_id:s title:s? status:s? change_count:i owner:s? actor:s? publication_state:s?",
    );
    defs["PlanDispatchItem"] = object("text checkbox_state heading_path line_number linked_tasks taskable", "plan_item_ref:s? text:s checkbox_state:s heading_path:[s] line_number:i linked_tasks:[PlanLinkedTask] taskable:b taskable_blocker:s?");
    defs["PlanPublication"] = object("", "plan_id:s? plan_revision_id:s? published_plan_id:s? published_head_revision_id:s? publication_state:s? head_publication_state:s? unpublished_head:b");
    defs["PlanCandidate"] = object("item_count open_item_count done_item_count unref_open_item_count linked_open_item_count taskable_item_count linked_task_count linked_task_status_counts", concat!(
        "plan_id:s? title:s? status:s? repo_name:s? artifact_path:s? artifact_selector:s? artifact_heading:s? ",
        "plan_revision_id:s? revision_number:i? publication_state:s? head_publication_state:s? ",
        "published_plan_id:s? published_head_revision_id:s? local_publication:PlanPublication? ",
        "local_unpublished_head:b item_count:i open_item_count:i done_item_count:i unref_open_item_count:i ",
        "linked_open_item_count:i taskable_item_count:i linked_task_count:i linked_task_status_counts:{i} ",
        "items:[PlanDispatchItem] open_items:[PlanDispatchItem] taskable_items:[PlanDispatchItem]"
    ));
    defs["PlanCandidatesSummary"] = closed("scanned_plan_count candidate_plan_count open_item_count taskable_item_count linked_task_count local_unpublished_head_count", "scanned_plan_count:i candidate_plan_count:i open_item_count:i taskable_item_count:i linked_task_count:i local_unpublished_head_count:i");
    fields(defs, "PlanQuery", "candidates:[PlanCandidate]");
    fields(defs, "PlanItem", "plan_item_ref:s? checkbox_state:s heading_path:[s] line_number:i linked_tasks:[PlanLinkedTask] taskable_blocker:s?");
    defs["PlanSyncSummary"] = closed("", "created_count:i updated_count:i unchanged_count:i failed_count:i skipped_count:i pruned_count:i adopted_count:i processed_count:i published_count:i artifact_count:i");
    fields(defs, "PlanSync", "target:s mode:s publish_results:[PlanSyncResult] artifact_results:[PlanSyncResult] summary:PlanSyncSummary task_start_advisory:TaskStartAdvisory?");
    defs["TaskStartAdvisory"] = object(
        "",
        "required:b mode:s command:s reason:s detail:s message:s",
    );
    defs["QueueLocalSummary"] = closed("task_record_count change_record_count draft_task_count published_task_count draft_change_count published_change_count unpublished_task_record_count unpublished_change_record_count active_draft_task_count open_draft_change_count stale_task_count stale_task_days stale_task_ids stale_task_command", "task_record_count:i change_record_count:i draft_task_count:i published_task_count:i draft_change_count:i published_change_count:i unpublished_task_record_count:i unpublished_change_record_count:i active_draft_task_count:i open_draft_change_count:i stale_task_count:i stale_task_days:i stale_task_ids:[s] stale_task_command:s?");
    defs["QueueLocal"] = closed(
        "available authority tasks changes summary",
        "available:b authority:s tasks:[Task] changes:[Change] summary:QueueLocalSummary",
    );
    defs["QueueTaskChangeCounts"] = object(
        "total open landed patchsets",
        "total:i open:i landed:i patchsets:i reviewable:i",
    );
    defs["QueueAttention"] = object("", "ready_to_land:b");
    defs["QueueTaskRow"] = object("", "task_id:s task:Task title:s status:s workflow:WorkflowState attention:QueueAttention workflow_state:s change_status:s landing_summary:NativeReceipt? summary:AuditSummary next_action:NextAction recommended_action:NextAction changes:QueueTaskChangeCounts owner:s? reviewer:s? patchset_id:s?");
    defs["QueueTaskSummary"] = object(
        "",
        "attention_required:i ready_to_land:i ready_to_complete:i blocked:i in_progress:i",
    );
    defs["QueueTaskInventory"] = object(
        "",
        "count:i tasks:[QueueTaskRow] items:[QueueTaskRow] summary:QueueTaskSummary",
    );
    defs["QueueReviewerInventory"] = object("", "count:i items:[QueueTaskRow] tasks:[QueueTaskRow] reviews:[ReviewEntry] summary:QueueTaskSummary");
    defs["QueueRemote"] = closed("configured remote_name repo_name url available_remotes task_queue reviewer_inbox error", "configured:b remote_name:s? repo_name:s url:s? available_remotes:[s] task_queue:QueueTaskInventory? reviewer_inbox:QueueReviewerInventory? error:s?");
    defs["WorktreeDiagnostic"] = object("", "name:s path:s? alias_path:s? line_name:s? current_line:s? head_snapshot_id:s? exists:b dirty:b stale:b workspace_status:s status:s reason:s error:s issues:[WorktreeIssue] findings:[WorktreeIssue] bound_task_id:s? cleanup:WorktreeCleanupDecision");
    defs["WorktreeIssue"] = object(
        "",
        "code:s kind:s severity:s message:s reason:s path:s? expected:s? actual:s?",
    );
    defs["WorktreeDoctor"] = object("", "worktree_count:i registered_count:i dirty_count:i stale_count:i missing_count:i clean_count:i rows:[WorktreeDiagnostic] worktrees:[WorktreeDiagnostic] findings:[WorktreeIssue] summary:{i}");
    defs["QueueWorkspace"] = closed(
        "status worktrees",
        "status:WorkspaceState worktrees:WorktreeDoctor",
    );
    defs["QueueCounts"] = closed("shared_task_count attention_required_count ready_to_land_count ready_to_complete_count reviewer_inbox_count local_draft_task_count stale_task_count local_draft_change_count workspace_dirty workspace_changed_count dirty_worktree_count stale_worktree_count", "shared_task_count:i attention_required_count:i ready_to_land_count:i ready_to_complete_count:i reviewer_inbox_count:i local_draft_task_count:i stale_task_count:i local_draft_change_count:i workspace_dirty:b workspace_changed_count:i dirty_worktree_count:i stale_worktree_count:i");
    defs["QueueSummary"] = closed("repo_name local remote workspace summary", "repo_name:s local:QueueLocal remote:QueueRemote workspace:QueueWorkspace summary:QueueCounts");
    defs["LineHygiene"] = object("", "mode:s idle_for:s? candidate_count:i? protected_count:i? inspected_count:i detail_command:s active_count:i archived_count:i stale_count:i candidates:[Line] protected:[Line] summary:{i}");
    fields(
        defs,
        "WorktreeDoctor",
        "total_count:i cleanup_candidate_count:i manual_review_candidate_count:i protected_count:i",
    );
    defs["StatusWorktreeBinding"] = object(
        "worktree_name task_id change_id change_ref binding_source",
        "worktree_name:s task_id:s? change_id:s? change_ref:s? binding_source:s remote_name:s repository_index:i",
    );
    defs["StatusWorktreeBinding"]["properties"]["binding_source"] =
        ait_core::json_support::json!({"const":"worktree"});
    fields(
        defs,
        "Status",
        concat!(
        "worktree_hygiene:WorktreeDoctor line_hygiene:LineHygiene reconciliation:ReconcileSummary ",
        "active_work:ActiveWork worktree_binding:StatusWorktreeBinding? worktree_binding_error:s ",
        "binding:Binding? target_binding_error:s"
    ),
    );
    defs["ActiveWork"] = object("", "tasks:[Task] task:Task? changes:[Change] task_count:i change_count:i bound_task_id:s? bound_change_id:s? next_action:NextAction");
}
