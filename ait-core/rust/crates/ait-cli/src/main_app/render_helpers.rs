use crate::json_support::encode_value_or;

fn string_field(value: Option<&JsonValue>) -> String {
    match value {
        None | Some(JsonValue::Null) => String::new(),
        Some(JsonValue::String(text)) => text.clone(),
        Some(JsonValue::Bool(flag)) => flag.to_string(),
        Some(JsonValue::Number(number)) => number.to_string(),
        Some(other) => encode_value_or(other, ""),
    }
}

fn string_field_or_default(value: Option<&JsonValue>, default: &str) -> String {
    let rendered = string_field(value);
    if rendered.is_empty() {
        default.to_string()
    } else {
        rendered
    }
}

const DEFAULT_AGENT_TEXT_LIST_LIMIT: usize = 20;
const AGENT_ACTION_JSON_CONTRACT: &str = "ait-agent-action/v1";

fn cloned_field(payload: &JsonValue, field: &str) -> JsonValue {
    payload.get(field).cloned().unwrap_or(JsonValue::Null)
}

fn cloned_public_patchset_field(payload: &JsonValue, field: &str) -> JsonValue {
    payload
        .get(field)
        .and_then(JsonValue::as_str)
        .map(ait_core::public_references::public_patchset_reference)
        .map(JsonValue::String)
        .unwrap_or(JsonValue::Null)
}

pub(crate) fn compact_status_payload(payload: &JsonValue) -> JsonValue {
    let changed_count = payload
        .get("workspace_changed_count")
        .and_then(JsonValue::as_i64)
        .unwrap_or(0);
    let next_action = if changed_count > 0 {
        json!({
            "code": "inspect_workspace",
            "command": "ait diff",
        })
    } else {
        let command = payload
            .get("reconciliation")
            .map(|reconciliation| {
                let safe = reconciliation
                    .get("safe_finding_count")
                    .and_then(JsonValue::as_i64)
                    .unwrap_or(0);
                let manual = reconciliation
                    .get("manual_resolution_count")
                    .and_then(JsonValue::as_i64)
                    .unwrap_or(0);
                let protected = reconciliation
                    .get("protected_count")
                    .and_then(JsonValue::as_i64)
                    .unwrap_or(0);
                status_reconciliation_next(reconciliation, safe, manual, protected)
            })
            .unwrap_or_default();
        if command.is_empty() {
            JsonValue::Null
        } else {
            json!({
                "code": "reconcile",
                "command": command,
            })
        }
    };
    let worktree = if payload
        .get("is_worktree")
        .and_then(JsonValue::as_bool)
        .unwrap_or(false)
    {
        json!({
            "name": cloned_field(payload, "worktree_name"),
        })
    } else {
        JsonValue::Null
    };
    json!({
        "contract": AGENT_ACTION_JSON_CONTRACT,
        "command": "status",
        "ok": true,
        "repo_name": cloned_field(payload, "repo_name"),
        "line_name": cloned_field(payload, "current_line"),
        "head_snapshot_id": cloned_field(payload, "head_snapshot_id"),
        "workspace": {
            "status": cloned_field(payload, "workspace_status"),
            "dirty": cloned_field(payload, "workspace_dirty"),
            "changed_count": cloned_field(payload, "workspace_changed_count"),
            "modified_count": cloned_field(payload, "workspace_modified_count"),
            "missing_count": cloned_field(payload, "workspace_missing_count"),
            "untracked_count": cloned_field(payload, "workspace_untracked_count"),
        },
        "worktree": worktree,
        "next_action": next_action,
        "evidence": compact_evidence("ait status"),
    })
}

/// A read-only command that returns the complete state behind a compact
/// payload without repeating the mutation that produced it.
fn compact_evidence(command: impl Into<String>) -> JsonValue {
    json!({ "command": command.into() })
}

fn compact_evidence_for_id(prefix: &str, id: Option<&str>) -> JsonValue {
    match id.map(str::trim).filter(|value| !value.is_empty()) {
        Some(id) => compact_evidence(format!("{prefix} {id}")),
        None => JsonValue::Null,
    }
}

fn shell_quote_text(text: &str) -> String {
    if text.chars().all(|character| {
        character.is_ascii_alphanumeric() || matches!(character, '/' | '-' | '_' | '.' | ':')
    }) {
        text.to_string()
    } else {
        format!("'{}'", text.replace('\'', "'\"'\"'"))
    }
}

pub(crate) fn compact_task_start_payload(payload: &JsonValue) -> JsonValue {
    let worktree = payload.get("worktree").unwrap_or(&JsonValue::Null);
    let edit_root = worktree.get("path").and_then(JsonValue::as_str);
    let edit_root_source = if worktree.get("root_source").and_then(JsonValue::as_str)
        == Some(crate::task_worktree_layout::EXPLICIT_TASK_WORKTREE_ROOT_SOURCE)
    {
        "explicit"
    } else {
        "managed"
    };
    let next_action = edit_root.map_or(JsonValue::Null, |path| {
        json!({
            "code": "enter_worktree",
            "command": format!("cd {}", shell_quote_text(path)),
        })
    });
    json!({
        "contract": AGENT_ACTION_JSON_CONTRACT,
        "command": "task.start",
        "ok": true,
        "task_id": cloned_field(payload, "task_id"),
        "line_name": cloned_field(worktree, "current_line"),
        "head_snapshot_id": cloned_field(worktree, "head_snapshot_id"),
        "worktree_name": cloned_field(worktree, "name"),
        "edit_root": edit_root,
        "edit_root_source": edit_root_source,
        "next_action": next_action,
        "evidence": compact_evidence_for_id(
            "ait task show",
            payload.get("task_id").and_then(JsonValue::as_str),
        ),
    })
}

pub(crate) fn compact_commit_create_payload(payload: &JsonValue) -> JsonValue {
    json!({
        "contract": AGENT_ACTION_JSON_CONTRACT,
        "command": "snapshot.create",
        "ok": true,
        "snapshot_id": cloned_field(payload, "snapshot_id"),
        "task_id": cloned_field(payload, "task_id"),
        "change_id": cloned_field(payload, "change_id"),
        "line_name": cloned_field(payload, "line_name"),
        "parent_snapshot_id": cloned_field(payload, "parent_snapshot_id"),
        "message": cloned_field(payload, "message"),
        "evidence": compact_evidence_for_id(
            "ait commit show",
            payload.get("snapshot_id").and_then(JsonValue::as_str),
        ),
    })
}

fn compact_nested_status(payload: &JsonValue, field: &str) -> JsonValue {
    payload
        .get(field)
        .and_then(|value| value.get("status"))
        .cloned()
        .unwrap_or(JsonValue::Null)
}

pub(crate) fn compact_task_finish_payload(payload: &JsonValue) -> JsonValue {
    let task_id = string_field(
        payload
            .get("task_id")
            .or_else(|| payload.get("task").and_then(|task| task.get("task_id"))),
    );
    let exact_change = string_field(
        payload
            .get("change_ref")
            .or_else(|| payload.get("change_id")),
    );
    let recovery = payload
        .get("closeout_recovery")
        .filter(|value| value.is_object())
        .map(|value| {
            let mut action = json!({
                "code": cloned_field(value, "code"),
                "command": value.get("command").and_then(JsonValue::as_str).map(|command| {
                    task_command_text(command, &task_id, &task_id, &exact_change)
                }),
            });
            for field in ["detail", "cwd"] {
                if let Some(value) = value.get(field).filter(|value| !value.is_null()) {
                    action[field] = value.clone();
                }
            }
            action
        })
        .unwrap_or(JsonValue::Null);
    let mode = payload
        .get("mode")
        .cloned()
        .or_else(|| {
            payload
                .get("task_land_contract")
                .and_then(|contract| contract.get("scope"))
                .cloned()
        })
        .unwrap_or(JsonValue::Null);
    let mut summary = json!({
        "contract": AGENT_ACTION_JSON_CONTRACT,
        "command": "task.finish",
        "ok": task_finish_exit_code(payload) == 0,
        "mode": mode,
        "task_id": cloned_field(payload, "task_id"),
        "patchset_id": cloned_public_patchset_field(payload, "patchset_id"),
        "target_line": cloned_field(payload, "target_line"),
        "landed_snapshot_id": cloned_field(payload, "landed_snapshot_id"),
        "closeout": {
            "status": cloned_field(payload, "closeout_status"),
            "task_status": cloned_field(payload, "task_status"),
            "change_status": cloned_field(payload, "change_status"),
            "worktree_status": compact_nested_status(payload, "bound_worktree_cleanup"),
            "line_status": compact_nested_status(payload, "bound_line_closeout"),
            "plan_status": compact_nested_status(payload, "plan_checklist_closeout"),
            "plan_markdown_status": compact_nested_status(payload, "plan_markdown_materialization"),
        },
        "post_finish_hooks": compact_post_finish_hooks(payload),
        "next_action": recovery,
        "evidence": compact_evidence_for_id("ait task audit", Some(task_id.as_str())),
    });
    if let Some(handoff) = payload.get("team_handoff") {
        summary["team_handoff"] = handoff.clone();
    }
    if let Some(log) = payload.get("team_finish_log") {
        summary["team_finish_log"] = log.clone();
    }
    let mut issues = json!({});
    for field in [
        "bound_worktree_cleanup",
        "bound_line_closeout",
        "plan_checklist_closeout",
        "plan_markdown_materialization",
    ] {
        let Some(component) = payload.get(field) else {
            continue;
        };
        if !matches!(
            component.get("status").and_then(JsonValue::as_str),
            Some("failed" | "blocked" | "partial" | "deferred")
        ) {
            continue;
        }
        let mut detail = json!({});
        for key in ["reason", "error", "detail", "path"] {
            if let Some(value) = component.get(key).filter(|value| !value.is_null()) {
                detail[key] = value.clone();
            }
        }
        if detail.as_object().is_some_and(|object| !object.is_empty()) {
            issues[field] = detail;
        }
    }
    if issues.as_object().is_some_and(|object| !object.is_empty()) {
        summary["closeout"]["issues"] = issues;
    }
    summary
}

