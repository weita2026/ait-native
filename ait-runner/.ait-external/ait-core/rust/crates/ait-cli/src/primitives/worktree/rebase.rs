use super::*;
use crate::runtime::SNAPSHOT_BINARY_DB_WRITE_LAYOUT;
use ait_core::local_snapshot::{
    LocalSnapshotBlobReadStore, LocalSnapshotTreeReadStore, SnapshotAuthoringOptions,
};
use ait_core::snapshot_rebase::rebase_snapshot_files;

pub fn worktree_restore_owned_head(
    repo: &RepoRuntime,
    name: Option<&str>,
    dry_run: bool,
) -> Result<JsonValue, String> {
    guard_no_active_line_merge(repo, name, "restoring the owned worktree head")?;
    let worktree_name = resolve_runtime_worktree_name(repo, name)?;
    let metadata = worktree_metadata_with_defaults(&load_worktree_metadata(repo, &worktree_name)?);
    if metadata_string(&metadata, "rebase_state").as_deref() == Some("conflicted") {
        return Err(format!(
            "Worktree {worktree_name} is in a conflicted rebase. Use `ait worktree rebase --continue` or `--abort`."
        ));
    }
    let worktree_path = required_path_field(&JsonValue::Object(metadata.clone()), "path")?;
    let Some(worktree_repo) = discover_worktree_repo(&worktree_path) else {
        return Err(format!("Worktree is missing or detached: {worktree_name}"));
    };
    let bound_task_id = metadata_string(&metadata, "bound_task_id").ok_or_else(|| {
        format!(
            "Worktree {worktree_name} is not task-bound; `ait worktree restore-owned-head` only supports task worktrees."
        )
    })?;
    let bound_change_id = metadata_string(&metadata, "bound_change_id");
    let current_line_name = worktree_repo.current_line_name()?;
    let current_head_snapshot_id = local_line_head_snapshot_id(&worktree_repo, &current_line_name)?
        .ok_or_else(|| format!("Worktree {worktree_name} has no current line head to restore."))?;
    let fork_snapshot_id = metadata_string(&metadata, "fork_snapshot_id").ok_or_else(|| {
        format!("Worktree {worktree_name} has no registered fork snapshot to restore against.")
    })?;
    let store = snapshot_store(&worktree_repo)?;
    // Restoring one line head intentionally follows its primary-parent
    // history. Reachability and rebase-base selection elsewhere use all
    // parents; this operation needs one unambiguous anchor to restore.
    let chain = snapshot_first_parent_chain(
        &store,
        &current_head_snapshot_id,
        None,
        SnapshotDagLimits::default(),
    )?;
    let Some(fork_index) = chain.iter().position(|value| value == &fork_snapshot_id) else {
        return Err(format!(
            "Current line head `{current_head_snapshot_id}` does not descend from registered fork `{fork_snapshot_id}`. Rebase, recreate, or retarget the bound worktree before running `ait worktree restore-owned-head`."
        ));
    };
    let workspace = workspace_delta_payload(&worktree_repo, Some(&current_head_snapshot_id), None)?;
    if !workspace
        .get("clean")
        .and_then(JsonValue::as_bool)
        .unwrap_or(false)
    {
        let changed_paths = json_string_list(workspace.get("changed_paths"));
        let sample = summarize_path_sample(&changed_paths);
        return Err(format!(
            "Worktree {worktree_name} has unsaved changes relative to current head `{current_head_snapshot_id}`: {sample}"
        ));
    }
    let head_segment = chain[fork_index + 1..].to_vec();
    let ownership_rows = snapshot_ownership_rows(&worktree_repo, &head_segment)?;
    let ownership_index = ownership_rows
        .iter()
        .filter_map(|row| {
            string_field(row, "snapshot_id").map(|snapshot_id| (snapshot_id, row.clone()))
        })
        .collect::<BTreeMap<_, _>>();

    let mut restore_anchor_snapshot_id = fork_snapshot_id.clone();
    let mut first_foreign_snapshot_id = None::<String>;
    let mut dropped_snapshots = Vec::new();
    for snapshot_id in &head_segment {
        let ownership = snapshot_owned_by_bound_slice(
            ownership_index.get(snapshot_id),
            snapshot_id,
            &bound_task_id,
            None,
            Some(&worktree_name),
        );
        if let Some(foreign_root) = first_foreign_snapshot_id.as_ref() {
            let mut dropped = ownership.clone();
            dropped.insert(
                "reason".to_string(),
                JsonValue::String(
                    ownership
                        .get("reason")
                        .and_then(JsonValue::as_str)
                        .map(str::to_string)
                        .unwrap_or_else(|| {
                            format!("descends from foreign snapshot {foreign_root}")
                        }),
                ),
            );
            dropped.insert(
                "foreign_root_snapshot_id".to_string(),
                JsonValue::String(foreign_root.clone()),
            );
            dropped_snapshots.push(JsonValue::Object(dropped));
            continue;
        }
        if ownership
            .get("owned")
            .and_then(JsonValue::as_bool)
            .unwrap_or(false)
        {
            restore_anchor_snapshot_id = snapshot_id.clone();
            continue;
        }
        first_foreign_snapshot_id = Some(snapshot_id.clone());
        let mut dropped = ownership.clone();
        dropped.insert(
            "foreign_root_snapshot_id".to_string(),
            JsonValue::String(snapshot_id.clone()),
        );
        dropped_snapshots.push(JsonValue::Object(dropped));
    }

    let mut restore_details = json!({
        "worktree_name": worktree_name,
        "path": worktree_path.to_string_lossy().to_string(),
        "task_id": bound_task_id,
        "change_id": bound_change_id,
        "line_name": current_line_name,
        "dry_run": dry_run,
        "foreign_detected": !dropped_snapshots.is_empty(),
        "fork_snapshot_id": fork_snapshot_id,
        "current_head_snapshot_id_before": current_head_snapshot_id,
        "materialized_snapshot_id_before": worktree_repo
            .config
            .get("materialized_snapshot_id")
            .and_then(JsonValue::as_str)
            .and_then(|value| normalized_text(Some(value))),
        "restored_snapshot_id": restore_anchor_snapshot_id,
        "dropped_snapshots": dropped_snapshots,
        "noop": dropped_snapshots.is_empty(),
    });
    if dropped_snapshots.is_empty() {
        let mut summary = worktree_get(repo, Some(&worktree_name), true)?;
        summary
            .as_object_mut()
            .expect("restore owned head summary")
            .insert("restore_owned_head".to_string(), restore_details);
        return Ok(summary);
    }

    let restore_data = restore_workspace_all(
        &worktree_repo,
        Some(&restore_anchor_snapshot_id),
        Some(&current_head_snapshot_id),
        false,
        dry_run,
    )?;
    restore_details
        .as_object_mut()
        .expect("restore owned head details")
        .insert("restore".to_string(), restore_data);
    if dry_run {
        let mut summary = worktree_get(repo, Some(&worktree_name), true)?;
        summary
            .as_object_mut()
            .expect("restore owned head dry-run summary")
            .insert("restore_owned_head".to_string(), restore_details);
        return Ok(summary);
    }

    materialize_worktree_docs_symlink(&repo.authoritative_repo_root(), &worktree_path)?;
    materialize_worktree_cargo_config(&repo.authoritative_repo_root(), &worktree_path)?;
    set_local_line_head(
        &worktree_repo,
        &current_line_name,
        Some(&restore_anchor_snapshot_id),
    )?;
    worktree_repo.set_worktree_materialized_snapshot(Some(&restore_anchor_snapshot_id))?;
    let restored_at = system_event_timestamp();
    let mut updated = load_worktree_metadata(repo, &worktree_name)?;
    updated.insert(
        "line_name".to_string(),
        JsonValue::String(current_line_name.clone()),
    );
    updated.insert("last_used_at".to_string(), JsonValue::String(restored_at));
    save_worktree_metadata(repo, &worktree_name, &updated)?;
    let mut summary = worktree_get(repo, Some(&worktree_name), true)?;
    summary
        .as_object_mut()
        .expect("restore owned head summary")
        .insert("restore_owned_head".to_string(), restore_details);
    Ok(summary)
}

