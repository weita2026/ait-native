//! CLI wire schemas. Native extensions are retained; fixed decision fields and
//! the nested identity, mapping, closeout and retry DTOs have shared types.
use ait_core::json_support::{json, JsonMap, JsonValue};
use std::sync::OnceLock;
mod external;
mod native;
mod operations;
mod read_models;
mod release;
mod settings;

fn reference(name: &str) -> JsonValue {
    json!({"$ref":format!("urn:ait:cli-data:v2#/$defs/{name}")})
}
fn typed(kind: &str) -> JsonValue {
    if let Some(kind) = kind.strip_suffix('?') {
        return json!({"anyOf":[typed(kind),{"type":"null"}]});
    }
    if kind.starts_with('[') && kind.ends_with(']') {
        return json!({"type":"array","items":typed(&kind[1..kind.len()-1])});
    }
    if kind.starts_with('{') && kind.ends_with('}') {
        return json!({"type":"object","additionalProperties":typed(&kind[1..kind.len()-1])});
    }
    match kind {
        "s" => json!({"type":"string"}),
        "b" => json!({"type":"boolean"}),
        "i" => json!({"type":"integer"}),
        "n" => json!({"type":"number"}),
        "null" => json!({"type":"null"}),
        name => reference(name),
    }
}
fn object(required: &str, fields: &str) -> JsonValue {
    let properties: JsonMap<String, JsonValue> = fields
        .split_whitespace()
        .map(|field| {
            let (name, kind) = field.split_once(':').expect("schema field:type");
            (name.into(), typed(kind))
        })
        .collect();
    json!({"type":"object","required":required.split_whitespace().collect::<Vec<_>>(),"properties":properties,"additionalProperties":reference("JsonValue")})
}
fn closed(required: &str, fields: &str) -> JsonValue {
    let mut value = object(required, fields);
    value["additionalProperties"] = json!(false);
    value
}
fn fields(defs: &mut JsonValue, name: &str, declaration: &str) {
    for field in declaration.split_whitespace() {
        let (key, kind) = field.split_once(':').expect("schema field:type");
        defs[name]["properties"][key] = typed(kind);
    }
}
fn enumeration(values: &[&str]) -> JsonValue {
    json!({"type":"string","enum":values})
}
fn inventory_with_scope(row: &str, scope: &str) -> JsonValue {
    let mut schema = object(
        "items",
        &format!("items:[{row}] collection:Collection current_line:s? shown:i total:i? completeness:Completeness inventory_total:i selection:s scope:{scope} omitted_scope:JsonObject next_action:NextAction"),
    );
    schema["anyOf"] = json!([
        {"required":["collection"]},
        {"required":["shown","total","completeness"]}
    ]);
    schema
}

fn inventory(row: &str) -> JsonValue {
    inventory_with_scope(row, "InventoryScope")
}

