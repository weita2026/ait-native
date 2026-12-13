//! Shared native workflow facts. Keep these names aligned with their producers;
//! the CLI does not infer acceptance from a convenient subset of fields.
use super::{closed, enumeration, fields, object, reference};
use ait_core::json_support::JsonValue;

pub(super) fn augment(defs: &mut JsonValue) {
    defs["RegisteredRecoveryLocation"] = object("name path", "name:s path:s");
    defs["RegisteredTaskRecovery"] = object(
        "status task_id remote_name repo_name dry_run worktree",
        "status:s task_id:s change_id:s? remote_name:s repo_name:s dry_run:b worktree:RegisteredRecoveryLocation",
    );
    defs["RegisteredTaskRecovery"]["properties"]["status"] = enumeration(&["already_registered"]);
    defs["CiRunnerOnce"] = object(
        "status",
        concat!(
            "status:s exit_code:i? worker_id:s attempt_root:s command:s? duration_ms:n ",
            "stdout_tail:s stderr_tail:s reason:s detail:s error:s server_url:s repository_index:i worker_job_index:i ",
            "task_id:s expected_identity:JsonObject observed_job:JsonObject observation_error:s wait_for_ci:b patchset_index:i? ci_run_seq:i?"
        ),
    );
    fields(defs, "Lifecycle", "ci_runner_once:CiRunnerOnce");
    defs["Initialization"] = object("action repo_root authority_path repo_name plan_language plan_style default_line task_worktree policy_profile default_author_mode default_model repairs", "action:s repo_root:s authority_path:s repo_name:s plan_language:Preference plan_style:Preference default_line:s task_worktree:JsonObject? policy_profile:s? default_author_mode:s? default_model:s? repairs:[s] agent_team_bootstrap:Team agent_harness:JsonObject");
    defs["GcValidation"] = object("state recommended_action next_actions reasons issues needs_attention has_pack_optimization has_delta_optimization tracked_blob_count packed_blob_count packed_delta_blob_count pack_count storage_savings_ratio delta_pre_archive_savings_ratio", "state:s? recommended_action:s? next_actions:[s] reasons:[s] issues:[s] needs_attention:b has_pack_optimization:b has_delta_optimization:b tracked_blob_count:i packed_blob_count:i packed_delta_blob_count:i pack_count:i storage_savings_ratio:n delta_pre_archive_savings_ratio:n");
    defs["GcReachability"] = closed("computed detail", "computed:b detail:s");
    defs["GcValidationSummary"] = object("state needs_attention recommended_action reasons next_actions", "state:s needs_attention:b? recommended_action:s reasons:[s] next_actions:[s] issues:[s] has_pack_optimization:b has_delta_optimization:b storage_savings_ratio:n");
    defs["GcSchemaCleanup"] = closed(
        "storage_backend skipped reason",
        "storage_backend:s skipped:b reason:s",
    );
    defs["GcOptimization"] = closed("tracked_blob_count storage_kind_counts packed_blob_ratio packed_delta_ratio delta_within_packed_ratio", "tracked_blob_count:i storage_kind_counts:{i} packed_blob_ratio:n packed_delta_ratio:n delta_within_packed_ratio:n");
    defs["GcMetadata"] = closed("tree_count tree_entry_count reachable_tree_count reachable_tree_entry_count unreachable_tree_count unreachable_tree_entry_count tree_pack_count reachable_tree_pack_count orphan_tree_pack_count tree_pack_archive_bytes tree_pack_index_error_count tree_reachability_error", "tree_count:i tree_entry_count:i reachable_tree_count:i? reachable_tree_entry_count:i? unreachable_tree_count:i? unreachable_tree_entry_count:i? tree_pack_count:i reachable_tree_pack_count:i? orphan_tree_pack_count:i tree_pack_archive_bytes:i tree_pack_index_error_count:i tree_reachability_error:s?");
    fields(defs, "Gc", concat!(
        "storage_backend:s reachable_blob_count:i? unreachable_blob_count:i? tree_entry_count:i ",
        "reachable_tree_count:i? reachable_tree_entry_count:i? unreachable_tree_count:i? ",
        "unreachable_tree_entry_count:i? tree_pack_count:i reachable_tree_pack_count:i? orphan_tree_pack_count:i ",
        "total_blobs:i packed_blob_count:i packed_full_blob_count:i packed_delta_blob_count:i total_blob_bytes:i ",
        "packed_blob_bytes:i packed_full_blob_bytes:i packed_delta_blob_bytes:i pack_archive_bytes:i tree_pack_archive_bytes:i ",
        "reachability_summary:GcReachability validation_summary:GcValidationSummary optimization_summary:GcOptimization ",
        "efficiency_summary:{n} metadata_summary:GcMetadata schema_cleanup_summary:GcSchemaCleanup ",
        "candidate_base_blob_pointer_rewrite_count:i candidate_duplicate_blob_count:i candidate_verified_fallback_blob_count:i ",
        "candidate_orphan_pack_member_count:i candidate_orphan_pack_paths:[s]"
    ));
    fields(
        defs,
        "Plan",
        "head_match:s head_artifact_matches_workspace:b? workspace_artifact_blob_id:s?",
    );
    fields(defs, "Tag", "schema:i");
    fields(defs, "ReleaseArtifact", "target:s?");
    fields(
        defs,
        "Remote",
        "remote_id:i is_default_push:i is_default_pull:i",
    );
    fields(defs, "Governance", "package_review:b payload:Governance review:ReviewSummary policy:Policy requirements:[PolicyRule] checks:[PolicyRule] attestations:[Attestation] reviews:[ReviewEntry] waivers:[Waiver]");
    // post_finish_hooks::run_post_finish_hooks, including lock/spawn failure,
    // warn/fail policy, and skipped hooks after an earlier failure.
    defs["Hook"] = closed(
        "status",
        concat!(
            "index:i name:s phase:s status:s run:[s] cwd:s on_failure:s reason:s detail:s ",
            "exit_code:i? error:s stdout_tail:s stderr_tail:s duration_ms:n log_path:s? ",
            "timeout_seconds:n finished_snapshot_id:s? current_head_snapshot_id:s?"
        ),
    );
    defs["Hooks"] = closed(
        "status",
        concat!(
        "status:s repo_root:s reason:s detail:s error:s configured_count:i failed_count:i phase:s source:s ",
        "fail_policy_failure_count:i completed_count:i skipped_count:i hooks:[Hook] results:[Hook] serialized:b current_head_snapshot_id:s?"
    ),
    );
    defs["OutsidePathPolicy"] = closed(
        "enumerated read written reason",
        "enumerated:b read:b written:b reason:s",
    );
    defs["RootRestore"] = object(
        "status",
        concat!(
        "status:s reason:s error:PhaseError detail:s default_line:s line:s workspace_root:s ",
        "previous_head_snapshot_id:s? target_snapshot_id:s? auto_rebase:b landed_diff_paths:[s] ",
        "workspace_read_scope:s outside_path_policy:OutsidePathPolicy main_seed_sync:Phase ",
        "dry_run:b force:b applied:b restored_paths:[s] removed_paths:[s] changed_paths:[s] ",
        "restored_count:i removed_count:i changed_count:i conflicts:[WorkspaceConflict]"
    ),
    );
    defs["WorkspaceConflict"] = object("", "path:s kind:s reason:s base_blob_id:s? ours_blob_id:s? theirs_blob_id:s? base_mode:s? ours_mode:s? theirs_mode:s? message:s");
    defs["WorktreeRemoval"] = object("", concat!(
        "name:s path:s alias_path:s? open_path:s? removed:b registration_removed:b alias_removed:b ",
        "path_removed:b status:s dry_run:b force:b line_name:s repo_root:s retained_paths:[s]"
    ));
    defs["WorktreeRemovalBatch"] = object("dry_run planned_count removed_count", "dry_run:b planned_count:i planned_rows:[WorktreeRemoval] removed_count:i removed_rows:[WorktreeRemoval]");
    defs["WorktreePrune"] = closed(
        "dry_run pruned_count remaining_count pruned_rows",
        "dry_run:b pruned_count:i remaining_count:i pruned_rows:[Worktree]",
    );
    defs["WorktreeCleanupPhase"] = object("status", "status:s reason:s error:PhaseError detail:s task_id:s? task_status:s change_status:s worktree:WorktreeRemoval");
    defs["LineCloseoutPart"] = object("status", "status:s reason:s error:PhaseError detail:s scope:s line_id:s? line_name:s target_line:s? head_snapshot_id:s? expected_revision_snapshot_id:s? archived_at:s? remote_name:s?");
    defs["LineCloseout"] = object("status", concat!(
        "status:s reason:s error:PhaseError detail:s task_id:s? task_status:s line_id:s? line_name:s ",
        "binding_source:s expected_revision_snapshot_id:s target_line:s? local:LineCloseoutPart remote:LineCloseoutPart"
    ));
    defs["SprintRetention"] = closed("status retention_limit", concat!(
        "status:s reason:s retention_limit:i tracked_card_count:i active_bound_card_count:i ",
        "completed_card_count:i retained_completed_count:i removed_count:i removed_artifact_paths:[s] syncs:[PlanSync]"
    ));
    defs["PlanChecklistCloseout"] = object(
        "status",
        concat!(
        "status:s reason:s error:PhaseError detail:s scope:s remote:s? task_id:s? task_status:s ",
        "open_peer_change_count:i updated:b plan_id:s origin_plan_revision_id:s ",
        "resolved_plan_revision_id:s? head_plan_revision_id:s validated_head_plan_revision_id:s ",
        "plan_item_ref:s artifact_path:s artifact_selector:s? origin_artifact_path:s? ",
        "origin_artifact_selector:s? expected_artifact_blob_id:s current_artifact_blob_id:s ",
        "line_number:i? nested_closed_count:i match_count:i sync:PlanSync retention:SprintRetention"
    ),
    );
    defs["PlanMaterialization"] = object("status", "status:s reason:s error:PhaseError detail:s updated_count:i skipped_count:i failed_count:i results:[PlanMaterializationRow]");
    defs["PlanMaterializationRow"] = object("", "status:s reason:s error:s plan_id:s plan_revision_id:s artifact_path:s artifact_selector:s? path:s updated:b");
    defs["WorkspaceState"] = object("", concat!(
        "repo_name:s workspace_root:s is_worktree:b current_line:s baseline_source:s baseline_line_name:s? ",
        "baseline_snapshot_id:s? head_snapshot_id:s? clean:b? changed_count:i? modified_count:i? ",
        "missing_count:i? untracked_count:i? changed_paths:[s] modified_paths:[s] missing_paths:[s] ",
        "untracked_paths:[s] evaluation:s reason:s read_scope:s"
    ));
    defs["Freshness"] = object("", "base_is_fresh:b? workspace_matches_patchset:b? dirty:b? local_head_snapshot_id:s? remote_head_snapshot_id:s? base_snapshot_id:s? revision_snapshot_id:s? reason:s");
    defs["ReviewEntry"] = object("", concat!(
        "review_id:s patchset_id:s task_id:s change_id:s? change_ref:s? reviewer:s reviewer_identity:s ",
        "actor:s action:s decision:s comment:s? message:s? author_mode:s model:s? created_at:s recorded_at:s ",
        "reviewer_kind:s blocking:b task_review:ReviewDecisionState"
    ));
    defs["ReviewDecisionState"] = object("", "status:s reason:s approvals:i blocking:i");
    defs["TaskReviewResult"] = closed(
        "payload package_review",
        "payload:ReviewEntry package_review:b",
    );
    defs["ReviewRequest"] = object("", "task_id:s change_id:s? patchset_id:s reviewer_groups:[s] note:s? status:s request_id:s recorded:b");
    defs["ReviewSummary"] = object("", concat!(
        "task_id:s change_id:s? change_ref:s? current_patchset_id:s? patchset_id:s? reviews:[ReviewEntry] ",
        "approvals:i task_approvals:i team_approvals:i blocking:i code_review_summaries:i ",
        "requires_code_review_summary:b task_review_required:b state:s decision:s"
    ));
    defs["Attestation"] = object("verification_state require_tests_pass require_human_review require_lint_pass revoked ci_backed", concat!(
        "attestation_id:s repository_index:i patchset_id:s task_id:s author_mode:s ",
        "verification_state:s require_tests_pass:b require_human_review:b require_lint_pass:b ",
        "revoked:b ci_backed:b tests_status:s lint_status:s ci_run_seq:i recorded_at:s"
    ));
    defs["PolicyRule"] = object("", "rule_name:s name:s status:s decision:s passed:b required:b waived:b reason:s message:s evidence:PolicyEvidence");
    defs["PolicyEvidence"] = object("", "patchset_id:s attestation_id:s review_id:s waiver_id:s ci_run_seq:i state:s status:s decision:s");
    defs["Waiver"] = object("", "waiver_id:s patchset_id:s rule_name:s reason:s actor:s expires_at:s? revoked:b created_at:s");
    defs["Policy"] = object("", "policy_id:s patchset_id:s repository_index:i decision:s status:s passed:b allowed:b blocking:i rules:[PolicyRule] requirements:[PolicyRule] waivers:[Waiver] evaluated_at:s reason:s next_action:NextAction?");
    defs["NativeReceipt"] = object(
        "",
        concat!(
        "repository_index:i task_id:s change_id:s? change_ref:s? patchset_id:s base_snapshot_id:s ",
        "revision_snapshot_id:s target_line:s target_line_id:s? land_id:s land_index:i ",
        "landed_snapshot_id:s submission_id:s worker_job_index:i status:s outcome:s target_line_index:i? land_seq:i? line_action:JsonValue ",
        "submitted_at:s accepted_at:s created_at:s result:NativeReceiptResult"
    ),
    );
    defs["NativeReceiptResult"] = object("", "status:s outcome:s blocker_class:s message:s land_id:s submission_id:s target_line:s revision_snapshot_id:s selected_revision_snapshot_id:s? line_action:JsonValue snapshot_action:JsonValue task:Task change:Change? patchset:Patchset");
    // FinishJson::task_successful_receipt retains the actual Remote receipt;
    // it cannot establish the missing package hash or original Job.
    defs["NativeAcceptedReceipt"] = object(
        "repository_index target_line_index task_id patchset_id submission_id target_line base_snapshot_id revision_snapshot_id landed_snapshot_id created_at updated_at status mode change_id change_ref pre_land_target_snapshot_id",
        concat!(
            "repository_index:i target_line_index:i task_id:s patchset_id:s submission_id:s ",
            "target_line:s base_snapshot_id:s revision_snapshot_id:s landed_snapshot_id:s ",
            "created_at:s updated_at:s status:s mode:s change_id:s? change_ref:s? ",
            "pre_land_target_snapshot_id:s? land_seq:i? line_action:JsonValue result:NativeReceiptResult?"
        ),
    );
    defs["NativeAcceptedReceipt"]["properties"]["status"] =
        ait_core::json_support::json!({"const":"succeeded"});
    defs["NativeAcceptedReceipt"]["properties"]["mode"] =
        enumeration(&["direct", "merge", "ff-only"]);
    defs["WorkflowState"] = object("", concat!(
        "landed:b task:Task change:Change? patchset:Patchset? patchset_source:s? base_line_name:s ",
        "target_line:s remote_base_snapshot_id:s? review_summary:ReviewSummary attestation:Attestation? ",
        "patchset_ci_status:CiStatus? policy:Policy? landing_summary:NativeReceipt? tests_state:s? ",
        "patchset_base_snapshot_id:s? patchset_revision_snapshot_id:s? base_is_fresh:b review_blocking:i ",
        "review_approvals:i task_review_approvals:i team_review_approvals:i code_review_summary_count:i ",
        "policy_decision:s requires_code_review_summary:b landing_status:s landing_submission_id:s? ",
        "landing_result:NativeReceiptResult landing_blocker_class:s stale_policy_blocker_cleared:b ",
        "resolved_task_id:s resolved_change_id:s? resolved_change_ref:s?"
    ));
    // Reconciliation producers retain their native disposition and receipt
    // facts. Evidence keys vary by finding code; identities remain typed.
    defs["ReconcileIdentities"] = object("", "task_id:s? local_task_id:s? remote_task_id:s? change_id:s? change_ref:s? line_name:s? worktree_name:s? patchset_id:s? snapshot_id:s?");
    defs["ReconcileActionPayload"] = ait_core::json_support::json!({"anyOf":[reference("Task"),reference("Line"),reference("Worktree"),reference("WorktreeRemovalBatch"),reference("RootRestore"),reference("PlanChecklistCloseout"),reference("Phase")]});
    defs["ReconcileActionResult"] = object(
        "mutated",
        "mutated:b operation:s result:ReconcileActionPayload error:s reason:s disposition:s?",
    );
    defs["ReconcileAction"] = object("", "code:s command:s automatic:b finding_id:s state:s status:s receipt_id:s? mutated:b operation:s result:ReconcileActionResult error:s");
    defs["ReconcileFinding"] = object("finding_id code disposition severity identities recommended_action detail", "finding_id:s code:s disposition:s severity:s identities:ReconcileIdentities evidence:JsonObject recommended_action:ReconcileAction detail:s");
    defs["ReconcileSummary"] = object("", concat!(
        "total_finding_count:i? selected_finding_count:i returned_finding_count:i remaining_count:i ",
        "truncated:b disposition_counts:{i} healthy:b state:s captured_at:s? safe_finding_count:i? ",
        "manual_resolution_count:i? protected_count:i? oldest_finding_first_observed_at:s? ",
        "oldest_finding_age_seconds:i? next_command:s error:s?"
    ));
    defs["Reconciliation"] = object(
        "",
        concat!(
        "contract:s operation:s automatic:b status:s mode:s scope:s trigger:s repo_name:s ",
        "remote_name:s? task_filter:s? safe_only:b limit:i inventory_digest:s captured_at:s ",
        "findings:[ReconcileFinding] actions:[ReconcileAction] summary:ReconcileSummary ",
        "mutated:b receipt_store_mutated:b receipts_created:i apply_available:b next_command:s ",
        "error:s reason:s detail:s sources:JsonObject inventory:{i}"
    ),
    );
    fields(defs, "Lifecycle", concat!(
        "workflow:WorkflowState workspace:WorkspaceState freshness:Freshness ",
        "attestation:Attestation? review:ReviewSummary? review_summary:ReviewSummary policy:Policy? ",
        "native_receipt:NativeAcceptedReceipt landing_summary:NativeReceipt? state:WorkflowState ",
        "bound_worktree_cleanup:WorktreeCleanupPhase bound_line_closeout:LineCloseout ",
        "repo_root_restore:RootRestore plan_checklist_closeout:PlanChecklistCloseout ",
        "plan_markdown_materialization:PlanMaterialization task_closeout:Phase ",
        "automatic_reconciliation:Reconciliation local_line_sync:Phase main_seed_sync:Phase ",
        "execution_status:s line_name:s current_line:s workspace_action:s open_peer_change_count:i ",
        "status:s already_abandoned:b remote_task_id:s"
    ));
    fields(defs, "CiStatus", "tests_status:s? overall_status:s? lint_status:s? projection:s contract:s selected_suite_count:i suite_result_count:i recent_jobs:[CiJob]");
    fields(defs, "Task", "current_patchset_id:s? remote_name:s?");
    fields(defs, "Status", "reconciliation:ReconcileSummary");
    defs["CacheContract"] = closed("cache_schema_version namespace namespace_root build_key cache_root runtime_extensions_root package_dir target_dir binary_profile lock_path manifest_path leases_dir core_repo_root core_source_fingerprint server_source_fingerprint ext_suffix rustflags worker_id", concat!(
        "cache_schema_version:s namespace:s namespace_root:s build_key:s cache_root:s runtime_extensions_root:s ",
        "package_dir:s target_dir:s binary_profile:s lock_path:s manifest_path:s leases_dir:s core_repo_root:s ",
        "core_source_fingerprint:s server_source_fingerprint:s? ext_suffix:s rustflags:s worker_id:s"
    ));
    defs["CacheManifest"] = object(
        "state build_key source_mtime_ns last_used_at size_bytes target_dir",
        concat!(
            "state:s build_key:s source_mtime_ns:i last_used_at:n size_bytes:i target_dir:s ",
            "manifest:CacheManifest lease:CacheLease prune:CachePrune"
        ),
    );
    defs["CacheManifest"]["$comment"] = ait_core::json_support::json!("The native extra_json parameter intentionally supplies additional manifest keys; fixed native fields retain their declared types.");
    defs["CacheLease"] = closed(
        "lease_path namespace_root build_key",
        "lease_path:s namespace_root:s build_key:s",
    );
    defs["CachePrune"] = closed("removed_idle removed_abandoned_builds removed_budget removed_unleased_ready total_bytes", "removed_idle:[s] removed_abandoned_builds:[s] removed_budget:[s] removed_unleased_ready:[s] total_bytes:i");
    defs["CacheLeaseRelease"] = closed("released prune", "released:s prune:CachePrune");
    defs["CacheSeed"] = object("seeded", "seeded:b reason:s canonical_extension_path:s cache_root:s target_dir:s extension_path:s ait_cli_path:s ait_server_seam_path:s manifest:CacheManifest core_source_fingerprint:s core_source_mtime_ns:i");
    // Expose the same exact shared types to downstream schema readers.
    defs["ReconcileResult"] = reference("Reconciliation");
}
