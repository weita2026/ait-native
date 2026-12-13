//! Only these descriptor-declared owned paths use the public vocabulary.
//! No recursive key or string substitution is performed.
use super::CliCommandId as Command;
use ait_core::json_support::{json, JsonValue};
mod extra;

type Rename = (&'static str, &'static str);
const BINDING_RESULT: Rename = ("result_snapshot_id", "result_commit_id");
const COMMIT_REFERENCE_FIELDS: &[&str] = &[
    "commit_id",
    "source_commit",
    "coordinator_commit",
    "parent_commit_id",
    "parent_commit_ids",
    "primary_parent_commit_id",
    "old_commit_id",
    "new_commit_id",
    "older_commit_id",
    "newer_commit_id",
    "left_commit_id",
    "right_commit_id",
    "query_commit_id",
    "base_commit_id",
    "revision_commit_id",
    "source_commit_id",
    "target_commit_id",
    "merge_base_commit_id",
    "merge_base_commit_ids",
    "head_commit_id",
    "current_commit_id",
    "merge_commit_id",
    "fork_commit_id",
    "initial_commit_id",
    "seed_commit_id",
    "baseline_seed_commit_id",
    "pre_finish_target_commit_id",
    "previous_target_head_commit_id",
    "result_commit_id",
    "latest_commit_id",
    "latest_change_commit_id",
    "owned_commit_id",
    "local_commit_id",
    "remote_base_commit_id",
    "target_base_commit_id",
    "target_branch_head_commit_id",
    "branch_head_commit_id",
    "baseline_commit_id",
    "materialized_commit_id",
    "resolved_commit_id",
    "selected_parent_commit_id",
    "selected_revision_commit_id",
    "alternate_parent_commit_ids",
    "branch_head_commit_id_before",
    "branch_head_commit_id_after",
    "local_branch_head_commit_id",
    "imported_commit_ids",
    "remote_head_commit_id",
    "bounded_by_commit_id",
    "materialized_commit_id_before",
    "current_head_commit_id_before",
    "foreign_root_commit_id",
    "restored_commit_id",
    "owned_head_commit_id",
    "old_base_commit_id",
    "old_head_commit_id",
    "new_base_commit_id",
    "new_head_commit_id",
    "rebase_original_head_commit_id",
    "rebase_onto_commit_id",
    "pre_workspace_commit_id",
    "base_commit_ids",
    "source_base_commit_id",
    "source_head_commit_id",
    "source_parent_commit_id",
    "source_parent_commit_ids",
    "source_primary_parent_commit_id",
    "dropped_commits",
    "previous_commit_id",
    "expected_revision_commit_id",
    "current_head_commit_id",
    "previous_head_commit_id",
    "finished_commit_id",
    "current_branch_head_commit_id",
    "onto_branch_head_commit_id",
    "patchset_base_commit_id",
    "patchset_revision_commit_id",
    "checked_commit_ids",
    "missing_commit_ids",
    "present_commit_ids",
    "committed_commit_ids",
];

fn public_reference(value: JsonValue) -> JsonValue {
    match value {
        JsonValue::String(id) => {
            JsonValue::String(crate::commit_identity::public_commit_id(&id).into_owned())
        }
        JsonValue::Array(ids) => JsonValue::Array(
            ids.into_iter()
                .map(|id| match id {
                    JsonValue::String(id) => JsonValue::String(
                        crate::commit_identity::public_commit_id(&id).into_owned(),
                    ),
                    other => other,
                })
                .collect(),
        ),
        other => other,
    }
}
const COMMIT_ROW: &[Rename] = &[
    ("snapshot_id", "commit_id"),
    ("snapshot_kind", "commit_kind"),
    ("line_name", "branch_name"),
    ("line_id", "branch_id"),
    ("parent_snapshot_id", "parent_commit_id"),
    ("parent_snapshot_ids", "parent_commit_ids"),
    ("primary_parent_snapshot_id", "primary_parent_commit_id"),
];
const COMMIT_ROOT: &[Rename] = &[
    ("default_line", "default_branch"),
    ("old_snapshot_id", "old_commit_id"),
    ("new_snapshot_id", "new_commit_id"),
    ("older_snapshot_id", "older_commit_id"),
    ("newer_snapshot_id", "newer_commit_id"),
    ("left_snapshot_id", "left_commit_id"),
    ("right_snapshot_id", "right_commit_id"),
    ("query_snapshot_id", "query_commit_id"),
    ("base_snapshot_id", "base_commit_id"),
    ("revision_snapshot_id", "revision_commit_id"),
    ("source_snapshot_id", "source_commit_id"),
    ("source_parent_snapshot_id", "source_parent_commit_id"),
    ("source_parent_snapshot_ids", "source_parent_commit_ids"),
    (
        "source_primary_parent_snapshot_id",
        "source_primary_parent_commit_id",
    ),
    ("target_snapshot_id", "target_commit_id"),
    ("merge_base_snapshot_id", "merge_base_commit_id"),
    ("merge_base_snapshot_ids", "merge_base_commit_ids"),
    ("merge_snapshot_id", "merge_commit_id"),
    ("merge_snapshot_created", "merge_commit_created"),
    ("creates_snapshot", "creates_commit"),
    ("includes_query_snapshot", "includes_query_commit"),
    ("head_snapshot_id", "head_commit_id"),
    ("snapshot_count", "commit_count"),
    ("reachable_snapshot_count", "reachable_commit_count"),
    ("aggregate_snapshot_count", "aggregate_commit_count"),
    ("current_line", "current_branch"),
    ("source_line", "source_branch"),
    ("target_line", "target_branch"),
    ("onto_line", "onto_branch"),
    ("snapshots", "commits"),
    ("contract", "native_contract"),
];
const BRANCH_ROW: &[Rename] = &[
    ("line_id", "branch_id"),
    ("line_name", "branch_name"),
    ("line_kind", "branch_kind"),
    ("head_snapshot_id", "head_commit_id"),
    ("snapshot_id", "commit_id"),
    ("current_snapshot_id", "current_commit_id"),
];
const BRANCH_ROOT: &[Rename] = &[
    ("current_line_before", "current_branch_before"),
    ("current_line", "current_branch"),
    ("previous_line", "previous_branch"),
    ("old_line_name", "old_branch_name"),
    ("new_line_name", "new_branch_name"),
    ("source_line_name", "source_branch_name"),
    ("target_line_name", "target_branch_name"),
    ("source_snapshot_id", "source_commit_id"),
    ("target_snapshot_id", "target_commit_id"),
    ("merge_snapshot_id", "merge_commit_id"),
    ("merge_snapshot_created", "merge_commit_created"),
    ("snapshots_deleted", "commits_deleted"),
    ("line_count", "branch_count"),
    ("merge_base_snapshot_ids", "merge_base_commit_ids"),
    ("parent_snapshot_ids", "parent_commit_ids"),
    ("contract", "native_contract"),
];