pub fn worktree_preview_rebase(
    repo: &RepoRuntime,
    name: Option<&str>,
    onto_line_name: Option<&str>,
) -> Result<JsonValue, String> {
    let prepared = prepare_worktree_rebase(repo, name, onto_line_name, false)?;
    let mut extras = json!({"dry_run": true});
    let action = if let Some(freeze) = plan_rebased_local_change(repo, &prepared)? {
        extras["change_ref"] = json!(freeze.reference);
        if let Some(id) = freeze.already_captured {
            extras["new_head_snapshot_id"] = json!(id);
            "resume_change_freeze"
        } else {
            "freeze_change"
        }
    } else if prepared.old_base_snapshot_id == prepared.new_base_snapshot_id
        && !prepared.rewrites_ancestry
    {
        "noop"
    } else {
        "rebase"
    };
    extras["action"] = json!(action);
    let mut summary = worktree_summary_from_metadata(repo, &prepared.metadata, true, false)?;
    summary["rebase"] = rebase_plan_payload(&prepared, extras);
    Ok(summary)
}

pub fn worktree_rebase(
    repo: &RepoRuntime,
    name: Option<&str>,
    onto_line_name: Option<&str>,
) -> Result<JsonValue, String> {
    let prepared = prepare_worktree_rebase(repo, name, onto_line_name, false)?;
    if let Some(freeze) = plan_rebased_local_change(repo, &prepared)? {
        let head = apply_rebased_local_change_freeze(&prepared, &freeze)?;
        let mut summary = worktree_get(repo, Some(&prepared.worktree_name), true)?;
        summary["rebase"] = rebase_plan_payload(
            &prepared,
            json!({"status":"applied","new_head_snapshot_id":head}),
        );
        return Ok(summary);
    }
    apply_prepared_worktree_rebase(repo, prepared)
}

struct RebasedLocalChangeFreeze {
    reference: String,
    binding: ait_core::workflow_binary_db::SnapshotWorkflowBinding,
    already_captured: Option<String>,
}

/// A first, unchanged revision requires an exact immutable rebase replay.
/// Preview and apply use the same read-only eligibility checks.
fn plan_rebased_local_change(
    caller: &RepoRuntime,
    prepared: &PreparedWorktreeRebase,
) -> Result<Option<RebasedLocalChangeFreeze>, String> {
    // The repository-root command may name another worktree without holding
    // that worktree's writer lock. Freeze only from the exact bound worktree.
    if !caller.is_worktree()
        || caller.root != prepared.worktree_repo.root
        || prepared.old_base_snapshot_id != prepared.new_base_snapshot_id
        || prepared.rewrites_ancestry
    {
        return Ok(None);
    }
    let repo = &prepared.worktree_repo;
    let Some(task) = metadata_string(&prepared.metadata, "bound_task_id") else {
        return Ok(None);
    };
    let namespace = repo.id_namespace_prefix();
    let scope =
        ait_core::workflow_primitives::workflow_origin_namespace_prefix("L", Some(&namespace))?;
    if !task.starts_with(&format!("{scope}T-")) || prepared.line_name == prepared.onto_line_name {
        return Ok(None);
    }
    let store = repo.task_store()?;
    let changes = store.changes_for_task(&task).map_err(|e| e.to_string())?;
    let mut writable = changes
        .iter()
        .filter(|row| matches!(row["status"].as_str(), Some("draft" | "active" | "review")));
    let Some(change) = writable.next() else {
        return Ok(None);
    };
    if writable.next().is_some()
        || change["publication_state"] != "local_draft"
        || change["forked_from_line"] != prepared.line_name
    {
        return Ok(None);
    }
    let fork = required_string_field(change, "fork_snapshot_id")?;
    let head = &prepared.old_head_snapshot_id;
    let base = &prepared.new_base_snapshot_id;
    if &fork == head || head == base || prepared.metadata["fork_snapshot_id"].as_str() != Some(base)
    {
        return Ok(None);
    }
    let reference = required_string_field(change, "change_ref")?;
    let change_id = required_string_field(change, "change_id")?;
    let latest_change = store
        .latest_change_snapshot_id(&reference)
        .map_err(|e| e.to_string())?;
    if latest_change.as_ref() == Some(head) {
        return Ok(None);
    }
    let history_count = store
        .change_snapshot_history_count(&reference)
        .map_err(|e| e.to_string())?;
    if history_count != u16::from(latest_change.is_some())
        || store
            .latest_task_snapshot_id(&task)
            .map_err(|e| e.to_string())?
            .as_ref()
            != Some(latest_change.as_ref().unwrap_or(head))
    {
        return Ok(None);
    }
    let snapshots = snapshot_store(repo)?;
    let current = snapshots
        .snapshot_by_id(head)?
        .ok_or("Rebased candidate is missing")?;
    if current.line_name != prepared.line_name
        || current.parent_snapshot_ids.as_slice() != [base.as_str()]
    {
        return Ok(None);
    }
    let common = snapshot_merge_bases(&snapshots, &fork, base, SnapshotDagLimits::default())?;
    let [common] = common.as_slice() else {
        return Ok(None);
    };
    if common == base || common == &fork {
        return Ok(None);
    }
    let mut owned = local_snapshot_chain_segment(repo, common, &fork, "worktree rebase")?;
    owned.push(head.clone());
    let owners = store
        .snapshot_ownership_rows(&owned)
        .map_err(|e| e.to_string())?;
    if owners.len() != owned.len()
        || owned.iter().any(|id| {
            owners
                .iter()
                .filter(|row| row["snapshot_id"].as_str() == Some(id))
                .count()
                != 1
        })
        || owners.iter().any(|row| {
            row["task_id"] != task
                || row["line_name"] != prepared.line_name
                || row["ownership_source"] != "durable_snapshot_binding"
                || (row["snapshot_id"].as_str() == Some(head) && !row["change_id"].is_null())
        })
    {
        return Ok(None);
    }
    let tree = |id: &str| -> Result<BTreeMap<String, SnapshotFileRow>, String> {
        let content = repo
            .binary_db_stores::<SNAPSHOT_BINARY_DB_WRITE_LAYOUT>()
            .content_for_root(repo.workspace_root());
        Ok(content
            .snapshot_tree_file_rows(Some(id))?
            .into_iter()
            .map(|row| (row.path.clone(), row))
            .collect())
    };
    let head_files = tree(head)?;
    let replay = rebase_snapshot_files(&tree(common)?, &tree(&fork)?, &tree(base)?);
    if replay.merged_files.as_ref() != Some(&head_files) {
        return Ok(None);
    }
    let (binding, local) = validated_snapshot_binding(repo, &task, &reference)?;
    if !local || binding.line_name != prepared.line_name || binding.change_id != change_id {
        return Err("Rebased Change does not own this worktree Line".into());
    }
    guard_no_planning_only_artifact_drift(repo, "ait worktree rebase")?;
    if local_line_head_snapshot_id(repo, &prepared.onto_line_name)?.as_ref() != Some(base)
        || local_line_head_snapshot_id(repo, &prepared.line_name)?.as_ref() != Some(head)
        || workspace_delta_payload_read_only(repo, Some(head))?["clean"] != true
    {
        return Err("Rebased candidate, target, or workspace changed before freezing".into());
    }
    if let Some(id) = latest_change.as_deref() {
        // The capture may have committed before its Line update. Recover only
        // the one exact owned, unchanged child of the same verified candidate.
        let snapshot = snapshots
            .snapshot_by_id(id)?
            .ok_or("Frozen Change candidate is missing")?;
        if snapshot.line_name != prepared.line_name
            || snapshot.parent_snapshot_ids.as_slice() != [head.as_str()]
            || tree(id)? != head_files
        {
            return Ok(None);
        }
    }
    Ok(Some(RebasedLocalChangeFreeze {
        reference,
        binding,
        already_captured: latest_change,
    }))
}

fn apply_rebased_local_change_freeze(
    prepared: &PreparedWorktreeRebase,
    freeze: &RebasedLocalChangeFreeze,
) -> Result<String, String> {
    let repo = &prepared.worktree_repo;
    let head = &prepared.old_head_snapshot_id;
    let frozen = if let Some(id) = &freeze.already_captured {
        id.clone()
    } else {
        let capture = repo
            .binary_db_stores::<SNAPSHOT_BINARY_DB_WRITE_LAYOUT>()
            .content_for_root(repo.workspace_root())
            .freeze_unchanged_workflow_snapshot(
                &repo.repo_name(),
                head,
                &format!("Freeze rebased revision {}", freeze.reference),
                &freeze.binding,
                &repo.id_namespace_prefix(),
            )?;
        required_string_field(&capture, "snapshot_id")?
    };
    let snapshot = snapshot_store(repo)?
        .snapshot_by_id(&frozen)?
        .ok_or("Frozen Change candidate is missing")?;
    repo.line_store()?.compare_and_swap_line_head(
        &prepared.line_name,
        Some(head),
        Some(&frozen),
        &snapshot.created_at,
    )?;
    repo.set_worktree_materialized_snapshot(Some(&frozen))?;
    Ok(frozen)
}