fn definitions() -> JsonValue {
    let mut defs = json!({});
    defs["JsonValue"] = json!({"anyOf":[{"type":"null"},{"type":"boolean"},{"type":"number"},{"type":"string"},{"type":"array","items":reference("JsonValue")},{"type":"object","additionalProperties":reference("JsonValue")}]});
    defs["JsonObject"] = typed("{JsonValue}");
    defs["NextAction"] = object(
        "code",
        "code:s command:s? message:s? summary:s detail:s label:s",
    );
    defs["Collection"]=closed("shown total completeness","shown:i total:i? completeness:Completeness omitted_scope:JsonObject continuation:NextAction");
    defs["Completeness"] = enumeration(&["complete", "bounded", "unknown"]);
    defs["InventoryScope"] = closed("local all", "local:b all:b remote_name:s?");
    defs["Binding"]=closed("target_line","target_line:s target_line_id:s? base_snapshot_id:s? fork_snapshot_id:s? source_line:s? source_snapshot_id:s? result_snapshot_id:s? remote_name:s? binding_source:BindingSource");
    defs["BindingSource"] = enumeration(&[
        "worktree",
        "local_receipt",
        "package_manifest",
        "remote_receipt",
    ]);
    defs["FormalIdentity"] = closed(
        "repository_index patchset_id base_snapshot_id revision_snapshot_id",
        "repository_index:i patchset_id:s base_snapshot_id:s revision_snapshot_id:s",
    );
    defs["PackageIdentity"]=closed("repository_index package_hash worker_job_index base_snapshot_id revision_snapshot_id","repository_index:i package_hash:s worker_job_index:i base_snapshot_id:s revision_snapshot_id:s");
    defs["FormalProcessIdentity"]=closed("repository_index patchset_id base_snapshot_id revision_snapshot_id target_line target_line_id","repository_index:i patchset_id:s base_snapshot_id:s revision_snapshot_id:s target_line:s target_line_id:s");
    defs["PackageProcessIdentity"]=closed("repository_index package_hash worker_job_index base_snapshot_id revision_snapshot_id target_line target_line_id","repository_index:i package_hash:s worker_job_index:i base_snapshot_id:s revision_snapshot_id:s target_line:s target_line_id:s");
    // Legacy HTTP/native pins remain distinct from the target-bound process
    // pins. A legacy shape never establishes a non-main target capability.
    defs["PackagePreviewIdentity"]=closed("contract repository_index repo_name remote_name authority_sha256 local_task_id target_branch target_branch_id base_commit_id revision_commit_id source_head_commit_id author_mode summary package_hash manifest_sha256 plan_inputs_sha256 evidence_path", "contract:s repository_index:i repo_name:s remote_name:s authority_sha256:s local_task_id:s target_branch:s target_branch_id:s base_commit_id:s revision_commit_id:s source_head_commit_id:s author_mode:s summary:s package_hash:s manifest_sha256:s plan_inputs_sha256:s evidence_path:s");
    defs["PackagePreviewIdentity"]["properties"]["contract"] =
        enumeration(&["workflow-package-preview/v1"]);
    defs["PackagePreview"] = closed(
        "contract manifest_path payload_path source_count size_bytes",
        "contract:s manifest_path:s payload_path:s source_count:i size_bytes:i",
    );
    defs["ExpectedIdentity"] = json!({"anyOf":[reference("FormalIdentity"),reference("PackageIdentity"),reference("FormalProcessIdentity"),reference("PackageProcessIdentity"),reference("PackagePreviewIdentity")]});
    defs["WorkflowIdentity"]=closed("repository_index patchset_id revision_snapshot_id base_snapshot_id dirty workspace_matches_patchset base_is_fresh invalidated withdrawn","repository_index:i? patchset_id:s? revision_snapshot_id:s? base_snapshot_id:s? dirty:b? workspace_matches_patchset:b? base_is_fresh:b? invalidated:b? withdrawn:b?");
    defs["SnapshotMember"] = closed("snapshot_id", "snapshot_id:s local_change_ref:s?");
    defs["SourceHistoryMember"] = closed(
        "local_task_id snapshots",
        "local_task_id:s snapshots:[SnapshotMember]",
    );
    defs["PackageChangeMapping"] = closed(
        "local_change_ref remote_change_ref",
        "local_change_ref:s remote_change_ref:s",
    );
    defs["PackageTaskMapping"] = closed(
        "local_task_id remote_task_id changes",
        "local_task_id:s remote_task_id:s changes:[PackageChangeMapping]",
    );
    defs["PackageCompletion"]=closed("outcome expected_identity patchset_id submission_id entries","outcome:CompletionOutcome expected_identity:PackageIdentity patchset_id:s? submission_id:s? entries:[PackageTaskMapping]");
    defs["CompletionOutcome"] = enumeration(&["confirmed", "incomplete", "unknown"]);
    defs["PackageExecution"]=closed("expected_identity ci_state availability recoverable author_mode","expected_identity:PackageIdentity ci_state:PackageCiState availability:Availability recoverable:b author_mode:s?");
    defs["PackageCiState"] = enumeration(&[
        "queued",
        "running",
        "passed",
        "failed",
        "interrupted",
        "unknown",
    ]);
    defs["Availability"] = enumeration(&["available", "unavailable", "unknown"]);
    defs["Phase"]=object("status","status:s reason:s? detail:s? error:PhaseError command:s path:s? name:s? task_id:s? line_name:s? snapshot_id:s? applied:b mutated:b dry_run:b");
    defs["PhaseError"] = json!({"anyOf":[typed("s"),reference("NativeError"),typed("null")]});
    defs["NativeError"] = object("", "code:s message:s detail:s path:s");
    defs["HashingCache"] = object(
        "reused_paths rehashed_paths state_read state_write read_ms",
        "reused_paths:i rehashed_paths:i state_read:s state_write:s read_ms:n write_ms:n",
    );
    defs["TimingValue"] = json!({"anyOf":[typed("n"),reference("PhaseTimings")]});
    defs["PhaseTimings"] = json!({"type":"object","properties":{"hashing_cache":reference("HashingCache")},"additionalProperties":reference("TimingValue")});
    defs["LocalFinishReceipt"]=object("task_id target_line landed_snapshot_id status","task_id:s change_ref:s? land_ordinal:i landed_snapshot_id:s pre_land_target_snapshot_id:s? target_line:s status:s submitted_at:s updated_at:s");
    defs["TaskFinishContract"]=closed("version scope readiness_policy plan_closeout_policy remote_contact_policy recovery_policy","version:s scope:s readiness_policy:s plan_closeout_policy:s remote_contact_policy:s recovery_policy:s");
    defs["WorktreeCleanupDecision"]=closed("class candidate reason protected_reason manual_review_candidate manual_review_reason older_than","class:s? candidate:b? reason:s? protected_reason:s? manual_review_candidate:b? manual_review_reason:s? older_than:s?");
    defs["Hook"]=object("","name:s phase:s status:s run:[s] cwd:s error:s? exit_code:i? stdout_tail:s stderr_tail:s log_path:s? duration_ms:n timeout_seconds:n on_failure:s");
    defs["Hooks"]=object("status","status:s configured_count:i failed_count:i completed_count:i skipped_count:i results:[Hook] hooks:[Hook] error:s");
    defs["Snapshot"]=object("snapshot_id","snapshot_id:s repo_name:s parent_snapshot_ids:[s] primary_parent_snapshot_id:s? parent_snapshot_id:s? root_tree_pack_id:s? root_entry_ordinal:i? root_tree_id:s? manifest_hash:s message:s? line_name:s snapshot_kind:s file_count:i total_bytes:i created_at:s task_id:s? change_id:s? change_ref:s? files:[SnapshotFile] publication_state:s");
    defs["SnapshotFile"] = object(
        "path blob_id size_bytes mode",
        "path:s blob_id:s size_bytes:i mode:s sha256:s",
    );
    fields(
        &mut defs,
        "Snapshot",
        "tree_inventory:Collection capture_changes:Collection",
    );
    // Admitted legacy Remote Tasks can have an unknown update time. The local
    // producer still requires its own timestamp; no replacement is inferred.
    defs["Task"]=object("task_id","task_id:s task_seq:i? repo_name:s title:s intent:s status:s identity_source:s planning_state:s publication_state:s plan_id:s? origin_plan_revision_id:s? plan_item_ref:s? plan_linked_at:s? published_task_id:s? published_remote_name:s? created_at:s updated_at:s? changes:[Change] local_finish:LocalFinishReceipt? successful_land:NativeAcceptedReceipt? binding:Binding?");
    defs["Change"]=object("change_id","change_id:s change_ref:s task_id:s repo_name:s title:s status:s base_line:s fork_snapshot_id:s? forked_from_line:s? revision_snapshot_id:s? head_snapshot_id:s? landed_snapshot_id:s? pre_land_target_snapshot_id:s? target_line:s? publication_state:s published_change_id:s? published_change_ref:s? published_task_id:s? selected_patchset_id:s? patchset_id:s? created_at:s updated_at:s");
    defs["Line"]=object("line_name","line_id:s line_name:s status:s archived_at:s? created_at:s updated_at:s head_snapshot_id:s? remote:s remote_repo_name:s scope:s current:b is_current:b");
    defs["Remote"]=object("name url","remote_id:s name:s url:s repo_name:s? is_default_push:b is_default_pull:b created_at:s patch_ci:JsonObject agent_harness:JsonObject");
    defs["Tag"] = object(
        "name snapshot_id",
        "schema:s name:s snapshot_id:s message:s created_at:s source_line:s deleted:b",
    );
    defs["Stash"]=object("stash_id snapshot_id","stash_id:s snapshot_id:s source_line_name:s base_snapshot_id:s? message:s? workspace_cleared:b created_at:s snapshot_created_at:s snapshot_kind:s parent_snapshot_id:s? file_count:i total_bytes:i dropped:b applied:b restore:WorkspaceMutation");
    defs["Worktree"]=object("name","name:s path:s? alias_path:s? open_path:s? venv_path:s? repo_root:s registered_line_name:s? current_line:s? head_snapshot_id:s? created_at:s? exists:b is_current:b workspace_status:s status_source:s status_checked_at:s? clean:b? changed_count:i? modified_paths:[s] missing_paths:[s] untracked_paths:[s] bound_task_id:s? bound_change_id:s? shell_command:s cargo_target_dir:s? cargo_build_dir:s? cleanup:WorktreeCleanupDecision retarget:JsonObject merge:JsonObject restore:WorkspaceMutation recreate:JsonObject root_source:s?");
    defs["WorkspaceMutation"]=object("","dry_run:b force:b applied:b repo_name:s current_line_before:s current_line:s line_name:s line_head_snapshot_id:s? materialized_snapshot_id_before:s? target_snapshot_id:s? baseline_snapshot_id:s? changed_paths:[s] restored_paths:[s] removed_paths:[s] changed_count:i restored_count:i removed_count:i conflicts:[JsonValue] conflict_paths:[s] snapshot_id:s path:s start_line:i end_line:i");
    defs["Patchset"]=object("patchset_id","patchset_id:s task_id:s change_id:s? change_ref:s? patchset_number:i patchset_index:i repository_index:i base_snapshot_id:s revision_snapshot_id:s summary:s? author_mode:s model:s? evaluation_state:s publish_state:s invalidated:b withdrawn:b selected:b ci:CiStatus");
    // Existing readiness v1 uses labelled Job IDs; readiness v2 uses the
    // native integer index. Preserve the producer's identity in either case.
    defs["CiJobId"] = json!({"anyOf":[typed("s"),typed("i")]});
    defs["CiJob"]=object("","worker_job_index:i repository_index:i patchset_index:i? state:s retry_pending:b patchset_ci:JsonObject job_id:CiJobId job_type:s attempt:i log_path:s error:s");
    defs["CiStatus"]=object("","available:b repository_index:i patchset_id:s patchset_index:i task_id:s change_id:s? change_ref:s? ci_run_seq:i ci_completed_at_s:i tests_status:s overall_status:s blocking_failure_count:i has_runnable_evidence:b latest_job:CiJob? suites:[JsonObject] failures:[JsonObject] logs:[JsonValue]");
    defs["Lifecycle"]=object("","contract:s task_id:s task:Task change:Change? patchset:Patchset? scope:s remote_name:s? mode:s apply_status:s apply_stopped_reason:s? closeout_status:s task_status:s task_status_before:s change_status:s? change_id:s? change_ref:s? target_line:s target_line_id:s? base_snapshot_id:s? fork_snapshot_id:s? revision_snapshot_id:s? result_snapshot_id:s? landed_snapshot_id:s? land_id:s? submission_id:s? previous_target_head_snapshot_id:s? local_finish:LocalFinishReceipt? task_land_contract:TaskFinishContract auto_snapshot:Snapshot? snapshot_created:b binding:Binding? expected_identity:ExpectedIdentity? package_identity_verified:b package_identity_error:s native_expected_identity:FormalIdentity native_receipt:JsonObject identity:WorkflowIdentity source_history:[SourceHistoryMember]? source_history_error:s completion:PackageCompletion package_execution:PackageExecution next_action:NextAction recommended_action:NextAction applied_actions:[AppliedAction] steps:[JsonObject] workflow:JsonObject workspace:JsonObject freshness:JsonObject attestation:JsonObject? review:JsonObject? policy:JsonObject? patchset_ci_status:CiStatus? closeout_recovery:NextAction bound_worktree_cleanup:Phase bound_line_closeout:Phase repo_root_restore:Phase local_line_sync:Phase main_seed_sync:Phase plan_checklist_closeout:Phase automatic_reconciliation:JsonObject post_finish_hooks:Hooks pre_finish_hooks:Hooks phase_timings_ms:PhaseTimings expected_identity_path:s");
    fields(&mut defs, "Lifecycle", "package_preview:PackagePreview");
    defs["PackageAbandonmentState"] = enumeration(&["abandoning", "abandoned", "unknown"]);
    defs["PackageAbandonmentIdentity"] =
        json!({"anyOf":[reference("PackageIdentity"),reference("PackageProcessIdentity")]});
    defs["PackageAbandonment"] = object(
        "contract state expected_identity complete",
        "contract:s state:PackageAbandonmentState expected_identity:PackageAbandonmentIdentity complete:b detail:s requested_reference:s",
    );
    defs["AppliedAction"] = object("code", "code:s result:JsonObject status:s error:s");
    defs["DiffText"] = closed(
        "status",
        "status:DiffTextStatus diff:s reason:s native_details:JsonObject",
    );
    defs["DiffTextStatus"] = enumeration(&[
        "available",
        "binary",
        "invalid_encoding",
        "oversized",
        "unavailable",
    ]);
    defs["DiffFile"]=object("path change_kind text","path:s change_kind:s old_mode:s? new_mode:s? old_blob_id:s? new_blob_id:s? old_size_bytes:i? new_size_bytes:i? mode_changed:b workspace_status:s old_metadata:JsonObject new_metadata:JsonObject insertions:i deletions:i text:DiffText");
    defs["Diff"]=object("files summary","old_snapshot_id:s? new_snapshot_id:s? base_snapshot_id:s? head_snapshot_id:s? current_line:s workspace_root:s repo_name:s text_max_bytes:i files:[DiffFile] summary:DiffSummary rename_hints:[JsonObject] directory_move_hints:[JsonObject]");
    defs["DiffSummary"]=object("files_changed insertions deletions","files_changed:i insertions:i deletions:i added_count:i deleted_count:i modified_count:i mode_changed_count:i");
    defs["Blame"]=object("target path range hunks","contract:s target:BlameTarget path:s range:BlameRange parent_selection:ParentSelection hunks:[BlameHunk] line_count:i snapshot_id:s resolved_snapshot_id:s resolved_plan_revision_id:s plan_id:s plan_revision_id:s confidence:s ownership_conflict:b warnings:[JsonObject]");
    defs["BlameTarget"]=object("kind","kind:s snapshot_id:s? resolved_snapshot_id:s? patchset_id:s? remote_name:s? plan_id:s? plan_ref:s? artifact_path:s resolved_plan_revision_id:s");
    defs["BlameRange"] = closed("start end", "start:i end:i");
    defs["ParentSelection"]=closed("mode parent_snapshot_ids primary_parent_snapshot_id selected_parent_snapshot_id alternate_parent_snapshot_ids","mode:s parent_snapshot_ids:[s] primary_parent_snapshot_id:s? selected_parent_snapshot_id:s? alternate_parent_snapshot_ids:[s]");
    defs["BlameHunk"]=object("start_line end_line","path:s start_line:i end_line:i line_count:i snapshot_id:s? parent_snapshot_id:s? task_id:s? change_id:s? change_ref:s? patchset_id:s? land_id:s? submission_id:s? line_name:s? message:s? created_at:s? author_mode:s? model_name:s? worktree_name:s? confidence:s provenance_confidence:s ownership_conflict:b accepted_task_ids:[s] plan_id:s? plan_revision_id:s? attribution:JsonObject origin:JsonObject");
    defs["Plan"]=object("plan_id","plan_id:s plan_ref:s? title:s state:s source_path:s? head_match:b? current_revision_id:s? head_revision_id:s? plan_revision_id:s? created_at:s updated_at:s");
    defs["PlanRevision"]=object("","plan_id:s plan_revision_id:s revision_id:s title:s markdown:s content:s parent_revision_id:s? created_at:s items:[PlanItem]");
    defs["PlanItem"]=object("","ref:s item_ref:s plan_item_ref:s title:s text:s checked:b completed:b status:s taskable:b source_line:i");
    defs["PlanSyncResult"]=object("","path:s source_path:s plan_id:s plan_ref:s plan_revision_id:s revision_id:s action:s status:s error:PhaseError");
    defs["PlanSync"]=object("status","status:s results:[PlanSyncResult] adoptions:[PlanSyncResult] error:PhaseError errors:[JsonObject] scope:s remote:s? guidance_refresh:Phase agent_team:JsonObject team_bootstrap:JsonObject");
    defs["PlanQuery"]=object("","scope:s remote:s? plans:[Plan] plan:Plan revision:PlanRevision revisions:[PlanRevision] items:[PlanItem] candidates:[JsonObject] summary:JsonObject content:s markdown:s source_path:s head_match:b drift:JsonObject");
    defs["Status"]=object("repo_name current_line workspace_dirty","repo_name:s workspace_root:s current_line:s head_snapshot_id:s? snapshot_count:i remote_count:i default_remote:s? workspace_status:s workspace_dirty:b workspace_changed_count:i workspace_modified_count:i workspace_missing_count:i workspace_untracked_count:i workspace_changed_paths_sample:[s] is_worktree:b worktree_name:s? worktree_hygiene:JsonObject line_hygiene:JsonObject reconciliation:JsonObject active_work:JsonObject binding:Binding");
    defs["ExternalFinding"] = object(
        "code severity message",
        "code:s severity:s message:s release_blocking:b name:s path:s",
    );
    defs["External"]=object("","command:s repo_name:s manifest_path:s lockfile_path:s externals:[ExternalRow] summary:{i} release_ready:b checked:{b} findings:[ExternalFinding] name:s path:s source:s destination:s linked:b removed:b results:[ExternalRow]");
    defs["ExternalRow"]=object("name","name:s repo_name:s repository_index:i snapshot:s materialize_to:s state:s linked:b dirty:b outdated:b lock_drift:b link_path:s? error:s");
    defs["Team"]=object("","status:s agent:i role:i member:i provider:s session_id:s? thread_id:s? detail:s condition:s activation:JsonObject contacts:[JsonObject] members:[JsonObject] sessions:[JsonObject] offer:JsonObject acknowledgement:JsonObject reused:b created:b");
    defs["Doctor"]=object("","repo_root:s runtime_root:s? state:s recommended_action:s reasons:[s] next_actions:[s] checks:[JsonObject] findings:[JsonObject] selected_backend:s selected_backend_ready:b rust_authority_ready:b compatibility:s authority_source:s extension_module:s extension_loaded:b extension_path:s? package_version:s extension_package_version:s? repository_inspected:b repository_ready:b? repository_authority:JsonObject? memory_root:s? inside_repo:b outside_repo:b commit_ignored:b protected_from_commits:b ignore_policy:JsonObject");
    defs["Configuration"]=object("repo_name repo_root","repo_root:s workspace_root:s is_worktree:b worktree_name:s? active_root_worktree_name:s? repo_name:s repository_index:i? current_line:s default_line:s default_remote:s? policy_profile:s? default_author_mode:s? default_model:s? detected_actor:s? user_name:s? user_email:s? effective_actor:s? effective_reviewer:s? effective_author_mode:s? effective_model:s? plan_language:Preference plan_style:Preference task_review:Preference id_namespace_prefix:Preference agent_teams:b workflow_default_scope:JsonObject agent_runtime:JsonObject task_worktree:JsonObject sprint:JsonObject plan_task_binding:JsonObject web_inbox_defaults:JsonObject hooks:JsonObject agent_team:Team team_bootstrap:Team agent_harness:JsonObject changed:JsonObject unset:s");
    defs["Preference"] = object("value source", "value:JsonValue source:s");
    defs["Gc"]=object("","contract:s state:s mode:s applied:b needs_attention:b pack_count:i blob_count:i tree_count:i snapshot_count:i total_bytes:i validation_summary:JsonObject stats:JsonObject final_storage:JsonObject errors:[JsonObject] failures:[JsonObject] candidate_orphan_pack_count:i removed_orphan_pack_count:i candidate_orphan_pack_ids:[s] removed_orphan_pack_ids:[s]");
    defs["Release"]=object("","release_id:s candidate_id:s repo_name:s version:s state:s source_snapshot_id:s snapshot_id:s channel:s target:s artifacts:[ReleaseArtifact] components:[JsonObject] candidate:JsonObject release:JsonObject checks:[JsonObject] results:[JsonObject] published:b promoted:b created:b reused:b applied:b output_path:s package_path:s bundle_path:s sha256:s logs:[s] blockers:[JsonValue] error:PhaseError");
    defs["ReleaseArtifact"] = object(
        "",
        "artifact_id:s component_id:s target:s path:s sha256:s size_bytes:i kind:s state:s",
    );
    defs["GitOperation"]=object("","contract:s operation:s stage:s status:s mode:s source:s destination:s remote:s repo_name:s dry_run:b applied:b imported:b exported:b restored:b source_snapshot_id:s? target_snapshot_id:s? result_snapshot_id:s? refs:[JsonObject] snapshots:[Snapshot] mappings:[JsonObject] conflicts:[JsonValue] changed_paths:[s] blockers:[JsonValue] validation:JsonObject recovery:JsonObject");
    defs["SourceCache"]=object("","schema:s contract:s kind:s state:s repo_root:s fingerprint:s mtime_ns:i fresh:b reasons:[s] cache_key:s cache_dir:s namespace_root:s artifact_dir:s artifact_path:s binary_path:s extension_path:s source_fingerprint:s core_source_fingerprint:s server_source_fingerprint:s source_mtime_ns:i worker_id:s manifest:JsonObject lease:JsonObject prune:JsonObject activated:b released:b removed_count:i protected_count:i entries:[JsonObject]");
    defs["Governance"]=object("","patchset_id:s task_id:s change_id:s? change_ref:s? repository_index:i base_snapshot_id:s revision_snapshot_id:s actor:s reviewer:s author_mode:s model:s decision:s message:s review:JsonObject payload:JsonObject package_review:JsonObject policy:JsonObject requirements:[JsonObject] checks:[JsonObject] attestations:[JsonObject] reviews:[JsonObject] waivers:[JsonObject] blocking:i passed:b allowed:b evaluation:JsonObject summary:JsonObject template:s style:s recorded:b");
    defs["Repo"]=object("","repo_name:s repository_index:i remote:s state:s status:s head_snapshot_id:s? current_line:s repository:JsonObject handshake:JsonObject ci_capabilities:JsonObject jobs:[CiJob] limit:i retired:b restored:b archive_path:s validation:JsonObject recovery:JsonObject old_head_snapshot_id:s? new_head_snapshot_id:s?");
    defs["LineMutation"]=object("","contract:s line_id:s line_name:s status:s old_line_name:s new_line_name:s head_snapshot_id:s? current_line_before:s current_line:s switched:b archived_at:s? source_line:s target_line:s source_snapshot_id:s? target_snapshot_id:s? base_snapshot_id:s? result_snapshot_id:s? changed_paths:[s] conflict_paths:[s] conflicts:[JsonValue] merged:b deleted:b applied:b dry_run:b candidates:[Line] protected:[Line] results:[JsonObject] summary:JsonObject");
    defs["WorktreeSyncAll"]=object("target dry_run ok requested_count synced_count skipped_count error_count synced_rows skipped_rows error_rows","target:s dry_run:b force:b ok:b requested_count:i synced_count:i skipped_count:i error_count:i synced_rows:[Worktree] skipped_rows:[Worktree] error_rows:[WorktreeError]");
    defs["WorktreeError"] = object(
        "name error",
        "name:s path:s? current_line:s? workspace_status:s? error:s",
    );
    native::augment(&mut defs);
    external::augment(&mut defs);
    settings::augment(&mut defs);
    release::augment(&mut defs);
    operations::augment(&mut defs);
    read_models::augment(&mut defs);
    defs
}