const WORKSPACE_FIELDS: &[Rename] = &[
    ("moves_line_head", "moves_branch_head"),
    ("source_base_snapshot_id", "source_base_commit_id"),
    ("source_head_snapshot_id", "source_head_commit_id"),
    (
        "current_line_head_snapshot_id",
        "current_branch_head_commit_id",
    ),
    ("onto_line_head_snapshot_id", "onto_branch_head_commit_id"),
    ("current_line_before", "current_branch_before"),
    ("line_head_snapshot_id", "branch_head_commit_id"),
    ("baseline_snapshot_id", "baseline_commit_id"),
    ("baseline_line_name", "baseline_branch_name"),
    ("materialized_snapshot_id", "materialized_commit_id"),
    ("resolved_snapshot_id", "resolved_commit_id"),
    ("selected_parent_snapshot_id", "selected_parent_commit_id"),
    (
        "alternate_parent_snapshot_ids",
        "alternate_parent_commit_ids",
    ),
    ("source_line_name", "source_branch_name"),
    ("snapshot_created_at", "commit_created_at"),
    ("snapshot_deleted", "commit_deleted"),
    (
        "line_head_snapshot_id_before",
        "branch_head_commit_id_before",
    ),
    ("line_head_snapshot_id_after", "branch_head_commit_id_after"),
    ("line_hygiene", "branch_hygiene"),
    ("line_count", "branch_count"),
];
const SYNC_FIELDS: &[Rename] = &[
    ("upserted_snapshots", "upserted_commits"),
    ("line", "branch"),
    ("remote_line", "remote_branch"),
    ("updated_line", "updated_branch"),
    ("local_line_present", "local_branch_present"),
    ("local_line_head_snapshot_id", "local_branch_head_commit_id"),
    ("imported_snapshots", "imported_commits"),
    ("imported_snapshot_ids", "imported_commit_ids"),
    ("pushed_snapshots", "pushed_commits"),
    ("uploaded_snapshots", "uploaded_commits"),
    ("checked_snapshots", "checked_commits"),
    ("skipped_snapshots", "skipped_commits"),
    ("remote_head_snapshot_id", "remote_head_commit_id"),
    ("bounded_by_snapshot_id", "bounded_by_commit_id"),
    ("line_updated", "branch_updated"),
    ("line_head_updated", "branch_head_updated"),
    ("line_update_skipped_reason", "branch_update_skipped_reason"),
];
const GIT_FIELDS: &[Rename] = &[
    ("imported_lines", "imported_branches"),
    ("line_count", "branch_count"),
    ("code_snapshot_created", "code_commit_created"),
];
const EXTERNAL_FIELDS: &[Rename] = &[
    ("commit", "commit_id"),
    ("previous_commit", "previous_commit_id"),
    ("new_commit", "new_commit_id"),
];

const WORKTREE_FIELDS: &[Rename] = &[
    ("current_line_before", "current_branch_before"),
    ("onto_line_name", "onto_branch_name"),
    ("line_head_snapshot_id", "branch_head_commit_id"),
    (
        "materialized_snapshot_id_before",
        "materialized_commit_id_before",
    ),
    (
        "current_head_snapshot_id_before",
        "current_head_commit_id_before",
    ),
    ("foreign_root_snapshot_id", "foreign_root_commit_id"),
    ("restored_snapshot_id", "restored_commit_id"),
    ("owned_head_snapshot_id", "owned_head_commit_id"),
    ("old_base_snapshot_id", "old_base_commit_id"),
    ("old_head_snapshot_id", "old_head_commit_id"),
    ("new_base_snapshot_id", "new_base_commit_id"),
    ("new_head_snapshot_id", "new_head_commit_id"),
    (
        "rebase_original_head_snapshot_id",
        "rebase_original_head_commit_id",
    ),
    ("rebase_onto_snapshot_id", "rebase_onto_commit_id"),
    ("pre_workspace_snapshot_id", "pre_workspace_commit_id"),
    ("base_snapshot_ids", "base_commit_ids"),
    ("source_base_snapshot_id", "source_base_commit_id"),
    ("source_head_snapshot_id", "source_head_commit_id"),
    ("dropped_snapshots", "dropped_commits"),
];
const WORKTREE_PATHS: &[&str] = &[
    "/items/*",
    "/rows/*",
    "/worktrees/*",
    "/results/*",
    "/planned_rows/*",
    "/removed_rows/*",
    "/candidates/*",
    "/protected/*",
    "/replay_results/*",
    "/restore",
    "/baseline",
    "/merge",
    "/rebase",
    "/worktree",
    "/owned_head_candidate",
    "/owned_head_candidates/*",
];
fn is_worktree(command: Command) -> bool {
    command.as_str().starts_with("worktree.")
}
fn workspace_paths(command: Command) -> &'static [&'static str] {
    match command {
        Command::Status => &[
            "/workspace",
            "/worktree_binding",
            "/binding",
            "/merge",
            "/rebase",
        ],
        Command::CommitCreate => &["/binding"],
        Command::QueueSummary => &[
            "/local/tasks/*",
            "/local/changes/*",
            "/workspace/status",
            "/workspace/worktrees/worktrees/*",
            "/workspace/worktrees/rows/*",
        ],
        Command::Diff => &["/summary"],
        Command::Blame => &["/target", "/parent_selection", "/hunks/*", "/lines/*"],
        Command::TagList | Command::StashList => &["/items/*"],
        Command::Pull | Command::Push => &["/updated_line", "/merge", "/restore"],
        Command::ExternalStatus => &["/externals/*", "/duplicates/*/entries/*"],
        Command::ExternalUpdate | Command::ExternalUnlink => {
            &["/changed_pins/*", "/materialization/entries/*"]
        }
        _ if is_worktree(command) => WORKTREE_PATHS,
        _ if is_lifecycle(command) => &["/binding"],
        _ => &[],
    }
}
fn workspace_fields(command: Command) -> Vec<Rename> {
    let mut fields = match command {
        Command::Status
        | Command::Diff
        | Command::Blame
        | Command::TagCreate
        | Command::TagList
        | Command::TagShow
        | Command::TagDelete
        | Command::StashSave
        | Command::StashList
        | Command::StashShow
        | Command::StashApply
        | Command::StashPop
        | Command::StashDrop
        | Command::BranchSwitch
        | Command::CommitRestoreLines
        | Command::CommitRevert
        | Command::CommitReplay
        | Command::ChangeRevert
        | Command::ChangeReplay
        | Command::Pull
        | Command::Push => WORKSPACE_FIELDS.to_vec(),
        _ => Vec::new(),
    };
    if is_worktree(command) || command == Command::QueueSummary {
        fields.extend_from_slice(WORKSPACE_FIELDS);
        fields.extend_from_slice(LIFECYCLE_FIELDS);
        fields.extend_from_slice(WORKTREE_FIELDS);
    }
    if matches!(
        command,
        Command::ExternalStatus | Command::ExternalUpdate | Command::ExternalUnlink
    ) {
        fields.extend_from_slice(EXTERNAL_FIELDS);
    }
    if matches!(command, Command::Pull | Command::Push) {
        fields.extend_from_slice(SYNC_FIELDS);
        fields.push(("target_line_name", "target_branch_name"));
    }
    if command.as_str().starts_with("git.") {
        fields.extend_from_slice(GIT_FIELDS);
    }
    if command.as_str().starts_with("release.") {
        fields.push(("line", "branch"));
    }
    if matches!(
        command,
        Command::TagCreate | Command::TagList | Command::TagShow | Command::TagDelete
    ) {
        fields.push(("schema", "native_schema"));
    }
    let mut seen = std::collections::BTreeSet::new();
    fields.retain(|pair| seen.insert(*pair));
    fields
}
fn workspace_object_fields(command: Command) -> Vec<Rename> {
    if matches!(
        command,
        Command::ExternalStatus | Command::ExternalUpdate | Command::ExternalUnlink
    ) {
        return EXTERNAL_FIELDS.to_vec();
    }
    let mut fields = COMMIT_ROW
        .iter()
        .chain(COMMIT_ROOT)
        .copied()
        .chain(workspace_fields(command))
        .filter(|(old, _)| !matches!(*old, "contract" | "snapshots"))
        .collect::<Vec<_>>();
    if matches!(command, Command::Status | Command::CommitCreate) {
        fields.extend_from_slice(&[
            ("target_line_id", "target_branch_id"),
            ("fork_snapshot_id", "fork_commit_id"),
        ]);
    }
    if command == Command::Status || is_lifecycle(command) {
        fields.push(BINDING_RESULT);
    }
    fields
}
fn workspace_objects(command: Command, value: &mut JsonValue, inverse: bool) -> Result<(), String> {
    let mut fields = workspace_object_fields(command);
    if inverse {
        fields = fields.into_iter().map(|(old, new)| (new, old)).collect();
    }
    for path in workspace_paths(command) {
        at_path(
            value,
            &path.trim_start_matches('/').split('/').collect::<Vec<_>>(),
            &mut |object| rename_object(object, &fields),
        )?;
    }
    Ok(())
}

