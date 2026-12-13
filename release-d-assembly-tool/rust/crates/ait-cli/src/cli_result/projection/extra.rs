//! Declared public summaries found by the complete command acceptance batch.
//! Wire objects and arbitrary/user-authored children are never traversed.
use super::*;

struct Group {
    paths: Vec<String>,
    fields: Vec<Rename>,
}

fn group(paths: impl IntoIterator<Item = String>, fields: &[Rename]) -> Group {
    let mut paths = paths.into_iter().collect::<Vec<_>>();
    // Visit children before a parent can rename their container.
    paths.sort_by_key(|path| std::cmp::Reverse(path.matches('/').count()));
    paths.dedup();
    let mut seen = std::collections::BTreeSet::new();
    Group {
        paths,
        fields: fields
            .iter()
            .copied()
            .filter(|pair| seen.insert(*pair))
            .collect(),
    }
}

fn strings(paths: &[&str]) -> Vec<String> {
    paths.iter().map(|path| path.to_string()).collect()
}

fn groups(command: Command) -> Vec<Group> {
    let mut groups = Vec::new();
    let receipt_fields: &[Rename] = &[
        ("target_line_index", "target_branch_index"),
        ("land_seq", "finish_seq"),
        ("land_ordinal", "finish_ordinal"),
        ("line_action", "branch_action"),
    ];
    let result_fields: &[Rename] = &[
        (
            "selected_revision_snapshot_id",
            "selected_revision_commit_id",
        ),
        ("line_action", "branch_action"),
        ("snapshot_action", "commit_action"),
    ];
    if is_lifecycle(command) {
        let receipts = [
            "/successful_land",
            "/local_finish",
            "/task/local_finish",
            "/items/*/local_finish",
            "/task/successful_land",
            "/items/*/successful_land",
            "/state/task/successful_land",
            "/land",
            "/landing_summary",
            "/state/landing_summary",
            "/changes/*/landing_summary",
            "/changes/*/change/landing_summary",
            "/change/landing_summary",
        ];
        groups.push(group(strings(&receipts), receipt_fields));
        groups.push(group(
            receipts.iter().map(|path| format!("{path}/result")),
            result_fields,
        ));
        groups.push(group(
            strings(&["/summary"]),
            &[("landed_change_count", "finished_change_count")],
        ));
    }
    if command == Command::QueueSummary {
        groups.push(group(
            strings(&["/summary"]),
            &[("ready_to_land_count", "ready_to_finish_count")],
        ));
        groups.push(group(
            strings(&[
                "/remote/task_queue/summary",
                "/remote/task_queue/items/*/attention",
            ]),
            &[("ready_to_land", "ready_to_finish")],
        ));
        groups.push(group(
            strings(&["/remote/task_queue/items/*/changes"]),
            &[("landed", "finished")],
        ));
        groups.push(group(
            strings(&["/remote/reviewer_inbox/items/*"]),
            &[("landing_summary", "finish_summary")],
        ));
        groups.push(group(
            strings(&["/remote/reviewer_inbox/items/*/landing_summary"]),
            receipt_fields,
        ));
        groups.push(group(
            strings(&["/remote/reviewer_inbox/items/*/landing_summary/result"]),
            result_fields,
        ));
    }
    if command == Command::TaskAudit {
        groups.push(group(
            strings(&["/summary"]),
            &[("landed_changes", "finished_changes")],
        ));
    }
    let fields = COMMIT_ROW
        .iter()
        .chain(COMMIT_ROOT)
        .chain(LIFECYCLE_FIELDS)
        .chain(WORKSPACE_FIELDS)
        .chain(WORKTREE_FIELDS)
        .chain(SYNC_FIELDS)
        .copied()
        .filter(|(old, _)| *old != "contract")
        .collect::<Vec<_>>();
    let receipt_vcs: &[Rename] = &[
        ("base_snapshot_id", "base_commit_id"),
        ("revision_snapshot_id", "revision_commit_id"),
        ("landed_snapshot_id", "result_commit_id"),
        ("pre_land_target_snapshot_id", "pre_finish_target_commit_id"),
        ("target_line", "target_branch"),
        ("target_line_id", "target_branch_id"),
    ];
    if is_lifecycle(command) {
        let paths = [
            "/successful_land",
            "/local_finish",
            "/task/local_finish",
            "/items/*/local_finish",
            "/task/successful_land",
            "/items/*/successful_land",
            "/state/task/successful_land",
            "/land",
            "/landing_summary",
            "/state/landing_summary",
            "/changes/*/landing_summary",
            "/changes/*/change/landing_summary",
            "/change/landing_summary",
        ];
        groups.push(group(strings(&paths), receipt_vcs));
        groups.push(group(
            paths.iter().map(|path| format!("{path}/result")),
            receipt_vcs,
        ));
    }
    if command == Command::QueueSummary {
        groups.push(group(
            strings(&[
                "/local/tasks/*",
                "/local/changes/*",
                "/remote/task_queue/items/*",
                "/remote/task_queue/items/*/task",
                "/remote/reviewer_inbox/items/*",
                "/remote/reviewer_inbox/items/*/task",
            ]),
            &fields,
        ));
        groups.push(group(
            strings(&[
                "/local/tasks/*/binding",
                "/remote/task_queue/items/*/task/binding",
                "/remote/reviewer_inbox/items/*/task/binding",
            ]),
            &fields
                .iter()
                .copied()
                .chain([BINDING_RESULT])
                .collect::<Vec<_>>(),
        ));
        groups.push(group(
            strings(&[
                "/remote/reviewer_inbox/items/*/landing_summary",
                "/remote/reviewer_inbox/items/*/landing_summary/result",
            ]),
            receipt_vcs,
        ));
    }
    if is_lifecycle(command) {
        groups.push(group(
            strings(&[
                "/completion/expected_identity",
                "/package_execution/expected_identity",
            ]),
            &[
                ("base_snapshot_id", "base_commit_id"),
                ("revision_snapshot_id", "revision_commit_id"),
                ("target_line", "target_branch"),
                ("target_line_id", "target_branch_id"),
            ],
        ));
        groups.push(group(
            strings(&["/source_history/*/snapshots/*", "/source_history/*"]),
            &COMMIT_ROW
                .iter()
                .copied()
                .chain([("snapshots", "commits")])
                .collect::<Vec<_>>(),
        ));
        groups.push(group(
            strings(&[
                "/repo_root_restore/main_seed_sync",
                "/base_line",
                "/freshness",
                "/patchset_refresh",
                "/worktree_retarget",
                "/worktree/retarget",
                "/worktree",
                "/state/worktree",
                "/worktree/merge",
                "/worktree/rebase",
                "/local_closeout_evidence",
                "/task_land_closeout/evidence",
                "/snapshot_sync",
                "/patchset_refresh/snapshot_sync",
                "/next_action/refresh_context",
                "/local_line_sync/workspace_restore/main_seed_sync",
                "/local_line_sync/workspace_restore",
                "/local_line_sync/local_sync/workspace_restore/main_seed_sync",
                "/local_line_sync/local_sync/workspace_restore",
                "/applied_actions/*/result/successful_land/result",
                "/applied_actions/*/result/successful_land",
                "/applied_actions/*/result/result",
                "/applied_actions/*/result/local_sync/workspace_restore/main_seed_sync",
                "/applied_actions/*/result/local_sync/workspace_restore",
                "/applied_actions/*/result/local_sync/main_seed_sync",
                "/applied_actions/*/result/local_sync",
                "/applied_actions/*/result",
            ]),
            &fields,
        ));
        groups.push(group(
            strings(&["/auto_snapshot/binding"]),
            &fields
                .iter()
                .copied()
                .chain([BINDING_RESULT])
                .collect::<Vec<_>>(),
        ));
        groups.push(group(
            strings(&["/summary"]),
            &[
                (
                    "ambiguous_line_change_count",
                    "ambiguous_branch_change_count",
                ),
                ("line_evidence_change_count", "branch_evidence_change_count"),
            ],
        ));
    }
    if is_lifecycle(command) || command == Command::WorkflowReconcile {
        let mut paths = Vec::new();
        for prefix in if command == Command::WorkflowReconcile {
            &[""][..]
        } else {
            &["/automatic_reconciliation"][..]
        } {
            for suffix in [
                "/findings/*/identities",
                "/actions/*/result/result/local_finish",
                "/actions/*/result/result",
                "/actions/*/result",
                "/receipt_updates/*/result/result",
                "/receipt_updates/*/identities",
                "/receipt_updates/*/preconditions",
                "/findings/*/evidence",
                "/inventory",
                "/sources/local",
                "/sources/remote",
            ] {
                paths.push(format!("{prefix}{suffix}"));
            }
        }
        let reconciliation = fields
            .iter()
            .copied()
            .chain([
                ("local_line_count", "local_branch_count"),
                ("remote_line_count", "remote_branch_count"),
                (
                    "expected_feature_line_present",
                    "expected_feature_branch_present",
                ),
                ("is_default_line", "is_default_branch"),
                ("line_status", "branch_status"),
            ])
            .collect::<Vec<_>>();
        groups.push(group(paths, &reconciliation));
    }
    if is_worktree(command) {
        let parents = WORKTREE_PATHS
            .iter()
            .copied()
            .chain(["", "/stale_rows/*", "/pruned_rows/*"]);
        let mut paths = strings(&[
            "/stale_rows/*",
            "/pruned_rows/*",
            "/recreate/candidate",
            "/recreate/candidates/*",
            "/restore_owned_head",
        ]);
        for parent in parents {
            paths.push(format!("{parent}/retarget"));
            paths.push(format!("{parent}/dirty_workspace"));
            paths.push(format!("{parent}/merge"));
            paths.push(format!("{parent}/rebase"));
        }
        groups.push(group(paths, &fields));
    }
    if matches!(
        command,
        Command::BranchSwitch
            | Command::CommitReplay
            | Command::CommitRevert
            | Command::CommitRestoreLines
            | Command::ChangeReplay
            | Command::ChangeRevert
            | Command::Pull
            | Command::StashSave
            | Command::StashApply
            | Command::StashPop
    ) {
        groups.push(group(
            strings(&["/dirty_workspace", "/restore/dirty_workspace"]),
            &fields,
        ));
    }
    if command == Command::BranchCleanup {
        groups.push(group(strings(&["/candidates/*"]), &fields));
    }
    if command.as_str().starts_with("git.") {
        groups.push(group(
            strings(&[
                "/snapshots/*",
                "/imported_lines/*",
                "/refs/*",
                "/last_mirrored_heads/*",
                "/child_operations/*/snapshots/*",
                "/child_operations/*/imported_lines/*",
                "/child_operations/*/refs/*",
                "/child_operations/*/last_mirrored_heads/*",
                "/child_operations/*",
                "/workspace_bootstrap",
                "/child_operations/*/workspace_bootstrap",
            ]),
            &fields
                .iter()
                .copied()
                .chain(GIT_FIELDS.iter().copied())
                .collect::<Vec<_>>(),
        ));
    }
    if command.as_str().starts_with("release.") {
        // These are source references to immutable receipt files, not the
        // signed/versioned file bodies. Their contract/path/hash remain exact.
        let references = fields
            .iter()
            .copied()
            .filter(|(old, _)| *old != "contract")
            .collect::<Vec<_>>();
        groups.push(group(strings(&["/provenance/*"]), &references));
        let receipts = references
            .iter()
            .copied()
            .filter(|(old, _)| *old != "snapshot_id")
            .chain([("snapshot_id", "source_commit")])
            .collect::<Vec<_>>();
        groups.push(group(strings(&["/component_receipts/*"]), &receipts));
        groups.push(group(
            strings(&[
                "/family/components/*",
                "/artifacts/*",
                "/license_material/*",
                "/source_publication/requirements/*/subtrees/*",
                "/promotion/source_publication/requirements/*/subtrees/*",
            ]),
            &[("source_snapshot", "source_commit")],
        ));
    }
    if matches!(command, Command::Pull | Command::Push) || is_lifecycle(command) {
        let mut paths = Vec::new();
        for prefix in ["", "/snapshot_sync", "/patchset_refresh/snapshot_sync"] {
            for suffix in [
                "/remote_sync_backend/diff",
                "/zstd_bulk/remote_plan",
                "/zstd_bulk/commit/remote_line",
                "/zstd_bulk/commit",
            ] {
                paths.push(format!("{prefix}{suffix}"));
            }
        }
        let references = fields
            .iter()
            .copied()
            .chain([
                ("checked_snapshot_ids", "checked_commit_ids"),
                ("missing_snapshot_ids", "missing_commit_ids"),
                ("present_snapshot_ids", "present_commit_ids"),
                ("committed_snapshot_ids", "committed_commit_ids"),
            ])
            .chain(SYNC_FIELDS.iter().copied())
            .collect::<Vec<_>>();
        groups.push(group(paths, &references));
    }
    groups
}

pub(super) fn apply(command: Command, data: &mut JsonValue, inverse: bool) -> Result<(), String> {
    let mut entries = groups(command)
        .into_iter()
        .flat_map(|group| {
            group
                .paths
                .into_iter()
                .map(move |path| (path, group.fields.clone()))
        })
        .collect::<Vec<_>>();
    entries.sort_by_key(|(path, _)| std::cmp::Reverse(path.matches('/').count()));
    if inverse {
        entries.reverse();
    }
    for (path, mut fields) in entries {
        if inverse {
            fields = fields.into_iter().map(|(old, new)| (new, old)).collect();
        }
        at_path(
            data,
            &path.trim_start_matches('/').split('/').collect::<Vec<_>>(),
            &mut |object| rename_object(object, &fields),
        )?;
    }
    Ok(())
}

pub(super) fn descriptors(command: Command) -> JsonValue {
    json!(groups(command)
        .into_iter()
        .map(|group| json!({
            "paths":group.paths, "fields":group.fields,
        }))
        .collect::<Vec<_>>())
}