fn operation_schema(command: &str) -> Option<JsonValue> {
    let schema=match command {
        "task.list"=>inventory("Task"),"change.list"=>inventory("Change"),"commit.list"=>inventory("Snapshot"),"branch.list"=>inventory("Line"),"remote.list"=>inventory("Remote"),"tag.list"=>inventory("Tag"),"stash.list"=>inventory("Stash"),"worktree.list"=>inventory("Worktree"),"patchset.list"=>inventory("Patchset"),"auth.bindings"=>inventory("AuthBinding"),
        "task.show"=>reference("Task"),"change.show"|"change.create"|"change.close"|"change.publish"=>reference("Change"),
        "task.start"=>json!({"allOf":[reference("Lifecycle"),object("task_id","worktree:Worktree? edit_root:s? root_source:s head_snapshot_id:s? title:s intent:s plan:Plan? plan_binding:JsonObject")]}),
        "task.audit"=>json!({"allOf":[reference("Lifecycle"),reference("TaskAudit")]}),
        "task.finish"|"workflow.ready"|"workflow.finish"=>reference("Lifecycle"),
        "task.abandon"=>json!({
            "if":{"required":["contract"],"properties":{"contract":{"const":"ait-agent-action/v1"}}},
            "then":reference("PackageAbandonment"),
            "else":reference("Lifecycle")
        }),
        "workflow.reconcile"=>reference("ReconcileResult"),
        "workflow.guide"=>reference("WorkflowGuide"),
        "commit.create"=>json!({"allOf":[reference("Snapshot"),object("","task:Task task_id:s change_id:s? change_ref:s? binding:Binding worktree:Worktree phase_timings_ms:PhaseTimings")]}),
        "commit.show"=>reference("Snapshot"),"commit.diff"|"diff"=>reference("Diff"),"blame"=>reference("Blame"),
        "commit.ancestry"=>object("contract query_snapshot_id direction parent_mode order includes_query_snapshot max_depth limit truncated result_count snapshots","contract:s query_snapshot_id:s direction:s parent_mode:s order:s includes_query_snapshot:b max_depth:i limit:i truncated:b result_count:i snapshots:[AncestryNode]"),
        "commit.is-ancestor"=>closed("contract older_snapshot_id newer_snapshot_id is_ancestor distance","contract:s older_snapshot_id:s newer_snapshot_id:s is_ancestor:b distance:i?"),
        "commit.merge-base"=>closed("contract left_snapshot_id right_snapshot_id all merge_base_snapshot_id merge_base_snapshot_ids available_merge_base_count ambiguous","contract:s left_snapshot_id:s right_snapshot_id:s all:b merge_base_snapshot_id:s? merge_base_snapshot_ids:[s] available_merge_base_count:i ambiguous:b"),
        "commit.restore-lines"|"commit.revert"|"commit.replay"|"change.revert"|"change.replay"=>reference("WorkspaceMutation"),
        "tag.create"|"tag.show"|"tag.delete"=>reference("Tag"),"stash.save"|"stash.show"|"stash.apply"|"stash.pop"|"stash.drop"=>reference("Stash"),
        "branch.show"=>reference("Line"),"branch.create"|"branch.switch"|"branch.merge"|"branch.rename"|"branch.archive"|"branch.delete"|"branch.cleanup"=>reference("LineMutation"),
        "remote.add"=>reference("Remote"),"remote.recover-head"|"repo.show"|"repo.restore"|"repo.retire"|"repo.jobs"|"repo.ci-capabilities"=>reference("Repo"),
        "status"=>reference("Status"),"config.show"|"config.set"|"config.unset"=>reference("Configuration"),
        "plan.list"=>json!({"allOf":[inventory_with_scope("Plan", "s"),object("scope","scope:s repo_name:s repository_index:i? remote:s?")]}),
        "plan.revisions"=>json!({"allOf":[inventory_with_scope("PlanRevision", "s"),object("scope","scope:s repo_name:s repository_index:i? remote:s?")]}),
        "plan.show"=>json!({"allOf":[reference("PlanQuery"),{"anyOf":[reference("Plan"),object("plan","plan:Plan")]}]}),
        "plan.items"=>json!({"allOf":[reference("PlanQuery"),object("items","items:[PlanItem]")]}),
        "plan.candidates"=>json!({"allOf":[reference("PlanQuery"),object("candidates summary","candidates:[PlanCandidate] summary:PlanCandidatesSummary")]}),
        "plan.inspect"=>json!({"allOf":[reference("PlanQuery"),object("plan","plan:Plan")]}),"plan.sync"=>reference("PlanSync"),
        "team.contacts"|"team.session.ensure"|"team.session.acknowledge"=>reference("Team"),
        "external.status"=>reference("ExternalStatus"),"external.update"=>reference("ExternalUpdate"),
        "external.doctor"=>reference("ExternalDoctor"),"external.link"=>reference("ExternalLink"),"external.unlink"=>reference("ExternalUnlink"),
        "gc.stats"=>json!({"allOf":[reference("Gc"),object("storage_backend validation_summary reachability_summary","storage_backend:s")]}),
        "gc.validate"=>reference("GcValidation"),
        "gc.prune"=>json!({"allOf":[reference("Gc"),object("mode applied candidate_orphan_pack_count","mode:s applied:b candidate_orphan_pack_count:i")]}),
        "git.import"|"git.export"|"git.migrate"|"git.mirror"|"git.recover"|"git.restore"=>reference("GitOperation"),
        "pull"|"push"=>reference("RemoteSyncResult"),
        "release.adapter.check"|"release.adapter.build"|"release.candidate.create"|"release.check"|"release.build"|"release.package"|"release.native-bundle"|"release.native-source"|"release.promote"|"release.publish"|"release.show"|"release.formula"=>reference("Release"),
        "patchset.show"|"patchset.publish"|"patchset.select"=>reference("Patchset"),"patchset.ci-status"|"patchset.rerun-ci"=>reference("CiStatus"),
        "review.show"=>reference("ReviewSummary"),
        "review.team.request"=>reference("ReviewRequest"),
        "review.team.approve"|"review.team.request-changes"|"review.team.comment"|"review.team.defer"|"review.code.submit"=>reference("ReviewEntry"),
        "review.task.approve"|"review.task.request-changes"|"review.task.comment"|"review.task.defer"=>reference("TaskReviewResult"),
        "attest.put"|"attest.show"=>reference("Attestation"),
        "policy.eval"|"policy.show"=>reference("Policy"),
        "policy.waive"=>reference("Waiver"),
        "review.code.template"=>closed("style template hint_command","style:s template:s hint_command:s"),
        "worktree.status"=>reference("WorkspaceState"),
        "worktree.restore"=>reference("WorkspaceMutation"),
        "worktree.remove"=>json!({"anyOf":[reference("WorktreeRemovalBatch"),reference("WorktreePrune")]}),
        "worktree.show"|"worktree.path"|"worktree.recreate"|"worktree.restore-owned-head"|"worktree.rebase"=>reference("Worktree"),
        "worktree.recover-task"=>json!({"anyOf":[reference("Worktree"),reference("RegisteredTaskRecovery")]}),
        "worktree.sync"=>json!({"anyOf":[reference("Worktree"),reference("WorktreeSyncAll")]}),
        "worktree.doctor"|"worktree.cleanup-candidates"|"worktree.cleanup"|"worktree.prune-stale"=>object("","dry_run:b yes:b applied:b summary:JsonObject rows:[Worktree] worktrees:[Worktree] candidates:[Worktree] protected:[Worktree] results:[JsonObject] removed_count:i"),
        "doctor.memory-root"|"doctor.runtime-root"|"doctor.plan-authority"=>reference("Doctor"),
        "queue.summary"=>reference("QueueSummary"),
        "auth.whoami"=>object("identity mode","identity:s mode:s repo_name:s roles:[s] bindings:[AuthBinding]"),"auth.grant"=>object("","actor_identity:s roles:[s] bindings:[AuthBinding] repo_name:s recorded:b"),
        "init"=>reference("Initialization"),
        "binary-db.agent-pool50"|"binary-db.upgrade-u64-seconds"=>object("","operation:s stage:s source_root:s generation_root:s activated:b validation:JsonObject result:JsonObject"),
        "current-source-cache.contract"=>reference("CacheContract"),
        "current-source-cache.mark-building"|"current-source-cache.activate"=>reference("CacheManifest"),
        "current-source-cache.release-lease"=>reference("CacheLeaseRelease"),
        "current-source-cache.prune"=>reference("CachePrune"),
        "current-source-cache.seed-canonical"=>reference("CacheSeed"),
        "current-source-cache.core-fingerprint"|"current-source-cache.server-fingerprint"=>closed("repo_root kind fingerprint","repo_root:s kind:s fingerprint:s"),
        "current-source-cache.core-mtime"|"current-source-cache.server-mtime"=>closed("repo_root kind source_mtime_ns","repo_root:s kind:s source_mtime_ns:i"),
        "current-source-cache.binary-fresh"=>closed("fresh metadata_path binary_path","fresh:b metadata_path:s binary_path:s"),
        "current-source-cache.extension-fresh"=>closed("fresh metadata_path extension_path","fresh:b metadata_path:s extension_path:s"),
        // The Rust bootstrap forwards the child's final result and exit. It
        // never constructs data under its own operation identity.
        "current-source-cache.run-cli"=>json!(false),
        _=>return None,
    };
    let mut branches = vec![schema];
    if ["workflow.ready", "workflow.finish"].contains(&command) {
        branches.push(json!({
            "if":{"required":["source_history"],"properties":{"source_history":{"type":"null"}}},
            "then":{"required":["source_history_error"],"properties":{"source_history_error":{"type":"string","minLength":1}}}
        }));
        branches.push(json!({
            "if":{"required":["package_identity_verified"],"properties":{"package_identity_verified":{"const":false}}},
            "then":{"required":["expected_identity","package_identity_error"],"properties":{"expected_identity":{"type":"null"},"package_identity_error":{"type":"string","minLength":1}}}
        }));
        branches.push(json!({
            "if":{"required":["package_identity_verified"],"properties":{"package_identity_verified":{"const":true}}},
            "then":{"required":["expected_identity"],"properties":{"expected_identity":reference("ExpectedIdentity")}}
        }));
    }
    Some(json!({"$id":format!("urn:ait:cli-data:v2:{command}"),"allOf":branches}))
}