fn compact_post_finish_hooks(payload: &JsonValue) -> JsonValue {
    let Some(result) = payload
        .get(POST_FINISH_HOOKS_PAYLOAD_KEY)
        .and_then(JsonValue::as_object)
    else {
        return JsonValue::Null;
    };
    let mut summary = json!({
        "status": result.get("status").cloned().unwrap_or(JsonValue::Null),
        "configured_count": result.get("configured_count").cloned().unwrap_or(JsonValue::Null),
        "failed_count": result.get("failed_count").cloned().unwrap_or(JsonValue::Null),
    });
    if matches!(
        result.get("status").and_then(JsonValue::as_str),
        Some("failed" | "partial")
    ) {
        if let Some(error) = result.get("error") {
            summary["error"] = error.clone();
        }
        if let Some(root) = result.get("repo_root") {
            summary["cwd"] = root.clone();
        }
    }
    let failures: Vec<JsonValue> = result
        .get("hooks")
        .and_then(JsonValue::as_array)
        .into_iter()
        .flatten()
        .filter(|entry| {
            !matches!(
                entry.get("status").and_then(JsonValue::as_str),
                Some("succeeded" | "skipped")
            )
        })
        .map(|entry| {
            let mut failure = json!({});
            for field in ["index", "status", "run", "exit_code", "on_failure"] {
                if let Some(value) = entry.get(field) {
                    failure[field] = value.clone();
                }
            }
            if let Some(detail) = ait_cli::post_finish_hooks::hook_failure_diagnostic(entry) {
                failure["diagnostic"] = json!(detail);
            }
            failure
        })
        .collect();
    if !failures.is_empty() {
        summary["failures"] = json!(failures);
        if let Some(root) = result.get("repo_root") {
            summary["cwd"] = root.clone();
        }
    }
    summary
}

fn bounded_evidence_text(
    rows: &[JsonValue],
    columns: &[&str],
    show_all: bool,
    limit: usize,
    all_command: &str,
) -> String {
    let shown = if show_all || rows.len() <= limit {
        rows
    } else {
        &rows[..limit]
    };
    let mut output = crate::render::list_text(shown, columns);
    if shown.len() < rows.len() {
        output.push_str(&format!(
            "\nshown: {}/{}\nmore: {all_command}",
            shown.len(),
            rows.len()
        ));
    }
    output
}

fn bounded_ordered_json_payload(payload: &JsonValue, show_all: bool, limit: usize) -> JsonValue {
    let Some(rows) = payload.as_array() else {
        return payload.clone();
    };
    if show_all || rows.len() <= limit {
        return payload.clone();
    }
    JsonValue::Array(rows.iter().take(limit).cloned().collect())
}

fn row_recency_key(row: &JsonValue) -> String {
    for field in [
        "updated_at",
        "created_at",
        "task_seq",
        "change_seq",
        "head_revision_number",
    ] {
        let value = string_field(row.get(field));
        if !value.is_empty() {
            return value;
        }
    }
    String::new()
}

fn row_identity_key(row: &JsonValue) -> String {
    for field in ["change_ref", "task_id", "plan_id", "snapshot_id", "line_id"] {
        let value = string_field(row.get(field));
        if !value.is_empty() {
            return value;
        }
    }
    String::new()
}

fn row_agent_priority(row: &JsonValue) -> i64 {
    if let Some(priority) = row.get("_agent_priority").and_then(JsonValue::as_i64) {
        return priority;
    }
    if row.get("publication_state").and_then(JsonValue::as_str) == Some("local_draft") {
        return 1;
    }
    0
}

fn agent_list_text(
    rows: &[JsonValue],
    columns: &[&str],
    show_all: bool,
    terminal_statuses: &[&str],
    matching_label: Option<&str>,
    all_command: &str,
) -> String {
    let (matching, matching_count, total_count) =
        select_agent_list_rows(rows, show_all, terminal_statuses);
    let mut output = crate::render::list_text(&matching, columns);

    if show_all || (matching.len() == total_count && matching_count == total_count) {
        return output;
    }
    match matching_label {
        Some(label) if matching_count < total_count => {
            if matching.len() < matching_count {
                output.push_str(&format!(
                    "\nshown: {}/{} {label} ({} total)",
                    matching.len(),
                    matching_count,
                    total_count
                ));
            } else {
                output.push_str(&format!(
                    "\nshown: {} {label} ({} total)",
                    matching.len(),
                    total_count
                ));
            }
        }
        _ => output.push_str(&format!("\nshown: {}/{}", matching.len(), total_count)),
    }
    output.push_str(&format!("\nmore: {all_command}"));
    output
}

fn select_agent_list_rows(
    rows: &[JsonValue],
    show_all: bool,
    terminal_statuses: &[&str],
) -> (Vec<JsonValue>, usize, usize) {
    let total_count = rows.len();
    let mut matching = rows.to_vec();
    matching.sort_by(|left, right| {
        row_agent_priority(right)
            .cmp(&row_agent_priority(left))
            .then_with(|| row_recency_key(right).cmp(&row_recency_key(left)))
            .then_with(|| row_identity_key(right).cmp(&row_identity_key(left)))
    });
    if !show_all && !terminal_statuses.is_empty() {
        matching.retain(|row| {
            let status = string_field(row.get("status"));
            !terminal_statuses.iter().any(|terminal| status == *terminal)
        });
    }
    let matching_count = matching.len();
    if !show_all {
        matching.truncate(DEFAULT_AGENT_TEXT_LIST_LIMIT);
    }
    (matching, matching_count, total_count)
}

fn agent_list_json_payload(
    payload: &JsonValue,
    show_all: bool,
    terminal_statuses: &[&str],
) -> JsonValue {
    let Some(rows) = payload.as_array() else {
        return payload.clone();
    };
    let (selected, _, _) = select_agent_list_rows(rows, show_all, terminal_statuses);
    JsonValue::Array(selected)
}

pub(crate) fn scoped_all_command(base: &str, local: bool, remote: Option<&str>) -> String {
    let mut command = format!("{base} --all");
    if local {
        command.push_str(" --local");
    } else if let Some(remote) = remote.filter(|value| !value.trim().is_empty()) {
        command.push_str(" --remote ");
        command.push_str(&shell_quote_text(remote));
    }
    command
}