pub(in crate::primitives) fn apply_prepared_worktree_rebase(
    repo: &RepoRuntime,
    prepared: PreparedWorktreeRebase,
) -> Result<JsonValue, String> {
    let workspace = worktree_get(repo, Some(&prepared.worktree_name), true)?;
    if !workspace
        .get("clean")
        .and_then(JsonValue::as_bool)
        .unwrap_or(false)
    {
        let changed_paths = json_string_list(workspace.get("changed_paths"));
        let sample = summarize_path_sample(&changed_paths);
        return Err(format!(
            "Worktree {} has unsaved changes relative to current head `{}`: {}",
            prepared.worktree_name, prepared.old_head_snapshot_id, sample,
        ));
    }
    let materialized_snapshot_id = prepared
        .worktree_repo
        .config
        .get("materialized_snapshot_id")
        .and_then(JsonValue::as_str)
        .and_then(|value| normalized_text(Some(value)));
    if materialized_snapshot_id.as_deref() != Some(prepared.old_head_snapshot_id.as_str()) {
        // The workspace has already been verified clean against the line head
        // above. If only the materialized marker is stale, repair metadata
        // directly instead of restoring over the intentional feature delta.
        prepared
            .worktree_repo
            .set_worktree_materialized_snapshot(Some(&prepared.old_head_snapshot_id))?;
    }
    if prepared.old_base_snapshot_id == prepared.new_base_snapshot_id && !prepared.rewrites_ancestry
    {
        update_worktree_metadata_fields(
            repo,
            &prepared.worktree_name,
            &[
                (
                    "fork_snapshot_id",
                    JsonValue::String(prepared.new_base_snapshot_id.clone()),
                ),
                (
                    "forked_from_line",
                    JsonValue::String(prepared.onto_line_name.clone()),
                ),
                (
                    "target_base_line",
                    JsonValue::String(prepared.onto_line_name.clone()),
                ),
                (
                    "last_retargeted_at",
                    JsonValue::String(system_event_timestamp()),
                ),
                ("rebase_state", JsonValue::String("idle".to_string())),
                ("rebase_conflict_paths", JsonValue::Array(Vec::new())),
            ],
            &[
                "rebase_started_at",
                "rebase_original_head_snapshot_id",
                "rebase_onto_snapshot_id",
            ],
        )?;
        let mut summary = worktree_get(repo, Some(&prepared.worktree_name), true)?;
        summary
            .as_object_mut()
            .expect("worktree noop rebase summary")
            .insert(
                "rebase".to_string(),
                rebase_plan_payload(&prepared, json!({"status": "noop"})),
            );
        return Ok(summary);
    }

    restore_workspace_all(
        &prepared.worktree_repo,
        Some(&prepared.new_base_snapshot_id),
        Some(&prepared.old_head_snapshot_id),
        false,
        false,
    )?;
    prepared
        .worktree_repo
        .set_worktree_materialized_snapshot(Some(&prepared.new_base_snapshot_id))?;
    for entry in &prepared.plan.files {
        let entry_path = required_string_field(entry, "path")?;
        match string_field(entry, "apply_status").as_deref() {
            Some("write") => write_workspace_snapshot_row(
                &prepared.worktree_repo,
                &entry_path,
                entry.get("feature"),
            )?,
            Some("remove") => {
                write_workspace_snapshot_row(&prepared.worktree_repo, &entry_path, None)?
            }
            _ => {}
        }
    }
    if !prepared.plan.conflict_paths.is_empty() {
        let rendered_conflicts = materialize_worktree_rebase_conflicts(&prepared)?;
        update_worktree_metadata_fields(
            repo,
            &prepared.worktree_name,
            &[
                (
                    "target_base_line",
                    JsonValue::String(prepared.onto_line_name.clone()),
                ),
                ("rebase_state", JsonValue::String("conflicted".to_string())),
                (
                    "rebase_started_at",
                    JsonValue::String(system_event_timestamp()),
                ),
                (
                    "rebase_original_head_snapshot_id",
                    JsonValue::String(prepared.old_head_snapshot_id.clone()),
                ),
                (
                    "rebase_onto_snapshot_id",
                    JsonValue::String(prepared.new_base_snapshot_id.clone()),
                ),
                (
                    "rebase_conflict_paths",
                    JsonValue::Array(
                        prepared
                            .plan
                            .conflict_paths
                            .iter()
                            .cloned()
                            .map(JsonValue::String)
                            .collect(),
                    ),
                ),
            ],
            &[],
        )?;
        let mut summary = worktree_get(repo, Some(&prepared.worktree_name), true)?;
        summary
            .as_object_mut()
            .expect("worktree conflicted rebase summary")
            .insert(
                "rebase".to_string(),
                rebase_plan_payload(
                    &prepared,
                    json!({
                        "status": "conflicted",
                        "rendered_conflicts": rendered_conflicts,
                    }),
                ),
            );
        return Ok(summary);
    }

    let new_workspace = workspace_delta_payload(
        &prepared.worktree_repo,
        Some(&prepared.new_base_snapshot_id),
        None,
    )?;
    let authored = (|| -> Result<String, String> {
        Ok(
            if new_workspace
                .get("clean")
                .and_then(JsonValue::as_bool)
                .unwrap_or(false)
            {
                create_integrated_rebase_snapshot(
                    &prepared.worktree_repo,
                    &prepared.old_head_snapshot_id,
                    &prepared.new_base_snapshot_id,
                )?
                .unwrap_or_else(|| prepared.new_base_snapshot_id.clone())
            } else {
                let snapshot = create_snapshot_with_parent(
                    &prepared.worktree_repo,
                    &format!(
                        "Rebase {} onto {}",
                        prepared.line_name, prepared.onto_line_name
                    ),
                    &prepared.new_base_snapshot_id,
                )?;
                required_string_field(&snapshot, "snapshot_id")?
            },
        )
    })();
    let new_head_snapshot_id = match authored {
        Ok(id) => id,
        Err(error) => {
            // Applied rebase starts from a verified clean workspace. If
            // capture did not advance its head, restore that exact workspace
            // so the saved original capture intent can be retried.
            let remote = current_worktree_metadata(&prepared.worktree_repo)?
                .and_then(|m| m.bound_task_id)
                .is_some_and(|id| id.starts_with('R'));
            if remote
                && local_line_head_snapshot_id(&prepared.worktree_repo, &prepared.line_name)?
                    .as_deref()
                    == Some(prepared.old_head_snapshot_id.as_str())
            {
                restore_workspace_all(
                    &prepared.worktree_repo,
                    Some(&prepared.old_head_snapshot_id),
                    None,
                    true,
                    false,
                )
                .map_err(|recovery| {
                    format!("{error}; rebase workspace recovery failed: {recovery}")
                })?;
                prepared
                    .worktree_repo
                    .set_worktree_materialized_snapshot(Some(&prepared.old_head_snapshot_id))
                    .map_err(|recovery| {
                        format!("{error}; rebase cursor recovery failed: {recovery}")
                    })?;
            }
            return Err(error);
        }
    };
    set_local_line_head(
        &prepared.worktree_repo,
        &prepared.line_name,
        Some(&new_head_snapshot_id),
    )?;
    prepared
        .worktree_repo
        .set_worktree_materialized_snapshot(Some(&new_head_snapshot_id))?;
    update_worktree_metadata_fields(
        repo,
        &prepared.worktree_name,
        &[
            (
                "fork_snapshot_id",
                JsonValue::String(prepared.new_base_snapshot_id.clone()),
            ),
            (
                "forked_from_line",
                JsonValue::String(prepared.onto_line_name.clone()),
            ),
            (
                "target_base_line",
                JsonValue::String(prepared.onto_line_name.clone()),
            ),
            (
                "last_retargeted_at",
                JsonValue::String(system_event_timestamp()),
            ),
            ("rebase_state", JsonValue::String("idle".to_string())),
            ("rebase_conflict_paths", JsonValue::Array(Vec::new())),
        ],
        &[
            "rebase_started_at",
            "rebase_original_head_snapshot_id",
            "rebase_onto_snapshot_id",
        ],
    )?;
    let mut summary = worktree_get(repo, Some(&prepared.worktree_name), true)?;
    summary
        .as_object_mut()
        .expect("worktree rebase summary")
        .insert(
            "rebase".to_string(),
            rebase_plan_payload(
                &prepared,
                json!({
                    "status": "applied",
                    "new_head_snapshot_id": new_head_snapshot_id,
                }),
            ),
        );
    Ok(summary)
}