fn native_catalog() -> &'static JsonValue {
    static CATALOG: OnceLock<JsonValue> = OnceLock::new();
    CATALOG.get_or_init(||{
        let mut defs=definitions();
        defs["AncestryNode"]=closed("snapshot_id depth parent_snapshot_ids","snapshot_id:s depth:i? parent_snapshot_ids:[s]");
        let operations:JsonMap<String,JsonValue>=crate::cli_registry::COMMANDS.iter().map(|entry|{
            let id=entry.id.as_str();(id.into(),operation_schema(id).unwrap_or_else(||panic!("Missing registered CLI data schema: {id}")))
        }).collect();
        json!({"$schema":"https://json-schema.org/draft/2020-12/schema","$id":"urn:ait:cli-data:v2","$defs":defs,"operations":operations})
    })
}

// Tests and consumers read the public shape. Runtime validation checks the
// native DTO at its source, before the accepted descriptor applies the v2
// vocabulary. Both schemas use the same field declarations.
pub fn catalog() -> &'static JsonValue {
    static PUBLIC: OnceLock<JsonValue> = OnceLock::new();
    PUBLIC.get_or_init(|| {
        let mut catalog = native_catalog().clone();
        let definitions = &native_catalog()["$defs"];
        for descriptor in crate::cli_result::command_descriptors().as_array().unwrap() {
            let command = descriptor["operation"].as_str().unwrap();
            let schema = &mut catalog["operations"][command];
            let mut additional = descriptor["owned_additional_groups"]
                .as_array()
                .unwrap()
                .iter()
                .flat_map(|group| {
                    group["paths"].as_array().unwrap().iter().map(move |path| {
                        (path.as_str().unwrap(), group["fields"].as_array().unwrap())
                    })
                })
                .collect::<Vec<_>>();
            additional.sort_by_key(|(path, _)| std::cmp::Reverse(path.matches('/').count()));
            for (path, fields) in additional {
                rename_schema_at(
                    schema,
                    &path.trim_start_matches('/').split('/').collect::<Vec<_>>(),
                    fields,
                    definitions,
                );
            }
            for (paths, fields) in [
                ("owned_row_paths", "owned_row_fields"),
                ("owned_delta_paths", "owned_delta_fields"),
                ("owned_workspace_paths", "owned_workspace_fields"),
                ("owned_lifecycle_paths", "owned_lifecycle_fields"),
                ("owned_sync_paths", "owned_sync_fields"),
            ] {
                for path in descriptor[paths].as_array().into_iter().flatten() {
                    let path = path.as_str().unwrap().trim_start_matches('/');
                    rename_schema_at(
                        schema,
                        &path.split('/').collect::<Vec<_>>(),
                        descriptor[fields].as_array().unwrap(),
                        definitions,
                    );
                }
            }
            rename_schema_at(
                schema,
                &["summary"],
                descriptor["owned_summary_fields"].as_array().unwrap(),
                definitions,
            );
            rename_schema_at(
                schema,
                &[],
                descriptor["owned_root_fields"].as_array().unwrap(),
                definitions,
            );
        }
        catalog
    })
}

