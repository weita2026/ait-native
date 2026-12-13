use super::*;
use ait_core::binary_db::{BinaryDbCommandLockSet, BinaryDbCommandScope, StorePath};

pub fn worktree_cleanup_candidates(
    repo: &RepoRuntime,
    older_than: Option<&str>,
    cleanup_policy: Option<&str>,
    include_protected: bool,
    allow_manual_only: bool,
) -> Result<JsonValue, String> {
    let normalized_policy = normalize_worktree_cleanup_policy(cleanup_policy, None)?;
    let (_, older_than_label) = normalize_worktree_older_than(older_than)?;
    let rows = worktree_list(repo, false)?
        .as_array()
        .cloned()
        .unwrap_or_default();
    let mut candidates = Vec::new();
    let mut protected = Vec::new();
    let mut stale_rows = Vec::new();
    let mut inspected_count = 0_i64;
    let mut protected_count = 0_i64;

    for row in rows {
        let Some(_row_obj) = row.as_object() else {
            continue;
        };
        let Some(name) = string_field(&row, "name") else {
            continue;
        };
        let refreshed = worktree_get(repo, Some(&name), true)?;
        let Some(refreshed_obj) = refreshed.as_object() else {
            continue;
        };
        if normalized_policy.as_deref().is_some()
            && string_field(&refreshed, "cleanup_policy").as_deref() != normalized_policy.as_deref()
        {
            continue;
        }
        inspected_count += 1;
        let decision = worktree_cleanup_decision(
            repo,
            refreshed_obj,
            string_field(&refreshed, "workspace_status")
                .unwrap_or_else(|| "missing".to_string())
                .as_str(),
            refreshed
                .get("is_current")
                .and_then(JsonValue::as_bool)
                .unwrap_or(false),
            Some(&older_than_label),
            allow_manual_only,
        )?;
        let mut enriched = refreshed_obj.clone();
        for (key, value) in decision {
            enriched.insert(key, value);
        }
        let enriched_value = JsonValue::Object(enriched.clone());
        match string_field(&JsonValue::Object(enriched.clone()), "cleanup_class").as_deref() {
            Some("stale") => stale_rows.push(JsonValue::Object(enriched)),
            Some("safe_auto_remove" | "safe_cleanup_candidate")
                if enriched_value
                    .get("cleanup_candidate")
                    .and_then(JsonValue::as_bool)
                    .unwrap_or(false) =>
            {
                candidates.push(JsonValue::Object(enriched));
            }
            Some("protected") => {
                protected_count += 1;
                if include_protected {
                    protected.push(JsonValue::Object(enriched));
                }
            }
            _ => {}
        }
    }

    candidates.sort_by(|left, right| {
        cleanup_candidate_sort_key(left).cmp(&cleanup_candidate_sort_key(right))
    });
    protected.sort_by(|left, right| {
        (
            string_field(left, "protected_reason").unwrap_or_default(),
            string_field(left, "name").unwrap_or_default(),
        )
            .cmp(&(
                string_field(right, "protected_reason").unwrap_or_default(),
                string_field(right, "name").unwrap_or_default(),
            ))
    });
    stale_rows.sort_by(|left, right| {
        (
            string_field(left, "workspace_status").unwrap_or_default(),
            string_field(left, "name").unwrap_or_default(),
        )
            .cmp(&(
                string_field(right, "workspace_status").unwrap_or_default(),
                string_field(right, "name").unwrap_or_default(),
            ))
    });

    Ok(json!({
        "older_than": older_than_label,
        "cleanup_policy": normalized_policy,
        "include_protected": include_protected,
        "allow_manual_only": allow_manual_only,
        "inspected_count": inspected_count,
        "candidate_count": candidates.len(),
        "protected_count": protected_count,
        "stale_count": stale_rows.len(),
        "candidates": candidates,
        "protected": if include_protected { protected } else { Vec::new() },
        "stale_rows": stale_rows,
    }))
}

pub fn worktree_cleanup(
    repo: &RepoRuntime,
    older_than: Option<&str>,
    cleanup_policy: Option<&str>,
    allow_manual_only: bool,
    limit: Option<usize>,
    dry_run: bool,
) -> Result<JsonValue, String> {
    let payload =
        worktree_cleanup_candidates(repo, older_than, cleanup_policy, false, allow_manual_only)?;
    let candidates = payload
        .get("candidates")
        .and_then(JsonValue::as_array)
        .cloned()
        .unwrap_or_default();
    let selected = match limit {
        Some(value) => candidates.into_iter().take(value).collect::<Vec<_>>(),
        None => candidates,
    };
    let planned_rows = selected
        .iter()
        .map(|row| {
            json!({
                "name": string_field(row, "name"),
                "path": string_field(row, "path"),
                "current_line": string_field(row, "current_line")
                    .or_else(|| string_field(row, "registered_line_name")),
                "cleanup_class": string_field(row, "cleanup_class"),
                "cleanup_policy": string_field(row, "cleanup_policy"),
                "cleanup_reason": string_field(row, "cleanup_reason"),
                "deleted_path": true,
                "force": row.get("force_remove_dirty").and_then(JsonValue::as_bool).unwrap_or(false),
            })
        })
        .collect::<Vec<_>>();
    if dry_run {
        return Ok(json!({
            "dry_run": true,
            "older_than": payload.get("older_than").cloned().unwrap_or(JsonValue::Null),
            "cleanup_policy": payload.get("cleanup_policy").cloned().unwrap_or(JsonValue::Null),
            "allow_manual_only": allow_manual_only,
            "candidate_count": payload.get("candidate_count").and_then(JsonValue::as_i64).unwrap_or(0),
            "planned_count": planned_rows.len(),
            "planned_rows": planned_rows,
            "removed_count": 0,
            "removed_rows": [],
        }));
    }
    let mut removed_rows = Vec::new();
    for row in selected {
        let name = required_string_field(&row, "name")?;
        let force = row
            .get("force_remove_dirty")
            .and_then(JsonValue::as_bool)
            .unwrap_or(false);
        removed_rows.push(remove_one_worktree(repo, &name, true, force)?);
    }
    Ok(json!({
        "dry_run": false,
        "older_than": payload.get("older_than").cloned().unwrap_or(JsonValue::Null),
        "cleanup_policy": payload.get("cleanup_policy").cloned().unwrap_or(JsonValue::Null),
        "allow_manual_only": allow_manual_only,
        "candidate_count": payload.get("candidate_count").and_then(JsonValue::as_i64).unwrap_or(0),
        "planned_count": planned_rows.len(),
        "planned_rows": planned_rows,
        "removed_count": removed_rows.len(),
        "removed_rows": removed_rows,
    }))
}

pub fn worktree_prune_stale(repo: &RepoRuntime, dry_run: bool) -> Result<JsonValue, String> {
    let rows = worktree_list(repo, true)?
        .as_array()
        .cloned()
        .unwrap_or_default();
    let mut pruned_rows = Vec::new();
    let mut live_count = 0_i64;
    for row in rows {
        let status = string_field(&row, "workspace_status").unwrap_or_default();
        if matches!(status.as_str(), "missing" | "detached") {
            pruned_rows.push(row);
        } else {
            live_count += 1;
        }
    }
    if !dry_run {
        for row in &pruned_rows {
            if let Some(name) = string_field(row, "name") {
                let _ = remove_one_worktree(repo, &name, false, false)?;
            }
        }
    }
    Ok(json!({
        "dry_run": dry_run,
        "pruned_count": pruned_rows.len(),
        "remaining_count": if dry_run { live_count + pruned_rows.len() as i64 } else { live_count },
        "pruned_rows": pruned_rows,
    }))
}

pub fn worktree_remove(
    repo: &RepoRuntime,
    names: &[String],
    all_stale: bool,
    delete_path: bool,
    force: bool,
    dry_run: bool,
) -> Result<JsonValue, String> {
    if all_stale {
        return worktree_prune_stale(repo, dry_run);
    }
    if names.is_empty() {
        return Err("Provide at least one worktree name.".to_string());
    }
    let mut ordered = Vec::new();
    let mut seen = BTreeSet::new();
    for raw in names {
        let normalized = normalize_worktree_name(raw)?;
        if seen.insert(normalized.clone()) {
            ordered.push(normalized);
        }
    }
    for name in &ordered {
        guard_no_active_line_merge(repo, Some(name), "removing the worktree")?;
    }
    let removals = ordered
        .iter()
        .map(|name| preflight_worktree_removal(repo, name, force))
        .collect::<Result<Vec<_>, _>>()?;
    let planned_rows = removals
        .iter()
        .map(|removal| {
            json!({
                "name": string_field(removal, "name"),
                "path": string_field(removal, "path"),
                "workspace_status": string_field(removal, "workspace_status"),
                "deleted_path": delete_path,
            })
        })
        .collect::<Vec<_>>();
    if dry_run {
        return Ok(json!({
            "dry_run": true,
            "planned_count": planned_rows.len(),
            "planned_rows": planned_rows,
            "removed_count": 0,
            "removed_rows": [],
        }));
    }
    let removed_rows = ordered
        .iter()
        .map(|name| remove_one_worktree(repo, name, delete_path, force))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(json!({
        "dry_run": false,
        "planned_count": planned_rows.len(),
        "planned_rows": planned_rows,
        "removed_count": removed_rows.len(),
        "removed_rows": removed_rows,
    }))
}