pub(crate) fn compact_review_show_payload(payload: &JsonValue) -> JsonValue {
    let Some(obj) = payload.as_object() else {
        return payload.clone();
    };

    let mut compact = ait_core::json_support::JsonMap::new();
    for field in [
        "current_patchset_id",
        "approvals",
        "blocking",
        "comments",
        "task_approvals",
        "team_approvals",
        "human_approvals",
        "human_task_approvals",
        "independent_human_approvals",
        "independent_task_approvals",
        "code_review_summaries",
        "code_review_summary_reviewers",
    ] {
        if let Some(value) = obj.get(field) {
            let value = if field.ends_with("patchset_id") {
                value
                    .as_str()
                    .map(ait_core::public_references::public_patchset_reference)
                    .map(JsonValue::String)
                    .unwrap_or_else(|| value.clone())
            } else {
                value.clone()
            };
            compact.insert(field.to_string(), value);
        }
    }

    if let Some(rows) = obj.get("review_requests").and_then(JsonValue::as_array) {
        let compact_rows = rows
            .iter()
            .filter_map(JsonValue::as_object)
            .map(|row| {
                let mut compact_row = ait_core::json_support::JsonMap::new();
                for field in ["patchset_id", "reviewer_group"] {
                    if let Some(value) = row.get(field) {
                        let value = if field.ends_with("patchset_id") {
                            value
                                .as_str()
                                .map(ait_core::public_references::public_patchset_reference)
                                .map(JsonValue::String)
                                .unwrap_or_else(|| value.clone())
                        } else {
                            value.clone()
                        };
                        compact_row.insert(field.to_string(), value);
                    }
                }
                JsonValue::Object(compact_row)
            })
            .collect::<Vec<_>>();
        compact.insert(
            "review_requests".to_string(),
            JsonValue::Array(compact_rows),
        );
    }

    JsonValue::Object(compact)
}

pub(crate) fn compact_policy_show_payload(payload: &JsonValue) -> JsonValue {
    let Some(obj) = payload.as_object() else {
        return payload.clone();
    };

    let mut compact = ait_core::json_support::JsonMap::new();
    for field in [
        "policy_id",
        "patchset_id",
        "decision",
        "content_class",
        "author_class",
        "effective_requirements",
        "evaluated_at",
        "next_action",
    ] {
        if let Some(value) = obj.get(field) {
            let value = if field.ends_with("patchset_id") {
                value
                    .as_str()
                    .map(ait_core::public_references::public_patchset_reference)
                    .map(JsonValue::String)
                    .unwrap_or_else(|| value.clone())
            } else {
                value.clone()
            };
            compact.insert(field.to_string(), value);
        }
    }

    if let Some(rows) = obj.get("checks").and_then(JsonValue::as_array) {
        let compact_rows = rows
            .iter()
            .filter_map(JsonValue::as_object)
            .map(|row| {
                let mut compact_row = ait_core::json_support::JsonMap::new();
                for field in ["name", "status"] {
                    if let Some(value) = row.get(field) {
                        compact_row.insert(field.to_string(), value.clone());
                    }
                }
                JsonValue::Object(compact_row)
            })
            .collect::<Vec<_>>();
        compact.insert("checks".to_string(), JsonValue::Array(compact_rows));
    }

    JsonValue::Object(compact)
}

pub(crate) fn result_text(
    title: &str,
    payload: &JsonValue,
    fields: &[&str],
) -> Result<String, String> {
    let command = crate::cli_result::legacy_title_command(title);
    let public = command
        .map(|command| crate::cli_result::project_owned_data(command, payload))
        .transpose()?;
    let obj = public
        .as_ref()
        .unwrap_or(payload)
        .as_object()
        .ok_or_else(|| format!("{title} payload must decode to an object."))?;
    let rows = fields
        .iter()
        .map(|field| {
            (
                command
                    .map(|command| crate::cli_result::public_field_name(command, field))
                    .unwrap_or(field),
                string_field(
                    obj.get(
                        command
                            .map(|command| crate::cli_result::public_field_name(command, field))
                            .unwrap_or(field),
                    ),
                ),
            )
        })
        .collect::<Vec<_>>();
    let canonical_title = command.map(|command| {
        if command == crate::cli_result::CliCommandId::CommitCreate {
            "ait commit".into()
        } else {
            format!("ait {}", command.as_str().replace('.', " "))
        }
    });
    Ok(crate::render::key_values_text(
        canonical_title.as_deref().unwrap_or(title),
        &rows,
    ))
}

fn emit_result(
    title: &str,
    payload: &JsonValue,
    json_output: bool,
    fields: &[&str],
) -> Result<(), String> {
    if json_output {
        return print_json(payload);
    }
    println!("{}", result_text(title, payload, fields)?);
    Ok(())
}

fn emit_auth_bindings_result(payload: &JsonValue, json_output: bool) -> Result<(), String> {
    if json_output {
        return print_json(payload);
    }
    println!("{}", crate::binding_output::format_auth_bindings(payload)?);
    Ok(())
}

pub(crate) fn status_result_text(payload: &JsonValue) -> Result<String, String> {
    let obj = payload
        .as_object()
        .ok_or_else(|| "status payload must decode to an object.".to_string())?;
    let current_line = string_field(obj.get("current_line"));
    let head_snapshot =
        crate::commit_identity::public_commit_id(&string_field(obj.get("head_snapshot_id")))
            .into_owned();
    let line = if current_line.is_empty() {
        head_snapshot
    } else if head_snapshot.is_empty() {
        current_line
    } else {
        format!("{current_line} @ {head_snapshot}")
    };
    let workspace_status = string_field_or_default(obj.get("workspace_status"), "unknown");
    let changed_count = obj
        .get("workspace_changed_count")
        .and_then(JsonValue::as_i64)
        .unwrap_or(0);
    let workspace = if changed_count > 0 {
        format!("{workspace_status} ({changed_count} changed)")
    } else {
        workspace_status
    };
    let mut rows = vec![
        ("repo", string_field(obj.get("repo_name"))),
        ("worktree", string_field(obj.get("worktree_name"))),
        ("branch", line),
        ("workspace", workspace),
    ];

    if let Some(worktree_hygiene) = obj.get("worktree_hygiene") {
        let cleanup = worktree_hygiene
            .get("cleanup_candidate_count")
            .and_then(JsonValue::as_i64)
            .unwrap_or(0);
        let manual = worktree_hygiene
            .get("manual_review_candidate_count")
            .and_then(JsonValue::as_i64)
            .unwrap_or(0);
        let stale = worktree_hygiene
            .get("stale_count")
            .and_then(JsonValue::as_i64)
            .unwrap_or(0);
        if cleanup + manual + stale > 0 {
            rows.push((
                "worktrees",
                format!("{cleanup} cleanup, {manual} manual, {stale} stale"),
            ));
        }
    }
    if let Some(line_hygiene) = obj.get("line_hygiene") {
        let cleanup = line_hygiene
            .get("candidate_count")
            .and_then(JsonValue::as_i64)
            .unwrap_or(0);
        let protected = line_hygiene
            .get("protected_count")
            .and_then(JsonValue::as_i64)
            .unwrap_or(0);
        if cleanup + protected > 0 {
            rows.push(("branches", format!("{cleanup} cleanup, {protected} protected")));
        }
    }
    let mut reconciliation_next = String::new();
    if let Some(reconciliation) = obj.get("reconciliation") {
        let safe = reconciliation
            .get("safe_finding_count")
            .and_then(JsonValue::as_i64)
            .unwrap_or(0);
        let manual = reconciliation
            .get("manual_resolution_count")
            .and_then(JsonValue::as_i64)
            .unwrap_or(0);
        let protected = reconciliation
            .get("protected_count")
            .and_then(JsonValue::as_i64)
            .unwrap_or(0);
        let mut findings = Vec::new();
        if safe > 0 {
            findings.push(format!("{safe} safe"));
        }
        if manual > 0 {
            findings.push(format!("{manual} manual"));
        }
        if protected > 0 {
            findings.push(format!("{protected} protected"));
        }
        reconciliation_next = status_reconciliation_next(reconciliation, safe, manual, protected);
        if !findings.is_empty() {
            rows.push(("reconciliation", findings.join(", ")));
        }
    }
    let mut lines = vec![crate::render::key_values_text("ait status", &rows)];
    if changed_count > 0 {
        let sample = json_string_array(obj.get("workspace_changed_paths_sample"));
        if !sample.is_empty() {
            lines.push(format!("changed: {}", sample.join(", ")));
        }
        if sample.len() < changed_count as usize {
            lines.push(format!(
                "shown: {}/{} changed paths",
                sample.len(),
                changed_count
            ));
        }
        lines.push("next: ait diff".into());
    } else if !reconciliation_next.is_empty() {
        lines.push(format!("next: {reconciliation_next}"));
    }

    Ok(lines.join("\n"))
}

fn emit_status_result(
    payload: &JsonValue,
    json_output: bool,
    full_output: bool,
) -> Result<(), String> {
    if json_output {
        return if full_output {
            print_json(payload)
        } else {
            print_json(&compact_status_payload(payload))
        };
    }
    println!("{}", status_result_text(payload)?);
    Ok(())
}
fn status_reconciliation_next(
    reconciliation: &JsonValue,
    safe: i64,
    manual: i64,
    protected: i64,
) -> String {
    if safe > 0 {
        let command = string_field(reconciliation.get("next_command"));
        if command.is_empty() {
            "ait workflow reconcile --dry-run".to_string()
        } else {
            command
        }
    } else if manual + protected > 0 {
        "ait workflow reconcile --dry-run".to_string()
    } else {
        String::new()
    }
}