fn rename_schema_at(
    schema: &mut JsonValue,
    path: &[&str],
    fields: &[JsonValue],
    definitions: &JsonValue,
) {
    if fields.is_empty() {
        return;
    }
    if let Some(reference) = schema["$ref"].as_str() {
        let name = reference
            .strip_prefix("urn:ait:cli-data:v2#/$defs/")
            .unwrap();
        if matches!(name, "JsonValue" | "JsonObject") {
            return;
        }
        *schema = definitions[name].clone();
    }
    for keyword in ["allOf", "anyOf"] {
        if let Some(branches) = schema.get_mut(keyword).and_then(JsonValue::as_array_mut) {
            for branch in branches {
                rename_schema_at(branch, path, fields, definitions);
            }
        }
    }
    for keyword in ["if", "then", "else"] {
        if let Some(branch) = schema.get_mut(keyword) {
            rename_schema_at(branch, path, fields, definitions);
        }
    }
    if let Some((segment, rest)) = path.split_first() {
        let child = if *segment == "*" {
            schema.get_mut("items")
        } else {
            schema
                .get_mut("properties")
                .and_then(|properties| properties.get_mut(segment))
        };
        if let Some(child) = child {
            rename_schema_at(child, rest, fields, definitions);
        }
        return;
    }
    for field in fields {
        let old = field[0].as_str().unwrap();
        let new = field[1].as_str().unwrap();
        let Some(properties) = schema
            .get_mut("properties")
            .and_then(JsonValue::as_object_mut)
        else {
            return;
        };
        if let Some(value) = properties.remove(old) {
            properties.entry(new).or_insert(value);
        }
        if let Some(required) = schema.get_mut("required").and_then(JsonValue::as_array_mut) {
            for name in required {
                if name == old {
                    *name = json!(new);
                }
            }
        }
    }
}

pub fn validate(command: &str, data: &JsonValue) -> Result<(), String> {
    let catalog = native_catalog();
    let schema = catalog["operations"]
        .get(command)
        .ok_or_else(|| format!("No registered data schema for {command}."))?;
    validate_at(schema, data, catalog, "data", 0)
}

#[cfg(test)]
pub(crate) fn validate_public(command: &str, data: &JsonValue) -> Result<(), String> {
    let public = catalog();
    validate_at(&public["operations"][command], data, public, "data", 0)
}