pub fn worktree_continue_rebase(
    repo: &RepoRuntime,
    name: Option<&str>,
) -> Result<JsonValue, String> {
    let prepared = prepare_worktree_rebase(repo, name, None, true)?;
    if metadata_string(&prepared.metadata, "rebase_state").as_deref() != Some("conflicted") {
        return Err(format!(
            "Worktree {} has no conflicted rebase to continue.",
            prepared.worktree_name
        ));
    }
    let new_base_snapshot_id = metadata_string(&prepared.metadata, "rebase_onto_snapshot_id")
        .ok_or_else(|| {
            format!(
                "Worktree {} is missing rebase state metadata; abort and retry.",
                prepared.worktree_name
            )
        })?;
    let old_head_snapshot_id =
        metadata_string(&prepared.metadata, "rebase_original_head_snapshot_id").ok_or_else(
            || {
                format!(
                    "Worktree {} is missing rebase state metadata; abort and retry.",
                    prepared.worktree_name
                )
            },
        )?;
    let onto_line_name = metadata_string(&prepared.metadata, "target_base_line")
        .or_else(|| metadata_string(&prepared.metadata, "forked_from_line"))
        .ok_or_else(|| {
            format!(
                "Worktree {} is missing rebase state metadata; abort and retry.",
                prepared.worktree_name
            )
        })?;
    let current_delta =
        workspace_delta_payload(&prepared.worktree_repo, Some(&new_base_snapshot_id), None)?;
    let new_head_snapshot_id = if current_delta
        .get("clean")
        .and_then(JsonValue::as_bool)
        .unwrap_or(false)
    {
        create_integrated_rebase_snapshot(
            &prepared.worktree_repo,
            &old_head_snapshot_id,
            &new_base_snapshot_id,
        )?
        .unwrap_or_else(|| new_base_snapshot_id.clone())
    } else {
        let snapshot = create_snapshot_with_parent(
            &prepared.worktree_repo,
            &format!("Rebase {} onto {}", prepared.line_name, onto_line_name),
            &new_base_snapshot_id,
        )?;
        required_string_field(&snapshot, "snapshot_id")?
    };
    set_local_line_head(
        &prepared.worktree_repo,
        &prepared.line_name,
        Some(&new_head_snapshot_id),
    )?;
    prepared
        .worktree_repo
        .set_worktree_materialized_snapshot(Some(&new_head_snapshot_id))?;
    update_worktree_metadata_fields(
        repo,
        &prepared.worktree_name,
        &[
            (
                "fork_snapshot_id",
                JsonValue::String(new_base_snapshot_id.clone()),
            ),
            (
                "forked_from_line",
                JsonValue::String(onto_line_name.clone()),
            ),
            (
                "target_base_line",
                JsonValue::String(onto_line_name.clone()),
            ),
            (
                "last_retargeted_at",
                JsonValue::String(system_event_timestamp()),
            ),
            ("rebase_state", JsonValue::String("idle".to_string())),
            ("rebase_conflict_paths", JsonValue::Array(Vec::new())),
        ],
        &[
            "rebase_started_at",
            "rebase_original_head_snapshot_id",
            "rebase_onto_snapshot_id",
        ],
    )?;
    let mut summary = worktree_get(repo, Some(&prepared.worktree_name), true)?;
    summary
        .as_object_mut()
        .expect("worktree continue rebase summary")
        .insert(
            "rebase".to_string(),
            json!({
                "worktree_name": prepared.worktree_name,
                "path": prepared.worktree_path.to_string_lossy().to_string(),
                "status": "continued",
                "old_head_snapshot_id": old_head_snapshot_id,
                "new_base_snapshot_id": new_base_snapshot_id,
                "new_head_snapshot_id": new_head_snapshot_id,
            }),
        );
    Ok(summary)
}

pub fn worktree_abort_rebase(repo: &RepoRuntime, name: Option<&str>) -> Result<JsonValue, String> {
    let prepared = prepare_worktree_rebase(repo, name, None, true)?;
    if metadata_string(&prepared.metadata, "rebase_state").as_deref() != Some("conflicted") {
        return Err(format!(
            "Worktree {} has no conflicted rebase to abort.",
            prepared.worktree_name
        ));
    }
    let old_head_snapshot_id =
        metadata_string(&prepared.metadata, "rebase_original_head_snapshot_id").ok_or_else(
            || {
                format!(
            "Worktree {} is missing the original head snapshot; manual recovery is required.",
            prepared.worktree_name
        )
            },
        )?;
    let baseline_snapshot_id = prepared
        .worktree_repo
        .config
        .get("materialized_snapshot_id")
        .and_then(JsonValue::as_str)
        .and_then(|value| normalized_text(Some(value)));
    restore_workspace_all(
        &prepared.worktree_repo,
        Some(&old_head_snapshot_id),
        baseline_snapshot_id.as_deref(),
        true,
        false,
    )?;
    set_local_line_head(
        &prepared.worktree_repo,
        &prepared.line_name,
        Some(&old_head_snapshot_id),
    )?;
    prepared
        .worktree_repo
        .set_worktree_materialized_snapshot(Some(&old_head_snapshot_id))?;
    update_worktree_metadata_fields(
        repo,
        &prepared.worktree_name,
        &[
            ("rebase_state", JsonValue::String("idle".to_string())),
            ("rebase_conflict_paths", JsonValue::Array(Vec::new())),
        ],
        &[
            "rebase_started_at",
            "rebase_original_head_snapshot_id",
            "rebase_onto_snapshot_id",
        ],
    )?;
    let mut summary = worktree_get(repo, Some(&prepared.worktree_name), true)?;
    summary
        .as_object_mut()
        .expect("worktree abort rebase summary")
        .insert(
            "rebase".to_string(),
            json!({
                "worktree_name": prepared.worktree_name,
                "path": prepared.worktree_path.to_string_lossy().to_string(),
                "status": "aborted",
                "restored_snapshot_id": old_head_snapshot_id,
            }),
        );
    Ok(summary)
}

#[derive(Clone, Debug)]
pub(in crate::primitives) struct WorktreeRebasePlan {
    pub(in crate::primitives) feature_delta_count: i64,
    pub(in crate::primitives) conflict_paths: Vec<String>,
    pub(in crate::primitives) apply_write_paths: Vec<String>,
    pub(in crate::primitives) apply_remove_paths: Vec<String>,
    pub(in crate::primitives) files: Vec<JsonValue>,
    pub(in crate::primitives) would_fast_forward: bool,
}

#[derive(Clone, Debug)]
pub(in crate::primitives) struct PreparedWorktreeRebase {
    pub(in crate::primitives) worktree_name: String,
    pub(in crate::primitives) metadata: JsonMap<String, JsonValue>,
    pub(in crate::primitives) worktree_path: PathBuf,
    pub(in crate::primitives) worktree_repo: RepoRuntime,
    pub(in crate::primitives) line_name: String,
    pub(in crate::primitives) old_base_snapshot_id: String,
    pub(in crate::primitives) old_head_snapshot_id: String,
    pub(in crate::primitives) new_base_snapshot_id: String,
    pub(in crate::primitives) onto_line_name: String,
    pub(in crate::primitives) rewrites_ancestry: bool,
    pub(in crate::primitives) plan: WorktreeRebasePlan,
}

pub(super) fn update_worktree_metadata_fields(
    repo: &RepoRuntime,
    worktree_name: &str,
    updates: &[(&str, JsonValue)],
    clear_keys: &[&str],
) -> Result<(), String> {
    let mut metadata = load_worktree_metadata(repo, worktree_name)?;
    for key in clear_keys {
        metadata.remove(*key);
    }
    for (key, value) in updates {
        metadata.insert((*key).to_string(), value.clone());
    }
    save_worktree_metadata(repo, worktree_name, &metadata)
}

pub(in crate::primitives) fn set_local_line_head(
    repo: &RepoRuntime,
    line_name: &str,
    snapshot_id: Option<&str>,
) -> Result<(), String> {
    let updated_at = system_event_timestamp();
    let workspace_root = repo.workspace_root();
    repo.local_snapshot_operation_store::<SNAPSHOT_BINARY_DB_WRITE_LAYOUT>(&workspace_root)?
        .set_line_head(line_name, snapshot_id, &updated_at)
        .map(|_| ())
}