pub(in crate::primitives) fn worktree_cleanup_reason(
    creation_kind: &str,
    cleanup_policy: &str,
    older_than_label: &str,
) -> String {
    match cleanup_policy {
        "after_idle" => {
            let noun = if matches!(creation_kind, "bootstrap_helper" | "land_helper") {
                "helper worktree"
            } else {
                "worktree"
            };
            format!("clean {noun} idle for {older_than_label}")
        }
        "after_task_complete" => {
            "clean task-complete worktree eligible for explicit cleanup".to_string()
        }
        "after_remote_land" => {
            "clean task-bound worktree eligible for auto-remove after remote finish".to_string()
        }
        _ => format!("cleanup policy {cleanup_policy}"),
    }
}

pub(in crate::primitives) fn worktree_cleanup_decision(
    repo: &RepoRuntime,
    payload: &JsonMap<String, JsonValue>,
    status_label: &str,
    is_current: bool,
    older_than: Option<&str>,
    allow_manual_only: bool,
) -> Result<JsonMap<String, JsonValue>, String> {
    let metadata = worktree_metadata_with_defaults(payload);
    let creation_kind =
        metadata_string(&metadata, "creation_kind").unwrap_or_else(|| "manual_add".to_string());
    let cleanup_policy =
        metadata_string(&metadata, "cleanup_policy").unwrap_or_else(|| "manual_only".to_string());
    let last_used_at = metadata_string(&metadata, "last_used_at");
    let (older_than_delta, older_than_label) = normalize_worktree_older_than(older_than)?;
    let bound_task_id = metadata_string(&metadata, "bound_task_id");
    let bound_change_id = metadata_string(&metadata, "bound_change_id");
    let mut binding_summary = JsonMap::from_iter([
        ("active_root_binding".to_string(), JsonValue::Bool(false)),
        (
            "task_id".to_string(),
            bound_task_id
                .clone()
                .map(JsonValue::String)
                .unwrap_or(JsonValue::Null),
        ),
        ("task_status".to_string(), JsonValue::Null),
        (
            "change_id".to_string(),
            bound_change_id
                .clone()
                .map(JsonValue::String)
                .unwrap_or(JsonValue::Null),
        ),
        ("change_status".to_string(), JsonValue::Null),
    ]);

    if status_label == "missing" {
        return Ok(JsonMap::from_iter([
            (
                "creation_kind".to_string(),
                JsonValue::String(creation_kind),
            ),
            (
                "cleanup_policy".to_string(),
                JsonValue::String(cleanup_policy),
            ),
            (
                "last_used_at".to_string(),
                last_used_at
                    .clone()
                    .map(JsonValue::String)
                    .unwrap_or(JsonValue::Null),
            ),
            (
                "cleanup_class".to_string(),
                JsonValue::String("stale".to_string()),
            ),
            ("cleanup_candidate".to_string(), JsonValue::Bool(false)),
            (
                "cleanup_reason".to_string(),
                JsonValue::String("missing worktree path".to_string()),
            ),
            ("protected_reason".to_string(), JsonValue::Null),
            (
                "manual_review_candidate".to_string(),
                JsonValue::Bool(false),
            ),
            ("manual_review_reason".to_string(), JsonValue::Null),
            ("force_remove_dirty".to_string(), JsonValue::Bool(false)),
            (
                "older_than".to_string(),
                JsonValue::String(older_than_label),
            ),
            (
                "binding_summary".to_string(),
                JsonValue::Object(binding_summary),
            ),
        ]));
    }
    if status_label == "detached" {
        return Ok(JsonMap::from_iter([
            (
                "creation_kind".to_string(),
                JsonValue::String(creation_kind),
            ),
            (
                "cleanup_policy".to_string(),
                JsonValue::String(cleanup_policy),
            ),
            (
                "last_used_at".to_string(),
                last_used_at
                    .clone()
                    .map(JsonValue::String)
                    .unwrap_or(JsonValue::Null),
            ),
            (
                "cleanup_class".to_string(),
                JsonValue::String("stale".to_string()),
            ),
            ("cleanup_candidate".to_string(), JsonValue::Bool(false)),
            (
                "cleanup_reason".to_string(),
                JsonValue::String("detached worktree layout".to_string()),
            ),
            ("protected_reason".to_string(), JsonValue::Null),
            (
                "manual_review_candidate".to_string(),
                JsonValue::Bool(false),
            ),
            ("manual_review_reason".to_string(), JsonValue::Null),
            ("force_remove_dirty".to_string(), JsonValue::Bool(false)),
            (
                "older_than".to_string(),
                JsonValue::String(older_than_label),
            ),
            (
                "binding_summary".to_string(),
                JsonValue::Object(binding_summary),
            ),
        ]));
    }

    let worktree_name = normalize_worktree_name(
        metadata_string(&metadata, "name")
            .as_deref()
            .unwrap_or("worktree"),
    )?;
    let active_root_binding =
        active_root_worktree_binding_name(repo) == Some(worktree_name.clone());
    let task_status = metadata_string(&metadata, "bound_task_status");
    let change_status = metadata_string(&metadata, "bound_change_status");
    binding_summary.insert(
        "active_root_binding".to_string(),
        JsonValue::Bool(active_root_binding),
    );
    binding_summary.insert(
        "task_status".to_string(),
        task_status
            .clone()
            .map(JsonValue::String)
            .unwrap_or(JsonValue::Null),
    );
    binding_summary.insert(
        "change_status".to_string(),
        change_status
            .clone()
            .map(JsonValue::String)
            .unwrap_or(JsonValue::Null),
    );

    let task_closed = matches!(
        task_status.as_deref(),
        Some("completed" | "abandoned" | "later_promotion_excluded" | "canceled")
    );
    let change_closed = matches!(change_status.as_deref(), Some("landed" | "archived"));
    let active_task_binding = bound_task_id.is_some() && !task_closed;
    let active_change_binding = bound_change_id.is_some() && !change_closed;
    let closed_task_cleanup_candidate = bound_task_id.is_some()
        && matches!(
            task_status.as_deref(),
            Some("abandoned" | "canceled" | "later_promotion_excluded")
        );

    let clean = payload.get("clean").and_then(JsonValue::as_bool);
    let mut protected_reason = None::<String>;
    let mut manual_review_candidate = false;
    let mut manual_review_reason = None::<String>;
    let mut force_remove_dirty = false;
    if is_current {
        protected_reason = Some("current worktree".to_string());
    } else if clean.is_none() {
        protected_reason = Some("workspace status not verified".to_string());
    } else if closed_task_cleanup_candidate {
        force_remove_dirty = clean == Some(false);
    } else if active_root_binding {
        protected_reason = Some("active root-worktree binding target".to_string());
    } else if clean == Some(false) {
        protected_reason = Some("dirty worktree".to_string());
    } else if active_task_binding {
        protected_reason = Some("active task-bound worktree".to_string());
    } else if active_change_binding && !closed_task_cleanup_candidate {
        protected_reason = Some("active change-bound worktree".to_string());
    } else if cleanup_policy == "manual_only" {
        manual_review_candidate = true;
        manual_review_reason =
            Some("clean manual worktree requires explicit manual-only cleanup opt-in".to_string());
        if !allow_manual_only {
            protected_reason = Some("cleanup policy manual_only".to_string());
        }
    } else if cleanup_policy == "never" {
        protected_reason = Some("cleanup policy never".to_string());
    }

    let mut cleanup_class = "protected".to_string();
    let mut cleanup_candidate = false;
    let mut cleanup_reason = None::<String>;
    if protected_reason.is_none() {
        let idle_long_enough =
            Utc::now() - coerce_worktree_datetime(last_used_at.as_deref()) >= older_than_delta;
        if closed_task_cleanup_candidate {
            cleanup_class = "safe_auto_remove".to_string();
            cleanup_candidate = true;
            cleanup_reason = Some(
                if task_status.as_deref() == Some("later_promotion_excluded") {
                    "later-promotion-excluded task-bound worktree eligible for auto-remove"
                        .to_string()
                } else {
                    "abandoned task-bound worktree eligible for auto-remove".to_string()
                },
            );
        } else if cleanup_policy == "after_idle" {
            if idle_long_enough {
                cleanup_class = "safe_cleanup_candidate".to_string();
                cleanup_candidate = true;
                cleanup_reason = Some(worktree_cleanup_reason(
                    &creation_kind,
                    &cleanup_policy,
                    &older_than_label,
                ));
            } else {
                protected_reason = Some(format!("idle threshold {older_than_label} not reached"));
            }
        } else if cleanup_policy == "after_task_complete" {
            if bound_task_id.is_none() {
                protected_reason = Some(
                    "cleanup policy after_task_complete requires task-bound worktree".to_string(),
                );
            } else if task_closed && (bound_change_id.is_none() || change_closed) {
                cleanup_class = "safe_cleanup_candidate".to_string();
                cleanup_candidate = true;
                cleanup_reason = Some(worktree_cleanup_reason(
                    &creation_kind,
                    &cleanup_policy,
                    &older_than_label,
                ));
            } else {
                protected_reason = Some("task completion cleanup is not ready yet".to_string());
            }
        } else if cleanup_policy == "after_remote_land" {
            if creation_kind != "task_auto_created"
                && !metadata
                    .get("auto_created_for_task")
                    .and_then(JsonValue::as_bool)
                    .unwrap_or(false)
            {
                protected_reason = Some(
                    "cleanup policy after_remote_land only applies to auto-created task worktrees"
                        .to_string(),
                );
            } else if bound_task_id.is_some()
                && task_closed
                && (bound_change_id.is_none() || change_closed)
            {
                cleanup_class = "safe_auto_remove".to_string();
                cleanup_candidate = true;
                cleanup_reason = Some(worktree_cleanup_reason(
                    &creation_kind,
                    &cleanup_policy,
                    &older_than_label,
                ));
            } else {
                protected_reason = Some("waiting for remote finish cleanup event".to_string());
            }
        } else if cleanup_policy == "manual_only" && allow_manual_only {
            cleanup_class = "safe_cleanup_candidate".to_string();
            cleanup_candidate = true;
            cleanup_reason =
                Some("clean manual worktree selected for explicit manual-only cleanup".to_string());
        } else {
            protected_reason = Some(format!(
                "cleanup policy {cleanup_policy} is not a candidate path"
            ));
        }
    }

    Ok(JsonMap::from_iter([
        (
            "creation_kind".to_string(),
            JsonValue::String(creation_kind),
        ),
        (
            "cleanup_policy".to_string(),
            JsonValue::String(cleanup_policy),
        ),
        (
            "last_used_at".to_string(),
            last_used_at
                .map(JsonValue::String)
                .unwrap_or(JsonValue::Null),
        ),
        (
            "cleanup_class".to_string(),
            JsonValue::String(cleanup_class),
        ),
        (
            "cleanup_candidate".to_string(),
            JsonValue::Bool(cleanup_candidate),
        ),
        (
            "cleanup_reason".to_string(),
            cleanup_reason
                .map(JsonValue::String)
                .unwrap_or(JsonValue::Null),
        ),
        (
            "protected_reason".to_string(),
            protected_reason
                .map(JsonValue::String)
                .unwrap_or(JsonValue::Null),
        ),
        (
            "manual_review_candidate".to_string(),
            JsonValue::Bool(manual_review_candidate),
        ),
        (
            "manual_review_reason".to_string(),
            manual_review_reason
                .map(JsonValue::String)
                .unwrap_or(JsonValue::Null),
        ),
        (
            "force_remove_dirty".to_string(),
            JsonValue::Bool(force_remove_dirty),
        ),
        (
            "older_than".to_string(),
            JsonValue::String(older_than_label),
        ),
        (
            "binding_summary".to_string(),
            JsonValue::Object(binding_summary),
        ),
    ]))
}