fn validate_at(
    schema: &JsonValue,
    value: &JsonValue,
    catalog: &JsonValue,
    path: &str,
    depth: usize,
) -> Result<(), String> {
    if schema == &json!(false) {
        return Err(format!(
            "{path}: this operation forwards a child completion and has no own result data."
        ));
    }
    if schema == &json!(true) {
        return Ok(());
    }
    if depth > 256 {
        return Err(format!("{path}: schema validation depth exceeds 256."));
    }
    if let Some(reference) = schema["$ref"].as_str() {
        let name = reference
            .strip_prefix("urn:ait:cli-data:v2#/$defs/")
            .ok_or_else(|| format!("Unsupported schema reference {reference}."))?;
        let schema = catalog["$defs"]
            .get(name)
            .ok_or_else(|| format!("Missing schema definition {name}."))?;
        return validate_at(schema, value, catalog, path, depth + 1);
    }
    if let Some(branches) = schema["allOf"].as_array() {
        for branch in branches {
            validate_at(branch, value, catalog, path, depth + 1)?;
        }
    }
    if let Some(condition) = schema.get("if") {
        let branch = if validate_at(condition, value, catalog, path, depth + 1).is_ok() {
            schema.get("then")
        } else {
            schema.get("else")
        };
        if let Some(branch) = branch {
            validate_at(branch, value, catalog, path, depth + 1)?;
        }
    }
    if let Some(branches) = schema["anyOf"].as_array() {
        if !branches
            .iter()
            .any(|branch| validate_at(branch, value, catalog, path, depth + 1).is_ok())
        {
            return Err(format!(
                "{path}: value does not match a registered variant."
            ));
        }
    }
    if let Some(kind) = schema["type"].as_str() {
        let valid = match kind {
            "object" => value.is_object(),
            "array" => value.is_array(),
            "string" => value.is_string(),
            "boolean" => value.is_boolean(),
            "integer" => value.as_i64().is_some() || value.as_u64().is_some(),
            "number" => value.is_number(),
            "null" => value.is_null(),
            _ => false,
        };
        if !valid {
            return Err(format!("{path}: expected {kind}."));
        }
    }
    if let Some(values) = schema["enum"].as_array() {
        if !values.contains(value) {
            return Err(format!("{path}: unknown enum value."));
        }
    }
    if let Some(expected) = schema.get("const") {
        if value != expected {
            return Err(format!("{path}: unexpected constant value."));
        }
    }
    if let (Some(value), Some(minimum)) = (value.as_str(), schema["minLength"].as_u64()) {
        if (value.chars().count() as u64) < minimum {
            return Err(format!("{path}: string is too short."));
        }
    }
    if let Some(object) = value.as_object() {
        if let Some(required) = schema["required"].as_array() {
            for name in required.iter().filter_map(JsonValue::as_str) {
                if !object.contains_key(name) {
                    return Err(format!("{path}.{name}: required field is missing."));
                }
            }
        }
        for (name, value) in object {
            if let Some(field) = schema["properties"].get(name) {
                validate_at(field, value, catalog, &format!("{path}.{name}"), depth + 1)?;
            } else if schema["additionalProperties"] == false {
                return Err(format!("{path}.{name}: unexpected field."));
            } else if schema["additionalProperties"].is_object() {
                validate_at(
                    &schema["additionalProperties"],
                    value,
                    catalog,
                    &format!("{path}.{name}"),
                    depth + 1,
                )?;
            }
        }
    }
    if let Some(items) = value.as_array() {
        if let Some(item_schema) = schema.get("items") {
            for (index, item) in items.iter().enumerate() {
                validate_at(
                    item_schema,
                    item,
                    catalog,
                    &format!("{path}[{index}]"),
                    depth + 1,
                )?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn workspace_baseline_fixture(source: &str, branch: JsonValue) -> JsonValue {
        json!({"repo_name":"fixture","workspace_root":"/fixture","is_worktree":true,
            "current_line":"feature/fixture","baseline_source":source,
            "baseline_line_name":branch,"baseline_snapshot_id":"SNP-000000000001",
            "clean":true,"changed_count":0,"changed_paths":[],"modified_paths":[],
            "missing_paths":[],"untracked_paths":[]})
    }

    fn queue_count_fixture() -> JsonValue {
        json!({"repo_name":"fixture",
            "local":{"available":true,"authority":"local_binary_db","tasks":[],"changes":[],"summary":{
                "task_record_count":0,"change_record_count":0,"draft_task_count":0,"published_task_count":0,
                "draft_change_count":0,"published_change_count":0,"unpublished_task_record_count":0,
                "unpublished_change_record_count":0,"active_draft_task_count":0,"open_draft_change_count":0,
                "stale_task_count":0,"stale_task_days":30,"stale_task_ids":[],"stale_task_command":null}},
            "remote":{"configured":true,"remote_name":"origin","repo_name":"fixture","url":"http://example.test",
                "available_remotes":["origin"],"error":null,"reviewer_inbox":null,
                "task_queue":{"count":1,"filters":{"status":"active"},"summary":{"active":1},"items":[{
                    "task":{"task_id":"RT-0001","status":"active"},
                    "workflow":{"state":"history","reason":"Imported local history is preserved."},
                    "changes":{"total":1,"open":1,"landed":0,"patchsets":1},
                    "current_patchset":{"source_kind":"legacy_summary_unknown","governance_authority":false},
                    "next_action":{"code":"open_history","label":"Open task history","detail":"Imported local history is preserved.","change_id":null}
                }]}},
            "workspace":{"status":{},"worktrees":{}},"summary":{
                "shared_task_count":1,"attention_required_count":0,"ready_to_land_count":0,"ready_to_complete_count":0,
                "reviewer_inbox_count":0,"local_draft_task_count":0,"stale_task_count":0,"local_draft_change_count":0,
                "workspace_dirty":false,"workspace_changed_count":0,"dirty_worktree_count":0,"stale_worktree_count":0}})
    }

    fn remote_audit_fixture() -> JsonValue {
        json!({"repo_name":"fixture","task_id":"RT-0001","task":{"task_id":"RT-0001","status":"active"},
            "target_line":"main","target_line_head":"SNP-000000000001","current_patchset":null,"land":null,
            "changes":[{"change_id":"C-01","change_ref":"RT-0001/C-01","task_id":"RT-0001",
                "title":"Original revision","status":"open","base_line":"main","fork_snapshot_id":"SNP-000000000001"}],
            "summary":{"verdict":"in_progress","total_changes":1,"landed_changes":0,"open_changes":1},
            "verdict":{"code":"in_progress","status":"in_progress"}})
    }

    fn local_audit_fixture() -> JsonValue {
        json!({"task":{"task_id":"LT-0001","status":"active"},
            "audit_source":{"mode":"local","remote_task_missing":false},
            "changes":[{"change":{"change_id":"C-01","change_ref":"LT-0001/C-01","task_id":"LT-0001",
                "base_line":"main","fork_snapshot_id":"SNP-000000000001"},
                "current_patchset":null,"selected_patchset":null,"display_patchset":null,
                "landing_summary":null,"preferred_line":null,"candidate_lines":[]}]})
    }

    fn assert_projection_failure(command: &str, data: JsonValue) {
        let result = crate::cli_result::complete_native(Some(command), Some(data), 0, None);
        assert_eq!(result.result["outcome"], "error", "{}", result.result);
        assert_eq!(result.result["error"]["code"], "RESULT_PROJECTION_FAILED");
    }

    #[test]
    fn pending_ci_projection_accepts_only_native_nullable_facts() {
        let job = json!({"repository_index":7,"worker_job_index":11,"patchset_index":1,
            "snapshot_index":null,"job_type":"patchset.ci","state":"queued","attempt_count":0,
            "max_attempts":3,"patchset_ci":{"ci_worker_job_index":null,"ci_completed_at_s":0}});
        let data = json!({"repository_index":7,"patchset_index":1,"task_id":"RT-1","patchset_id":"RT-1/P-01",
            "change_id":null,"change_ref":null,"tests_status":"pending","ci_completed_at_s":null,
            "latest_job":job,"recent_jobs":[job]});
        let completion = crate::cli_result::complete_native(
            Some("patchset.ci-status"),
            Some(data.clone()),
            0,
            None,
        );
        assert_eq!(completion.result["outcome"], "ok", "{}", completion.result);
        assert_eq!(completion.result["data"], data);
        validate_public("patchset.ci-status", &completion.result["data"]).unwrap();
        for wrong in [json!(false), json!("pending"), json!([]), json!({})] {
            let mut malformed = data.clone();
            malformed["ci_completed_at_s"] = wrong;
            assert_projection_failure("patchset.ci-status", malformed);
        }
        for (field, wrong) in [
            ("worker_job_index", JsonValue::Null),
            ("repository_index", json!("7")),
            ("patchset_index", json!("1")),
            ("attempt_count", JsonValue::Null),
            ("state", json!(0)),
            ("result", json!(false)),
            ("result", JsonValue::Null),
            ("result", json!({"tests_status":false})),
        ] {
            let mut malformed = data.clone();
            malformed["latest_job"][field] = wrong;
            assert_projection_failure("patchset.ci-status", malformed);
        }
        let mut malformed = data.clone();
        malformed["latest_job"]["patchset_ci"]["ci_worker_job_index"] = json!("11");
        assert_projection_failure("patchset.ci-status", malformed);
        let mut malformed = data;
        malformed["recent_jobs"][0]["attempt_count"] = json!("0");
        assert_projection_failure("patchset.ci-status", malformed);
    }

    #[test]
    fn native_ci_job_history_preserves_typed_row_facts_without_current_evidence() {
        let job = json!({"repository_index":7,"worker_job_index":10,"job_kind":7,
            "job_type":"patchset.ci","state_kind":4,"state":"failed","diagnostic_status":"failed",
            "retry_pending":false,"outcome_kind":5,"error_kind":3,"attempt_count":1,
            "max_attempts":1,"patchset_index":1,"snapshot_index":null,"available_at_s":10,
            "locked_at_s":11,"created_at_s":10,"updated_at_s":12,"tombstoned":false});
        for (command, data) in [
            ("repo.jobs", json!({"repository_index":7,"job":job})),
            ("repo.jobs", json!({"repository_index":7,"jobs":[job]})),
            (
                "patchset.ci-status",
                json!({"ci_completed_at_s":null,"tests_status":"pending",
                "latest_job":null,"recent_jobs":[job]}),
            ),
        ] {
            let completion =
                crate::cli_result::complete_native(Some(command), Some(data.clone()), 0, None);
            assert_eq!(completion.result["outcome"], "ok", "{}", completion.result);
            assert_eq!(completion.result["data"], data);
            validate_public(command, &completion.result["data"]).unwrap();
        }
        for (field, wrong) in [
            ("job_kind", json!("7")),
            ("state_kind", json!(false)),
            ("outcome_kind", JsonValue::Null),
            ("error_kind", json!("3")),
            ("available_at_s", json!([])),
            ("locked_at_s", json!({})),
            ("tombstoned", json!(0)),
            ("patchset_ci", JsonValue::Null),
        ] {
            let mut malformed = job.clone();
            malformed[field] = wrong;
            assert_projection_failure("repo.jobs", json!({"job":malformed}));
        }
        for field in [
            "patchset_index",
            "selected_suite_count",
            "suite_result_count",
            "ci_completed_at_s",
        ] {
            let mut malformed = job.clone();
            malformed["patchset_ci"] = json!({field:"wrong"});
            assert_projection_failure("repo.jobs", json!({"job":malformed}));
        }
    }

    #[test]
    fn team_app_actions_preserve_codex_and_action_free_results_but_reject_mismatches() {
        let codex = json!({"tool":"mcp__codex_app__set_thread_title",
            "arguments":{"threadId":"original-thread","title":"Original title"}});
        for native in [
            json!({"status":"activation_required","instructions":"Continue activation","app_actions":[codex.clone()]}),
            json!({"status":"ready","provider":"opencode","app_actions":[]}),
            json!({"status":"ready","provider":"opencode","instructions":null}),
        ] {
            let result = crate::cli_result::complete_native(
                Some("team.session.ensure"),
                Some(native.clone()),
                0,
                None,
            );
            let expected = if native["status"] == "activation_required" {
                "blocked"
            } else {
                "ok"
            };
            assert_eq!(result.result["outcome"], expected, "{}", result.result);
            assert_eq!(result.result["data"], native);
        }
        let malformed = [
            json!({"tool":"mcp__codex_app__set_thread_title","arguments":{"title":"Missing thread"}}),
            json!({"tool":"mcp__codex_app__set_thread_title","arguments":{"session_id":"self","title":"Wrong tool"}}),
            json!({"tool":"mcp__ccd_session_mgmt__set_session_title","arguments":{"threadId":"original-thread","title":"Wrong tool"}}),
            json!({"tool":"SendMessage","arguments":{"to":"original-session","message":false}}),
            json!({"tool":"mcp__ccd_session__start_session","arguments":{
                "initiation":"user_asked","title":"Member","name":"agent-3","context":"fresh",
                "use_worktree":"false","prompt":"Apply role","background":"Existing team"}}),
            json!({"tool":"unregistered-tool","arguments":{"threadId":"original-thread","title":"Unknown"}}),
        ];
        for action in malformed {
            for command in ["team.session.ensure", "team.session.acknowledge"] {
                assert_projection_failure(
                    command,
                    json!({"status":"ready","app_actions":[action.clone()]}),
                );
            }
        }
        assert_projection_failure(
            "team.session.acknowledge",
            json!({"status":"ready","instructions":false}),
        );
        let failure = crate::cli_result::complete_native(
            Some("team.session.ensure"),
            None,
            1,
            Some("Native provider authority rejected activation".into()),
        );
        assert_eq!(failure.result["outcome"], "error");
        assert_eq!(
            failure.result["error"]["message"],
            "Native provider authority rejected activation"
        );
    }

    #[test]
    fn workspace_baseline_modes_preserve_public_branch_and_commit_identity() {
        for (source, branch) in [
            ("snapshot", JsonValue::Null),
            ("current_line_head", json!("feature/fixture")),
            ("line_head", json!("main")),
        ] {
            let data = workspace_baseline_fixture(source, branch.clone());
            let completion = crate::cli_result::complete_native(
                Some("worktree.status"),
                Some(data.clone()),
                0,
                None,
            );
            assert_eq!(completion.result["outcome"], "ok", "{}", completion.result);
            let public = &completion.result["data"];
            assert_eq!(public.get("baseline_branch_name"), Some(&branch));
            assert_eq!(public["baseline_commit_id"], "CMT-000000000001");
            assert_eq!(public["current_branch"], "feature/fixture");
            assert_eq!(public["baseline_source"], source);
            assert!(public.get("baseline_line_name").is_none());
            assert!(public.get("baseline_snapshot_id").is_none());
            validate_at(
                &catalog()["operations"]["worktree.status"],
                public,
                catalog(),
                "data",
                0,
            )
            .unwrap();

            let mut queue = queue_count_fixture();
            queue["workspace"]["status"] = data.clone();
            for (command, consumer) in [
                ("queue.summary", queue),
                ("task.finish", json!({"workspace":data})),
            ] {
                let completion =
                    crate::cli_result::complete_native(Some(command), Some(consumer), 0, None);
                assert_eq!(completion.result["outcome"], "ok", "{}", completion.result);
            }
        }
    }

    #[test]
    fn workspace_baseline_values_remain_typed_in_shared_consumers() {
        for branch in [json!(1), json!(false), json!([]), json!({})] {
            let data = workspace_baseline_fixture("snapshot", branch);
            assert_projection_failure("worktree.status", data.clone());
            let mut queue = queue_count_fixture();
            queue["workspace"]["status"] = data.clone();
            assert_projection_failure("queue.summary", queue);
            assert_projection_failure("task.finish", json!({"workspace":data}));
        }
        let mut data = workspace_baseline_fixture("snapshot", JsonValue::Null);
        data["baseline_snapshot_id"] = json!(1);
        assert_projection_failure("worktree.status", data);
        let mut data = workspace_baseline_fixture("snapshot", JsonValue::Null);
        data["clean"] = json!("true");
        assert_projection_failure("worktree.status", data);
    }

    #[test]
    fn captured_queue_count_shape_projects_without_native_fallback() {
        for reviewable in [false, true] {
            let mut data = queue_count_fixture();
            if reviewable {
                data["remote"]["task_queue"]["items"][0]["changes"]["reviewable"] = json!(1);
            }
            let completion = crate::cli_result::complete_native(
                Some("queue.summary"),
                Some(data.clone()),
                0,
                None,
            );
            assert_eq!(completion.result["outcome"], "ok", "{}", completion.result);
            let mut expected_queue = data["remote"]["task_queue"].clone();
            let changes = expected_queue["items"][0]["changes"]
                .as_object_mut()
                .unwrap();
            let finished = changes.remove("landed").unwrap();
            assert!(changes.insert("finished".into(), finished).is_none());
            assert_eq!(
                completion.result["data"]["remote"]["task_queue"],
                expected_queue
            );
            validate_at(
                &catalog()["operations"]["queue.summary"],
                &completion.result["data"],
                catalog(),
                "data",
                0,
            )
            .unwrap();
        }
    }

    #[test]
    fn captured_remote_audit_flat_changes_project_without_invented_fields() {
        let data = remote_audit_fixture();
        let completion =
            crate::cli_result::complete_native(Some("task.audit"), Some(data.clone()), 0, None);
        assert_eq!(completion.result["outcome"], "ok", "{}", completion.result);
        assert_eq!(
            completion.result["data"]["changes"],
            json!([{"change_id":"C-01","change_ref":"RT-0001/C-01","task_id":"RT-0001",
                "title":"Original revision","status":"open","base_branch":"main","fork_commit_id":"CMT-000000000001"}])
        );
        assert!(completion.result["data"]["changes"][0]
            .get("change")
            .is_none());
        validate_at(
            &catalog()["operations"]["task.audit"],
            &completion.result["data"],
            catalog(),
            "data",
            0,
        )
        .unwrap();
    }

    #[test]
    fn local_audit_wrappers_and_projected_field_types_remain_required() {
        let data = local_audit_fixture();
        let completion =
            crate::cli_result::complete_native(Some("task.audit"), Some(data.clone()), 0, None);
        assert_eq!(completion.result["outcome"], "ok", "{}", completion.result);
        assert_eq!(
            completion.result["data"]["changes"][0]["change"]["fork_commit_id"],
            "CMT-000000000001"
        );
        let mut public = completion.result["data"].clone();
        public["changes"][0]["change"]["fork_commit_id"] = json!(7);
        assert!(validate_at(
            &catalog()["operations"]["task.audit"],
            &public,
            catalog(),
            "data",
            0
        )
        .is_err());
        let mut missing = data;
        missing["changes"][0]
            .as_object_mut()
            .unwrap()
            .remove("change");
        assert_projection_failure("task.audit", missing);
        let mut wrong_scope = remote_audit_fixture();
        wrong_scope["audit_source"] = json!({"mode":"local"});
        assert_projection_failure("task.audit", wrong_scope);
    }

    #[test]
    fn queue_counts_and_audit_rows_reject_malformed_or_missing_evidence() {
        for field in ["total", "open", "landed", "patchsets"] {
            let mut data = queue_count_fixture();
            data["remote"]["task_queue"]["items"][0]["changes"]
                .as_object_mut()
                .unwrap()
                .remove(field);
            assert_projection_failure("queue.summary", data);
        }
        for wrong in [
            json!([]),
            json!(null),
            json!("one"),
            json!({"total":"1","open":1,"landed":0,"patchsets":1}),
            json!({"total":1,"open":1,"landed":0,"patchsets":1,"reviewable":false}),
        ] {
            let mut data = queue_count_fixture();
            data["remote"]["task_queue"]["items"][0]["changes"] = wrong;
            assert_projection_failure("queue.summary", data);
        }
        let mut missing = remote_audit_fixture();
        missing["changes"][0]
            .as_object_mut()
            .unwrap()
            .remove("change_id");
        assert_projection_failure("task.audit", missing);
        let mut malformed = remote_audit_fixture();
        malformed["changes"][0]["status"] = json!(false);
        assert_projection_failure("task.audit", malformed);
        let mut wrapped = remote_audit_fixture();
        wrapped["changes"] = local_audit_fixture()["changes"].clone();
        assert_projection_failure("task.audit", wrapped);
    }
    #[test]
    fn packaged_schema_references_resolve_for_every_operation_and_nested_fact() {
        fn check(value: &JsonValue, catalog: &JsonValue) {
            match value {
                JsonValue::Object(object) => {
                    if let Some(reference) = object.get("$ref").and_then(JsonValue::as_str) {
                        let name = reference
                            .strip_prefix("urn:ait:cli-data:v2#/$defs/")
                            .unwrap();
                        assert!(
                            catalog["$defs"].get(name).is_some(),
                            "Unresolved CLI schema {name}"
                        );
                    }
                    for child in object.values() {
                        check(child, catalog);
                    }
                }
                JsonValue::Array(items) => {
                    for child in items {
                        check(child, catalog);
                    }
                }
                _ => {}
            }
        }
        check(catalog(), catalog());
    }
    #[test]
    fn registry_has_a_resolved_data_schema_for_every_parser_operation() {
        let catalog = catalog();
        assert_eq!(
            catalog["operations"].as_object().unwrap().len(),
            crate::cli_registry::COMMANDS.len()
        );
        for entry in crate::cli_registry::COMMANDS {
            let schema = &catalog["operations"][entry.id.as_str()];
            assert_eq!(
                schema["$id"],
                format!("urn:ait:cli-data:v2:{}", entry.id.as_str())
            );
        }
    }
    #[test]
    fn task_update_time_preserves_unknown_and_rejects_wrong_types() {
        let current = json!({"task_id":"RCT-0001", "status":"active",
            "created_at":"2026-07-24T00:25:38+00:00", "updated_at":"2026-12-12T08:00:00Z"});
        let mut historical = json!({"task_id":"RCT-0002", "status":"completed",
            "created_at":"2026-07-24T00:25:38+00:00", "updated_at":null});
        let mut omitted = historical.clone();
        omitted.as_object_mut().unwrap().remove("updated_at");
        for row in [&current, &historical, &omitted] {
            for (command, data) in [
                ("task.show", row.clone()),
                (
                    "task.list",
                    json!({"items":[current.clone(), row], "shown":2,
                    "total":2, "completeness":"complete"}),
                ),
            ] {
                let completion =
                    crate::cli_result::complete_native(Some(command), Some(data.clone()), 0, None);
                assert_eq!(completion.exit_code, 0, "{}", completion.result);
                assert_eq!(completion.result["outcome"], "ok");
                assert_eq!(completion.result["data"], data);
                validate_public(command, &completion.result["data"]).unwrap();
            }
        }
        for invalid in [json!(0), json!(1.5), json!(false), json!([]), json!({})] {
            historical["updated_at"] = invalid;
            for (command, data) in [
                ("task.show", historical.clone()),
                (
                    "task.list",
                    json!({"items":[current.clone(), historical.clone()],
                    "shown":2, "total":2, "completeness":"complete"}),
                ),
            ] {
                assert!(validate(command, &data).is_err());
                let completion =
                    crate::cli_result::complete_native(Some(command), Some(data), 0, None);
                // Projection failure preserves the completed native read's exit.
                assert_eq!(completion.exit_code, 0);
                assert_eq!(completion.result["outcome"], "error");
                assert_eq!(completion.result["data"]["native_outcome"], "ok");
                assert_eq!(completion.result["data"]["native_exit_code"], 0);
                assert_eq!(
                    completion.result["error"]["code"],
                    "RESULT_PROJECTION_FAILED"
                );
            }
        }
        // The exception belongs to the Remote Task update field, not all dates.
        let mut invalid_creation = current;
        invalid_creation["created_at"] = JsonValue::Null;
        assert!(validate("task.show", &invalid_creation).is_err());
        assert!(validate(
            "change.show",
            &json!({"change_id":"C-01", "updated_at":null})
        )
        .is_err());
    }

    #[test]
    fn task_binding_null_preserves_unknown_target_facts_and_rejects_wrong_types() {
        let mut data = json!({
            "task_id": "LCT-0001",
            "status": "active",
            "publication_state": "local_draft",
            "binding": null,
            "target_binding_error": "The original target cannot be established."
        });
        let completion =
            crate::cli_result::complete_native(Some("task.show"), Some(data.clone()), 0, None);
        assert_eq!(completion.exit_code, 0);
        assert_eq!(completion.result["outcome"], "ok", "{}", completion.result);
        assert_eq!(completion.result["data"], data);
        let public = catalog();
        let schema = &public["operations"]["task.show"];
        validate_at(schema, &completion.result["data"], public, "data", 0).unwrap();

        data["binding"] = json!({"target_line": "A"});
        validate("task.show", &data).unwrap();
        let completion =
            crate::cli_result::complete_native(Some("task.show"), Some(data.clone()), 0, None);
        assert_eq!(completion.result["data"]["binding"]["target_branch"], "A");
        validate_at(schema, &completion.result["data"], public, "data", 0).unwrap();

        for binding in [
            json!(false),
            json!(0),
            json!("main"),
            json!([]),
            json!({"target_line": 1}),
        ] {
            data["binding"] = binding;
            assert!(validate("task.show", &data).is_err());
        }
        for binding in [
            json!(false),
            json!(0),
            json!("main"),
            json!([]),
            json!({"target_branch": 1}),
        ] {
            let mut data = completion.result["data"].clone();
            data["binding"] = binding;
            assert!(validate_at(schema, &data, public, "data", 0).is_err());
        }
    }

    #[test]
    fn lifecycle_receipt_bindings_match_public_schemas_and_preserve_native_evidence() {
        let public = catalog();
        let receipt = json!({
            "task_id": "LCT-0001",
            "target_line": "main",
            "landed_snapshot_id": "SNP-000000000001",
            "status": "succeeded"
        });
        for command in [
            "task.show",
            "task.start",
            "task.audit",
            "task.finish",
            "task.abandon",
            "workflow.ready",
            "workflow.finish",
        ] {
            for result in [json!("SNP-000000000001"), json!(null)] {
                let native = json!({
                    "task_id": "LCT-0001",
                    "task": {"task_id": "LCT-0001", "status": "completed"},
                    "status": "completed",
                    "binding": {
                        "binding_source": "local_receipt",
                        "target_line": "main",
                        "target_line_id": "LNE-00000001",
                        "base_snapshot_id": "SNP-000000000000",
                        "result_snapshot_id": result
                    },
                    "local_finish": receipt
                });
                let completion = crate::cli_result::complete_native(
                    Some(command),
                    Some(native.clone()),
                    0,
                    None,
                );
                assert_eq!(completion.exit_code, 0, "{}", completion.result);
                assert_eq!(completion.result["outcome"], "ok", "{}", completion.result);
                let data = &completion.result["data"];
                assert_eq!(data["local_finish"]["task_id"], receipt["task_id"]);
                assert_eq!(data["local_finish"]["target_branch"], "main");
                assert_eq!(data["local_finish"]["result_commit_id"], "CMT-000000000001");
                assert_eq!(native["local_finish"], receipt);
                assert_eq!(native["binding"]["result_snapshot_id"], result);
                assert_eq!(
                    data["binding"]["result_commit_id"],
                    if result.is_null() {
                        json!(null)
                    } else {
                        json!("CMT-000000000001")
                    }
                );
                assert!(data["binding"].get("result_snapshot_id").is_none());
                let schema = &public["operations"][command];
                validate_at(schema, data, public, "data", 0)
                    .unwrap_or_else(|error| panic!("{command}: {error}"));
                for invalid in [json!(false), json!(0), json!({}), json!([])] {
                    let mut data = data.clone();
                    data["binding"]["result_commit_id"] = invalid;
                    assert!(validate_at(schema, &data, public, "data", 0).is_err());
                }
                let mut legacy = data.clone();
                legacy["binding"]["result_snapshot_id"] = result;
                assert!(validate_at(schema, &legacy, public, "data", 0).is_err());
            }
        }
    }

    #[test]
    fn package_job_nullable_indexes_preserve_integers_and_reject_wrong_types() {
        let data = json!({
            "repository_index": 0,
            "count": 1,
            "jobs": [{
                "worker_job_index": 2781,
                "repository_index": 0,
                "patchset_index": null,
                "snapshot_index": null,
                "job_type": "patchset.ci",
                "state": "failed"
            }]
        });
        for field in ["patchset_index", "snapshot_index"] {
            let mut data = data.clone();
            for index in [json!(null), json!(0), json!(17)] {
                data["jobs"][0][field] = index;
                let completion = crate::cli_result::complete_native(
                    Some("repo.jobs"),
                    Some(data.clone()),
                    0,
                    None,
                );
                assert_eq!(completion.exit_code, 0);
                assert_eq!(completion.result["outcome"], "ok", "{}", completion.result);
                assert_eq!(completion.result["data"], data);
            }
            for index in [json!(false), json!("0"), json!({}), json!([]), json!(1.5)] {
                data["jobs"][0][field] = index;
                assert!(validate("repo.jobs", &data).is_err());
            }
        }
    }

    #[test]
    fn nested_native_package_mappings_are_typed_without_inventing_snapshot_membership() {
        let identity = json!({"repository_index":0,"package_hash":"sha256:seal","worker_job_index":0,"base_snapshot_id":"SNP-B","revision_snapshot_id":"SNP-R"});
        let mut payload = json!({"apply_status":"done","expected_identity":identity,"completion":{"outcome":"confirmed","expected_identity":identity,"patchset_id":"RCT-1/P-01","submission_id":"SUB-1","entries":[{"local_task_id":"LCT-1","remote_task_id":"RCT-1","changes":[]}]},"source_history":null,"source_history_error":"Original packet seal is unavailable."});
        validate("workflow.finish", &payload).unwrap();
        payload["completion"]["entries"][0]["remote_task_id"] = json!(false);
        assert!(validate("workflow.finish", &payload).is_err());
    }
    #[test]
    fn relation_false_and_zero_are_valid_but_wrong_field_types_are_rejected() {
        let mut data = json!({"contract":"ait.snapshot.is-ancestor/v1","older_snapshot_id":"SNP-A","newer_snapshot_id":"SNP-B","is_ancestor":false,"distance":0});
        validate("commit.is-ancestor", &data).unwrap();
        data["is_ancestor"] = json!("false");
        assert!(validate("commit.is-ancestor", &data).is_err());
    }
    #[test]
    fn unavailable_packet_proof_cannot_publish_a_verified_process_seal() {
        let mut data = json!({"source_history":null,"package_identity_verified":false,"expected_identity":null,"package_identity_error":"Original packet is no longer available."});
        assert!(validate("workflow.finish", &data).is_err());
        data["source_history_error"] = json!("Original sealed membership is unavailable.");
        validate("workflow.finish", &data).unwrap();
        data["expected_identity"] = json!({"repository_index":0,"patchset_id":"RCT-1/P-01","base_snapshot_id":"SNP-B","revision_snapshot_id":"SNP-R"});
        assert!(validate("workflow.finish", &data).is_err());
    }

    #[test]
    fn team_contacts_actions_and_sidecar_project_and_validate_variants() {
        let send_message_action = json!({
            "tool": "send_message",
            "arguments": {"Recipient": "22222222-2222-4222-8222-222222222222", "Message": "Refresh role"}
        });
        let ensure_reload = crate::cli_result::complete_native(
            Some("team.session.ensure"),
            Some(json!({
                "status": "activation_required",
                "action": "member_reload",
                "provider": "gemini",
                "app_actions": [send_message_action]
            })),
            0,
            None,
        );
        assert_eq!(
            ensure_reload.result["outcome"], "blocked",
            "{}",
            ensure_reload.result
        );

        let ack_ready = crate::cli_result::complete_native(
            Some("team.session.acknowledge"),
            Some(json!({
                "status": "ready",
                "action": "activated",
                "provider": "gemini",
                "delivery_method": "antigravity_acknowledged",
                "work_started": false
            })),
            0,
            None,
        );
        assert_eq!(ack_ready.result["outcome"], "ok", "{}", ack_ready.result);

        let contacts_ok = crate::cli_result::complete_native(
            Some("team.contacts"),
            Some(json!({
                "status": "ok",
                "team_enabled": true,
                "members": [
                    {
                        "agent_index": 0,
                        "name": "Newton",
                        "role_index": 0,
                        "role_title": "Project Manager",
                        "role_artifact_path": "docs/roles/0_Project Manager.md",
                        "role_revision_index": 1,
                        "session_id": "11111111-1111-4111-8111-111111111111",
                        "loaded_role_revision_index": 1,
                        "role_reload_status": "complete",
                        "role_state": "active",
                        "availability": "idle",
                        "host_status": "idle",
                        "delivery": {
                            "route": "codex_app_send_message",
                            "tool": "mcp__codex_app__send_message_to_thread",
                            "arguments": {"threadId": "11111111-1111-4111-8111-111111111111", "prompt": "<message>"},
                            "placeholder": "<message>"
                        }
                    },
                    {
                        "agent_index": 1,
                        "name": "Curie",
                        "role_index": 1,
                        "role_title": "Developer",
                        "role_artifact_path": "docs/roles/1_Developer.md",
                        "role_revision_index": 1,
                        "session_id": "22222222-2222-4222-8222-222222222222",
                        "loaded_role_revision_index": 1,
                        "role_reload_status": "complete",
                        "role_state": "active",
                        "availability": "idle",
                        "host_status": "idle",
                        "delivery": {
                            "route": "antigravity_agentapi_send",
                            "argv": ["/tmp/agy/bin/agentapi", "send-message", "22222222-2222-4222-8222-222222222222", "<message>"],
                            "placeholder": "<message>",
                            "instructions": "Replace <message> in argv with your literal message argument and execute argv directly."
                        }
                    },
                    {
                        "agent_index": 2,
                        "name": "Maxwell",
                        "role_index": 1,
                        "role_title": "Developer",
                        "role_artifact_path": "docs/roles/1_Developer.md",
                        "role_revision_index": 1,
                        "session_id": "33333333-3333-4333-8333-333333333333",
                        "loaded_role_revision_index": 1,
                        "role_reload_status": "complete",
                        "role_state": "active",
                        "availability": "unknown",
                        "host_status": "unknown",
                        "delivery": {
                            "route": "antigravity_sidecar_send",
                            "socket_path": "/tmp/agy/bridge.sock",
                            "method": "POST",
                            "url": "http://localhost/send",
                            "body": {"conversation_id": "33333333-3333-4333-8333-333333333333", "message": "<message>"},
                            "argv": ["curl", "-sS", "--fail-with-body", "--unix-socket", "/tmp/agy/bridge.sock", "-X", "POST", "http://localhost/send", "-H", "Content-Type: application/json", "--data-binary", "@-"],
                            "placeholder": "<message>",
                            "instructions": "Replace <message> in body with your literal message text, serialize body as JSON, and pipe it to stdin of argv."
                        }
                    },
                    {
                        "agent_index": 3,
                        "name": "Bohr",
                        "role_index": 2,
                        "role_title": "Reviewer",
                        "role_artifact_path": "docs/roles/2_Reviewer.md",
                        "role_revision_index": 1,
                        "session_id": "44444444-4444-4444-8444-444444444444",
                        "loaded_role_revision_index": 1,
                        "role_reload_status": "complete",
                        "role_state": "active",
                        "availability": "unknown",
                        "host_status": "unknown",
                        "delivery": {
                            "route": "unavailable",
                            "detail": "Antigravity sidecar bridge socket is unavailable"
                        }
                    }
                ],
                "mutated": false
            })),
            0,
            None,
        );
        assert_eq!(
            contacts_ok.result["outcome"], "ok",
            "{}",
            contacts_ok.result
        );

        let config_ok = crate::cli_result::complete_native(
            Some("config.set"),
            Some(json!({
                "repo_name": "fixture",
                "repo_root": "/tmp/fixture",
                "team_bootstrap": {
                    "status": "activation_required",
                    "sidecar": {
                        "id": "ait-contacts-bridge",
                        "socket_path": "/tmp/agy/bridge.sock",
                        "status": "ready"
                    }
                }
            })),
            0,
            None,
        );
        assert_eq!(config_ok.result["outcome"], "ok", "{}", config_ok.result);

        // Malformed deliveries must fail schema validation.
        for bad_delivery in [
            json!({"route": "antigravity_send_message", "tool": "send_message", "arguments": {"threadId": "x", "prompt": "y"}, "placeholder": "<message>"}),
            json!({"route": "antigravity_agentapi_send", "argv": ["agentapi"], "placeholder": "<message>"}),
            json!({"route": "antigravity_sidecar_send", "method": "POST"}),
            json!({"route": "unavailable"}),
        ] {
            assert_projection_failure(
                "team.contacts",
                json!({
                    "status": "ok",
                    "members": [{
                        "agent_index": 0,
                        "name": "Newton",
                        "role_index": 0,
                        "role_title": "Project Manager",
                        "role_artifact_path": "docs/roles/0_Project Manager.md",
                        "role_revision_index": 1,
                        "session_id": "11111111-1111-4111-8111-111111111111",
                        "loaded_role_revision_index": 1,
                        "role_reload_status": "complete",
                        "role_state": "active",
                        "availability": "unknown",
                        "host_status": "unknown",
                        "delivery": bad_delivery
                    }]
                }),
            );
        }
    }
}
#[test]
fn registered_task_recovery_keeps_the_native_nested_location_and_exit() {
    let native = json!({"status":"already_registered","task_id":"RT-1","change_id":null,
            "remote_name":"origin","repo_name":"fixture","dry_run":false,
            "worktree":{"name":"rt-1","path":"/owned/task"}});
    let completion = crate::cli_result::complete_native(
        Some("worktree.recover-task"),
        Some(native.clone()),
        0,
        None,
    );
    assert_eq!(completion.exit_code, 0, "{}", completion.result);
    assert_eq!(completion.result["outcome"], "ok");
    assert_eq!(completion.result["data"], native);
    let mut invalid = native;
    invalid["worktree"]["path"] = json!(0);
    assert!(validate("worktree.recover-task", &invalid).is_err());
}