// These are public lifecycle projections, never the embedded guarded wire DTOs.
const LIFECYCLE_FIELDS: &[Rename] = &[
    ("successful_land", "successful_finish"),
    ("already_landed", "already_finished"),
    ("task_land_contract", "task_finish_contract"),
    ("task_land_closeout", "task_finish_closeout"),
    ("atomic_task_land", "atomic_task_finish"),
    ("landing_summary", "finish_summary"),
    ("land", "finish"),
    ("lands", "finishes"),
    ("landed", "finished"),
    ("target_line_head", "target_branch_head_commit_id"),
    ("target_line_index", "target_branch_index"),
    ("line_action", "branch_action"),
    (
        "local_head_contains_landed_snapshot",
        "local_head_contains_landed_commit",
    ),
    ("feature_lines", "feature_branches"),
    ("patchset_base_snapshot_id", "patchset_base_commit_id"),
    (
        "patchset_revision_snapshot_id",
        "patchset_revision_commit_id",
    ),
    ("line", "branch"),
    ("current_head_snapshot_id", "current_head_commit_id"),
    ("previous_head_snapshot_id", "previous_head_commit_id"),
    ("finished_snapshot_id", "finished_commit_id"),
    ("baseline_snapshot_id", "baseline_commit_id"),
    (
        "expected_revision_snapshot_id",
        "expected_revision_commit_id",
    ),
    ("base_line", "base_branch"),
    ("base_line_id", "base_branch_id"),
    ("target_line_id", "target_branch_id"),
    ("target_line_name", "target_branch_name"),
    ("target_base_line", "target_base_branch"),
    ("target_base_line_id", "target_base_branch_id"),
    ("forked_from_line", "forked_from_branch"),
    ("fork_snapshot_id", "fork_commit_id"),
    ("source_line_name", "source_branch_name"),
    ("default_line", "default_branch"),
    ("registered_line_name", "registered_branch_name"),
    ("current_line_name", "current_branch_name"),
    ("base_line_name", "base_branch_name"),
    ("current_snapshot_id", "current_commit_id"),
    ("initial_snapshot_id", "initial_commit_id"),
    ("seed_snapshot_id", "seed_commit_id"),
    ("seed_snapshot_total_bytes", "seed_commit_total_bytes"),
    ("baseline_seed_snapshot_id", "baseline_seed_commit_id"),
    ("pre_land_target_snapshot_id", "pre_finish_target_commit_id"),
    (
        "previous_target_head_snapshot_id",
        "previous_target_head_commit_id",
    ),
    ("landed_snapshot_id", "result_commit_id"),
    ("latest_snapshot_id", "latest_commit_id"),
    ("latest_change_snapshot_id", "latest_change_commit_id"),
    ("owned_snapshot_id", "owned_commit_id"),
    ("local_snapshot_id", "local_commit_id"),
    ("remote_base_snapshot_id", "remote_base_commit_id"),
    ("target_base_snapshot_id", "target_base_commit_id"),
    ("line_head_snapshot_id", "branch_head_commit_id"),
    ("ancestor_snapshot_count", "ancestor_commit_count"),
    ("local_line", "local_branch"),
    ("remote_line", "remote_branch"),
    ("snapshot", "commit"),
    ("latest_snapshot", "latest_commit"),
    ("auto_snapshot", "auto_commit"),
    ("snapshot_sync", "commit_sync"),
    ("final_snapshot_promotion", "final_commit_promotion"),
    ("local_line_sync", "local_branch_sync"),
    ("bound_line_closeout", "bound_branch_closeout"),
    ("task_candidate_lines", "task_candidate_branches"),
    ("candidate_lines", "candidate_branches"),
    ("preferred_line", "preferred_branch"),
];
// Children precede their parents so container names can be restored in reverse.
const LIFECYCLE_OBJECT_PATHS: &[&str] = &[
    "/items/*/successful_land",
    "/state/task/successful_land",
    "/task/successful_land",
    "/successful_land",
    "/land",
    "/landing_summary/result",
    "/landing_summary",
    "/atomic_task_land",
    "/items/*/local_finish",
    "/items/*",
    "/task/local_finish",
    "/state/task/local_finish",
    "/state/local_finish",
    "/local_finish",
    "/local_closeout_evidence/record",
    "/local_closeout_evidence/receipt/record",
    "/task_land_closeout/evidence/receipt/record",
    "/pre_finish_hooks/hooks/*",
    "/pre_finish_hooks/results/*",
    "/pre_finish_hooks",
    "/post_finish_hooks/hooks/*",
    "/post_finish_hooks/results/*",
    "/post_finish_hooks",
    "/team_handoff",
    "/worktree/main_seed",
    "/state/worktree/main_seed",
    "/state/worktree",
    "/state/latest_snapshot",
    "/state/workspace",
    "/state/task",
    "/state/change",
    "/state/patchset",
    "/patchset_refresh/snapshot_sync",
    "/patchset_refresh",
    "/snapshot_sync",
    "/changes/*/display_patchset",
    "/changes/*/preferred_line",
    "/changes/*/candidate_lines/*",
    "/changes/*/change",
    "/changes/*",
    "/task_candidate_lines/*",
    "/worktree",
    "/binding",
    "/target_binding",
    "/state",
    "/snapshot",
    "/latest_snapshot",
    "/auto_snapshot",
    "/expected_identity",
    "/identity",
    "/task",
    "/change",
    "/patchset",
    "/target",
    "/repository",
    "/workspace",
    "/repo_root_restore",
    "/main_seed_sync",
    "/bound_line_closeout/local/line",
    "/bound_line_closeout/local",
    "/bound_line_closeout/remote/line",
    "/bound_line_closeout/remote",
    "/bound_line_closeout",
    "/local_line_sync/local_sync",
    "/local_line_sync/result",
    "/local_line_sync",
    "/closeout_recovery",
];
const LIFECYCLE_NATIVE_PATHS: &[&str] = &[
    "/native_receipt",
    "/native_expected_identity",
    "/receipt",
    "/next_action/request/body",
    "/commit_sync/remote_repository",
    "/patchset_refresh/commit_sync/remote_repository",
    "/commit_sync/remote_sync_backend/capabilities",
    "/patchset_refresh/commit_sync/remote_sync_backend/capabilities",
    "/history_promotion",
    "/final_commit_promotion",
];