pub(in crate::primitives) fn cleanup_candidate_sort_key(
    value: &JsonValue,
) -> (i32, DateTime<Utc>, String) {
    (
        if string_field(value, "cleanup_class").as_deref() == Some("safe_auto_remove") {
            0
        } else {
            1
        },
        coerce_worktree_datetime(string_field(value, "last_used_at").as_deref()),
        string_field(value, "name").unwrap_or_default(),
    )
}

pub(in crate::primitives) fn coerce_worktree_datetime(value: Option<&str>) -> DateTime<Utc> {
    let Some(text) = normalized_text(value) else {
        return DateTime::parse_from_rfc3339("1970-01-01T00:00:00+00:00")
            .map(|value| value.with_timezone(&Utc))
            .unwrap_or_else(|_| Utc::now());
    };
    DateTime::<FixedOffset>::parse_from_rfc3339(&text)
        .map(|value| value.with_timezone(&Utc))
        .unwrap_or_else(|_| {
            DateTime::parse_from_rfc3339("1970-01-01T00:00:00+00:00")
                .map(|value| value.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now())
        })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum WorktreeRemovalWorkspaceStatusPolicy {
    Inspect,
    SkipForAuthoritativeTaskFinish,
    SkipForAbandonedTask,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum WorktreeRemovalCwdPolicy {
    Preserve,
    ReleaseCliOwned,
}

fn read_worktree_removal_workspace_status(
    worktree_repo: &RepoRuntime,
) -> Result<JsonValue, String> {
    workspace_delta_payload(
        worktree_repo,
        local_branch_head_commit_id(worktree_repo, &worktree_repo.current_line_name()?)?.as_deref(),
        None,
    )
}

fn preflight_worktree_removal_with_status_reader<F>(
    repo: &RepoRuntime,
    name: &str,
    force: bool,
    workspace_status_policy: WorktreeRemovalWorkspaceStatusPolicy,
    read_workspace_status: F,
) -> Result<JsonValue, String>
where
    F: FnOnce(&RepoRuntime) -> Result<JsonValue, String>,
{
    if workspace_status_policy != WorktreeRemovalWorkspaceStatusPolicy::Inspect && !force {
        return Err(if workspace_status_policy
            == WorktreeRemovalWorkspaceStatusPolicy::SkipForAbandonedTask
        {
            "Abandoned Task worktree cleanup requires forced removal."
        } else {
            "Authoritative Task-finish worktree cleanup requires forced removal."
        }
        .to_string());
    }
    let worktree_name = resolve_runtime_worktree_name(repo, Some(name))?;
    let metadata = load_worktree_metadata(repo, &worktree_name)?;
    let worktree_path = required_path_field(&JsonValue::Object(metadata.clone()), "path")?;
    if repo.workspace_root().canonicalize().ok() == worktree_path.canonicalize().ok() {
        return Err("Cannot remove the current worktree from inside itself.".to_string());
    }
    let worktree_status = match workspace_status_policy {
        WorktreeRemovalWorkspaceStatusPolicy::Inspect => {
            match discover_worktree_repo(&worktree_path) {
                Some(worktree_repo) => Some(read_workspace_status(&worktree_repo)?),
                None => None,
            }
        }
        WorktreeRemovalWorkspaceStatusPolicy::SkipForAuthoritativeTaskFinish
        | WorktreeRemovalWorkspaceStatusPolicy::SkipForAbandonedTask => None,
    };
    if let Some(status) = worktree_status.as_ref() {
        if !status
            .get("clean")
            .and_then(JsonValue::as_bool)
            .unwrap_or(false)
            && !force
        {
            let sample = summarize_path_sample(&json_path_list(status.get("changed_paths")));
            return Err(format!(
                "Worktree {worktree_name} has unsaved changes: {sample}. Use --force to remove it."
            ));
        }
    }
    let mut removal = json!({
        "name": worktree_name,
        "path": worktree_path.to_string_lossy().to_string(),
        "metadata_path": worktree_registry_path(repo, &worktree_name).to_string_lossy().to_string(),
        "workspace_status": if workspace_status_policy != WorktreeRemovalWorkspaceStatusPolicy::Inspect {
            "not_evaluated"
        } else if worktree_status.as_ref().is_none_or(|value| value.get("clean").and_then(JsonValue::as_bool).unwrap_or(false)) {
            "clean"
        } else {
            "dirty"
        },
    });
    if workspace_status_policy != WorktreeRemovalWorkspaceStatusPolicy::Inspect {
        removal["workspace_status_evaluation"] = JsonValue::String("skipped".to_string());
        removal["workspace_status_reason"] =
            JsonValue::String(
                if workspace_status_policy
                    == WorktreeRemovalWorkspaceStatusPolicy::SkipForAbandonedTask
                {
                    "explicit_task_abandonment_is_authoritative"
                } else {
                    "ready_remote_task_land_is_authoritative"
                }
                .to_string(),
            );
        removal["workspace_read_scope"] =
            JsonValue::String("bound_worktree_metadata_only".to_string());
    }
    Ok(removal)
}

fn preflight_worktree_removal_with_policy(
    repo: &RepoRuntime,
    name: &str,
    force: bool,
    workspace_status_policy: WorktreeRemovalWorkspaceStatusPolicy,
) -> Result<JsonValue, String> {
    preflight_worktree_removal_with_status_reader(
        repo,
        name,
        force,
        workspace_status_policy,
        read_worktree_removal_workspace_status,
    )
}

pub(in crate::primitives) fn preflight_worktree_removal(
    repo: &RepoRuntime,
    name: &str,
    force: bool,
) -> Result<JsonValue, String> {
    preflight_worktree_removal_with_policy(
        repo,
        name,
        force,
        WorktreeRemovalWorkspaceStatusPolicy::Inspect,
    )
}

pub(in crate::primitives) fn remove_one_worktree_after_local_task_finish(
    repo: &RepoRuntime,
    name: &str,
) -> Result<JsonValue, String> {
    // A local receipt does not waive workspace inspection. CLI process
    // context is released independently, after that inspection and locking.
    // Admission readers finish without a workspace writer. Take configuration
    // before metadata retirement; administrative writers still fail fast.
    let mut configuration = crate::config_surface::begin_local_finish_cleanup_mutation(repo)?;
    remove_one_worktree_with_policy_observed(
        repo,
        name,
        true,
        false,
        (
            WorktreeRemovalWorkspaceStatusPolicy::Inspect,
            WorktreeRemovalCwdPolicy::ReleaseCliOwned,
        ),
        &mut configuration,
        |_| {},
    )
}

pub(in crate::primitives) fn remove_one_worktree(
    repo: &RepoRuntime,
    name: &str,
    delete_path: bool,
    force: bool,
) -> Result<JsonValue, String> {
    remove_one_worktree_with_policy(
        repo,
        name,
        delete_path,
        force,
        WorktreeRemovalWorkspaceStatusPolicy::Inspect,
        WorktreeRemovalCwdPolicy::Preserve,
    )
}

pub(in crate::primitives) fn remove_one_worktree_after_authoritative_task_finish(
    repo: &RepoRuntime,
    name: &str,
) -> Result<JsonValue, String> {
    remove_one_worktree_with_policy(
        repo,
        name,
        true,
        true,
        WorktreeRemovalWorkspaceStatusPolicy::SkipForAuthoritativeTaskFinish,
        WorktreeRemovalCwdPolicy::ReleaseCliOwned,
    )
}

pub(in crate::primitives) fn remove_one_worktree_after_task_abandon(
    repo: &RepoRuntime,
    name: &str,
    configuration: &mut crate::config_surface::RootConfigMutation,
) -> Result<JsonValue, String> {
    remove_one_worktree_with_policy_observed(
        repo,
        name,
        true,
        true,
        (
            WorktreeRemovalWorkspaceStatusPolicy::SkipForAbandonedTask,
            WorktreeRemovalCwdPolicy::Preserve,
        ),
        configuration,
        |_| {},
    )
}

fn copy_worktree_removal_workspace_evaluation(source: &JsonValue, target: &mut JsonValue) {
    let Some(target_obj) = target.as_object_mut() else {
        return;
    };
    for key in [
        "workspace_status_evaluation",
        "workspace_status_reason",
        "workspace_read_scope",
    ] {
        if let Some(value) = source.get(key) {
            target_obj.insert(key.to_string(), value.clone());
        }
    }
}

fn worktree_cargo_lock_paths(cache_path: &Path) -> Result<Vec<PathBuf>, String> {
    let mut paths = Vec::new();
    let root_lease = cache_path.join(".ait-ci-build-lease");
    if root_lease.is_file() {
        paths.push(root_lease);
    }
    let mut entries = fs::read_dir(cache_path)
        .map_err(|err| err.to_string())?
        .map(|entry| entry.map_err(|err| err.to_string()))
        .collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        if !entry.file_type().map_err(|err| err.to_string())?.is_dir() {
            continue;
        }
        for lock_name in [".cargo-build-lock", ".cargo-lock", ".cargo-artifact-lock"] {
            let candidate = entry.path().join(lock_name);
            if candidate.is_file() {
                paths.push(candidate);
            }
        }
    }
    paths.sort();
    paths.dedup();
    Ok(paths)
}

pub(in crate::primitives) fn cleanup_registered_worktree_cargo_build_dir(
    worktree_path: &Path,
    worktree_name: &str,
) -> Result<JsonValue, String> {
    let Some(_) = registered_worktree_cargo_build_dir(worktree_path, worktree_name) else {
        return Ok(json!({
            "status": "not_managed",
            "removed": false,
            "path": JsonValue::Null,
            "target_path": JsonValue::Null,
            "target_removed": false,
        }));
    };
    let target_path = registered_worktree_cargo_target_dir(worktree_path, worktree_name)
        .ok_or_else(|| {
            format!("Task Cargo target directory is not bound to worktree {worktree_name}.")
        })?;
    cleanup_worktree_cargo_dirs(
        worktree_name,
        task_worktree_cargo_build_dirs(worktree_path, worktree_name)?,
        target_path,
    )
}

fn worktree_lock_is_contended(error: &std::io::Error) -> bool {
    error.kind() == std::io::ErrorKind::WouldBlock
        || error
            .raw_os_error()
            .is_some_and(|code| Some(code) == fs2::lock_contended_error().raw_os_error())
}

fn cleanup_worktree_cargo_dirs(
    worktree_name: &str,
    cache_paths: Vec<PathBuf>,
    target_path: PathBuf,
) -> Result<JsonValue, String> {
    let cache_path_text = cache_paths
        .first()
        .ok_or("Task Cargo cache inventory is empty")?
        .to_string_lossy()
        .to_string();
    let target_path_text = target_path.to_string_lossy().to_string();
    let cache_paths = cache_paths
        .into_iter()
        .filter(|path| path_exists_or_directory_link(path))
        .collect::<Vec<_>>();
    let target_exists = path_exists_or_directory_link(&target_path);
    if cache_paths.is_empty() && !target_exists {
        return Ok(json!({
            "status": "absent",
            "removed": false,
            "path": cache_path_text,
            "target_path": target_path_text,
            "target_removed": false,
        }));
    }
    for path in cache_paths
        .iter()
        .chain(target_exists.then_some(&target_path))
    {
        let metadata = fs::symlink_metadata(path).map_err(|err| err.to_string())?;
        if metadata.file_type().is_symlink() || !metadata.is_dir() {
            return Err(format!(
                "Refusing to remove a Task Cargo cache/artifact that is not a physical directory: {}",
                path.display()
            ));
        }
    }

    let mut locks = Vec::new();
    let mut lock_paths = Vec::new();
    for path in &cache_paths {
        lock_paths.extend(worktree_cargo_lock_paths(path)?);
    }
    if target_exists {
        lock_paths.extend(worktree_cargo_lock_paths(&target_path)?);
    }
    lock_paths.sort();
    lock_paths.dedup();
    for lock_path in lock_paths {
        let file = match OpenOptions::new().read(true).write(true).open(&lock_path) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => {
                return Err(format!(
                    "Failed to inspect Task Cargo build-cache lock {}: {error}",
                    lock_path.display()
                ));
            }
        };
        match FileExt::try_lock_exclusive(&file) {
            Ok(()) => locks.push(file),
            Err(error) if worktree_lock_is_contended(&error) => {
                return Err(format!(
                    "Refusing to close Task worktree {worktree_name} while its Cargo target/build state is active through {}.",
                    lock_path.display()
                ));
            }
            Err(error) => {
                return Err(format!(
                    "Failed to lock Task Cargo target/build state for {} through {}: {error}",
                    worktree_name,
                    lock_path.display()
                ));
            }
        }
    }
    if target_exists {
        remove_tree_force(&target_path)?;
    }
    for path in &cache_paths {
        remove_tree_force(path)?;
    }
    drop(locks);
    Ok(json!({
        "status": "removed",
        "removed": true,
        "path": cache_path_text,
        "target_path": target_path_text,
        "target_removed": target_exists,
    }))
}