pub(super) fn snapshot_owned_by_bound_slice(
    provenance: Option<&JsonValue>,
    snapshot_id: &str,
    expected_task_id: &str,
    expected_change_id: Option<&str>,
    _expected_worktree_name: Option<&str>,
) -> JsonMap<String, JsonValue> {
    let task = provenance.and_then(|row| string_field(row, "task_id"));
    let change = provenance.and_then(|row| string_field(row, "change_id"));
    let reason = if provenance.is_none() {
        Some("missing workflow provenance".to_string())
    } else if task.as_deref() != Some(expected_task_id) {
        Some(format!("task {}", task.as_deref().unwrap_or("none")))
    } else if expected_change_id.is_some() && change.as_deref() != expected_change_id {
        Some(format!("change {}", change.as_deref().unwrap_or("none")))
    } else {
        None
    };
    JsonMap::from_iter([
        ("snapshot_id".into(), json!(snapshot_id)),
        ("owner_task_id".into(), json!(task)),
        ("owner_change_id".into(), json!(change)),
        ("owned".into(), json!(reason.is_none())),
        ("reason".into(), json!(reason)),
    ])
}

pub(in crate::primitives) fn read_worktree_snapshot_blob_bytes(
    repo: &RepoRuntime,
    row: Option<&JsonValue>,
) -> Result<Vec<u8>, String> {
    let Some(row) = row else {
        return Ok(Vec::new());
    };
    let Some(blob_id) = file_map_row_blob_id(row) else {
        return Ok(Vec::new());
    };
    let workspace_root = repo.workspace_root();
    let store =
        repo.local_snapshot_operation_store::<SNAPSHOT_BINARY_DB_WRITE_LAYOUT>(&workspace_root)?;
    store.read_blob_bytes(&blob_id)
}

pub(super) fn decode_worktree_merge_text(data: &[u8]) -> Option<String> {
    if data.contains(&0) {
        return None;
    }
    String::from_utf8(data.to_vec()).ok()
}

pub(super) fn render_worktree_rebase_conflict_text(
    base_text: &str,
    feature_text: &str,
    target_text: &str,
    feature_label: &str,
    target_label: &str,
) -> String {
    format!(
        "<<<<<<< {feature_label}\n{feature_text}||||||| base\n{base_text}=======\n{target_text}>>>>>>> {target_label}\n"
    )
}

pub(in crate::primitives) fn write_workspace_snapshot_row(
    repo: &RepoRuntime,
    path: &str,
    row: Option<&JsonValue>,
) -> Result<(), String> {
    let abs_path = repo.workspace_root().join(path);
    if let Some(row) = row {
        if let Some(parent) = abs_path.parent() {
            fs::create_dir_all(parent).map_err(|err| err.to_string())?;
        }
        if abs_path.exists() && abs_path.is_dir() {
            return Err(format!("Cannot restore file over directory: {path}"));
        }
        fs::write(
            &abs_path,
            read_worktree_snapshot_blob_bytes(repo, Some(row))?,
        )
        .map_err(|err| err.to_string())?;
        let mode = parse_mode_bits(file_map_row_mode(row).as_deref())?;
        set_portable_mode(&abs_path, mode).map_err(|err| err.to_string())?;
        return Ok(());
    }
    if abs_path.exists() {
        fs::remove_file(&abs_path).map_err(|err| err.to_string())?;
        prune_empty_parent_dirs(&repo.workspace_root(), &abs_path)?;
    }
    Ok(())
}

pub(super) fn write_workspace_text_file(
    repo: &RepoRuntime,
    path: &str,
    text: &str,
) -> Result<(), String> {
    let abs_path = repo.workspace_root().join(path);
    if let Some(parent) = abs_path.parent() {
        fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    }
    if abs_path.exists() && abs_path.is_dir() {
        return Err(format!("Cannot restore file over directory: {path}"));
    }
    fs::write(&abs_path, text).map_err(|err| err.to_string())
}

pub(super) fn compute_worktree_rebase_plan(
    repo: &RepoRuntime,
    old_base_snapshot_id: &str,
    old_head_snapshot_id: &str,
    new_base_snapshot_id: &str,
) -> Result<WorktreeRebasePlan, String> {
    let workspace_root = repo.workspace_root();
    let store =
        repo.local_snapshot_operation_store::<SNAPSHOT_BINARY_DB_WRITE_LAYOUT>(&workspace_root)?;
    let snapshot_file_map = |snapshot_id: &str| {
        store
            .snapshot_tree_file_rows(Some(snapshot_id))
            .map(|rows| {
                rows.into_iter()
                    .map(|row| (row.path.clone(), row))
                    .collect::<BTreeMap<_, _>>()
            })
    };
    let base_files = snapshot_file_map(old_base_snapshot_id)?;
    let head_files = snapshot_file_map(old_head_snapshot_id)?;
    let target_files = snapshot_file_map(new_base_snapshot_id)?;
    let plan = rebase_snapshot_files(&base_files, &head_files, &target_files);
    let mut files = Vec::new();
    for change in &plan.paths {
        let path = &change.path;
        let base_row = base_files.get(path);
        let head_row = head_files.get(path);
        let target_row = target_files.get(path);
        files.push(json!({
            "path": path,
            "feature_changed": change.feature_changed,
            "target_changed": change.target_changed,
            "resolution": change.resolution.as_str(),
            "apply_status": change.apply.as_str(),
            "old": base_row.map(worktree_snapshot_file_row_json).unwrap_or(JsonValue::Null),
            "feature": head_row.map(worktree_snapshot_file_row_json).unwrap_or(JsonValue::Null),
            "target": target_row.map(worktree_snapshot_file_row_json).unwrap_or(JsonValue::Null),
        }));
    }
    Ok(WorktreeRebasePlan {
        feature_delta_count: plan.feature_delta_count as i64,
        conflict_paths: plan.conflict_paths,
        apply_write_paths: plan.write_paths,
        apply_remove_paths: plan.remove_paths,
        files,
        would_fast_forward: plan.feature_delta_count == 0,
    })
}

fn worktree_snapshot_file_row_json(row: &SnapshotFileRow) -> JsonValue {
    json!({
        "path": row.path,
        "blob_id": row.blob_id,
        "size_bytes": row.size_bytes,
        "mode": row.mode,
        "sha256": row.sha256,
    })
}

pub(in crate::primitives) fn prepare_worktree_rebase(
    repo: &RepoRuntime,
    name: Option<&str>,
    onto_line_name: Option<&str>,
    allow_conflicted_state: bool,
) -> Result<PreparedWorktreeRebase, String> {
    prepare_worktree_rebase_with_target_snapshot(
        repo,
        name,
        onto_line_name,
        None,
        allow_conflicted_state,
    )
}

pub(in crate::primitives) fn prepare_worktree_rebase_to_snapshot(
    repo: &RepoRuntime,
    name: Option<&str>,
    onto_line_name: &str,
    authoritative_target_snapshot_id: &str,
) -> Result<PreparedWorktreeRebase, String> {
    prepare_worktree_rebase_with_target_snapshot(
        repo,
        name,
        Some(onto_line_name),
        Some(authoritative_target_snapshot_id),
        false,
    )
}

