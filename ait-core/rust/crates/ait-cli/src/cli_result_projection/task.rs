//! Public terminal-phase summaries, separate from native recovery authority.
use ait_core::json_support::JsonValue;

fn remove(value: &mut JsonValue, names: &[&str]) {
    if let Some(object) = value.as_object_mut() {
        for name in names {
            object.remove(*name);
        }
    }
}

fn succeeded(value: &JsonValue) -> bool {
    value.get("error").is_none_or(JsonValue::is_null)
        && matches!(
            value["status"].as_str(),
            Some(
                "complete"
                    | "completed"
                    | "refreshed"
                    | "restored"
                    | "synced"
                    | "in_sync"
                    | "removed"
                    | "archived"
                    | "succeeded"
                    | "ok"
            )
        )
}

fn compact_hooks(value: &mut JsonValue) {
    for field in ["hooks", "results"] {
        if let Some(hooks) = value.get_mut(field).and_then(JsonValue::as_array_mut) {
            for hook in hooks {
                if succeeded(hook) {
                    // Successful child output already went to structured stderr.
                    // Failed/spawn-failed hooks retain argv, cwd and diagnostics.
                    remove(hook, &["stdout_tail", "stderr_tail", "run", "cwd"]);
                }
            }
        }
    }
    if succeeded(value) {
        remove(value, &["detail", "repo_root", "source", "serialized"]);
    }
}

fn compact_sync(value: &mut JsonValue) {
    if !succeeded(value) {
        return;
    }
    remove(
        value,
        &[
            "adoptions",
            "artifact_results",
            "publish_results",
            "target",
            "scope",
            "mode",
        ],
    );
    if let Some(rows) = value["results"].as_array_mut() {
        for row in rows {
            // The owning closeout already identifies the artifact and Plan.
            remove(
                row,
                &["artifact_path", "artifact_selector", "local_plan_ref"],
            );
        }
    }
}

pub(super) fn compact_automatic_reconciliation(phase: &mut JsonValue) {
    if succeeded(phase) {
        // Keep findings/actions, mutations, counts, limits and continuation.
        remove(
            phase,
            &[
                "contract",
                "sources",
                "inventory",
                "inventory_digest",
                "initial_inventory_digest",
                "lease",
                "summary_cache",
                "cooperative_budget",
                "automatic_trigger",
                "captured_at",
                "repo_name",
                "task_filter",
            ],
        );
    }
}

pub(super) fn compact_admission(data: &mut JsonValue) {
    remove(data, &["phase_timings_ms"]);
    if let Some(seed) = data.pointer_mut("/worktree/main_seed") {
        if succeeded(seed) {
            // Seed identity and location remain useful admission facts.
            remove(seed, &["phase_timings_ms"]);
        }
    }
}

pub(super) fn compact_finish(data: &mut JsonValue) {
    // These constants describe implementation policy, not this operation's result.
    remove(data, &["task_finish_contract", "phase_timings_ms"]);
    let phases = [
        ("local_sync", "local_branch_sync"),
        ("main_seed_sync", "main_seed_sync"),
        ("bound_worktree_cleanup", "bound_worktree_cleanup"),
        ("atomic_task_finish", "atomic_task_finish"),
    ]
    .map(|(child, root)| (child, data.get(root).cloned()));
    if let Some(actions) = data
        .get_mut("applied_actions")
        .and_then(JsonValue::as_array_mut)
    {
        for action in actions {
            if let Some(result) = action.get_mut("result") {
                for (field, root) in &phases {
                    if root.is_some() && result.get(*field) == root.as_ref() {
                        remove(result, &[*field]);
                    }
                }
            }
        }
    }
    let local_finish = data.get("local_finish").cloned();
    let finish = data.get("finish").cloned();
    if data.get("task").is_some() {
        let task = &mut data["task"];
        if task.get("local_finish") == local_finish.as_ref() {
            remove(task, &["local_finish"]);
        }
        if finish.is_some() && task.get("successful_finish") == finish.as_ref() {
            remove(task, &["successful_finish"]);
        }
        remove(
            task,
            &[
                "title",
                "intent",
                "task_seq",
                "created_at",
                "updated_at",
                "closed_at",
                "plan_linked_at",
            ],
        );
    }
    if data["change"].is_null() && data["change_id"].is_null() && data["change_ref"].is_null() {
        remove(data, &["change"]);
        for key in ["change_id", "change_ref", "change_status"] {
            if data[key].is_null() {
                remove(data, &[key]);
            }
        }
    }
    let seed = data.get("main_seed_sync").cloned();
    if let Some(restore) = data.get_mut("repo_root_restore") {
        if succeeded(restore) {
            if restore.get("main_seed_sync") == seed.as_ref() {
                remove(restore, &["main_seed_sync"]);
            }
            let paths = restore.get("landed_diff_paths").cloned();
            if let Some(plan) = restore.get_mut("plan") {
                // Retain write/remove/unchanged counts and distinct path sets.
                // Drop only path inventories proved identical to the result.
                for field in [
                    "requested_paths",
                    "write_paths",
                    "remove_paths",
                    "unchanged_paths",
                ] {
                    if paths.is_some() && plan.get(field) == paths.as_ref() {
                        remove(plan, &[field]);
                    }
                }
            }
        }
    }
    if let Some(seed) = data.get_mut("main_seed_sync") {
        if succeeded(seed) {
            remove(
                seed,
                &[
                    "phase_timings_ms",
                    "name",
                    "path",
                    "root_source",
                    "seed_refreshed_at",
                    "copy_strategy",
                    "refresh_strategy",
                    "fallback_reason",
                    "fallback_used",
                ],
            );
        }
    }
    for field in ["pre_finish_hooks", "post_finish_hooks"] {
        if let Some(hooks) = data.get_mut(field) {
            compact_hooks(hooks);
        }
    }
    if let Some(closeout) = data.get_mut("plan_checklist_closeout") {
        if succeeded(closeout) {
            if let Some(sync) = closeout.get_mut("sync") {
                compact_sync(sync);
            }
            if let Some(retention) = closeout.get_mut("retention") {
                if succeeded(retention) || retention["status"] == "pruned" {
                    // Preserve removed paths/counts; nested Plan sync wrappers repeat them.
                    remove(retention, &["syncs"]);
                }
            }
        }
    }
    if let Some(cleanup) = data.get_mut("bound_worktree_cleanup") {
        if succeeded(cleanup) {
            if let Some(cache) = cleanup
                .get_mut("worktree")
                .and_then(|w| w.get_mut("cargo_build_cache_cleanup"))
            {
                if succeeded(cache) {
                    remove(cache, &["path", "target_path"]);
                }
            }
        }
    }
    if let Some(handoff) = data.get_mut("team_handoff") {
        if handoff["delivery_state"] == "complete" {
            remove(handoff, &["coordinator"]);
        }
    }
}