pub(in crate::primitives) fn finalize_promoted_worktree_registration(
    repo: &RepoRuntime,
    worktree_name: &str,
    original_path: &Path,
    promoted_path: &Path,
    cargo_build_cache_cleanup: JsonValue,
) -> Result<JsonValue, String> {
    let registry_path = worktree_registry_path(repo, worktree_name);
    if !registry_path.is_file() {
        return Ok(json!({
            "name": worktree_name,
            "path": original_path.to_string_lossy().to_string(),
            "promoted_path": promoted_path.to_string_lossy().to_string(),
            "status": "already_consumed",
            "removed": true,
            "deleted_path": false,
            "cargo_build_cache_cleanup": cargo_build_cache_cleanup,
        }));
    }
    let metadata = load_worktree_metadata(repo, worktree_name)?;
    let registered_path = required_path_field(&JsonValue::Object(metadata.clone()), "path")?;
    if resolve_path_strict_false(&registered_path) != resolve_path_strict_false(original_path) {
        return Err(format!(
            "Refusing to consume worktree registration {worktree_name}: registered path {} does not match promoted source {}.",
            registered_path.display(),
            original_path.display()
        ));
    }
    let alias_path = metadata_string(&metadata, "alias_path").map(PathBuf::from);
    if let Some(alias_path) = alias_path.as_ref() {
        if path_exists_or_directory_link(alias_path) {
            remove_path_entry(alias_path)?;
        }
    }
    fs::remove_file(&registry_path).map_err(|err| err.to_string())?;
    update_root_config(repo, |config| {
        if config.get("worktree_name").and_then(JsonValue::as_str) == Some(worktree_name) {
            config.remove("worktree_name");
        }
    })?;
    Ok(json!({
        "name": worktree_name,
        "path": original_path.to_string_lossy().to_string(),
        "promoted_path": promoted_path.to_string_lossy().to_string(),
        "alias_path": alias_path.map(|value| value.to_string_lossy().to_string()),
        "status": "promoted_and_consumed",
        "removed": true,
        "deleted_path": false,
        "cargo_build_cache_cleanup": cargo_build_cache_cleanup,
    }))
}

fn remove_one_worktree_with_policy(
    repo: &RepoRuntime,
    name: &str,
    delete_path: bool,
    force: bool,
    workspace_status_policy: WorktreeRemovalWorkspaceStatusPolicy,
    cwd_policy: WorktreeRemovalCwdPolicy,
) -> Result<JsonValue, String> {
    let mut configuration = crate::config_surface::begin_root_config_mutation(repo)?;
    remove_one_worktree_with_policy_observed(
        repo,
        name,
        delete_path,
        force,
        (workspace_status_policy, cwd_policy),
        &mut configuration,
        |_| {},
    )
}

fn worktree_cleanup_error(operation: &str, path: &Path, error: impl std::fmt::Display) -> String {
    #[cfg(all(windows, debug_assertions))]
    {
        use std::io::Write;
        // Observe the original failure while this process and its locks are
        // still alive. Diagnostics must not replace or retry that operation.
        let _ = writeln!(
            std::io::stderr().lock(),
            "worktree-cleanup-failure operation={operation:?} path={path:?} pid={} cwd={:?} error={error}",
            std::process::id(),
            std::env::current_dir()
        );
    }
    format!(
        "Worktree cleanup {operation} failed for {}: {error}",
        path.display()
    )
}