fn prepare_worktree_rebase_with_target_snapshot(
    repo: &RepoRuntime,
    name: Option<&str>,
    onto_line_name: Option<&str>,
    authoritative_target_snapshot_id: Option<&str>,
    allow_conflicted_state: bool,
) -> Result<PreparedWorktreeRebase, String> {
    guard_no_active_line_merge(repo, name, "rebasing the worktree")?;
    let worktree_name = resolve_runtime_worktree_name(repo, name)?;
    let metadata = worktree_metadata_with_defaults(&load_worktree_metadata(repo, &worktree_name)?);
    if metadata_string(&metadata, "rebase_state").as_deref() == Some("conflicted")
        && !allow_conflicted_state
    {
        return Err(format!(
            "Worktree {worktree_name} is already in a conflicted rebase. Use --continue or --abort."
        ));
    }
    let worktree_path = required_path_field(&JsonValue::Object(metadata.clone()), "path")?;
    let Some(worktree_repo) = discover_worktree_repo(&worktree_path) else {
        return Err(format!("Worktree is missing or detached: {worktree_name}"));
    };
    let line_name = worktree_repo.current_line_name()?;
    let old_head_snapshot_id = local_line_head_snapshot_id(&worktree_repo, &line_name)?
        .ok_or_else(|| format!("Current branch {line_name} has no head commit to rebase."))?;
    let onto_line_name = normalized_text(onto_line_name)
        .or_else(|| effective_worktree_target_base_line(&metadata, None))
        .ok_or_else(|| {
            format!(
                "Worktree {worktree_name} has no target base branch. Pass --onto <BRANCH_NAME>."
            )
        })?;
    if let Some(task_id) = metadata_string(&metadata, "bound_task_id") {
        if task_local_read_with_task_store(&repo.task_store()?, &task_id).is_ok() {
            let binding = local_task_target_binding(&worktree_repo, &task_id)?;
            if binding["target_line"].as_str() != Some(onto_line_name.as_str()) {
                return Err(format!(
                    "Task {task_id} is bound to {}; --onto cannot retarget a Task",
                    binding["target_line"]
                ));
            }
        } else if let Some(bound) = metadata_string(&metadata, "target_base_line") {
            if onto_line_name != bound {
                return Err(format!(
                    "Task {task_id} is bound to `{bound}`; --onto cannot retarget a Task"
                ));
            }
        }
    }
    let new_base_snapshot_id = match authoritative_target_snapshot_id {
        Some(snapshot_id) => {
            let snapshot_id = normalized_text(Some(snapshot_id)).ok_or_else(|| {
                format!(
                    "Authoritative remote base line {onto_line_name} has no head Snapshot. Refresh workflow state before publishing."
                )
            })?;
            if !remote_sync_snapshot_content_complete_for_repo(repo, &snapshot_id)? {
                return Err(format!(
                    "Authoritative remote base Snapshot {snapshot_id} for line {onto_line_name} is not locally complete. Refresh or hydrate the remote workflow state before publishing."
                ));
            }
            snapshot_id
        }
        None => local_line_head_snapshot_id(repo, &onto_line_name)?
            .ok_or_else(|| format!("Base line {onto_line_name} has no head snapshot."))?,
    };
    let registered_fork_snapshot_id = metadata_string(&metadata, "fork_snapshot_id");
    let mut old_base_snapshot_id = registered_fork_snapshot_id
        .clone()
        .or_else(|| {
            latest_common_snapshot(repo, &old_head_snapshot_id, Some(&new_base_snapshot_id))
                .ok()
                .flatten()
        })
        .ok_or_else(|| format!("Could not infer a fork snapshot for worktree {worktree_name}."))?;
    if snapshot_distance_if_ancestor(
        repo,
        Some(&old_base_snapshot_id),
        Some(&old_head_snapshot_id),
    )?
    .is_none()
    {
        if let Some(candidate) = recoverable_worktree_rebase_fork(
            repo,
            &old_base_snapshot_id,
            None,
            &old_head_snapshot_id,
            &new_base_snapshot_id,
        )? {
            old_base_snapshot_id = candidate;
        } else {
            return Err(format!(
                "Fork snapshot {old_base_snapshot_id} is not an ancestor of line head {old_head_snapshot_id}; manual recovery is required."
            ));
        }
    }
    if old_base_snapshot_id != new_base_snapshot_id
        && snapshot_distance_if_ancestor(
            repo,
            Some(&old_base_snapshot_id),
            Some(&new_base_snapshot_id),
        )?
        .is_none()
    {
        if let Some(candidate) = recoverable_worktree_rebase_fork(
            repo,
            &old_base_snapshot_id,
            None,
            &old_head_snapshot_id,
            &new_base_snapshot_id,
        )? {
            old_base_snapshot_id = candidate;
        } else {
            return Err(format!(
                "Base line {onto_line_name} no longer descends from fork snapshot {old_base_snapshot_id}; automatic retarget is not safe."
            ));
        }
    }
    let plan = compute_worktree_rebase_plan(
        repo,
        &old_base_snapshot_id,
        &old_head_snapshot_id,
        &new_base_snapshot_id,
    )?;
    let rewrites_ancestry = requires_same_base_ancestry_rewrite(
        registered_fork_snapshot_id.as_deref(),
        &old_base_snapshot_id,
        &old_head_snapshot_id,
        &new_base_snapshot_id,
    );
    Ok(PreparedWorktreeRebase {
        worktree_name,
        metadata,
        worktree_path,
        worktree_repo,
        line_name,
        old_base_snapshot_id,
        old_head_snapshot_id,
        new_base_snapshot_id,
        onto_line_name,
        rewrites_ancestry,
        plan,
    })
}

fn requires_same_base_ancestry_rewrite(
    registered_fork_snapshot_id: Option<&str>,
    computed_old_base_snapshot_id: &str,
    old_head_snapshot_id: &str,
    new_base_snapshot_id: &str,
) -> bool {
    // A divergent registered fork can fall back to the target's common ancestor.
    // Treating that recovered equality as a no-op preserves the divergent parent
    // chain even though the worktree was explicitly retargeted to another line.
    computed_old_base_snapshot_id == new_base_snapshot_id
        && old_head_snapshot_id != new_base_snapshot_id
        && registered_fork_snapshot_id
            .is_some_and(|registered_fork| registered_fork != new_base_snapshot_id)
}

fn valid_bound_change_rebase_fork(
    repo: &RepoRuntime,
    rejected_fork_snapshot_id: &str,
    candidate_fork_snapshot_id: Option<&str>,
    old_head_snapshot_id: &str,
    new_base_snapshot_id: &str,
) -> Result<Option<String>, String> {
    let Some(candidate) = candidate_fork_snapshot_id else {
        return Ok(None);
    };
    if candidate == rejected_fork_snapshot_id
        || snapshot_distance_if_ancestor(repo, Some(candidate), Some(old_head_snapshot_id))?
            .is_none()
        || (candidate != new_base_snapshot_id
            && snapshot_distance_if_ancestor(repo, Some(candidate), Some(new_base_snapshot_id))?
                .is_none())
    {
        return Ok(None);
    }
    Ok(Some(candidate.to_string()))
}

fn recoverable_worktree_rebase_fork(
    repo: &RepoRuntime,
    rejected_fork_snapshot_id: &str,
    bound_change_fork_snapshot_id: Option<&str>,
    old_head_snapshot_id: &str,
    new_base_snapshot_id: &str,
) -> Result<Option<String>, String> {
    if let Some(candidate) = valid_bound_change_rebase_fork(
        repo,
        rejected_fork_snapshot_id,
        bound_change_fork_snapshot_id,
        old_head_snapshot_id,
        new_base_snapshot_id,
    )? {
        return Ok(Some(candidate));
    }
    latest_common_snapshot(repo, old_head_snapshot_id, Some(new_base_snapshot_id))
}

pub(super) fn materialize_worktree_rebase_conflicts(
    prepared: &PreparedWorktreeRebase,
) -> Result<Vec<JsonValue>, String> {
    let mut rendered = Vec::new();
    for entry in &prepared.plan.files {
        if string_field(entry, "resolution").as_deref() != Some("conflict") {
            continue;
        }
        let path = required_string_field(entry, "path")?;
        let base_bytes =
            read_worktree_snapshot_blob_bytes(&prepared.worktree_repo, entry.get("old"))?;
        let feature_bytes =
            read_worktree_snapshot_blob_bytes(&prepared.worktree_repo, entry.get("feature"))?;
        let target_bytes =
            read_worktree_snapshot_blob_bytes(&prepared.worktree_repo, entry.get("target"))?;
        let feature_text = decode_worktree_merge_text(&feature_bytes);
        let target_text = decode_worktree_merge_text(&target_bytes);
        if let (Some(feature_text), Some(target_text)) = (feature_text, target_text) {
            write_workspace_text_file(
                &prepared.worktree_repo,
                &path,
                &render_worktree_rebase_conflict_text(
                    &decode_worktree_merge_text(&base_bytes).unwrap_or_default(),
                    &feature_text,
                    &target_text,
                    &prepared.line_name,
                    &prepared.onto_line_name,
                ),
            )?;
            rendered.push(json!({"path": path, "kind": "text_markers"}));
        } else if entry.get("feature").is_some_and(|value| !value.is_null()) {
            write_workspace_snapshot_row(&prepared.worktree_repo, &path, entry.get("feature"))?;
            rendered.push(json!({"path": path, "kind": "binary_or_non_utf8_feature_version"}));
        } else {
            write_workspace_snapshot_row(&prepared.worktree_repo, &path, entry.get("target"))?;
            rendered.push(json!({"path": path, "kind": "binary_or_non_utf8_target_version"}));
        }
    }
    Ok(rendered)
}