fn finish_models(command: Command) -> Vec<(&'static str, ait_core::finish_json::FinishReadModel)> {
    use ait_core::finish_json::FinishReadModel as Model;
    let mut models = if is_lifecycle(command) {
        vec![("", Model::Atomic), ("/state", Model::Atomic)]
    } else {
        vec![]
    };
    match command {
        Command::TaskShow => models.push(("", Model::Task)),
        Command::TaskList => models.push(("", Model::Tasks)),
        Command::TaskAudit => models.push(("", Model::Audit)),
        Command::ChangeShow => models.push(("", Model::Change)),
        Command::ChangeList => models.push(("", Model::Changes)),
        Command::QueueSummary => models.extend([
            ("/remote", Model::QueueSummary),
            ("/local/tasks", Model::Tasks),
            ("/local/changes", Model::Changes),
        ]),
        _ => {}
    }
    models
}

fn finish_values(command: Command, value: &mut JsonValue, inverse: bool) -> Result<(), String> {
    for (path, model) in finish_models(command) {
        let model_value = if path.is_empty() {
            Some(&mut *value)
        } else {
            value.pointer_mut(path)
        };
        if let Some(model_value) = model_value {
            ait_core::finish_json::project_finish_read_model(model_value, model, !inverse, false)?;
        }
    }
    if is_lifecycle(command) {
        for path in ["/workflow/state", "/queue_workflow/state", "/state/state"] {
            if let Some(token) = value.pointer_mut(path) {
                let (old, new) = if inverse {
                    ("ready_to_finish", "ready_to_land")
                } else {
                    ("ready_to_land", "ready_to_finish")
                };
                if token.as_str() == Some(old) {
                    *token = json!(new);
                }
            }
        }
        for path in [
            "/next_action",
            "/recommended_action",
            "/workflow/next_action",
            "/workflow/next_action/code",
            "/queue_workflow/next_action",
            "/queue_workflow/next_action/code",
            "/next_action/code",
            "/recommended_action/code",
            "/state/next_action/code",
            "/state/recommended_action/code",
        ] {
            if let Some(token) = value.pointer_mut(path) {
                let (old, new) = if inverse {
                    ("finish", "land")
                } else {
                    ("land", "finish")
                };
                if token.as_str() == Some(old) {
                    *token = json!(new);
                }
            }
        }
    }
    Ok(())
}

fn is_lifecycle(command: Command) -> bool {
    matches!(
        command,
        Command::TaskStart
            | Command::TaskList
            | Command::TaskShow
            | Command::TaskAudit
            | Command::TaskFinish
            | Command::TaskAbandon
            | Command::WorkflowReady
            | Command::WorkflowFinish
            | Command::ChangeCreate
            | Command::ChangeList
            | Command::ChangeShow
            | Command::ChangeRevert
            | Command::ChangeReplay
            | Command::ChangeClose
            | Command::ChangePublish
            | Command::PatchsetPublish
            | Command::PatchsetList
            | Command::PatchsetShow
            | Command::PatchsetSelect
            | Command::PatchsetCiStatus
            | Command::PatchsetRerunCi
    )
}

fn lifecycle_objects(command: Command, value: &mut JsonValue, inverse: bool) -> Result<(), String> {
    let package_abandonment = command == Command::TaskAbandon
        && value["contract"] == "ait-agent-action/v1"
        && value["expected_identity"]["package_hash"].is_string()
        && value["complete"].is_boolean()
        && matches!(
            value["state"].as_str(),
            Some("abandoning" | "abandoned" | "unknown")
        );
    let mut names = COMMIT_ROW
        .iter()
        .chain(COMMIT_ROOT)
        .chain(LIFECYCLE_FIELDS)
        .filter(|(old, _)| !matches!(*old, "contract" | "snapshots"))
        .copied()
        .collect::<Vec<_>>();
    if inverse {
        names = names.into_iter().map(|(old, new)| (new, old)).collect();
    }
    let paths: Vec<_> = if inverse {
        LIFECYCLE_OBJECT_PATHS.iter().rev().collect()
    } else {
        LIFECYCLE_OBJECT_PATHS.iter().collect()
    };
    for path in paths {
        if package_abandonment && *path == "/state" {
            // The package lifecycle returns a progress label in this field.
            continue;
        }
        at_path(
            value,
            &path.trim_start_matches('/').split('/').collect::<Vec<_>>(),
            &mut |object| {
                if *path == "/binding" {
                    let (native, public) = BINDING_RESULT;
                    rename_object(
                        object,
                        &[if inverse {
                            (public, native)
                        } else {
                            (native, public)
                        }],
                    )?;
                }
                if path.ends_with("/snapshot_sync") {
                    let sync_names = SYNC_FIELDS
                        .iter()
                        .map(|(old, new)| if inverse { (*new, *old) } else { (*old, *new) })
                        .collect::<Vec<_>>();
                    rename_object(object, &sync_names)?;
                }
                rename_object(object, &names)
            },
        )?;
    }
    Ok(())
}

fn is_branch(command: Command) -> bool {
    command.as_str().starts_with("branch.")
}

fn row_paths(command: Command) -> &'static [&'static str] {
    match command {
        Command::CommitList | Command::TaskList => &["/items/*"],
        Command::CommitAncestry => &["/snapshots/*"],
        Command::BranchList => &["/items/*"],
        Command::BranchCleanup => &["/planned_rows/*", "/protected/*", "/archived_rows/*"],
        _ => &[],
    }
}

fn root_fields(command: Command) -> Vec<Rename> {
    let fields = if is_branch(command) {
        BRANCH_ROOT
    } else {
        COMMIT_ROOT
    };
    fields
        .iter()
        .copied()
        .filter(|(old, _)| {
            *old != "contract" || Command::NATIVE_CONTRACT_COMMANDS.contains(&command)
        })
        .collect()
}

pub(crate) fn public_field_name(command: Command, field: &str) -> &str {
    let rows = if is_branch(command) {
        BRANCH_ROW
    } else {
        COMMIT_ROW
    };
    let root = root_fields(command);
    rows.iter()
        .chain(&root)
        .chain(if is_lifecycle(command) {
            LIFECYCLE_FIELDS
        } else {
            &[]
        })
        .copied()
        .chain(workspace_fields(command))
        .find_map(|(old, new)| (old == field).then_some(new))
        .unwrap_or(field)
}

pub(crate) fn legacy_title_command(title: &str) -> Option<Command> {
    let operation = title
        .strip_prefix("ait-cli ")
        .or_else(|| title.strip_prefix("ait "))?;
    if operation == "commit" {
        return Some(Command::CommitCreate);
    }
    let operation = operation.replace(' ', ".");
    let canonical = operation
        .strip_prefix("snapshot.")
        .map(|suffix| format!("commit.{suffix}"))
        .or_else(|| {
            operation
                .strip_prefix("line.")
                .map(|suffix| format!("branch.{suffix}"))
        })
        .unwrap_or(operation);
    Command::from_canonical(&canonical)
}