fn remove_one_worktree_with_policy_observed(
    repo: &RepoRuntime,
    name: &str,
    delete_path: bool,
    force: bool,
    (workspace_status_policy, cwd_policy): (
        WorktreeRemovalWorkspaceStatusPolicy,
        WorktreeRemovalCwdPolicy,
    ),
    configuration: &mut crate::config_surface::RootConfigMutation,
    mut observe_retirement: impl FnMut(bool),
) -> Result<JsonValue, String> {
    #[cfg(not(windows))]
    let _ = cwd_policy;
    let removal =
        preflight_worktree_removal_with_policy(repo, name, force, workspace_status_policy)?;
    let worktree_name = required_string_field(&removal, "name")?;
    let worktree_path = required_path_field(&removal, "path")?;
    let metadata = load_worktree_metadata(repo, &worktree_name)?;
    let alias_path = metadata_string(&metadata, "alias_path").map(PathBuf::from);
    let marker_path = worktree_path.join(WORKTREE_CONFIG_NAME);
    let ait_link = worktree_path.join(APP_DIR);
    let abandoned =
        workspace_status_policy == WorktreeRemovalWorkspaceStatusPolicy::SkipForAbandonedTask;
    if delete_path && !abandoned {
        guard_uncollected_markdown(repo, &worktree_path, "worktree removal")?;
    }
    let cargo_build_cache_cleanup = if delete_path {
        if abandoned {
            // Native owner/registration were verified by abandonment. This
            // also recovers after its last overlay/root entries disappeared.
            let (_, target) = task_worktree_cargo_dirs(repo, &worktree_name);
            cleanup_worktree_cargo_dirs(
                &worktree_name,
                task_worktree_cargo_build_dirs(&repo.authoritative_repo_root(), &worktree_name)?,
                target,
            )?
        } else {
            cleanup_registered_worktree_cargo_build_dir(&worktree_path, &worktree_name)?
        }
    } else {
        json!({
            "status": "not_requested",
            "removed": false,
            "path": JsonValue::Null,
        })
    };
    // Admission reads registered overlays/cursors under the same metadata
    // lock family. Keep their retirement atomic with respect to that reader.
    // Preflight and cache cleanup above must not run under this writer: they
    // may open the DB or acquire their own locks.
    let _metadata_cleanup = BinaryDbCommandLockSet::acquire(
        &StorePath::from(repo.authoritative_repo_root().join(".ait/binary-db")),
        BinaryDbCommandScope::General,
    )
    .map_err(|error| error.to_string())?;
    observe_retirement(false);
    #[cfg(windows)]
    if delete_path
        && cwd_policy == WorktreeRemovalCwdPolicy::ReleaseCliOwned
        && worktree_path.exists()
    {
        crate::closeout_context::release_owned_worktree_cwd(
            &repo.authoritative_repo_root(),
            &worktree_path,
        )?;
    }
    if !abandoned && marker_path.exists() {
        fs::remove_file(&marker_path)
            .map_err(|err| worktree_cleanup_error("remove_file", &marker_path, err))?;
    }
    if !abandoned && path_exists_or_directory_link(&ait_link) {
        remove_path_entry(&ait_link)
            .map_err(|err| worktree_cleanup_error("remove_path_entry", &ait_link, err))?;
    }
    if delete_path && worktree_path.exists() {
        let mut children = fs::read_dir(&worktree_path)
            .map_err(|err| worktree_cleanup_error("read_dir", &worktree_path, err))?
            .map(|entry| {
                entry
                    .map(|value| value.path())
                    .map_err(|err| worktree_cleanup_error("read_dir_entry", &worktree_path, err))
            })
            .collect::<Result<Vec<_>, _>>()?;
        children.sort_by(|left, right| right.cmp(left));
        for child in children {
            if abandoned && (child == marker_path || child == ait_link) {
                continue;
            }
            remove_registered_worktree_child(&child, abandoned)
                .map_err(|err| worktree_cleanup_error("remove_tree_force", &child, err))?;
        }
        // Retain owner evidence until only the overlay/link remain. Interrupted
        // abandonment can then verify and resume without a new receipt.
        if abandoned {
            if path_exists_or_directory_link(&ait_link) {
                remove_path_entry(&ait_link)
                    .map_err(|err| worktree_cleanup_error("remove_path_entry", &ait_link, err))?;
            }
            if marker_path.exists() {
                fs::remove_file(&marker_path)
                    .map_err(|err| worktree_cleanup_error("remove_file", &marker_path, err))?;
            }
        }
        if worktree_path.exists() {
            fs::remove_dir(&worktree_path)
                .map_err(|err| worktree_cleanup_error("remove_dir", &worktree_path, err))?;
        }
    }
    if let Some(alias_path) = alias_path.as_ref() {
        if path_exists_or_directory_link(alias_path) {
            remove_path_entry(alias_path)
                .map_err(|err| worktree_cleanup_error("remove_path_entry", alias_path, err))?;
        }
    }
    let mut clear_root_binding = || {
        let clear = |config: &mut JsonMap<String, JsonValue>| {
            if config.get("worktree_name").and_then(JsonValue::as_str)
                == Some(worktree_name.as_str())
            {
                config.remove("worktree_name");
            }
        };
        configuration.update(|config| {
            clear(config);
            Ok(())
        })
    };
    if abandoned {
        clear_root_binding()?;
    }
    let registry_path = worktree_registry_path(repo, &worktree_name);
    fs::remove_file(&registry_path)
        .map_err(|err| worktree_cleanup_error("remove_file", &registry_path, err))?;
    observe_retirement(true);
    if !abandoned {
        clear_root_binding()?;
    }
    let mut output = json!({
        "name": worktree_name,
        "path": worktree_path.to_string_lossy().to_string(),
        "alias_path": alias_path.map(|value| value.to_string_lossy().to_string()),
        "removed": true,
        "deleted_path": delete_path,
        "workspace_status": string_field(&removal, "workspace_status"),
        "cargo_build_cache_cleanup": cargo_build_cache_cleanup,
    });
    copy_worktree_removal_workspace_evaluation(&removal, &mut output);
    Ok(output)
}

fn remove_registered_worktree_child(path: &Path, abandoned: bool) -> Result<(), String> {
    // Only the abandonment path has proved disposable-root ownership. Do not
    // broaden generic deletion or follow an entry to inspect its target.
    #[cfg(unix)]
    if abandoned {
        return remove_owned_abandoned_worktree_entry(path);
    }
    #[cfg(not(unix))]
    let _ = abandoned;
    remove_tree_force(path)
}