pub(super) fn rebase_plan_payload(
    prepared: &PreparedWorktreeRebase,
    extras: JsonValue,
) -> JsonValue {
    let mut payload = json!({
        "worktree_name": prepared.worktree_name,
        "path": prepared.worktree_path.to_string_lossy().to_string(),
        "line_name": prepared.line_name,
        "onto_line_name": prepared.onto_line_name,
        "old_base_snapshot_id": prepared.old_base_snapshot_id,
        "old_head_snapshot_id": prepared.old_head_snapshot_id,
        "new_base_snapshot_id": prepared.new_base_snapshot_id,
        "rewrites_ancestry": prepared.rewrites_ancestry,
        "feature_delta_count": prepared.plan.feature_delta_count,
        "conflict_count": prepared.plan.conflict_paths.len(),
        "conflict_paths": prepared.plan.conflict_paths,
        "apply_write_paths": prepared.plan.apply_write_paths,
        "apply_remove_paths": prepared.plan.apply_remove_paths,
        "files": prepared.plan.files,
        "would_fast_forward": prepared.plan.would_fast_forward,
    });
    if let (Some(target), Some(extra)) = (payload.as_object_mut(), extras.as_object()) {
        for (key, value) in extra {
            target.insert(key.clone(), value.clone());
        }
    }
    payload
}

/// Retain Task ownership when its submitted Snapshot is already included in
/// the new base and rebase changes no content. This is a lineage receipt,
/// not another integration; ordinary unchanged checkpoints remain refused.
fn create_integrated_rebase_snapshot(
    repo: &RepoRuntime,
    old_head: &str,
    new_base: &str,
) -> Result<Option<String>, String> {
    if old_head == new_base {
        return Ok(None);
    }
    if current_worktree_metadata(repo)?
        .and_then(|metadata| metadata.bound_task_id)
        .is_none()
    {
        return Ok(None);
    }
    let (binding, local) = current_worktree_snapshot_binding(repo)?;
    if !local {
        if snapshot_distance_if_ancestor(repo, Some(old_head), Some(new_base))?.is_none() {
            return Ok(None);
        }
        let snapshot = create_remote_snapshot_with_parent(
            repo,
            "Record Task-owned rebase of already-integrated changes",
            new_base,
            true,
        )?;
        return Ok(Some(required_string_field(&snapshot, "snapshot_id")?));
    }
    let latest = if binding.change_id.is_empty() {
        repo.task_store()?
            .latest_task_snapshot_id(&binding.task_id)
            .map_err(|error| error.to_string())?
    } else {
        let change_ref = change_reference_for_context(Some(&binding.task_id), &binding.change_id)?;
        repo.task_store()?
            .latest_change_snapshot_id(&change_ref)
            .map_err(|error| error.to_string())?
    };
    if latest.as_deref() != Some(old_head)
        || snapshot_distance_if_ancestor(repo, Some(old_head), Some(new_base))?.is_none()
    {
        return Ok(None);
    }
    let line = local_line_row(repo, &binding.line_name)?;
    if string_field(&line, "status").as_deref() == Some("archived")
        || string_field(&line, "head_snapshot_id").as_deref() != Some(old_head)
    {
        return Err("Task Line changed before integrated rebase Snapshot authoring; inspect the bound worktree before retrying.".to_string());
    }
    let content = repo
        .binary_db_stores::<SNAPSHOT_BINARY_DB_WRITE_LAYOUT>()
        .content_for_root(repo.workspace_root());
    let snapshot = content.create_snapshot_content_with_workflow_binding(
        &repo.repo_name(),
        &binding.line_name,
        &[new_base.to_string()],
        Some("Record Task-owned rebase of already-integrated changes"),
        true,
        SnapshotAuthoringOptions {
            allow_unchanged_tree: true,
        },
        Some((&binding, repo.id_namespace_prefix().as_str())),
    )?;
    let id = required_string_field(&snapshot, "snapshot_id")?;
    set_local_line_head(repo, &binding.line_name, Some(&id))?;
    Ok(Some(id))
}

pub(super) fn create_snapshot_with_parent(
    repo: &RepoRuntime,
    message: &str,
    parent_snapshot_id: &str,
) -> Result<JsonValue, String> {
    let line_name = repo.current_line_name()?;
    let previous_head_snapshot_id = local_line_head_snapshot_id(repo, &line_name)?;
    let workspace_root = repo.workspace_root();
    let mut snapshot_store =
        repo.local_snapshot_operation_store::<SNAPSHOT_BINARY_DB_WRITE_LAYOUT>(&workspace_root)?;
    if current_worktree_metadata(repo)?.is_some() {
        let (binding, local) = current_worktree_snapshot_binding(repo)?;
        if !local {
            return create_remote_snapshot_with_parent(repo, message, parent_snapshot_id, false);
        }
        if local {
            snapshot_store =
                snapshot_store.with_workflow_binding(binding, repo.id_namespace_prefix());
        }
    }
    set_local_line_head(repo, &line_name, Some(parent_snapshot_id))?;
    let created = snapshot_store.create_snapshot(
        &repo.repo_name(),
        &line_name,
        Some(message),
        repo.is_worktree(),
    );
    let snapshot = match created {
        Ok(snapshot) => snapshot,
        Err(err) => {
            set_local_line_head(repo, &line_name, previous_head_snapshot_id.as_deref())?;
            return Err(err);
        }
    };
    Ok(snapshot)
}

#[cfg(test)]
mod selected_binary_line_tests {
    use super::*;
    use ait_core::line_store::LineStore;
    use ait_core::local_snapshot::{LocalSnapshotReadStore, LocalSnapshotWriteStore};
    use std::fs;
    use std::path::Path;
    use tempfile::TempDir;