fn emit_remote_list_result(payload: &JsonValue, json_output: bool) -> Result<(), String> {
    if json_output {
        return print_json(payload);
    }
    println!("{}", remote_list_text(payload)?);
    Ok(())
}

pub(crate) fn remote_list_text(payload: &JsonValue) -> Result<String, String> {
    let rows = payload
        .as_array()
        .ok_or_else(|| "remote list payload must decode to a list.".to_string())?;
    Ok(crate::render::list_text(
        rows,
        &[
            "name",
            "url",
            "repo_name",
            "is_default_push",
            "is_default_pull",
        ],
    ))
}

fn emit_remote_add_result(payload: &JsonValue, json_output: bool) -> Result<(), String> {
    if json_output {
        return print_json(payload);
    }
    println!("{}", render_remote_add_text(payload)?);
    Ok(())
}

pub(crate) fn render_remote_add_text(payload: &JsonValue) -> Result<String, String> {
    let obj = payload
        .as_object()
        .ok_or_else(|| "remote add payload must decode to an object.".to_string())?;
    let mut lines = vec![
        "ait-cli remote add".to_string(),
        format!("name: {}", string_field(obj.get("name"))),
        format!("url: {}", string_field(obj.get("url"))),
        format!("repo_name: {}", string_field(obj.get("repo_name"))),
        format!(
            "is_default_push: {}",
            string_field(obj.get("is_default_push"))
        ),
        format!(
            "is_default_pull: {}",
            string_field(obj.get("is_default_pull"))
        ),
        format!("created_at: {}", string_field(obj.get("created_at"))),
    ];
    if let Some(patch_ci) = obj.get("patch_ci").and_then(JsonValue::as_object) {
        let suites = patch_ci
            .get("blocking_suite_ids")
            .and_then(JsonValue::as_array)
            .map(|values| {
                values
                    .iter()
                    .filter_map(JsonValue::as_str)
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default();
        lines.extend([
            String::new(),
            "Patchset CI".to_string(),
            format!("status: {}", string_field(patch_ci.get("status"))),
            format!("manifest: {}", string_field(patch_ci.get("manifest_path"))),
            format!("blocking_suites: {suites}"),
        ]);
        if patch_ci
            .get("required")
            .and_then(JsonValue::as_bool)
            .unwrap_or(false)
        {
            lines.extend([
                "Configure test commands at `suites[].runner.commands`.".to_string(),
                "Keep `plane: patchset`, `mode: gate`, and `default_blocking: true`.".to_string(),
                "After future CI changes, create a new commit before pushing.".to_string(),
            ]);
        } else {
            lines.push(
                "The effective local policy does not require Patchset tests; no manifest was generated."
                    .to_string(),
            );
        }
    }
    Ok(lines.join("\n"))
}

fn emit_doctor_result(title: &str, payload: &JsonValue, json_output: bool) -> Result<(), String> {
    if json_output {
        return print_json(payload);
    }
    println!("{}", render_doctor_text(title, payload)?);
    Ok(())
}

fn json_string_array(value: Option<&JsonValue>) -> Vec<String> {
    value
        .and_then(JsonValue::as_array)
        .map(|values| {
            values
                .iter()
                .filter_map(JsonValue::as_str)
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default()
}

fn emit_queue_summary_result(payload: &JsonValue, json_output: bool) -> Result<(), String> {
    if json_output {
        return print_json(payload);
    }
    println!("{}", queue_summary_text(payload)?);
    Ok(())
}

pub(crate) fn queue_summary_text(payload: &JsonValue) -> Result<String, String> {
    let obj = payload
        .as_object()
        .ok_or_else(|| "queue summary payload must decode to an object.".to_string())?;
    let summary = obj
        .get("summary")
        .and_then(JsonValue::as_object)
        .ok_or_else(|| "queue summary payload is missing summary.".to_string())?;
    let remote = obj
        .get("remote")
        .and_then(JsonValue::as_object)
        .ok_or_else(|| "queue summary payload is missing remote.".to_string())?;
    let mut output = crate::render::key_values_text(
        "ait-cli queue summary",
        &[
            ("repo", string_field(obj.get("repo_name"))),
            ("remote", {
                let remote_name = string_field(remote.get("remote_name"));
                if remote_name.is_empty() {
                    string_field(remote.get("repo_name"))
                } else {
                    remote_name
                }
            }),
            (
                "shared tasks",
                string_field(summary.get("shared_task_count")),
            ),
            (
                "ready to finish",
                string_field(summary.get("ready_to_land_count")),
            ),
            (
                "review inbox",
                string_field(summary.get("reviewer_inbox_count")),
            ),
            (
                "local draft tasks",
                string_field(summary.get("local_draft_task_count")),
            ),
            (
                "workspace changed",
                string_field(summary.get("workspace_changed_count")),
            ),
            (
                "dirty worktrees",
                string_field(summary.get("dirty_worktree_count")),
            ),
            (
                "stale worktrees",
                string_field(summary.get("stale_worktree_count")),
            ),
            ("stale tasks", string_field(summary.get("stale_task_count"))),
        ],
    );
    let stale = summary
        .get("stale_task_count")
        .and_then(JsonValue::as_i64)
        .unwrap_or(0);
    if stale > 0 {
        output.push_str(&format!(
            "\nstale: {stale} active local Task(s) without an update for 30+ days; review with `ait task list --all --local`, then `ait task abandon <task-id> --local` each one that is done."
        ));
    }
    if let Some(error) = remote.get("error").and_then(JsonValue::as_str) {
        if !error.trim().is_empty() {
            output.push_str(&format!("\n\nremote summary unavailable\n- {error}"));
        }
    }
    Ok(output)
}

fn emit_task_audit_result(
    task_id: &str,
    payload: &JsonValue,
    json_output: bool,
) -> Result<(), String> {
    if json_output {
        return print_json(payload);
    }
    println!("{}", task_audit_result_text(task_id, payload)?);
    Ok(())
}

pub(crate) fn task_audit_result_text(task_id: &str, payload: &JsonValue) -> Result<String, String> {
    let public =
        crate::cli_result::public_text_data(crate::cli_result::CliCommandId::TaskAudit, payload)?;
    let payload = &public;
    let change_rows = payload.get("changes").and_then(JsonValue::as_array);
    let active = change_rows.map_or(0, |rows| {
        rows.iter()
            .filter(|row| {
                let change = row.get("change").unwrap_or(row);
                !matches!(
                    string_field(change.get("status")).as_str(),
                    "landed" | "archived" | "superseded" | "canceled" | "abandoned"
                )
            })
            .count()
    });
    let display = if active <= 1 {
        task_workflow_display_payload(payload, task_id)
    } else {
        payload.clone()
    };
    let payload = &display;
    let obj = payload
        .as_object()
        .ok_or_else(|| "task audit payload must decode to an object.".to_string())?;
    let task = obj
        .get("task")
        .and_then(JsonValue::as_object)
        .ok_or_else(|| "task audit task must decode to an object.".to_string())?;
    let summary = obj
        .get("summary")
        .and_then(JsonValue::as_object)
        .ok_or_else(|| "task audit summary must decode to an object.".to_string())?;
    let workflow = obj
        .get("workflow")
        .and_then(JsonValue::as_object)
        .ok_or_else(|| "task audit workflow must decode to an object.".to_string())?;
    let target = obj
        .get("target")
        .and_then(JsonValue::as_object)
        .ok_or_else(|| "task audit target must decode to an object.".to_string())?;
    let task_land_closeout = obj.get("task_land_closeout").and_then(JsonValue::as_object);
    let task_status = string_field(task.get("status"));
    let workflow_state = string_field(workflow.get("state"));
    let action = obj
        .get("recommended_action")
        .or_else(|| obj.get("next_action"))
        .and_then(JsonValue::as_object);
    let action_code = action
        .map(|value| string_field(value.get("code")))
        .unwrap_or_default();
    let state = match (task_status.is_empty(), workflow_state.is_empty()) {
        (false, false) if task_status != workflow_state => {
            format!("{task_status} / {workflow_state}")
        }
        (false, _) => task_status,
        (_, false) => workflow_state,
        _ => String::new(),
    };
    let mut rows = vec![
        ("title", string_field(task.get("title"))),
        ("state", state),
        ("result", string_field(summary.get("verdict"))),
        ("target", string_field(target.get("line_name"))),
    ];
    let workflow_reason = string_field(workflow.get("reason"));
    if let Some(label) = task_audit_reason_label(&action_code) {
        rows.push((label, workflow_reason));
    }
    if let Some(closeout) = task_land_closeout {
        let closeout_status = string_field(closeout.get("status"));
        if !closeout_status.is_empty() && closeout_status != "pending_task_land" {
            rows.push(("closeout", closeout_status));
        }
    }
    let mut output = crate::render::key_values_text(&format!("ait task audit {task_id}"), &rows);
    if let Some(action) = action {
        let label = string_field(action.get("label"));
        let detail = string_field(action.get("detail"));
        if action_code != "none" && (!label.is_empty() || !detail.is_empty()) {
            let rendered = match (label.is_empty(), detail.is_empty()) {
                (false, false) => format!("{label} — {detail}"),
                (false, true) => label,
                (true, false) => detail,
                (true, true) => String::new(),
            };
            if !rendered.is_empty() {
                output.push_str(&format!("\naction: {rendered}"));
            }
        }
    }
    if let Some(recovery) = task_land_closeout
        .and_then(|closeout| closeout.get("recovery"))
        .and_then(JsonValue::as_object)
    {
        let detail = string_field(recovery.get("detail"));
        let command = string_field(recovery.get("command"));
        if !detail.is_empty() || !command.is_empty() {
            if !detail.is_empty() {
                output.push_str(&format!("\nrecovery: {detail}"));
            }
            if !command.is_empty() {
                output.push_str(&format!("\nnext: {command}"));
            }
        }
    }
    if active > 1 {
        output.push('\n');
        output.push_str("\nmultiple internal work records: no public selector is available");
        output.push_str(&format!("\nevidence: ait task audit {task_id}"));
    }
    Ok(output)
}

fn task_audit_reason_label(action_code: &str) -> Option<&'static str> {
    match action_code {
        "continue_task_work" | "create_change" => Some("pending"),
        "none" => None,
        code if code.contains("blocked") => Some("blocker"),
        _ => Some("attention"),
    }
}

fn emit_review_code_submit_result(payload: &JsonValue, json_output: bool) -> Result<(), String> {
    if json_output {
        return print_json(payload);
    }
    println!("{}", review_code_submit_text(payload)?);
    Ok(())
}

pub(crate) fn review_code_submit_text(payload: &JsonValue) -> Result<String, String> {
    let task_review = payload
        .get("task_review")
        .and_then(JsonValue::as_object)
        .ok_or_else(|| "review code submit payload is missing task_review.".to_string())?;
    Ok(crate::render::key_values_text(
        "ait-cli review code submit",
        &[
            ("patchset_id", string_field(payload.get("patchset_id"))),
            ("code_reviewer", string_field(payload.get("reviewer"))),
            ("code_action", string_field(payload.get("action"))),
            ("task_review_mode", string_field(task_review.get("mode"))),
            (
                "task_review_status",
                string_field(task_review.get("status")),
            ),
            ("task_reviewer", string_field(task_review.get("reviewer"))),
        ],
    ))
}

pub(crate) fn review_code_template_text(payload: &JsonValue) -> Result<String, String> {
    let obj = payload
        .as_object()
        .ok_or_else(|| "review code template payload must decode to an object.".to_string())?;
    Ok(string_field(obj.get("template")))
}

pub(crate) fn review_show_text(payload: &JsonValue) -> Result<String, String> {
    let obj = payload
        .as_object()
        .ok_or_else(|| "review show payload must decode to an object.".to_string())?;
    let mut output = crate::render::key_values_text(
        "ait-cli review show",
        &[
            (
                "current_patchset_id",
                string_field(obj.get("current_patchset_id")),
            ),
            (
                "approvals",
                string_field_or_default(obj.get("approvals"), "0"),
            ),
            (
                "blocking",
                string_field_or_default(obj.get("blocking"), "0"),
            ),
            (
                "comments",
                string_field_or_default(obj.get("comments"), "0"),
            ),
        ],
    );
    if let Some(rows) = obj
        .get("review_requests")
        .and_then(JsonValue::as_array)
        .filter(|rows| !rows.is_empty())
    {
        output.push_str("\n\n");
        output.push_str(&crate::render::list_text(
            rows,
            &["patchset_id", "reviewer_group", "note"],
        ));
    }
    if let Some(rows) = obj
        .get("reviews")
        .and_then(JsonValue::as_array)
        .filter(|rows| !rows.is_empty())
    {
        output.push_str("\n\n");
        output.push_str(&crate::render::list_text(
            rows,
            &["reviewer", "patchset_id", "action", "blocking", "comment"],
        ));
    }
    Ok(output)
}

pub(crate) fn policy_show_text(payload: &JsonValue) -> Result<String, String> {
    let obj = payload
        .as_object()
        .ok_or_else(|| "policy show payload must decode to an object.".to_string())?;
    let mut output = crate::render::key_values_text(
        "ait-cli policy show",
        &[
            ("policy_id", string_field(obj.get("policy_id"))),
            ("patchset_id", string_field(obj.get("patchset_id"))),
            ("decision", string_field(obj.get("decision"))),
            ("evaluated_at", string_field(obj.get("evaluated_at"))),
        ],
    );
    if let Some(rows) = obj
        .get("checks")
        .and_then(JsonValue::as_array)
        .filter(|rows| !rows.is_empty())
    {
        output.push_str("\n\n");
        output.push_str(&crate::render::list_text(
            rows,
            &["name", "status", "message"],
        ));
    }
    if let Some(next) = obj.get("next_action") {
        if let Some(summary) = next.get("summary").and_then(JsonValue::as_str) {
            output.push_str(&format!("\n\n{summary}"));
        }
        if let Some(command) = next.get("command").and_then(JsonValue::as_str) {
            output.push_str(&format!("\nNext: `{command}`"));
        }
    }
    Ok(output)
}

pub(crate) fn required_object_string_field(
    payload: &JsonValue,
    key: &str,
) -> Result<String, String> {
    let value = payload
        .as_object()
        .and_then(|obj| obj.get(key))
        .ok_or_else(|| format!("worktree payload is missing `{key}`."))?;
    let rendered = string_field(Some(value));
    if rendered.is_empty() {
        Err(format!("worktree payload has an empty `{key}` field."))
    } else {
        Ok(rendered)
    }
}

pub(crate) fn worktree_open_path_text(payload: &JsonValue) -> Result<String, String> {
    let open_path = string_field(payload.get("open_path"));
    if !open_path.is_empty() {
        return Ok(open_path);
    }
    let alias_path = string_field(payload.get("alias_path"));
    if !alias_path.is_empty() {
        return Ok(alias_path);
    }
    required_object_string_field(payload, "path")
}

pub(crate) fn task_start_progress_line(payload: &JsonValue) -> Option<String> {
    let phase = payload.get("phase").and_then(JsonValue::as_str)?.trim();
    let open_path = payload
        .get("open_path")
        .and_then(JsonValue::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty());
    match phase {
        "plan_sync_started" => Some(format!(
            "synchronizing Plan source: {} ({})",
            payload
                .get("artifact_path")
                .and_then(JsonValue::as_str)
                .unwrap_or("unknown"),
            payload
                .get("scope")
                .and_then(JsonValue::as_str)
                .unwrap_or("unknown")
        )),
        "plan_synced" => Some(format!(
            "Plan synchronized: {}",
            payload
                .get("plan_id")
                .and_then(JsonValue::as_str)
                .unwrap_or("unknown")
        )),
        "plan_item_validated" => Some(format!(
            "Plan item taskable: {} (title source: {})",
            payload
                .get("plan_item_ref")
                .and_then(JsonValue::as_str)
                .unwrap_or("unknown"),
            payload
                .get("title_source")
                .and_then(JsonValue::as_str)
                .unwrap_or("unknown")
        )),
        "task_created" => Some(format!(
            "task created: {}",
            payload
                .get("task_id")
                .and_then(JsonValue::as_str)
                .unwrap_or("unknown")
        )),
        "change_created" => Some("work initialized".to_string()),
        "worktree_bootstrap_started" => {
            let worktree_name = payload
                .get("worktree_name")
                .and_then(JsonValue::as_str)
                .unwrap_or("unknown");
            Some(match open_path {
                Some(path) => {
                    format!("starting bound worktree bootstrap: {worktree_name} at {path}")
                }
                None => format!("starting bound worktree bootstrap: {worktree_name}"),
            })
        }
        "aligning_main_seed" => Some(format!(
            "aligning main-seed to {}@{}",
            payload
                .get("line_name")
                .and_then(JsonValue::as_str)
                .unwrap_or("main"),
            payload
                .get("seed_snapshot_id")
                .and_then(JsonValue::as_str)
                .unwrap_or("unknown")
        )),
        "materializing_worktree" => {
            let worktree_name = payload
                .get("worktree_name")
                .and_then(JsonValue::as_str)
                .unwrap_or("unknown");
            let source = payload.get("source").and_then(JsonValue::as_str);
            Some(match (source, open_path) {
                (Some("main_seed_mirror"), Some(path)) => format!(
                    "preparing worktree {worktree_name} at {path} from main-seed (not ready yet)"
                ),
                (Some("main_seed_mirror"), None) => {
                    format!("preparing worktree {worktree_name} from main-seed (not ready yet)")
                }
                (_, Some(path)) => {
                    format!("preparing worktree {worktree_name} at {path} (not ready yet)")
                }
                _ => format!("preparing worktree {worktree_name} (not ready yet)"),
            })
        }
        "worktree_ready" => {
            let worktree_name = payload
                .get("worktree_name")
                .and_then(JsonValue::as_str)
                .unwrap_or("unknown");
            Some(match open_path {
                Some(path) => format!("worktree ready: {worktree_name} at {path}"),
                None => format!("worktree ready: {worktree_name}"),
            })
        }
        _ => None,
    }
}

pub(crate) fn task_start_result_text(payload: &JsonValue) -> Result<String, String> {
    let public =
        crate::cli_result::public_text_data(crate::cli_result::CliCommandId::TaskStart, payload)?;
    let payload = &public;
    let obj = payload
        .as_object()
        .ok_or_else(|| "task start payload must decode to an object.".to_string())?;
    let title = string_field(
        obj.get("title")
            .or_else(|| obj.get("task").and_then(|task| task.get("title"))),
    );
    let cd_command = string_field(obj.get("cd_command"));
    let mut lines = vec![crate::render::key_values_text(
        "ait task start",
        &[
            ("task", string_field(obj.get("task_id"))),
            ("title", title),
            ("next", cd_command),
        ],
    )];
    for line in plan_backed_markdown_text_lines(payload) {
        lines.push(line);
    }
    if let Some(error) = obj
        .get("automatic_reconciliation")
        .and_then(|value| value.get("error"))
        .and_then(JsonValue::as_str)
        .filter(|value| !value.trim().is_empty())
    {
        lines.push(format!("warning: reconciliation: {error}"));
    }
    Ok(lines.join("\n"))
}

fn emit_task_start_result(
    payload: &JsonValue,
    json_output: bool,
    full_output: bool,
) -> Result<(), String> {
    if json_output {
        return if full_output {
            print_json(payload)
        } else {
            print_json(&compact_task_start_payload(payload))
        };
    }
    println!("{}", task_start_result_text(payload)?);
    Ok(())
}
fn emit_commit_create_result(
    payload: &JsonValue,
    json_output: bool,
    full_output: bool,
) -> Result<(), String> {
    if json_output {
        return if full_output {
            print_json(payload)
        } else {
            print_json(&compact_commit_create_payload(payload))
        };
    }
    emit_result(
        "ait-cli commit",
        payload,
        false,
        &[
            "snapshot_id",
            "task_id",
            "line_name",
            "parent_snapshot_id",
            "message",
        ],
    )
}

fn emit_task_finish_result(
    payload: &JsonValue,
    requested: &str,
    json_output: bool,
    full_output: bool,
) -> Result<(), String> {
    if json_output {
        return if full_output {
            print_json(payload)
        } else {
            print_json(&compact_task_finish_payload(payload))
        };
    }
    println!(
        "{}",
        render_task_finish_text(&task_workflow_display_payload(payload, requested))?
    );
    Ok(())
}

pub(crate) fn worktree_path_payload(payload: &JsonValue) -> Result<JsonValue, String> {
    let obj = payload
        .as_object()
        .ok_or_else(|| "worktree payload must decode to an object.".to_string())?;
    Ok(json!({
        "name": string_field(obj.get("name")),
        "path": string_field(obj.get("path")),
        "open_path": string_field(obj.get("open_path")),
        "alias_path": string_field(obj.get("alias_path")),
        "cd_command": string_field(obj.get("cd_command")),
        "shell_command": string_field(obj.get("shell_command")),
        "current_line": string_field(obj.get("current_line")),
        "workspace_status": string_field(obj.get("workspace_status")),
        "changed_count": obj.get("changed_count").cloned().unwrap_or(JsonValue::Null),
        "src_path": obj.get("src_path").cloned().unwrap_or(JsonValue::Null),
        "venv_path": obj.get("venv_path").cloned().unwrap_or(JsonValue::Null),
        "venv_bin_path": obj.get("venv_bin_path").cloned().unwrap_or(JsonValue::Null),
        "cargo_target_dir": obj.get("cargo_target_dir").cloned().unwrap_or(JsonValue::Null),
        "cargo_build_dir": obj.get("cargo_build_dir").cloned().unwrap_or(JsonValue::Null),
    }))
}

fn emit_worktree_status_result(
    payload: &JsonValue,
    json_output: bool,
    verbose: bool,
) -> Result<(), String> {
    if json_output {
        return print_json(payload);
    }
    println!("{}", worktree_status_text(payload, verbose)?);
    Ok(())
}

pub(crate) fn worktree_status_text(payload: &JsonValue, verbose: bool) -> Result<String, String> {
    let payload = crate::cli_result::public_text_data(
        crate::cli_result::CliCommandId::WorktreeStatus,
        payload,
    )?;
    let mut output = Vec::new();
    let obj = payload
        .as_object()
        .ok_or_else(|| "worktree status payload must decode to an object.".to_string())?;
    let changed_count = obj
        .get("changed_count")
        .and_then(JsonValue::as_i64)
        .unwrap_or(0);
    let current_line = string_field(obj.get("current_line"));
    let baseline_snapshot = string_field(obj.get("baseline_snapshot_id"));
    let line = if current_line.is_empty() {
        baseline_snapshot
    } else if baseline_snapshot.is_empty() {
        current_line
    } else {
        format!("{current_line} @ {baseline_snapshot}")
    };
    let mut rows = vec![
        ("worktree", string_field(obj.get("worktree_name"))),
        ("branch", line),
        (
            "workspace",
            if changed_count == 0 {
                "clean".to_string()
            } else {
                format!("dirty ({changed_count} changed)")
            },
        ),
    ];
    if verbose {
        rows.extend([
            ("root", string_field(obj.get("workspace_root"))),
            ("baseline source", string_field(obj.get("baseline_source"))),
            (
                "baseline branch",
                string_field(obj.get("baseline_line_name")),
            ),
        ]);
    }
    output.push(crate::render::key_values_text("ait worktree status", &rows));

    if changed_count > 0 {
        let changed_paths = json_string_array(obj.get("changed_paths"));
        for path in changed_paths.iter().take(DEFAULT_AGENT_TEXT_LIST_LIMIT) {
            output.push(format!("changed: {path}"));
        }
        if changed_paths.len() > DEFAULT_AGENT_TEXT_LIST_LIMIT {
            output.push(format!(
                "shown: {}/{} changed paths",
                DEFAULT_AGENT_TEXT_LIST_LIMIT,
                changed_paths.len()
            ));
            output.push("more: ait worktree status".to_string());
        }
        output.push("next: ait diff".to_string());
    }
    Ok(output.join("\n"))
}

pub(crate) fn branch_list_text(
    payload: &JsonValue,
    show_all: bool,
    remote: Option<&str>,
    current_line: &str,
) -> Result<String, String> {
    let rows = payload
        .as_array()
        .ok_or_else(|| "branch list payload must decode to an array.".to_string())?;
    let mut rows = rows.to_vec();
    for row in &mut rows {
        let priority = if row.get("line_name").and_then(JsonValue::as_str) == Some(current_line) {
            2
        } else if string_field(row.get("head_snapshot_id")).is_empty() {
            1
        } else {
            0
        };
        if priority > 0 {
            if let Some(object) = row.as_object_mut() {
                object.insert("_agent_priority".to_string(), JsonValue::from(priority));
            }
        }
    }
    let public = crate::cli_result::project_owned_data(
        crate::cli_result::CliCommandId::BranchList,
        &json!({"items":rows}),
    )?;
    let rows = public["items"]
        .as_array()
        .ok_or("Branch inventory presentation must contain rows")?;
    let all_command = scoped_all_command("ait branch list", false, remote);
    Ok(agent_list_text(
        rows,
        &["branch_name", "status", "head_commit_id"],
        show_all,
        &[],
        None,
        &all_command,
    ))
}

fn emit_branch_cleanup_result(
    payload: &JsonValue,
    json_output: bool,
    show_all: bool,
    include_protected: bool,
    idle_for: &str,
    cleanup_kind: Option<&str>,
    limit: Option<usize>,
) -> Result<(), String> {
    if json_output {
        return print_json(payload);
    }
    println!(
        "{}",
        branch_cleanup_text(
            payload,
            show_all,
            include_protected,
            idle_for,
            cleanup_kind,
            limit
        )?
    );
    Ok(())
}

fn branch_text_rows(rows: &[JsonValue]) -> Result<Vec<JsonValue>, String> {
    rows.iter()
        .map(|row| {
            crate::cli_result::project_owned_data(crate::cli_result::CliCommandId::BranchShow, row)
        })
        .collect()
}

pub(crate) fn branch_cleanup_text(
    payload: &JsonValue,
    show_all: bool,
    include_protected: bool,
    idle_for: &str,
    cleanup_kind: Option<&str>,
    limit: Option<usize>,
) -> Result<String, String> {
    let mut blocks = Vec::new();
    let obj = payload
        .as_object()
        .ok_or_else(|| "branch cleanup payload must decode to an object.".to_string())?;
    blocks.push(crate::render::key_values_text(
        "ait-cli branch cleanup",
        &[
            ("mode", string_field(obj.get("mode"))),
            ("idle_for", string_field(obj.get("idle_for"))),
            ("cleanup_kind", string_field(obj.get("cleanup_kind"))),
            ("inspected_count", string_field(obj.get("inspected_count"))),
            ("candidate_count", string_field(obj.get("candidate_count"))),
            ("protected_count", string_field(obj.get("protected_count"))),
            ("planned_count", string_field(obj.get("planned_count"))),
            ("archived_count", string_field(obj.get("archived_count"))),
        ],
    ));
    let mut all_command = format!("ait branch cleanup --idle-for {idle_for}");
    if let Some(kind) = cleanup_kind.filter(|value| !value.trim().is_empty()) {
        all_command.push_str(&format!(" --kind {kind}"));
    }
    if let Some(limit) = limit {
        all_command.push_str(&format!(" --limit {limit}"));
    }
    if include_protected {
        all_command.push_str(" --include-protected");
    }
    all_command.push_str(" --all");

    let applied = obj
        .get("applied")
        .and_then(JsonValue::as_bool)
        .unwrap_or(false);
    let rows_key = if applied {
        "archived_rows"
    } else {
        "planned_rows"
    };
    if let Some(rows) = obj.get(rows_key).and_then(JsonValue::as_array) {
        if !rows.is_empty() {
            let display_rows = branch_text_rows(rows)?;
            blocks.push(String::new());
            blocks.push(
                if applied {
                    "archived branches"
                } else {
                    "cleanup candidates"
                }
                .to_string(),
            );
            blocks.push(bounded_evidence_text(
                &display_rows,
                if applied {
                    &["branch_name", "status", "head_commit_id", "archived_at"]
                } else {
                    &[
                        "branch_name",
                        "lifecycle_kind",
                        "cleanup_policy",
                        "last_activity_at",
                        "cleanup_reason",
                    ]
                },
                show_all,
                DEFAULT_AGENT_TEXT_LIST_LIMIT,
                &all_command,
            ));
        }
    }
    if let Some(rows) = obj.get("protected").and_then(JsonValue::as_array) {
        if !rows.is_empty() {
            let mut reason_counts = std::collections::BTreeMap::<String, usize>::new();
            for row in rows {
                *reason_counts
                    .entry(string_field_or_default(
                        row.get("protected_reason"),
                        "unspecified",
                    ))
                    .or_default() += 1;
            }
            let mut reason_rows = reason_counts
                .into_iter()
                .map(|(reason, count)| json!({"protected_reason": reason, "count": count}))
                .collect::<Vec<_>>();
            reason_rows.sort_by(|left, right| {
                right
                    .get("count")
                    .and_then(JsonValue::as_u64)
                    .cmp(&left.get("count").and_then(JsonValue::as_u64))
                    .then_with(|| {
                        string_field(left.get("protected_reason"))
                            .cmp(&string_field(right.get("protected_reason")))
                    })
            });
            blocks.push(String::new());
            blocks.push("protected reasons".to_string());
            blocks.push(crate::render::list_text(
                &reason_rows,
                &["count", "protected_reason"],
            ));

            let mut protected_rows = rows.to_vec();
            protected_rows.sort_by(|left, right| {
                cleanup_protected_priority(left)
                    .cmp(&cleanup_protected_priority(right))
                    .then_with(|| {
                        string_field(left.get("line_name"))
                            .cmp(&string_field(right.get("line_name")))
                    })
            });
            let protected_rows = branch_text_rows(&protected_rows)?;
            blocks.push(String::new());
            blocks.push("protected examples".to_string());
            let columns = [
                "branch_name",
                "lifecycle_kind",
                "cleanup_policy",
                "protected_reason",
            ];
            if show_all {
                blocks.push(crate::render::list_text(&protected_rows, &columns));
            } else {
                let mut seen_reasons = std::collections::BTreeSet::new();
                let examples = protected_rows
                    .iter()
                    .filter(|row| {
                        seen_reasons.insert(string_field_or_default(
                            row.get("protected_reason"),
                            "unspecified",
                        ))
                    })
                    .cloned()
                    .collect::<Vec<_>>();
                blocks.push(crate::render::list_text(&examples, &columns));
                if examples.len() < protected_rows.len() {
                    blocks.push(format!(
                        "shown: {}/{} representative rows",
                        examples.len(),
                        protected_rows.len()
                    ));
                    blocks.push(format!("more: {all_command}"));
                }
            }
        }
    }
    let protected_count = obj
        .get("protected_count")
        .and_then(JsonValue::as_u64)
        .unwrap_or(0);
    if protected_count > 0 && !include_protected {
        let mut inspect_command =
            format!("ait branch cleanup --idle-for {idle_for} --include-protected");
        if let Some(kind) = cleanup_kind.filter(|value| !value.trim().is_empty()) {
            inspect_command.push_str(&format!(" --kind {kind}"));
        }
        if let Some(limit) = limit {
            inspect_command.push_str(&format!(" --limit {limit}"));
        }
        inspect_command.push_str(" --all");
        blocks.push(format!("protected detail: {inspect_command}"));
    }
    Ok(blocks.join("\n"))
}

fn cleanup_protected_priority(row: &JsonValue) -> u8 {
    match row
        .get("protected_reason")
        .and_then(JsonValue::as_str)
        .unwrap_or("")
    {
        "current branch" | "current line" => 0,
        "default branch" | "default line" => 1,
        "branch is still used by a worktree" | "line is still used by a worktree" => 2,
        "branch is still used by an active change" | "line is still used by an active change" => 3,
        "branch is already archived" | "line is already archived" => 4,
        "branch lifecycle is manual_only" | "line lifecycle is manual_only" => 5,
        _ => 6,
    }
}

fn emit_worktree_list_result(payload: &JsonValue, json_output: bool) -> Result<(), String> {
    if json_output {
        return print_json(payload);
    }
    println!("{}", worktree_list_text(payload)?);
    Ok(())
}

pub(crate) fn worktree_list_text(payload: &JsonValue) -> Result<String, String> {
    let mut output = Vec::new();
    let rows = payload
        .as_array()
        .ok_or_else(|| "worktree list payload must decode to an array.".to_string())?;
    output.push(crate::render::list_text(
        rows,
        &[
            "name",
            "path",
            "current_line",
            "workspace_status",
            "cleanup_class",
            "cleanup_policy",
            "exists",
            "is_current",
        ],
    ));
    Ok(output.join("\n"))
}

fn emit_worktree_show_result(payload: &JsonValue, json_output: bool) -> Result<(), String> {
    emit_worktree_operation_result(
        payload,
        json_output,
        crate::binding_output::format_worktree_show,
    )
}

fn emit_worktree_doctor_result(payload: &JsonValue, json_output: bool) -> Result<(), String> {
    if json_output {
        return print_json(payload);
    }
    println!("{}", worktree_doctor_text(payload)?);
    Ok(())
}

pub(crate) fn worktree_doctor_text(payload: &JsonValue) -> Result<String, String> {
    let mut output = Vec::new();
    let obj = payload
        .as_object()
        .ok_or_else(|| "worktree doctor payload must decode to an object.".to_string())?;
    output.push(crate::render::key_values_text(
        "ait-cli worktree doctor",
        &[
            (
                "status_mode",
                string_field_or_default(obj.get("status_mode"), "metadata"),
            ),
            (
                "refresh_status",
                string_field_or_default(obj.get("refresh_status"), "false"),
            ),
            ("total_count", string_field(obj.get("total_count"))),
            ("current_count", string_field(obj.get("current_count"))),
            ("clean_count", string_field(obj.get("clean_count"))),
            ("dirty_count", string_field(obj.get("dirty_count"))),
            ("missing_count", string_field(obj.get("missing_count"))),
            ("detached_count", string_field(obj.get("detached_count"))),
            ("protected_count", string_field(obj.get("protected_count"))),
            (
                "safe_auto_remove_count",
                string_field(obj.get("safe_auto_remove_count")),
            ),
            (
                "safe_cleanup_candidate_count",
                string_field(obj.get("safe_cleanup_candidate_count")),
            ),
            (
                "manual_review_candidate_count",
                string_field(obj.get("manual_review_candidate_count")),
            ),
        ],
    ));
    for (label, key) in [
        ("cleanup_candidate_rows", "cleanup_candidate_rows"),
        ("manual_review_rows", "manual_review_rows"),
        ("stale_rows", "stale_rows"),
    ] {
        if let Some(rows) = obj.get(key).and_then(JsonValue::as_array) {
            if !rows.is_empty() {
                output.push(String::new());
                output.push(label.to_string());
                output.push(crate::render::list_text(
                    rows,
                    &[
                        "name",
                        "path",
                        "current_line",
                        "workspace_status",
                        "cleanup_class",
                        "cleanup_policy",
                    ],
                ));
            }
        }
    }
    if obj
        .get("status_mode")
        .and_then(JsonValue::as_str)
        .unwrap_or("metadata")
        == "metadata"
    {
        output.push(String::new());
        output.push(
            "Run `ait worktree doctor --refresh` to verify live workspace status.".to_string(),
        );
    }
    Ok(output.join("\n"))
}

fn emit_worktree_cleanup_candidates_result(
    payload: &JsonValue,
    json_output: bool,
) -> Result<(), String> {
    if json_output {
        return print_json(payload);
    }
    println!("{}", worktree_cleanup_candidates_text(payload)?);
    Ok(())
}

pub(crate) fn worktree_cleanup_candidates_text(payload: &JsonValue) -> Result<String, String> {
    let mut output = Vec::new();
    let obj = payload.as_object().ok_or_else(|| {
        "worktree cleanup-candidates payload must decode to an object.".to_string()
    })?;
    output.push(crate::render::key_values_text(
        "ait-cli worktree cleanup-candidates",
        &[
            ("older_than", string_field(obj.get("older_than"))),
            ("cleanup_policy", string_field(obj.get("cleanup_policy"))),
            (
                "allow_manual_only",
                string_field(obj.get("allow_manual_only")),
            ),
            ("inspected_count", string_field(obj.get("inspected_count"))),
            ("candidate_count", string_field(obj.get("candidate_count"))),
            ("protected_count", string_field(obj.get("protected_count"))),
            ("stale_count", string_field(obj.get("stale_count"))),
        ],
    ));
    if let Some(rows) = obj.get("candidates").and_then(JsonValue::as_array) {
        if !rows.is_empty() {
            output.push(String::new());
            output.push(crate::render::list_text(
                rows,
                &[
                    "name",
                    "cleanup_class",
                    "cleanup_policy",
                    "last_used_at",
                    "cleanup_reason",
                ],
            ));
        }
    }
    if let Some(rows) = obj.get("protected").and_then(JsonValue::as_array) {
        if !rows.is_empty() {
            output.push(String::new());
            output.push(crate::render::list_text(
                rows,
                &["name", "cleanup_policy", "protected_reason"],
            ));
        }
    }
    Ok(output.join("\n"))
}

fn emit_worktree_cleanup_rows(
    title: &str,
    payload: &JsonValue,
    count_key: &str,
    rows_key: &str,
    fallback_count_key: &str,
    fallback_rows_key: &str,
) -> Result<(), String> {
    println!(
        "{}",
        worktree_cleanup_rows_text(
            title,
            payload,
            count_key,
            rows_key,
            fallback_count_key,
            fallback_rows_key
        )?
    );
    Ok(())
}

pub(crate) fn worktree_cleanup_rows_text(
    title: &str,
    payload: &JsonValue,
    count_key: &str,
    rows_key: &str,
    fallback_count_key: &str,
    fallback_rows_key: &str,
) -> Result<String, String> {
    let mut output = Vec::new();
    let obj = payload
        .as_object()
        .ok_or_else(|| format!("{title} payload must decode to an object."))?;
    let primary_rows = obj.get(rows_key).and_then(JsonValue::as_array);
    let primary_count = obj.get(count_key);
    let rows = primary_rows.or_else(|| obj.get(fallback_rows_key).and_then(JsonValue::as_array));
    let row_count = if primary_rows.is_some() {
        string_field(primary_count)
    } else {
        string_field(obj.get(fallback_count_key))
    };
    output.push(crate::render::key_values_text(
        title,
        &[
            ("candidate_count", string_field(obj.get("candidate_count"))),
            ("row_count", row_count),
            ("dry_run", string_field(obj.get("dry_run"))),
        ],
    ));
    if let Some(rows) = rows {
        if !rows.is_empty() {
            output.push(String::new());
            output.push(crate::render::list_text(
                rows,
                &[
                    "name",
                    "path",
                    "current_line",
                    "workspace_status",
                    "cleanup_reason",
                    "deleted_path",
                ],
            ));
        }
    }
    Ok(output.join("\n"))
}

fn emit_worktree_cleanup_report_result(
    payload: &JsonValue,
    json_output: bool,
) -> Result<(), String> {
    if json_output {
        return print_json(payload);
    }
    emit_worktree_cleanup_rows(
        "ait-cli worktree cleanup",
        payload,
        "planned_count",
        "planned_rows",
        "removed_count",
        "removed_rows",
    )
}

fn emit_worktree_sync_result(payload: &JsonValue, json_output: bool) -> Result<(), String> {
    if json_output {
        return print_json(payload);
    }
    println!("{}", worktree_sync_text(payload)?);
    Ok(())
}

pub(crate) fn worktree_sync_text(payload: &JsonValue) -> Result<String, String> {
    let mut output = Vec::new();
    let obj = payload
        .as_object()
        .ok_or_else(|| "worktree sync payload must decode to an object.".to_string())?;
    if obj.get("requested_count").is_some() {
        output.push(crate::render::key_values_text(
            "ait-cli worktree sync",
            &[
                ("requested_count", string_field(obj.get("requested_count"))),
                ("synced_count", string_field(obj.get("synced_count"))),
                ("skipped_count", string_field(obj.get("skipped_count"))),
                ("error_count", string_field(obj.get("error_count"))),
                ("ok", string_field(obj.get("ok"))),
            ],
        ));
        for (label, key) in [
            ("synced_rows", "synced_rows"),
            ("skipped_rows", "skipped_rows"),
            ("error_rows", "error_rows"),
        ] {
            if let Some(rows) = obj.get(key).and_then(JsonValue::as_array) {
                if !rows.is_empty() {
                    output.push(String::new());
                    output.push(label.to_string());
                    output.push(crate::render::list_text(
                        rows,
                        &["name", "path", "current_line", "workspace_status", "error"],
                    ));
                }
            }
        }
        return Ok(output.join("\n"));
    }
    output.push(result_text(
        "ait-cli worktree sync",
        payload,
        &[
            "name",
            "path",
            "current_line",
            "workspace_status",
            "status",
            "changed_count",
        ],
    )?);
    Ok(output.join("\n"))
}

fn emit_worktree_prune_result(payload: &JsonValue, json_output: bool) -> Result<(), String> {
    if json_output {
        return print_json(payload);
    }
    println!("{}", worktree_prune_text(payload)?);
    Ok(())
}

pub(crate) fn worktree_prune_text(payload: &JsonValue) -> Result<String, String> {
    let mut output = Vec::new();
    let obj = payload
        .as_object()
        .ok_or_else(|| "worktree prune payload must decode to an object.".to_string())?;
    output.push(crate::render::key_values_text(
        "ait-cli worktree prune-stale",
        &[
            ("dry_run", string_field(obj.get("dry_run"))),
            ("pruned_count", string_field(obj.get("pruned_count"))),
        ],
    ));
    if let Some(rows) = obj.get("pruned_rows").and_then(JsonValue::as_array) {
        if !rows.is_empty() {
            output.push(String::new());
            output.push(crate::render::list_text(
                rows,
                &["name", "path", "current_line", "workspace_status", "exists"],
            ));
        }
    }
    Ok(output.join("\n"))
}