/// A descriptor-constrained presentation view for existing native formatters.
/// It is never serialized or used as wire input. User and evidence objects stay intact.
pub(super) fn native_text_view(command: Command, data: &JsonValue) -> Result<JsonValue, String> {
    let mut native = data.clone();
    let inverse = |names: &[Rename]| {
        names
            .iter()
            .map(|(old, new)| (*new, *old))
            .collect::<Vec<_>>()
    };
    let rows = inverse(if is_branch(command) {
        BRANCH_ROW
    } else {
        COMMIT_ROW
    });
    let root = inverse(&root_fields(command));
    rename_object(&mut native, &root)?;
    rename_object(&mut native, &rows)?;
    rename_object(&mut native, &inverse(&workspace_fields(command)))?;
    workspace_objects(command, &mut native, true)?;
    if is_lifecycle(command) {
        rename_object(&mut native, &inverse(LIFECYCLE_FIELDS))?;
        lifecycle_objects(command, &mut native, true)?;
    }
    for path in row_paths(command) {
        at_path(
            &mut native,
            &path.trim_start_matches('/').split('/').collect::<Vec<_>>(),
            &mut |row| rename_object(row, &rows),
        )?;
    }
    if command == Command::CommitDiff {
        if let Some(summary) = native.get_mut("summary") {
            rename_object(summary, &root)?;
        }
    }
    if command == Command::CommitShow {
        if let Some(delta) = native.get_mut("delta") {
            if let Some(summary) = delta.get_mut("summary") {
                rename_object(summary, &root)?;
            }
            rename_object(delta, &root)?;
        }
    }
    extra::apply(command, &mut native, true)?;
    finish_values(command, &mut native, true)?;
    Ok(native)
}

fn rename_object(value: &mut JsonValue, names: &[Rename]) -> Result<(), String> {
    let Some(object) = value.as_object_mut() else {
        return Ok(());
    };
    if names.contains(&("successful_land", "successful_finish"))
        && object.get("execution_status").and_then(JsonValue::as_str) == Some("already_landed")
    {
        object.insert("execution_status".into(), json!("already_finished"));
    }
    for (old, new) in names {
        if object.contains_key(*old) && object.contains_key(*new) {
            return Err(format!(
                "Native result has conflicting owned fields {old} and {new}"
            ));
        }
        if let Some(value) = object.remove(*old) {
            object.insert(
                (*new).into(),
                if COMMIT_REFERENCE_FIELDS.contains(new) {
                    public_reference(value)
                } else {
                    value
                },
            );
        }
    }
    Ok(())
}

fn at_path(
    value: &mut JsonValue,
    path: &[&str],
    action: &mut impl FnMut(&mut JsonValue) -> Result<(), String>,
) -> Result<(), String> {
    let Some((next, remaining)) = path.split_first() else {
        return action(value);
    };
    if *next == "*" {
        if let Some(rows) = value.as_array_mut() {
            for row in rows {
                at_path(row, remaining, action)?;
            }
        }
    } else if let Some(child) = value.get_mut(*next) {
        at_path(child, remaining, action)?;
    }
    Ok(())
}

fn canonical_command(value: &mut JsonValue) -> Result<(), String> {
    let Some(command) = value.as_str() else {
        return Ok(());
    };
    let renamed = if let Some(arguments) = command.strip_prefix("ait snapshot create ") {
        Some(format!("ait commit {arguments}"))
    } else if let Some(arguments) = command.strip_prefix("ait snapshot ") {
        Some(format!("ait commit {arguments}"))
    } else {
        command
            .strip_prefix("ait line ")
            .map(|arguments| format!("ait branch {arguments}"))
    };
    *value = JsonValue::String(public_command_references(
        renamed.as_deref().unwrap_or(command),
    ));
    Ok(())
}

// Parse only a descriptor-owned action string. Retain original token spans so
// paths, quoted prose, spacing and branch names never undergo string replacement.
fn public_command_references(command: &str) -> String {
    let mut tokens = Vec::new();
    let mut chars = command.char_indices().peekable();
    while let Some(&(start, ch)) = chars.peek() {
        if ch.is_whitespace() {
            chars.next();
            continue;
        }
        let mut text = String::new();
        let mut quote = None;
        let mut end = start;
        while let Some(&(offset, ch)) = chars.peek() {
            if quote.is_none() && ch.is_whitespace() {
                break;
            }
            chars.next();
            end = offset + ch.len_utf8();
            if quote == Some(ch) {
                quote = None;
            } else if quote.is_none() && matches!(ch, '\'' | '"') {
                quote = Some(ch);
            } else if ch == '\\' && quote != Some('\'') {
                if let Some((offset, next)) = chars.next() {
                    text.push(next);
                    end = offset + next.len_utf8();
                } else {
                    return command.into();
                }
            } else {
                text.push(ch);
            }
        }
        if quote.is_some() {
            return command.into();
        }
        tokens.push((start..end, text));
    }
    let words = tokens
        .iter()
        .map(|(_, text)| text.as_str())
        .collect::<Vec<_>>();
    if words.first() != Some(&"ait") {
        return command.into();
    }
    let mut ids = Vec::new();
    if words.get(1) == Some(&"commit") {
        match words.get(2).copied() {
            Some("show" | "restore-lines" | "revert" | "replay" | "ancestry") => ids.push(3),
            Some("diff" | "is-ancestor" | "merge-base") => ids.extend([3, 4]),
            _ => {}
        }
    }
    let mut replacements = Vec::new();
    for (index, word) in words.iter().enumerate().skip(2) {
        if *word == "--" {
            break;
        }
        if &command[tokens[index].0.clone()] != *word {
            continue;
        }
        let flag = match (words.get(1).copied(), words.get(2).copied(), *word) {
            (Some("branch"), Some("create"), "--from-snapshot" | "--from-commit") => {
                Some(("--from-commit", true))
            }
            (Some("commit"), _, "--resume") => Some(("--resume", true)),
            (Some("worktree"), Some("restore" | "status"), "--snapshot" | "--commit") => {
                Some(("--commit", true))
            }
            (Some("worktree"), Some("restore" | "status" | "sync"), "--line" | "--branch") => {
                Some(("--branch", false))
            }
            (Some("blame"), _, "--snapshot" | "--commit") => Some(("--commit", true)),
            (Some("blame"), _, "--via-parent") => Some(("--via-parent", true)),
            (Some("change"), Some("create"), "--fork-snapshot" | "--fork-commit") => {
                Some(("--fork-commit", true))
            }
            (Some("change"), Some("create"), "--base-line" | "--base-branch") => {
                Some(("--base-branch", false))
            }
            _ => None,
        };
        if let Some((canonical, is_id)) = flag {
            if canonical != *word {
                replacements.push((tokens[index].0.clone(), canonical.to_string()));
            }
            if is_id {
                ids.push(index + 1);
            }
        }
    }
    ids.sort_unstable();
    ids.dedup();
    for index in ids {
        if let Some((span, id)) = tokens.get(index) {
            let public = crate::commit_identity::public_commit_id(id);
            if public == id.as_str() {
                continue;
            }
            let original = &command[span.clone()];
            let replacement = if original == id {
                public.into_owned()
            } else if original == format!("'{id}'") {
                format!("'{public}'")
            } else if original == format!("\"{id}\"") {
                format!("\"{public}\"")
            } else {
                continue;
            };
            replacements.push((span.clone(), replacement));
        }
    }
    replacements.sort_by_key(|(span, _)| std::cmp::Reverse(span.start));
    let mut output = command.to_string();
    for (span, replacement) in replacements {
        output.replace_range(span, &replacement);
    }
    output
}