    fn write_file(path: &Path, content: &str) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create parent");
        }
        fs::write(path, content).expect("write file");
    }

    fn binary_snapshot_repo() -> (TempDir, RepoRuntime) {
        let temp = TempDir::new().expect("repo tempdir");
        let root = temp.path();
        fs::create_dir_all(root.join(".ait")).expect("create .ait");
        write_file(
            &root.join(".ait/config.json"),
            r#"{"repo_name":"fixture-ait","default_line":"main","snapshot_binary_db_storage":"binary"}"#,
        );
        let repo = RepoRuntime::discover_from_path(root).expect("discover runtime");
        repo.binary_db_stores::<SNAPSHOT_BINARY_DB_WRITE_LAYOUT>()
            .lines()
            .create_line("main", None, "2026-07-08T00:00:00Z")
            .expect("create Binary DB line");
        (temp, repo)
    }

    #[cfg(unix)]
    fn authoritative_rebase_fixture() -> (
        TempDir,
        RepoRuntime,
        RepoRuntime,
        String,
        String,
        String,
        String,
    ) {
        let (temp, root_repo) = binary_snapshot_repo();
        let root = root_repo.workspace_root();
        let snapshot_store = root_repo
            .local_snapshot_operation_store::<SNAPSHOT_BINARY_DB_WRITE_LAYOUT>(&root)
            .expect("root snapshot store");

        write_file(&root.join("base.txt"), "base\n");
        let base = snapshot_store
            .create_snapshot("fixture-ait", "main", Some("base"), false)
            .expect("base snapshot");
        let base_id = required_string_field(&base, "snapshot_id").expect("base id");

        write_file(&root.join("remote.txt"), "remote authority\n");
        let remote = snapshot_store
            .create_snapshot("fixture-ait", "main", Some("remote target"), false)
            .expect("remote target snapshot");
        let remote_id = required_string_field(&remote, "snapshot_id").expect("remote id");

        root_repo
            .binary_db_stores::<SNAPSHOT_BINARY_DB_WRITE_LAYOUT>()
            .lines()
            .set_line_head("main", Some(&base_id), "2026-07-08T00:00:01Z")
            .expect("reset local main");
        fs::remove_file(root.join("remote.txt")).expect("remove remote-only file");
        write_file(&root.join("local.txt"), "local authority\n");
        let local = snapshot_store
            .create_snapshot("fixture-ait", "main", Some("local target"), false)
            .expect("local target snapshot");
        let local_id = required_string_field(&local, "snapshot_id").expect("local id");

        let task_store = root_repo.task_store().unwrap();
        let task = ait_core::task_store::TaskStore::create_task(
            &task_store,
            "fixture-ait",
            "Rebase",
            "Rebase fixture",
            None,
            None,
            None,
            None,
        )
        .unwrap();
        let task_id = task["task_id"].as_str().unwrap();
        ait_core::change_store::ChangeStore::create_change(
            &task_store,
            task_id,
            "fixture-ait",
            "Rebase",
            "main",
            None,
            Some(&base_id),
        )
        .unwrap();
        let worktree_name = task_id.to_ascii_lowercase();
        let feature_line = format!("feature/{worktree_name}");
        root_repo
            .binary_db_stores::<SNAPSHOT_BINARY_DB_WRITE_LAYOUT>()
            .lines()
            .create_line(&feature_line, Some(&base_id), "2026-07-08T00:00:02Z")
            .expect("feature line");
        let worktree_root = root.join("managed").join(&worktree_name);
        fs::create_dir_all(&worktree_root).expect("worktree root");
        std::os::unix::fs::symlink(root.join(".ait"), worktree_root.join(".ait"))
            .expect("shared .ait");
        write_file(
            &worktree_root.join(".ait-worktree.json"),
            &json!({
                "repo_root": root,
                "workspace_root": worktree_root,
                "worktree_name": worktree_name,
                "current_line": feature_line,
                "materialized_snapshot_id": base_id,
            })
            .to_string(),
        );
        write_file(&worktree_root.join("base.txt"), "base\n");
        fs::create_dir_all(root.join(".ait/worktrees")).expect("worktree registry");
        write_file(
            &root.join(format!(".ait/worktrees/{worktree_name}.json")),
            &json!({
                "name": worktree_name,
                "path": worktree_root,
                "repo_root": root,
                "line_name": feature_line,
                "bound_task_id": task_id,
                "bound_change_id": "C-01",
                "fork_snapshot_id": base_id,
                "forked_from_line": "main",
                "target_base_line": "main",
                "rebase_state": "idle",
                "rebase_conflict_paths": [],
                "created_at": "2026-07-08T00:00:02Z",
            })
            .to_string(),
        );
        let worktree_repo =
            RepoRuntime::discover_from_path(&worktree_root).expect("worktree runtime");
        write_file(&worktree_root.join("feature.txt"), "feature\n");
        let feature = snapshot_create_in_current_workspace(&worktree_repo, Some("feature"))
            .expect("feature snapshot");
        let feature_id =
            required_string_field(&feature, "snapshot_id").expect("feature snapshot id");

        (
            temp,
            root_repo,
            worktree_repo,
            base_id,
            remote_id,
            local_id,
            feature_id,
        )
    }

    #[test]
    fn divergent_registered_fork_rewrites_equal_recovered_base_ancestry() {
        assert!(requires_same_base_ancestry_rewrite(
            Some("SNP-SIDE"),
            "SNP-MAIN",
            "SNP-FEATURE",
            "SNP-MAIN",
        ));
    }

    #[test]
    fn aligned_or_base_only_rebase_remains_a_noop() {
        assert!(!requires_same_base_ancestry_rewrite(
            Some("SNP-MAIN"),
            "SNP-MAIN",
            "SNP-FEATURE",
            "SNP-MAIN",
        ));
        assert!(!requires_same_base_ancestry_rewrite(
            Some("SNP-SIDE"),
            "SNP-MAIN",
            "SNP-MAIN",
            "SNP-MAIN",
        ));
        assert!(!requires_same_base_ancestry_rewrite(
            None,
            "SNP-MAIN",
            "SNP-FEATURE",
            "SNP-MAIN",
        ));
    }

    #[cfg(unix)]
    #[test]
    fn authoritative_target_rebase_ignores_divergent_local_line_and_applies_one_prepared_plan() {
        let (_temp, root_repo, worktree_repo, base_id, remote_id, local_id, feature_id) =
            authoritative_rebase_fixture();

        let metadata_before = fs::read(
            root_repo
                .workspace_root()
                .join(".ait/worktrees/lt-0001.json"),
        )
        .expect("metadata before missing target");
        let missing =
            prepare_worktree_rebase_to_snapshot(&worktree_repo, None, "main", "SNP-000000000000")
                .expect_err("missing authoritative target must fail closed");
        assert!(missing.contains("is not locally complete"), "{missing}");
        assert_eq!(
            fs::read(
                root_repo
                    .workspace_root()
                    .join(".ait/worktrees/lt-0001.json")
            )
            .expect("metadata after missing target"),
            metadata_before
        );

        let manual = prepare_worktree_rebase(&worktree_repo, None, Some("main"), false)
            .expect("manual local rebase preparation");
        assert_eq!(manual.new_base_snapshot_id, local_id);

        let prepared =
            prepare_worktree_rebase_to_snapshot(&worktree_repo, None, "main", &remote_id)
                .expect("authoritative remote rebase preparation");
        assert_eq!(prepared.old_base_snapshot_id, base_id);
        assert_eq!(prepared.old_head_snapshot_id, feature_id);
        assert_eq!(prepared.new_base_snapshot_id, remote_id);

        let applied = apply_prepared_worktree_rebase(&worktree_repo, prepared)
            .expect("apply authoritative prepared rebase");
        assert_eq!(applied["rebase"]["status"], json!("applied"));
        let rebased_id = required_string_field(&applied["rebase"], "new_head_snapshot_id")
            .expect("rebased head");
        assert_eq!(
            root_repo
                .binary_db_stores::<SNAPSHOT_BINARY_DB_WRITE_LAYOUT>()
                .lines()
                .line_by_name("main")
                .expect("read local main")
                .expect("local main")
                .head_snapshot_id
                .as_deref(),
            Some(local_id.as_str()),
        );
        let rebased = snapshot_show(&worktree_repo, &rebased_id).expect("rebased snapshot");
        assert_eq!(rebased["parent_snapshot_id"], json!(remote_id));
        let paths = worktree_repo
            .local_snapshot_operation_store::<SNAPSHOT_BINARY_DB_WRITE_LAYOUT>(
                &worktree_repo.workspace_root(),
            )
            .expect("rebased snapshot store")
            .snapshot_tree_file_rows(Some(&rebased_id))
            .expect("rebased files")
            .into_iter()
            .map(|row| row.path)
            .collect::<BTreeSet<_>>();
        assert_eq!(
            paths,
            BTreeSet::from([
                "base.txt".to_string(),
                "feature.txt".to_string(),
                "remote.txt".to_string(),
            ])
        );
    }

    #[test]
    fn create_snapshot_with_parent_uses_selected_binary_line_head_override() {
        let (_temp, repo) = binary_snapshot_repo();
        let root = repo.workspace_root();
        let snapshot_store = repo
            .local_snapshot_operation_store::<SNAPSHOT_BINARY_DB_WRITE_LAYOUT>(&root)
            .expect("selected snapshot store");

        write_file(&root.join("file.txt"), "first\n");
        let first = snapshot_store
            .create_snapshot("fixture-ait", "main", Some("first"), false)
            .expect("create first Binary DB snapshot");
        let first_id = required_string_field(&first, "snapshot_id").expect("first snapshot id");

        write_file(&root.join("file.txt"), "second\n");
        let second = snapshot_store
            .create_snapshot("fixture-ait", "main", Some("second"), false)
            .expect("create second Binary DB snapshot");
        let second_id = required_string_field(&second, "snapshot_id").expect("second snapshot id");
        assert_eq!(
            repo.binary_db_stores::<SNAPSHOT_BINARY_DB_WRITE_LAYOUT>()
                .lines()
                .line_by_name("main")
                .expect("read Binary DB line")
                .expect("Binary DB line exists")
                .head_snapshot_id
                .as_deref(),
            Some(second_id.as_str())
        );

        write_file(&root.join("file.txt"), "rebased\n");
        let rebased = create_snapshot_with_parent(&repo, "rebased", &first_id)
            .expect("create rebase snapshot");
        let rebased_id =
            required_string_field(&rebased, "snapshot_id").expect("rebased snapshot id");

        assert_eq!(rebased["parent_snapshot_id"], first_id);
        assert_ne!(rebased_id, second_id);
        let read_back = snapshot_store
            .get_snapshot(&rebased_id)
            .expect("read rebased Binary DB snapshot");
        assert_eq!(read_back["parent_snapshot_id"], first_id);
        assert_eq!(
            repo.binary_db_stores::<SNAPSHOT_BINARY_DB_WRITE_LAYOUT>()
                .lines()
                .line_by_name("main")
                .expect("read Binary DB line")
                .expect("Binary DB line exists")
                .head_snapshot_id
                .as_deref(),
            Some(rebased_id.as_str())
        );
    }
}