#[cfg(unix)]
fn remove_owned_abandoned_worktree_entry(path: &Path) -> Result<(), String> {
    let metadata = fs::symlink_metadata(path).map_err(|err| err.to_string())?;
    let kind = metadata.file_type();
    if !kind.is_dir() {
        // Unlink only this name. chmod would also change any inode aliases
        // outside the verified checkout, including hard-linked FIFOs.
        return fs::remove_file(path).map_err(|err| err.to_string());
    }
    // Only directories need writable permissions to unlink their children.
    // Do not send a subtree through the generic recursive chmod operation.
    let mode = portable_mode(&metadata, 0o755);
    set_portable_mode(path, mode | 0o700).map_err(|err| err.to_string())?;
    for entry in fs::read_dir(path).map_err(|err| err.to_string())? {
        let entry = entry.map_err(|err| err.to_string())?;
        remove_owned_abandoned_worktree_entry(&entry.path())?;
    }
    fs::remove_dir(path).map_err(|err| err.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::init_surface::{init_repo, InitRequest};
    use std::cell::Cell;
    use std::io::ErrorKind;
    #[cfg(unix)]
    use std::os::unix::fs::symlink as symlink_dir;
    #[cfg(windows)]
    use std::os::windows::fs::symlink_dir;
    use tempfile::tempdir;

    #[test]
    fn directory_link_cleanup_preserves_live_target_contents() {
        let temp = tempdir().unwrap();
        let target = temp.path().join("target");
        let link = temp.path().join("link");
        fs::create_dir(&target).unwrap();
        fs::write(target.join("preserve.txt"), "preserve\n").unwrap();
        create_directory_link(&link, &target).unwrap();

        remove_path_entry(&link).unwrap();

        assert!(fs::symlink_metadata(&link).is_err_and(|e| e.kind() == ErrorKind::NotFound));
        assert_eq!(
            fs::read(target.join("preserve.txt")).unwrap(),
            b"preserve\n"
        );
    }

    #[test]
    fn directory_link_cleanup_handles_a_dangling_target() {
        let temp = tempdir().unwrap();
        let target = temp.path().join("absent-target");
        let link = temp.path().join("link");
        create_directory_link(&link, &target).unwrap();

        remove_path_entry(&link).unwrap();

        assert!(fs::symlink_metadata(&link).is_err_and(|e| e.kind() == ErrorKind::NotFound));
        assert!(!target.exists());
    }

    #[test]
    fn directory_link_cleanup_keeps_file_link_targets_intact() {
        #[cfg(unix)]
        use std::os::unix::fs::symlink as symlink_file;
        #[cfg(windows)]
        use std::os::windows::fs::symlink_file;

        let temp = tempdir().unwrap();
        let target = temp.path().join("target.txt");
        let link = temp.path().join("link.txt");
        fs::write(&target, "preserve\n").unwrap();
        symlink_file(&target, &link).unwrap();

        remove_path_entry(&link).unwrap();

        assert!(fs::symlink_metadata(&link).is_err_and(|e| e.kind() == ErrorKind::NotFound));
        assert_eq!(fs::read(&target).unwrap(), b"preserve\n");
    }

    #[test]
    fn metadata_cleanup_decision_does_not_probe_workflow_retired_backend() {
        let temp = tempdir().expect("repo tempdir");
        let repo_root = temp.path().join("repo");
        fs::create_dir_all(repo_root.join(APP_DIR)).expect("create authority directory");
        fs::write(
            repo_root.join(APP_DIR).join("config.json"),
            json!({
                "repo_name": "fixture-ait",
                "default_line": "main",
                "current_line": "main",
            })
            .to_string(),
        )
        .expect("write config");
        let repo = RepoRuntime::discover_from_path(&repo_root).expect("repo runtime");
        let metadata = json!({
            "name": "rct-1",
            "path": repo_root.join("rct-1").to_string_lossy().to_string(),
            "bound_task_id": "RCT-1",
            "bound_change_id": "RCT-1/C-01",
            "auto_created_for_task": true,
            "creation_kind": "task_auto_created",
            "cleanup_policy": "after_remote_land",
            "created_at": "2026-07-15T00:00:00Z",
        });
        let decision = worktree_cleanup_decision(
            &repo,
            metadata.as_object().expect("metadata object"),
            "unknown",
            false,
            None,
            false,
        )
        .expect("metadata-only cleanup decision");

        assert_eq!(decision["cleanup_candidate"], json!(false));
        assert_eq!(decision["binding_summary"]["task_id"], json!("RCT-1"));
        assert_eq!(decision["binding_summary"]["task_status"], JsonValue::Null);
        assert_eq!(
            decision["binding_summary"]["change_status"],
            JsonValue::Null
        );
    }

    #[test]
    fn authoritative_task_land_removal_preflight_skips_workspace_status_reader() {
        let temp = tempdir().expect("repo tempdir");
        init_repo(&InitRequest {
            root: temp.path().to_path_buf(),
            name: Some("fixture-ait".to_string()),
            default_line: "main".to_string(),
            policy_profile: "prototype".to_string(),
            default_author_mode: "ai_with_human_review".to_string(),
            default_model: None,
            repair_existing: false,
        })
        .expect("init repo");
        let repo = RepoRuntime::discover_from_path(temp.path()).expect("repo runtime");
        let worktree_name = "rt-authoritative";
        let worktree_path = temp.path().join(worktree_name);
        fs::create_dir_all(&worktree_path).expect("create worktree path");
        symlink_dir(temp.path().join(APP_DIR), worktree_path.join(APP_DIR))
            .expect("link worktree authority");
        fs::write(
            worktree_path.join(WORKTREE_CONFIG_NAME),
            json!({
                "current_line": "feature/rt-authoritative",
                "repo_root": temp.path().to_string_lossy().to_string(),
                "workspace_root": worktree_path.to_string_lossy().to_string(),
                "worktree_name": worktree_name,
            })
            .to_string(),
        )
        .expect("write worktree marker");
        fs::write(
            worktree_registry_path(&repo, worktree_name),
            json!({
                "name": worktree_name,
                "path": worktree_path.to_string_lossy().to_string(),
                "repo_root": temp.path().to_string_lossy().to_string(),
            })
            .to_string(),
        )
        .expect("write worktree metadata");

        let inspected = Cell::new(false);
        let error = preflight_worktree_removal_with_status_reader(
            &repo,
            worktree_name,
            false,
            WorktreeRemovalWorkspaceStatusPolicy::Inspect,
            |_| {
                inspected.set(true);
                Ok(json!({
                    "clean": false,
                    "changed_paths": ["src/lib.rs"],
                }))
            },
        )
        .expect_err("ordinary removal must protect dirty worktrees");
        assert!(inspected.get());
        assert!(error.contains("unsaved changes: src/lib.rs"));

        let inspected = Cell::new(false);
        let removal = preflight_worktree_removal_with_status_reader(
            &repo,
            worktree_name,
            true,
            WorktreeRemovalWorkspaceStatusPolicy::SkipForAuthoritativeTaskFinish,
            |_| {
                inspected.set(true);
                Err("full workspace status reader must not run".to_string())
            },
        )
        .expect("authoritative task land preflight");
        assert!(!inspected.get());
        assert_eq!(removal["workspace_status"], json!("not_evaluated"));
        assert_eq!(removal["workspace_status_evaluation"], json!("skipped"));
        assert_eq!(
            removal["workspace_status_reason"],
            json!("ready_remote_task_land_is_authoritative")
        );
        assert_eq!(
            removal["workspace_read_scope"],
            json!("bound_worktree_metadata_only")
        );
    }

    fn write_removable_task_worktree(
        repo: &RepoRuntime,
        worktree_name: &str,
        worktree_path: &Path,
    ) {
        fs::create_dir_all(worktree_path).expect("create worktree path");
        symlink_dir(
            repo.authoritative_repo_root().join(APP_DIR),
            worktree_path.join(APP_DIR),
        )
        .expect("link worktree authority");
        fs::write(
            worktree_path.join(WORKTREE_CONFIG_NAME),
            json!({
                "current_line": format!("feature/{worktree_name}"),
                "repo_root": repo.authoritative_repo_root().to_string_lossy().to_string(),
                "workspace_root": worktree_path.to_string_lossy().to_string(),
                "worktree_name": worktree_name,
            })
            .to_string(),
        )
        .expect("write worktree marker");
        fs::write(
            worktree_registry_path(repo, worktree_name),
            json!({
                "name": worktree_name,
                "path": worktree_path.to_string_lossy().to_string(),
                "repo_root": repo.authoritative_repo_root().to_string_lossy().to_string(),
            })
            .to_string(),
        )
        .expect("write worktree metadata");
    }

    fn write_registered_cursor(repo: &RepoRuntime, name: &str, worktree: &Path) -> Vec<u8> {
        let task = crate::primitives::task::task_create(
            repo,
            "Cursor lifetime",
            "Keep operation state within its worktree lifetime",
            true,
            None,
            None,
            None,
            None,
        )
        .expect("create cursor owner Task");
        let task_id = required_string_field(&task, "task_id").expect("cursor Task identity");
        for path in [
            worktree_registry_path(repo, name),
            worktree.join(WORKTREE_CONFIG_NAME),
        ] {
            let mut metadata = read_json_object_value(&path);
            metadata.insert("bound_task_id".into(), json!(task_id));
            write_json_pretty(&path, &JsonValue::Object(metadata)).expect("bind cursor owner");
        }
        let mut bytes = vec![0; 32];
        bytes[..4].copy_from_slice(&1u32.to_le_bytes());
        fs::create_dir_all(worktree.join(".ait-worktree")).expect("cursor directory");
        fs::write(worktree.join(".ait-worktree/cursor.bin"), &bytes).expect("write cursor");
        bytes
    }

    #[test]
    fn local_finish_inspects_workspace_before_releasing_cli_cwd() {
        const ROOT: &str = "AIT_TEST_LOCAL_FINISH_CWD_ROOT";
        if let Some(root) = std::env::var_os(ROOT) {
            let root = resolve_path_strict_false(&PathBuf::from(root));
            let authority = root.join("repo");
            fs::create_dir(&authority).unwrap();
            std::env::set_current_dir(&authority).unwrap();
            let run = |args: &[&str]| {
                let argv = std::iter::once("ait")
                    .chain(args.iter().copied())
                    .map(std::ffi::OsString::from)
                    .collect();
                assert_eq!(crate::main_app::entry_with_args(argv), 0, "{args:?}");
            };
            run(&["init"]);
            run(&["config", "set", "--user-name", "closeout-regression"]);
            run(&["config", "set", "--sprint", "off"]);
            let repo = RepoRuntime::discover_from_path(&authority).unwrap();
            let edit_root = root.join("edit");
            let started = crate::binding_services::start_task(
                &repo,
                &crate::binding_services::TaskStartRequest {
                    title: Some("Local finish CWD".into()),
                    source: None,
                    intent: "Preserve inspection before releasing the finishing CLI CWD".into(),
                    local: true,
                    remote_name: None,
                    edit_root: Some(edit_root.clone()),
                },
                None,
            )
            .unwrap();
            let task_id = required_string_field(&started, "task_id").unwrap();
            let name = required_string_field(&started["worktree"], "name").unwrap();
            fs::write(edit_root.join("closeout.rs"), "fn closeout() {}\n").unwrap();
            std::env::set_current_dir(&edit_root).unwrap();
            let before = std::env::current_dir().unwrap();
            let refused = crate::closeout_context::with_cli_closeout(|| {
                remove_one_worktree_after_local_task_finish(&repo, &name)
            })
            .expect_err("local closeout must inspect and protect unsaved changes");
            assert!(refused.contains("unsaved changes"), "{refused}");
            assert_eq!(std::env::current_dir().unwrap(), before);
            assert!(edit_root.join(WORKTREE_CONFIG_NAME).is_file());
            assert!(worktree_registry_path(&repo, &name).is_file());

            // Exercise real dispatch and the receipted local finish caller once.
            run(&[
                "task",
                "finish",
                &task_id,
                "--message",
                "CWD closeout",
                "--local",
            ]);
            #[cfg(windows)]
            assert_eq!(
                std::env::current_dir().unwrap().canonicalize().unwrap(),
                authority.canonicalize().unwrap()
            );
            // Other platforms allow unlinking their CWD; keep this isolated
            // test process valid before it returns to the harness.
            std::env::set_current_dir(&authority).unwrap();
            assert!(!edit_root.exists());
            assert!(!worktree_registry_path(&repo, &name).exists());
            assert_eq!(
                fs::read_to_string(authority.join("closeout.rs")).unwrap(),
                "fn closeout() {}\n"
            );
            return;
        }
        let temp = tempdir().unwrap();
        let case = std::thread::current().name().unwrap().to_owned();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &case, "--nocapture"])
            .env(ROOT, temp.path())
            .env("CODEX_HOME", temp.path().join("native-home"))
            .current_dir(temp.path())
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "status={:?}\nstdout={}\nstderr={}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[test]
    fn local_finish_waits_for_an_admission_reader_without_reapplying_or_removing_peer_work() {
        use crate::binding_services::{
            finish_task, start_task, TaskFinishRequest, TaskStartRequest,
        };
        use ait_core::repo_state_json::RootConfigLease;
        use std::sync::mpsc;
        use std::time::{Duration, Instant};

        let temp = tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let root = base.join("repo");
        fs::create_dir(&root).unwrap();
        init_repo(&InitRequest {
            root: root.clone(),
            name: Some("fixture-ait".into()),
            default_line: "main".into(),
            policy_profile: "prototype".into(),
            default_author_mode: "ai_with_human_review".into(),
            default_model: None,
            repair_existing: false,
        })
        .unwrap();
        let repo = RepoRuntime::discover_from_path(&root).unwrap();
        crate::config_surface::config_set(
            &repo,
            &crate::config_surface::ConfigSetRequest {
                user_name: Some("closeout-regression".into()),
                ..Default::default()
            },
        )
        .unwrap();
        update_root_config(&repo, |config| {
            config.insert(
                "task_worktree".into(),
                json!({"ephemeral_root":base.join("managed")}),
            );
        })
        .unwrap();
        let repo = RepoRuntime::discover_from_path(&root).unwrap();
        let start = |name: &str| {
            let card = format!("docs/sprints/{name}.md");
            fs::create_dir_all(root.join("docs/sprints")).unwrap();
            fs::write(root.join(&card), format!("# {name} [plan-ref: {name}/root]\n\n- [ ] Complete {name} [ref: {name}/task]\n")).unwrap();
            start_task(
                &repo,
                &TaskStartRequest {
                    title: None,
                    source: Some(format!("{card}#{name}/task")),
                    intent: name.into(),
                    local: true,
                    remote_name: None,
                    edit_root: Some(base.join(name)),
                },
                None,
            )
            .unwrap()
        };
        let owner = start("finishing-owner");
        let task = required_string_field(&owner, "task_id").unwrap();
        let edit = required_path_field(&owner["worktree"], "path").unwrap();
        fs::write(edit.join("accepted.rs"), "fn accepted() {}\n").unwrap();
        let candidate = commit_create_for_reference(
            &RepoRuntime::discover_from_path(&edit).unwrap(),
            &task,
            Some("frozen owner candidate"),
        )
        .unwrap();
        let peer = start("active-peer");
        let peer_edit = required_path_field(&peer["worktree"], "path").unwrap();
        fs::write(peer_edit.join("unsaved.rs"), "fn peer() {}\n").unwrap();
        let store = repo.task_store().unwrap();
        // Runtime admission owns this shared lease only while reading metadata,
        // before it can wait on either Task or canonical workspace writers.
        let reader = RootConfigLease::read(&root.join(".ait/config.json")).unwrap();
        let request = TaskFinishRequest {
            task_id: task.clone(),
            local: true,
            remote_name: None,
            message: None,
            sync_plan_markdown: false,
        };
        let worker_request = request.clone();
        let (sent, received) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            let execution = RepoRuntime::discover_from_path(&edit).unwrap();
            sent.send(finish_task(&execution, &worker_request)).unwrap();
        });
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut early = None;
        let applied = loop {
            if store.local_task_receipt(&task).unwrap().is_some() {
                break true;
            }
            if let Ok(result) = received.try_recv() {
                early = Some(result);
                break false;
            }
            if Instant::now() >= deadline {
                break false;
            }
            std::thread::sleep(Duration::from_millis(2));
        };
        if early.is_none() {
            early = received.recv_timeout(Duration::from_millis(100)).ok();
        }
        let waited = early.is_none();
        drop(reader);
        let result = early
            .unwrap_or_else(|| received.recv_timeout(Duration::from_secs(10)).unwrap())
            .unwrap();
        worker.join().unwrap();
        assert!(applied, "finish must reach its apply-once receipt");
        assert!(
            waited,
            "cleanup did not wait for admission: {}",
            result["bound_worktree_cleanup"]
        );
        assert_eq!(result["bound_worktree_cleanup"]["status"], "removed");
        assert!(result.get("automatic_reconciliation").is_none());
        assert_eq!(result["landed_snapshot_id"], candidate["snapshot_id"]);
        assert!(!required_path_field(&owner["worktree"], "path")
            .unwrap()
            .exists());
        assert_eq!(
            fs::read_to_string(peer_edit.join("unsaved.rs")).unwrap(),
            "fn peer() {}\n"
        );
        assert_eq!(
            fs::read_to_string(root.join("accepted.rs")).unwrap(),
            "fn accepted() {}\n"
        );
        let receipt_bytes = fs::read(root.join(".ait/binary-db/land.bin")).unwrap();
        let head = local_branch_row(&repo, "main").unwrap()["head_snapshot_id"].clone();
        let recovered = finish_task(&repo, &request).unwrap();
        assert_eq!(recovered["execution_status"], "already_finished");
        assert!(recovered.get("automatic_reconciliation").is_none());
        assert_eq!(
            fs::read(root.join(".ait/binary-db/land.bin")).unwrap(),
            receipt_bytes
        );
        assert_eq!(
            local_branch_row(&repo, "main").unwrap()["head_snapshot_id"],
            head
        );
        // A lease owned by this same operation is a real blocker, not a reader
        // to wait for. Its partial result must still recover the same receipt.
        let blocked = start("blocked-owner");
        let blocked_task = required_string_field(&blocked, "task_id").unwrap();
        let blocked_edit = required_path_field(&blocked["worktree"], "path").unwrap();
        fs::write(blocked_edit.join("blocked.rs"), "fn blocked() {}\n").unwrap();
        let blocked_repo = RepoRuntime::discover_from_path(&blocked_edit).unwrap();
        commit_create_for_reference(&blocked_repo, &blocked_task, Some("blocked owner")).unwrap();
        let blocked_request = TaskFinishRequest {
            task_id: blocked_task,
            ..request
        };
        let same_thread = RootConfigLease::read(&root.join(".ait/config.json")).unwrap();
        let partial = finish_task(&blocked_repo, &blocked_request).unwrap();
        drop(same_thread);
        assert_eq!(partial["execution_status"], "applied");
        assert!(partial.get("automatic_reconciliation").is_none());
        assert_eq!(partial["bound_worktree_cleanup"]["status"], "failed");
        assert!(partial["bound_worktree_cleanup"]["error"]
            .as_str()
            .unwrap()
            .contains("operation_busy"));
        let compact =
            crate::cli_result::complete_native(Some("task.finish"), Some(partial), 0, None);
        assert_eq!(compact.result["outcome"], "partial");
        assert!(blocked_edit.join(WORKTREE_CONFIG_NAME).is_file());
        let blocked_receipts = fs::read(root.join(".ait/binary-db/land.bin")).unwrap();
        let blocked_head = local_branch_row(&repo, "main").unwrap()["head_snapshot_id"].clone();
        let recovered = finish_task(&repo, &blocked_request).unwrap();
        assert_eq!(recovered["execution_status"], "already_finished");
        assert!(recovered.get("automatic_reconciliation").is_none());
        assert_eq!(recovered["bound_worktree_cleanup"]["status"], "removed");
        assert_eq!(
            fs::read(root.join(".ait/binary-db/land.bin")).unwrap(),
            blocked_receipts
        );
        assert_eq!(
            local_branch_row(&repo, "main").unwrap()["head_snapshot_id"],
            blocked_head
        );
        assert!(peer_edit.join(WORKTREE_CONFIG_NAME).is_file());
        assert!(!root.join(".ait/reconciliation").exists());
    }

    #[test]
    fn current_admission_and_finish_or_abandon_cursor_retirement_are_exclusive() {
        use ait_core::binary_db_generation::admit_activated_binary_db_generation_for_runtime;
        use std::sync::mpsc;

        for policy in [
            WorktreeRemovalWorkspaceStatusPolicy::SkipForAuthoritativeTaskFinish,
            WorktreeRemovalWorkspaceStatusPolicy::SkipForAbandonedTask,
        ] {
            let temp = tempdir().expect("repo tempdir");
            init_repo(&InitRequest {
                root: temp.path().to_path_buf(),
                name: Some("fixture-ait".to_string()),
                default_line: "main".to_string(),
                policy_profile: "prototype".to_string(),
                default_author_mode: "ai_with_human_review".to_string(),
                default_model: None,
                repair_existing: false,
            })
            .expect("init repo");
            let repo = RepoRuntime::discover_from_path(temp.path()).expect("repo runtime");
            let root = repo.authoritative_repo_root();
            let authority = root.join(".ait/binary-db");
            let name = "rt-cursor-retirement";
            let worktree = root.join(name);
            write_removable_task_worktree(&repo, name, &worktree);
            write_registered_cursor(&repo, name, &worktree);
            admit_activated_binary_db_generation_for_runtime(&root, &authority, "fixture-ait")
                .expect("admit live cursor fixture");
            let lock_path = BinaryDbCommandLockSet::lock_paths(
                &StorePath::from(authority.clone()),
                BinaryDbCommandScope::General,
            )[0]
            .clone();
            let mut admission = None;
            let mut observations = 0;
            let config_path = root.join(".ait/config.json");
            let mut configuration = crate::config_surface::begin_root_config_mutation(&repo)
                .expect("own config before metadata retirement");
            let removal = remove_one_worktree_with_policy_observed(
                &repo,
                name,
                true,
                true,
                (policy, WorktreeRemovalCwdPolicy::Preserve),
                &mut configuration,
                |retired| {
                    observations += 1;
                    let probe = fs::File::open(&lock_path).expect("open metadata lock");
                    let contention = FileExt::try_lock_shared(&probe).unwrap_err();
                    assert!(
                        worktree_lock_is_contended(&contention),
                        "admission reader must be excluded throughout destructive cleanup: {contention}"
                    );
                    assert_eq!(worktree_registry_path(&repo, name).exists(), !retired);
                    assert_eq!(worktree.join(".ait-worktree/cursor.bin").exists(), !retired);
                    let contender = fs::File::open(&config_path).expect("open config contender");
                    assert!(FileExt::try_lock_shared(&contender).is_err());
                    assert!(FileExt::try_lock_exclusive(&contender).is_err());
                    if !retired {
                        assert!(worktree.join(WORKTREE_CONFIG_NAME).exists());
                        let (started, entering) = mpsc::sync_channel(0);
                        let root = root.clone();
                        let authority = authority.clone();
                        admission = Some(std::thread::spawn(move || {
                            started.send(()).expect("signal admission entry");
                            admit_activated_binary_db_generation_for_runtime(
                                &root,
                                &authority,
                                "fixture-ait",
                            )
                        }));
                        entering.recv().expect("concurrent admission entered");
                    }
                },
            )
            .expect("retire worktree while another root opens");
            assert_eq!(observations, 2);
            assert_eq!(removal["removed"], json!(true));
            assert!(!worktree.exists());
            drop(configuration);
            admission
                .unwrap()
                .join()
                .expect("admission thread")
                .expect("current admission survives complete cursor/registry retirement");
            let task_file = authority.join("task.bin");
            let malformed = 99u32.to_le_bytes();
            fs::write(&task_file, malformed).expect("malform permanent authority header");
            admit_activated_binary_db_generation_for_runtime(&root, &authority, "fixture-ait")
                .map(|_| ())
                .expect_err("cleanup must not relax permanent authority validation");
            assert_eq!(fs::read(task_file).unwrap(), malformed);
        }
    }

    #[test]
    fn terminal_worktree_removal_reclaims_exact_idle_cargo_build_cache() {
        let temp = tempdir().expect("repo tempdir");
        init_repo(&InitRequest {
            root: temp.path().to_path_buf(),
            name: Some("fixture-ait".to_string()),
            default_line: "main".to_string(),
            policy_profile: "prototype".to_string(),
            default_author_mode: "ai_with_human_review".to_string(),
            default_model: None,
            repair_existing: false,
        })
        .expect("init repo");
        let repo = RepoRuntime::discover_from_path(temp.path()).expect("repo runtime");
        let worktree_name = "rt-idle-cache";
        let worktree_path = temp.path().join(worktree_name);
        write_removable_task_worktree(&repo, worktree_name, &worktree_path);
        let cache_path = registered_worktree_cargo_build_dir(&worktree_path, worktree_name)
            .expect("registered cache path");
        let target_path = registered_worktree_cargo_target_dir(&worktree_path, worktree_name)
            .expect("registered target path");
        let profile_path = cache_path.join("release");
        fs::create_dir_all(&profile_path).expect("cache profile");
        fs::write(profile_path.join(".cargo-build-lock"), "").expect("Cargo build lock");
        fs::write(profile_path.join("intermediate"), "bytes").expect("cache artifact");
        let target_profile_path = target_path.join("release");
        fs::create_dir_all(&target_profile_path).expect("target profile");
        fs::write(target_profile_path.join(".cargo-artifact-lock"), "")
            .expect("Cargo artifact lock");
        fs::write(target_profile_path.join("ait-cli"), "binary").expect("Task final artifact");
        let ssd = ssd_cargo_build_root(&worktree_path).join("task-workspaces");
        fs::create_dir_all(ssd.join(worktree_name)).unwrap();
        fs::write(ssd.join(worktree_name).join("intermediate"), "SSD cache").unwrap();
        fs::create_dir_all(ssd.join("another-task")).unwrap();
        fs::write(ssd.join("another-task/keep"), "foreign Task").unwrap();

        let removal = remove_one_worktree_after_authoritative_task_finish(&repo, worktree_name)
            .expect("terminal worktree removal");

        assert_eq!(
            removal["cargo_build_cache_cleanup"]["status"],
            json!("removed")
        );
        assert_eq!(removal["cargo_build_cache_cleanup"]["removed"], json!(true));
        assert_eq!(
            removal["cargo_build_cache_cleanup"]["target_removed"],
            json!(true)
        );
        assert!(!cache_path.exists());
        assert!(!target_path.exists());
        assert!(!worktree_path.exists());
        assert!(!ssd.join(worktree_name).exists());
        assert_eq!(
            fs::read_to_string(ssd.join("another-task/keep")).unwrap(),
            "foreign Task"
        );
    }

    #[test]
    fn fallback_cache_writer_blocks_all_owned_cache_cleanup_until_released() {
        let temp = tempdir().unwrap();
        init_repo(&InitRequest {
            root: temp.path().to_path_buf(),
            name: Some("fixture-ait".into()),
            default_line: "main".into(),
            policy_profile: "prototype".into(),
            default_author_mode: "ai_with_human_review".into(),
            default_model: None,
            repair_existing: false,
        })
        .unwrap();
        let repo = RepoRuntime::discover_from_path(temp.path()).unwrap();
        let name = "rt-ssd-active";
        let worktree = temp.path().join(name);
        write_removable_task_worktree(&repo, name, &worktree);
        let primary = registered_worktree_cargo_build_dir(&worktree, name).unwrap();
        fs::create_dir_all(&primary).unwrap();
        fs::write(primary.join("keep"), "RAM or primary cache").unwrap();
        let fallback = ssd_cargo_build_root(&worktree)
            .join("task-workspaces")
            .join(name);
        fs::create_dir_all(&fallback).unwrap();
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(fallback.join(".ait-ci-build-lease"))
            .unwrap();
        FileExt::lock_exclusive(&lock).unwrap();
        assert!(remove_one_worktree_after_authoritative_task_finish(&repo, name).is_err());
        assert!(worktree.is_dir());
        assert!(primary.join("keep").is_file());
        assert!(fallback.is_dir());
        FileExt::unlock(&lock).unwrap();
        remove_one_worktree_after_authoritative_task_finish(&repo, name).unwrap();
        assert!(!fallback.exists());
        assert!(!primary.exists());
    }

    #[test]
    fn terminal_worktree_removal_fails_closed_with_active_profile_lock_and_retries() {
        let temp = tempdir().expect("repo tempdir");
        init_repo(&InitRequest {
            root: temp.path().to_path_buf(),
            name: Some("fixture-ait".to_string()),
            default_line: "main".to_string(),
            policy_profile: "prototype".to_string(),
            default_author_mode: "ai_with_human_review".to_string(),
            default_model: None,
            repair_existing: false,
        })
        .expect("init repo");
        let repo = RepoRuntime::discover_from_path(temp.path()).expect("repo runtime");
        let worktree_name = "rt-active-cache";
        let worktree_path = temp.path().join(worktree_name);
        write_removable_task_worktree(&repo, worktree_name, &worktree_path);
        let cursor = write_registered_cursor(&repo, worktree_name, &worktree_path);
        let cache_path = registered_worktree_cargo_build_dir(&worktree_path, worktree_name)
            .expect("registered cache path");
        let profile_path = cache_path.join("ait-ci");
        fs::create_dir_all(&profile_path).expect("cache profile");
        let lock_path = profile_path.join(".cargo-build-lock");
        fs::write(&lock_path, "").expect("Cargo build lock");
        let active_lock = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&lock_path)
            .expect("open active lock");
        FileExt::lock_exclusive(&active_lock).expect("hold active Cargo lock");

        let error = remove_one_worktree_after_authoritative_task_finish(&repo, worktree_name)
            .expect_err("active Cargo cache must block terminal worktree removal");

        assert!(error.contains("while its Cargo target/build state is active"));
        assert!(cache_path.exists());
        assert!(worktree_path.exists());
        assert!(worktree_registry_path(&repo, worktree_name).is_file());
        assert_eq!(
            fs::read(worktree_path.join(".ait-worktree/cursor.bin")).unwrap(),
            cursor
        );
        FileExt::unlock(&active_lock).expect("release active Cargo lock");

        let removal = remove_one_worktree_after_authoritative_task_finish(&repo, worktree_name)
            .expect("retry terminal worktree removal");
        assert_eq!(
            removal["cargo_build_cache_cleanup"]["status"],
            json!("removed")
        );
        assert!(!cache_path.exists());
        assert!(!worktree_path.exists());
        assert!(!worktree_registry_path(&repo, worktree_name).exists());
    }

    #[test]
    fn terminal_worktree_removal_fails_closed_with_active_target_lock_and_retries() {
        let temp = tempdir().expect("repo tempdir");
        init_repo(&InitRequest {
            root: temp.path().to_path_buf(),
            name: Some("fixture-ait".to_string()),
            default_line: "main".to_string(),
            policy_profile: "prototype".to_string(),
            default_author_mode: "ai_with_human_review".to_string(),
            default_model: None,
            repair_existing: false,
        })
        .expect("init repo");
        let repo = RepoRuntime::discover_from_path(temp.path()).expect("repo runtime");
        let worktree_name = "rt-active-target";
        let worktree_path = temp.path().join(worktree_name);
        write_removable_task_worktree(&repo, worktree_name, &worktree_path);
        let target_path = registered_worktree_cargo_target_dir(&worktree_path, worktree_name)
            .expect("registered target path");
        let profile_path = target_path.join("release");
        fs::create_dir_all(&profile_path).expect("target profile");
        let lock_path = profile_path.join(".cargo-artifact-lock");
        fs::write(&lock_path, "").expect("Cargo artifact lock");
        let active_lock = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&lock_path)
            .expect("open active lock");
        FileExt::lock_exclusive(&active_lock).expect("hold active Cargo artifact lock");

        let error = remove_one_worktree_after_authoritative_task_finish(&repo, worktree_name)
            .expect_err("active Cargo target must block terminal worktree removal");

        assert!(error.contains("while its Cargo target/build state is active"));
        assert!(target_path.exists());
        assert!(worktree_path.exists());
        assert!(worktree_registry_path(&repo, worktree_name).is_file());
        FileExt::unlock(&active_lock).expect("release active Cargo artifact lock");

        let removal = remove_one_worktree_after_authoritative_task_finish(&repo, worktree_name)
            .expect("retry terminal worktree removal");
        assert_eq!(
            removal["cargo_build_cache_cleanup"]["target_removed"],
            json!(true)
        );
        assert!(!target_path.exists());
        assert!(!worktree_path.exists());
        assert!(!worktree_registry_path(&repo, worktree_name).exists());
    }
}