pub fn project_owned_data(command: Command, native: &JsonValue) -> Result<JsonValue, String> {
    if !native.is_object() {
        return Err("Native operation data must be an object".into());
    }
    let mut data = native.clone();
    extra::apply(command, &mut data, false)?;
    let rows = if is_branch(command) {
        BRANCH_ROW
    } else {
        COMMIT_ROW
    };
    for path in row_paths(command) {
        at_path(
            &mut data,
            &path.trim_start_matches('/').split('/').collect::<Vec<_>>(),
            &mut |row| rename_object(row, rows),
        )?;
    }
    if command == Command::CommitDiff {
        if let Some(summary) = data.get_mut("summary") {
            rename_object(summary, COMMIT_ROOT)?;
        }
    }
    if command == Command::CommitShow {
        if let Some(delta) = data.get_mut("delta") {
            if let Some(summary) = delta.get_mut("summary") {
                rename_object(summary, COMMIT_ROOT)?;
            }
            rename_object(delta, COMMIT_ROOT)?;
        }
    }
    for path in ["/evidence/command", "/next_action/command", "/next_command"] {
        at_path(
            &mut data,
            &path.trim_start_matches('/').split('/').collect::<Vec<_>>(),
            &mut canonical_command,
        )?;
    }
    if data["command"].as_str() == Some("snapshot.create") && command == Command::CommitCreate {
        data["command"] = json!("commit.create");
    }
    if is_lifecycle(command) {
        lifecycle_objects(command, &mut data, false)?;
        rename_object(&mut data, LIFECYCLE_FIELDS)?;
    }
    workspace_objects(command, &mut data, false)?;
    rename_object(&mut data, &workspace_fields(command))?;
    rename_object(&mut data, rows)?;
    rename_object(&mut data, &root_fields(command))?;
    finish_values(command, &mut data, false)?;
    Ok(data)
}

pub fn command_descriptors() -> JsonValue {
    json!(crate::cli_registry::COMMANDS.iter().map(|descriptor| {
        let command = &descriptor.id;
        let bound = descriptor.policy != crate::cli_registry::ExitPolicy::ForwardChild;
        let name = command.as_str();
        let canonical_input = if *command == Command::CommitCreate { "commit <TASK_ID>".into() } else { name.replace('.', " ") };
        let row_fields = if is_branch(*command) { BRANCH_ROW } else { COMMIT_ROW };
        let root = root_fields(*command);
        let root_fields = row_fields.iter().chain(&root)
            .chain(if is_lifecycle(*command) { LIFECYCLE_FIELDS } else { &[] }).copied()
            .chain(workspace_fields(*command)).collect::<Vec<_>>();
        let export = format!("cli_{}", name.replace(['.', '-'], "_"));
        let mut pieces = export.split('_');
        let mut napi = pieces.next().unwrap_or_default().to_string();
        for piece in pieces {
            let mut chars = piece.chars();
            if let Some(first) = chars.next() { napi.extend(first.to_uppercase()); napi.push_str(chars.as_str()); }
        }
        json!({"operation":name,"contract":super::CONTRACT_V2,"canonical_input":canonical_input,
            "compatibility_inputs":[],"rust_export":bound.then_some(&export),"pyo3_export":bound.then_some(&export),
            "public_commit_prefix":"CMT-","native_commit_prefix":"SNP-","commit_hex_digits":12,
            "owned_commit_reference_fields":COMMIT_REFERENCE_FIELDS,
            "napi_export":bound.then_some(&napi),"request":super::requests::schema(*command),"owned_row_paths":row_paths(*command),
            "owned_row_fields":if is_branch(*command) {BRANCH_ROW} else {COMMIT_ROW},
            "owned_root_fields":root_fields,"owned_summary_fields":if *command == Command::CommitDiff {COMMIT_ROOT} else {&[]},
            "owned_delta_paths":if *command == Command::CommitShow {&["/delta","/delta/summary"][..]} else {&[]},
            "owned_delta_fields":if *command == Command::CommitShow {COMMIT_ROOT} else {&[]},
            "owned_workspace_paths":workspace_paths(*command),
            "owned_workspace_fields":workspace_object_fields(*command),
            "owned_lifecycle_paths":if is_lifecycle(*command) {LIFECYCLE_OBJECT_PATHS} else {&[]},
            "owned_lifecycle_fields":if is_lifecycle(*command) {COMMIT_ROW.iter().chain(COMMIT_ROOT).chain(LIFECYCLE_FIELDS).filter(|(old,_)| !matches!(*old,"contract"|"snapshots")).copied().collect::<Vec<_>>()} else {vec![]},
            "owned_sync_paths":if is_lifecycle(*command) {&["/snapshot_sync","/patchset_refresh/snapshot_sync"][..]} else {&[]},
            "owned_sync_fields":if is_lifecycle(*command) {SYNC_FIELDS} else {&[]},
            "native_evidence_paths":native_evidence_paths(*command),
            "owned_additional_groups":extra::descriptors(*command),
            "owned_finish_models":finish_models(*command).iter().map(|(path,model)| json!({"path":path,"model":format!("{model:?}")})).collect::<Vec<_>>(),
            "owned_additional_order":"deepest_first",
            "public_projection":crate::cli_result_projection::public_descriptor(name),
            "owned_command_paths":["/evidence/command","/next_action/command","/next_command"],"unlisted_paths":"preserve",
            "native_error_exit":descriptor.policy.error_exit(),"evaluated_false_exit":if matches!(command,Command::CommitIsAncestor|Command::CommitMergeBase) {json!(1)} else {JsonValue::Null}})
    }).collect::<Vec<_>>())
}

