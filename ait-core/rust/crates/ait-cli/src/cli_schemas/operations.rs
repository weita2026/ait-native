//! Native audit, repository/CI and Git interoperability projections. Fields
//! shared across native status variants retain their actual optionality.
use super::{closed, fields, object};
use ait_core::json_support::JsonValue;

pub(super) fn augment(defs: &mut JsonValue) {
    defs["AuthBinding"] = object("", "binding_id:s repository_index:i repo_name:s actor_identity:s identity:s role:s role_name:s roles:[s] profile_index:i granted:b created_at:s created_at_s:i");
    defs["TaskPlanSource"] = closed("from artifact_path artifact_selector plan_item_ref scope remote plan_id plan_revision_id local_plan_id local_plan_revision_id sync_action", "from:s artifact_path:s artifact_selector:s plan_item_ref:s scope:s remote:s? plan_id:s plan_revision_id:s local_plan_id:s local_plan_revision_id:s sync_action:s transport_contract:s");
    fields(defs, "Lifecycle", "plan_source:TaskPlanSource title_source:s cd_command:s plan_id:s? origin_plan_revision_id:s? plan_item_ref:s?");
    fields(
        defs,
        "Worktree",
        concat!(
        "cd_command:s line_name:s target_line:s? target_line_id:s? fork_snapshot_id:s? ",
        "target_path:s preferred_path:s ephemeral_enabled:b fallback_reason:s? default_line:s? ",
        "seed_snapshot_id:s? seed_snapshot_total_bytes:i? main_seed_ram_max_bytes:i?"
    ),
    );
    defs["AuditSource"] = closed("mode", "mode:s detail:s remote_task_missing:b");
    defs["AuditRepository"] = object("", "repo_name:s default_line:s repository_index:i");
    defs["AuditTarget"] = object("", "line_id:s? line_name:s? head_snapshot_id:s? ancestor_snapshot_count:i source:s? ancestry:[s]");
    defs["AuditSummary"] = object("", concat!(
        "change_count:i open_change_count:i landed_change_count:i patchset_count:i ",
        "effective_on_target_change_count:i open_on_target_change_count:i stale_workflow_change_count:i ",
        "ready_to_complete:b effectively_complete_on_target:b stale_workflow_records:b ",
        "missing_remote_change_count:i line_evidence_change_count:i ambiguous_line_change_count:i ",
        "verdict:s open_changes:i total_changes:i landed_changes:i"
    ));
    defs["AuditPatchset"] = object(
        "",
        "patchset_id:s? revision_snapshot_id:s? base_snapshot_id:s? selected:b",
    );
    defs["AuditChange"] = object(
        "change",
        concat!(
        "change:Change current_patchset:AuditPatchset? selected_patchset:AuditPatchset? ",
        "display_patchset:AuditPatchset? landing_summary:NativeReceipt? effective_on_target:b ",
        "stale_workflow_record:b missing_remote_record:b target_state:s target_reason:s ",
        "preferred_line:Line? candidate_lines:[Line] review_summary:ReviewSummary policy:Policy?"
    ),
    );
    defs["AuditPlanEvidence"] = object("status", "status:s reason:s scope:s plan_id:s? plan_item_ref:s? origin_plan_revision_id:s? resolved_plan_revision_id:s? checked:b completed:b artifact_path:s? line_number:i? error:s");
    defs["AuditWorktreeEvidence"] = closed("status", "status:s name:s? line_name:s? error:s");
    defs["AuditLinesEvidence"] = closed(
        "status candidate_count active_count active_sample",
        "status:s candidate_count:i active_count:i active_sample:[s]",
    );
    defs["AuditChangesEvidence"] = closed(
        "status change_count incomplete_count incomplete_sample",
        "status:s change_count:i incomplete_count:i incomplete_sample:[s]",
    );
    defs["AuditReceiptEvidence"] = closed(
        "status record on_target",
        "status:s record:LocalFinishReceipt? on_target:b",
    );
    defs["AuditCloseoutEvidence"] = closed("status scope", "status:s scope:s reason:s error:s plan:AuditPlanEvidence bound_worktree:AuditWorktreeEvidence feature_lines:AuditLinesEvidence changes:AuditChangesEvidence receipt:AuditReceiptEvidence");
    defs["TaskAudit"] = object("task", "task:Task repository:AuditRepository summary:AuditSummary changes:[JsonValue] target:AuditTarget audit_source:AuditSource local_finish:LocalFinishReceipt? local_closeout_evidence:AuditCloseoutEvidence task_candidate_lines:[Line] queue_workflow:WorkflowState");
    // Local audit annotates Changes; Remote Audit retains flat Server rows.
    // Select the existing shape without accepting either row in the wrong scope.
    defs["TaskAudit"]["if"] = ait_core::json_support::json!({"required":["audit_source"]});
    defs["TaskAudit"]["then"] = object("", "changes:[AuditChange]");
    defs["TaskAudit"]["else"] = object("", "changes:[Change]");
    fields(
        defs,
        "WorkflowState",
        "state:s reason:s target_line_id:s? target_binding_error:s?",
    );
    fields(
        defs,
        "WorkflowIdentity",
        "target_line:s? target_line_id:s? target_binding_error:s?",
    );
    defs["CiRerun"] = closed("cli", "cli:s");
    defs["Tg1RequiredSummary"] = closed(
        "",
        "status:s validation_status:s pytest_status:s live_count:i minimum_count:i",
    );
    defs["CiSuiteResult"] = object("", "suite_id:s status:s plane:s mode:s error:s message:s artifact_id:s artifact_path:s log_artifact_id:s blocking:b duration_ms:n duration_seconds:n exit_code:i detail_omitted:b tg1_required_summary:Tg1RequiredSummary");
    defs["CiFailure"] = object(
        "",
        "suite_id:s code:s message:s error:s blocking:b artifact_path:s",
    );
    defs["CiJobPayload"] = object("", "patchset_id:s change_id:s repo_name:s target_line:s trigger:s execution_profile:s suite_ids:[s] change_seq:i patchset_number:i count:i window_days:i");
    defs["CiJobResult"] = object("", "contract:s status:s patchset_id:s change_id:s repo_name:s target_line:s trigger:s execution_profile:s tests_status:s stage:s selected_suite_ids:[s] blocking_failures:[s] suite_failures:[s] admitted_cpu_tokens:i runner_parallelism:i suite_result_count:i blocking_failure_count:i suite_results:[CiSuiteResult]");
    defs["PatchsetCiSummary"] = object("", "patchset_index:i overall_status:s lint_status:s tests_status:s selected_suite_count:i suite_result_count:i blocking_failure_count:i ci_run_seq:i ci_worker_job_index:i? ci_completed_at_s:i has_runnable_evidence:b suite_results:[CiSuiteResult] selected_suite_ids:[s]");
    fields(defs, "CiJob", concat!(
        "job_type:s? state:s? diagnostic_status:s? last_error:s? available_at:s? trigger:s? ",
        "created_at:s? updated_at:s? created_at_s:i updated_at_s:i repository_index:i ",
        "job_kind:i state_kind:i outcome_kind:i error_kind:i available_at_s:i locked_at_s:i tombstoned:b ",
        "snapshot_index:i? attempt_count:i max_attempts:i attempts_remaining:i tests_status:s ",
        "selected_suite_ids:[s] blocking_failures:[s] suite_result_count:i blocking_failure_count:i ",
        "suite_results:[CiSuiteResult] rerun:CiRerun payload:CiJobPayload result:CiJobResult ",
        "patchset_ci:PatchsetCiSummary"
    ));
    fields(
        defs,
        "CiStatus",
        concat!(
            "contract:s projection:s repo_name:s lint_status:s ci_completed_at_s:i? selected_suite_ids:[s] ",
            "suite_results:[CiSuiteResult] suite_result_count:i recent_limit_applied:i ",
            "recent_jobs:[CiJob] suites:[CiSuiteResult] failures:[CiFailure] queued:b trigger:s?"
        ),
    );
    defs["PackStorageValidation"] = closed("state error_count", "state:s error_count:i");
    defs["PackStorage"] = closed("contract zstd_only_verified object_pack_format tree_pack_format object_pack_count tree_pack_count zstd_object_pack_count zstd_tree_pack_count requires_zstd_remote_sync validation", "contract:s zstd_only_verified:b object_pack_format:s tree_pack_format:s object_pack_count:i tree_pack_count:i zstd_object_pack_count:i zstd_tree_pack_count:i requires_zstd_remote_sync:b validation:PackStorageValidation");
    defs["RepositoryAuthority"] = object("", "repository_index:i repository_name:s repo_name:s namespace:s tombstoned:b default_line:s head_snapshot_id:s? policy_flags:i created_at_s:i updated_at_s:i");
    defs["NativeRunnerCapability"] =
        object("", "contract:s repository_entrypoint:s supported:b ready:b");
    defs["RemoteSyncCapabilities"] = object(
        "",
        "zstd_pack_bulk:b zstd_pack_bulk_download:b zstd_pull_manifest:b snapshot_dag:b",
    );
    defs["CiCapabilities"] = object("", "native_runner:NativeRunnerCapability remote_sync_capabilities:RemoteSyncCapabilities repository_pack_storage:PackStorageCapability");
    defs["PackStorageCapability"] = object("contract", "contract:s required:b");
    defs["ServerHandshake"] = object("", "ready:b authority_backend:s contract_version:s supported_async_job_types:[s] ci_capabilities:CiCapabilities ci_readiness:CiReadiness operational_capabilities:OperationalCapabilities");
    defs["CiReadiness"] = object(
        "",
        "ready:b state:s missing:[s] blockers:[s] requirements:[s] native_runner_ready:b",
    );
    defs["OperationalCapabilities"] = object(
        "",
        "contract:s worker_jobs:b repository_retirement:b repository_restore:b",
    );
    defs["RepositoryArchive"] = closed(
        "path remote_json file_count byte_count reused",
        "path:s remote_json:s file_count:i byte_count:i reused:b",
    );
    defs["RepositoryDrain"] = object("", "ready_for_export:b queued_count:i running_count:i active_job_count:i blocking_job_count:i worker_jobs:[CiJob]");
    defs["RepositoryRetirementState"] = object("", "contract:s state:s repository_index:i repo_name:s ready_for_export:b drain:RepositoryDrain? tombstoned:b purged:b aborted:b");
    fields(defs, "Repo", concat!(
        "contract:s operation:s repository:RepositoryAuthority handshake:ServerHandshake ",
        "ci_capabilities:CiCapabilities? ci_readiness:CiReadiness operational_capabilities:OperationalCapabilities ",
        "pack_storage:PackStorage? count:i jobs:[CiJob] job:CiJob worker_job_index:i ",
        "ready_for_export:b drain:RepositoryDrain? server:RepositoryRetirementState ",
        "namespace:s restored_at_s:i already_restored:b aborted:b already_aborted:b ",
        "local_transients_cleaned:b archive_preserved:b"
    ));
    // Retirement reports an archive descriptor; restore reports its path.
    defs["RepositoryArchiveOrPath"] = ait_core::json_support::json!({"anyOf":[super::typed("s"),super::reference("RepositoryArchive"),super::typed("null")]});
    fields(defs, "Repo", "archive:RepositoryArchiveOrPath");
    defs["GitRef"] = object(
        "",
        concat!(
            "git_ref_name:s git_object_id:s? snapshot_id:s? ait_kind:s ait_name:s ait_identity:s? ",
            "ait_state_id:s? previous_git_object_id:s? previous_ait_state_id:s? classification:s ",
            "state:s line_id:s line_name:s path:s commit:s mode:s object_type:s error:s"
        ),
    );
    defs["GitBlocker"] = object(
        "kind count disposition",
        "kind:s count:i disposition:s entries:[GitRef] refs:[s]",
    );
    defs["GitClassification"] = closed("kind count disposition", "kind:s count:i disposition:s");
    defs["GitSourceTraversal"] = closed(
        "visits edges body_reads staged_compressions",
        "visits:i edges:i body_reads:i staged_compressions:i",
    );
    fields(defs, "GitOperation", concat!(
        "operation_id:s generation_id:s source_generation_id:s? plan_hash:s target:s ",
        "source_repository_fingerprint:s target_repository_fingerprint:s endpoint_repository_fingerprint:s ",
        "endpoint:s endpoint_identity:s direction:s git_object_format:s supported_object_formats:[s] ",
        "head_symbolic_ref:s? head_object_id:s? symbolic_head_mapped:b target_exists:b target_bare:b ",
        "commit_count:i imported_commit_count:i reused_commit_count:i line_count:i tag_count:i ",
        "snapshot_count:i exact_git_object_reuse_count:i native_commit_count:i object_count:i ref_count:i ",
        "equal_count:i inbound_only_count:i outbound_only_count:i divergent_count:i force_updated:b ",
        "compare_and_swap:b execution_mode:s requires_decision:b fsck:s resume_supported:b ",
        "resumed:b replayed:b mutated:b storage:s metadata_bundle:s mapping_json_count:i ",
        "refs:[GitRef] imported_lines:[GitRef] last_mirrored_heads:[GitRef] child_operations:[GitOperation] ",
        "blockers:[GitBlocker] classifications:[GitClassification] source_traversal:GitSourceTraversal ",
        "git_object_id:s file_count:i markdown_count:i staging_root:s content_fingerprint:s ",
        "legacy_mapping_count:i legacy_tag_count:i runtime_json_writes:i retained_previous_authority:s? ",
        "retained_tag_evidence:s repair_files:[s] complete_fixed_owners_preserved:b plan_revision_ordinals_preserved:b"
    ));
    // Push/pull use the native remote-sync DTO rather than Git interop DTOs.
    defs["RemoteSyncMetrics"] = object(
        "",
        "remote_round_trips:i http_retry_count:i transferred_pack_bytes:i pack_parallelism:i",
    );
    defs["RemoteSyncResult"] = object("remote repo_name", concat!(
        "remote:s repo_name:s mode:s line:s line_name:s relationship:s action:s remote_line:Line? ",
        "local_line_present:b local_line_head_snapshot_id:s? updated_line:Line? imported_snapshots:i ",
        "imported_snapshot_ids:[s] head_snapshot_id:s? line_head_updated:b workspace_restored:b restore_applied:b ",
        "restore:WorkspaceMutation? phase_timings_ms:PhaseTimings remote_sync_metrics:RemoteSyncMetrics ",
        "pushed_snapshots:i checked_snapshots:i uploaded_snapshots:i skipped_snapshots:i ",
        "sync_scope:s sync_reason:s remote_head_snapshot_id:s? bounded_by_snapshot_id:s? line_updated:b"
    ));
}