fn native_evidence_paths(command: Command) -> &'static [&'static str] {
    if is_lifecycle(command) {
        LIFECYCLE_NATIVE_PATHS
    } else if is_worktree(command) {
        &["/metadata", "/native_receipt"]
    } else {
        match command {
            Command::CommitCreate => &["/capture_binding"],
            Command::QueueSummary => &[],
            Command::ExternalStatus | Command::ExternalUpdate | Command::ExternalUnlink => {
                &["/lockfile", "/manifest", "/current_source_core"]
            }
            Command::Pull | Command::Push => &[
                "/remote_branch",
                "/remote_repository",
                "/remote_sync_backend/capabilities",
            ],
            Command::RepoShow | Command::RepoCiCapabilities => {
                &["/repository", "/ci_capabilities", "/handshake"]
            }
            Command::RepoRetire | Command::RepoRestore => &["/server", "/archive"],
            _ if command.as_str().starts_with("release.") => &[
                "/family",
                "/artifacts",
                "/metadata",
                "/license_material",
                "/source_publication",
                "/promotion",
                "/authorization",
            ],
            _ => &[],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn external_display_references_restore_their_own_field_names_and_keep_wire_evidence() {
        let native = json!({"externals":[{"commit":"SNP-0123456789AB","name":"SNP-0123456789AB"}],
            "lockfile":{"nodes":[{"commit":"CMT-0123456789AB"}]}});
        let public = project_owned_data(Command::ExternalStatus, &native).unwrap();
        assert_eq!(public["externals"][0]["commit_id"], "CMT-0123456789AB");
        assert_eq!(public["externals"][0]["name"], "SNP-0123456789AB");
        assert_eq!(public["lockfile"], native["lockfile"]);
        let text = native_text_view(Command::ExternalStatus, &public).unwrap();
        assert_eq!(text["externals"][0]["commit"], "CMT-0123456789AB");
        assert!(text["externals"][0].get("commit_id").is_none());
        let update=project_owned_data(Command::ExternalUpdate,&json!({"changed_pins":[{"branch":"main","previous_commit":"SNP-000000000000","new_commit":"SNP-0123456789AB"}]})).unwrap();
        assert_eq!(update["changed_pins"][0]["branch"], "main");
        assert_eq!(
            update["changed_pins"][0]["new_commit_id"],
            "CMT-0123456789AB"
        );
        assert_eq!(
            native_text_view(Command::ExternalUpdate, &update).unwrap()["changed_pins"][0]
                ["new_commit"],
            "CMT-0123456789AB"
        );
    }
    #[test]
    fn typed_commit_references_use_the_public_prefix_without_rewriting_literals_or_wire() {
        let native = json!({"snapshot_id":"SNP-0123456789AB","parent_snapshot_ids":["SNP-000000000000",null],
            "message":"SNP-0123456789AB","files":[{"path":"SNP-0123456789AB","snapshot_id":"literal"}],
            "native_receipt":{"snapshot_id":"SNP-0123456789AB"},
            "evidence":{"command":"ait snapshot show 'SNP-0123456789AB'"}});
        let public = project_owned_data(Command::CommitShow, &native).unwrap();
        assert_eq!(public["commit_id"], "CMT-0123456789AB");
        assert_eq!(
            public["parent_commit_ids"],
            json!(["CMT-000000000000", null])
        );
        for key in ["message", "files", "native_receipt"] {
            assert_eq!(public[key], native[key]);
        }
        assert_eq!(
            public["evidence"]["command"],
            "ait commit show 'CMT-0123456789AB'"
        );
        assert_eq!(
            public_command_references(
                "ait branch create SNP-0123456789AB --from-commit SNP-000000000000"
            ),
            "ait branch create SNP-0123456789AB --from-commit CMT-000000000000"
        );
        assert_eq!(
            public_command_references(
                "ait commit restore-lines SNP-0123456789AB 'SNP-0123456789AB' --line 2"
            ),
            "ait commit restore-lines CMT-0123456789AB 'SNP-0123456789AB' --line 2"
        );
    }
    #[test]
    fn lifecycle_pins_and_references_are_owned_but_wire_evidence_is_unchanged() {
        let pin = json!({"repository_index":0,"worker_job_index":0,"package_hash":"literal",
            "base_snapshot_id":"SNP-B","revision_snapshot_id":"SNP-R"});
        let native = json!({"target_line":"snapshot/line","landed_snapshot_id":"SNP-R",
            "binding":{"target_line":"snapshot/line","result_snapshot_id":"SNP-000000000001"},
            "expected_identity":pin,"completion":{"expected_identity":pin,"outcome":"unknown"},
            "package_execution":{"expected_identity":pin},"native_receipt":pin,"native_expected_identity":pin,
            "local_finish":{"target_line":"main","landed_snapshot_id":"SNP-R"},
            "state":{"latest_snapshot":{"snapshot_id":"SNP-R","line_id":0},"workspace":{"current_line":"main"}},
            "worktree":{"line_name":"snapshot/line","main_seed":{"snapshot_id":"SNP-B"}},
            "message":{"snapshot_id":"literal","target_line":"literal"}});
        let data = project_owned_data(Command::WorkflowFinish, &native).unwrap();
        assert_eq!(data["target_branch"], "snapshot/line");
        assert_eq!(data["result_commit_id"], "SNP-R");
        assert_eq!(data["binding"]["result_commit_id"], "CMT-000000000001");
        assert_eq!(data["expected_identity"]["base_commit_id"], "SNP-B");
        assert_eq!(data["expected_identity"]["worker_job_index"], 0);
        assert_eq!(data["state"]["latest_commit"]["branch_id"], 0);
        assert_eq!(data["worktree"]["main_seed"]["commit_id"], "SNP-B");
        assert_eq!(data["local_finish"]["target_branch"], "main");
        assert_eq!(data["local_finish"]["result_commit_id"], "SNP-R");
        for field in ["completion", "package_execution"] {
            assert_eq!(data[field]["expected_identity"]["base_commit_id"], "SNP-B");
            assert_eq!(data[field]["expected_identity"]["worker_job_index"], 0);
        }
        for field in ["native_receipt", "native_expected_identity", "message"] {
            assert_eq!(data[field], native[field]);
        }
        let mut text_view = native;
        text_view["binding"]["result_snapshot_id"] = json!("CMT-000000000001");
        assert_eq!(
            native_text_view(Command::WorkflowFinish, &data).unwrap(),
            text_view
        );
        let descriptors = command_descriptors();
        assert_eq!(
            descriptors.as_array().unwrap().len(),
            crate::cli_registry::COMMANDS.len()
        );
        for descriptor in descriptors.as_array().unwrap() {
            let binding =
                crate::cli_registry::metadata(descriptor["operation"].as_str().unwrap()).unwrap();
            for (owned, registered) in [
                ("rust_export", "rust"),
                ("pyo3_export", "python"),
                ("napi_export", "napi"),
            ] {
                assert_eq!(descriptor[owned], binding[registered]);
            }
        }
        assert_eq!(
            descriptors
                .as_array()
                .unwrap()
                .iter()
                .find(|d| d["operation"] == "workflow.finish")
                .unwrap()["compatibility_inputs"],
            json!([])
        );
    }
    #[test]
    fn descriptors_preserve_user_and_wire_objects_and_actual_identity_values() {
        let native = json!({"snapshot_id":"SNP-OLD","line_id":0,"line_name":"snapshot/line",
            "message":{"snapshot_id":"literal","line_id":"literal"},
            "files":[{"path":"snapshot-line.txt","diff":"+snapshot_id and line_id"}],
            "native_receipt":{"snapshot_id":"SNP-WIRE","line_id":0},
            "evidence":{"command":"ait snapshot show SNP-OLD"}});
        let data = project_owned_data(Command::CommitShow, &native).unwrap();
        assert_eq!(data["commit_id"], "SNP-OLD");
        assert_eq!(data["branch_id"], 0);
        assert_eq!(data["branch_name"], "snapshot/line");
        for field in ["message", "files", "native_receipt"] {
            assert_eq!(data[field], native[field]);
        }
        assert!(data.get("snapshot_id").is_none());
        assert_eq!(data["evidence"]["command"], "ait commit show SNP-OLD");
        let range = project_owned_data(
            Command::CommitRestoreLines,
            &json!({"snapshot_id":"SNP-OLD","line":2}),
        )
        .unwrap();
        assert_eq!(range["line"], 2);
        assert!(range.get("branch").is_none());
        let release = project_owned_data(Command::ReleaseCandidateCreate,
            &json!({"contract":"ait.release.family.candidate/v1", "snapshot_id":"SNP-000000000001"})).unwrap();
        assert_eq!(release["contract"], "ait.release.family.candidate/v1");
        assert!(release.get("native_contract").is_none());
        assert_eq!(release["commit_id"], "CMT-000000000001");
        let binding = json!({"contract":"ait.snapshot_capture_binding.v2", "snapshot_id":"SNP-000000000001", "line_name":"main", "repository_index":0, "task_id":"RT-1", "change_ref":null});
        let capture = project_owned_data(
            Command::CommitCreate,
            &json!({"snapshot_id":"SNP-000000000001", "capture_binding":binding}),
        )
        .unwrap();
        assert_eq!(capture["commit_id"], "CMT-000000000001");
        assert_eq!(capture["capture_binding"], binding);
        let replay =
            project_owned_data(Command::CommitReplay, &json!({"moves_line_head":false})).unwrap();
        assert_eq!(replay["moves_branch_head"], false);
        let tree = project_owned_data(Command::WorktreeList, &json!({"items":[{"merge":{"source_snapshot_id":null,"base_snapshot_ids":["SNP-000000000000"]}}]})).unwrap();
        assert!(tree["items"][0]["merge"]["source_commit_id"].is_null());
        assert_eq!(
            tree["items"][0]["merge"]["base_commit_ids"],
            json!(["CMT-000000000000"])
        );
    }
}

#[cfg(test)]
mod finish_vocabulary_tests {
    use super::*;

    #[test]
    fn task_receipt_presentation_keeps_candidate_result_previous_head_and_partial_cleanup_separate()
    {
        let receipt = json!({"task_id":"RCT-1", "landed_snapshot_id":"SNP-000000000002", "pre_land_target_snapshot_id":null,
            "revision_snapshot_id":"SNP-000000000003", "target_line":"topic", "submission_id":"RCT-1/L-01"});
        let native = json!({"task":{"task_id":"RCT-1", "successful_land":receipt}, "land":receipt,
            "revision_snapshot_id":"SNP-000000000003", "landed_snapshot_id":"SNP-000000000002",
            "execution_status":"already_landed", "closeout_status":"partial", "bound_worktree_cleanup":{"status":"failed", "error":"permission denied"},
            "native_receipt":{"contract":"task-land-package-guarded/v1", "landed_snapshot_id":"SNP-000000000002"}});
        let public = project_owned_data(Command::TaskFinish, &native).unwrap();
        assert_eq!(public["result_commit_id"], "CMT-000000000002");
        assert_eq!(public["revision_commit_id"], "CMT-000000000003");
        assert!(public["task"]["successful_finish"]["pre_finish_target_commit_id"].is_null());
        assert_eq!(
            public["task"]["successful_finish"]["result_commit_id"],
            public["result_commit_id"]
        );
        assert_eq!(public["finish"]["submission_id"], "RCT-1/L-01");
        assert_eq!(public["closeout_status"], "partial");
        assert_eq!(public["execution_status"], "already_finished");
        assert_eq!(
            public["bound_worktree_cleanup"],
            native["bound_worktree_cleanup"]
        );
        assert_eq!(public["native_receipt"], native["native_receipt"]);
        let text = native_text_view(Command::TaskFinish, &public).unwrap();
        assert_eq!(
            text["task"]["successful_land"]["landed_snapshot_id"],
            "CMT-000000000002"
        );
        assert_eq!(text["execution_status"], "already_finished");
        assert_eq!(text["native_receipt"], native["native_receipt"]);
        assert_eq!(
            text["bound_worktree_cleanup"],
            native["bound_worktree_cleanup"]
        );
    }
    #[test]
    fn canonical_receipt_fields_keep_selected_commit_and_result_distinct_in_the_schema() {
        let receipt = json!({"repository_index":7,"target_line_index":0,"task_id":"RCT-1","change_id":null,"change_ref":null,
            "patchset_id":"RCT-1/P-01","submission_id":"RCT-1/L-01","target_line":"topic","base_snapshot_id":"SNP-000000000001",
            "revision_snapshot_id":"SNP-000000000002","landed_snapshot_id":"SNP-000000000003","pre_land_target_snapshot_id":null,
            "status":"succeeded","mode":"merge","created_at":"2026-12-12T00:00:00Z","updated_at":"2026-12-12T00:00:01Z",
            "land_seq":1,"line_action":null,"result":{"selected_revision_snapshot_id":"SNP-000000000002","line_action":"moved","snapshot_action":null}});
        let native = json!({"task":{"task_id":"RCT-1","status":"completed","successful_land":receipt},"land":receipt,
            "revision_snapshot_id":"SNP-000000000002","landed_snapshot_id":"SNP-000000000003","closeout_status":"partial",
            "native_receipt":receipt});
        let public = project_owned_data(Command::TaskFinish, &native).unwrap();
        let accepted = &public["task"]["successful_finish"];
        assert_eq!(accepted["target_branch_index"], 0);
        assert_eq!(accepted["finish_seq"], 1);
        assert_eq!(accepted["result_commit_id"], "CMT-000000000003");
        assert_eq!(
            accepted["result"]["selected_revision_commit_id"],
            "CMT-000000000002"
        );
        assert_eq!(
            public["finish"]["result"]["selected_revision_commit_id"],
            "CMT-000000000002"
        );
        assert_eq!(accepted["result"]["branch_action"], "moved");
        assert!(accepted["branch_action"].is_null());
        assert!(accepted["result"]["commit_action"].is_null());
        assert_eq!(public["native_receipt"], native["native_receipt"]);
        crate::cli_schemas::validate("task.finish", &public).unwrap();
    }

    #[test]
    fn queue_counts_and_workflow_actions_project_without_changing_permission_tokens() {
        let native = json!({"remote":{"task_queue":{"summary":{"ready_to_land":2},"items":[{"workflow":{"state":"ready_to_land"},"changes":{"landed":1},"attention":{"ready_to_land":true},"next_action":"land"}]},
            "reviewer_inbox":{"items":[{"change_status":"landed","workflow_state":"ready_to_land","landing_summary":{"target_line_index":0,"land_seq":1}}]}},
            "local":{"tasks":[],"changes":[]},"summary":{"ready_to_land_count":2},"permissions":{"land":true},"metadata":{"status":"landed"}});
        let public = project_owned_data(Command::QueueSummary, &native).unwrap();
        assert_eq!(public["summary"]["ready_to_finish_count"], 2);
        assert_eq!(
            public["remote"]["task_queue"]["summary"]["ready_to_finish"],
            2
        );
        assert_eq!(
            public["remote"]["task_queue"]["items"][0]["changes"]["finished"],
            1
        );
        assert_eq!(
            public["remote"]["task_queue"]["items"][0]["workflow"]["state"],
            "ready_to_finish"
        );
        assert_eq!(
            public["remote"]["reviewer_inbox"]["items"][0]["change_status"],
            "finished"
        );
        assert_eq!(
            public["remote"]["reviewer_inbox"]["items"][0]["finish_summary"]["target_branch_index"],
            0
        );
        assert_eq!(public["permissions"], native["permissions"]);
        assert_eq!(public["metadata"], native["metadata"]);
    }
}
