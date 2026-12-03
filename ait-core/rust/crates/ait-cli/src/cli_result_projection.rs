//! Explicit reviewed exceptions to native DTO retention.
use ait_core::json_support::{json, JsonValue};
mod task;

/// The existing --files selector requests the complete tree. The default
/// inspection retains primary-parent changes and an immutable continuation.
/// An initial commit has no parent delta, so its whole tree is relevant.
pub(crate) fn commit_inventory(data: &mut JsonValue, files: bool) -> Result<(), String> {
    let entries = data["files"]
        .as_array()
        .ok_or("Commit tree inventory must be an array.")?;
    let total = entries.len();
    let include_tree = files || !data["delta"].is_object();
    let mut collection = json!({
        "shown":if include_tree {total} else {0},
        "total":total,
        "completeness":if include_tree {"complete"} else {"bounded"}
    });
    if !include_tree {
        let id = data["snapshot_id"]
            .as_str()
            .ok_or("Commit tree inventory has no immutable identity.")?;
        let id = crate::commit_identity::public_commit_id(id);
        collection["omitted_scope"] = json!({"kind":"complete_commit_tree"});
        collection["continuation"] = json!({
            "code":"inspect_commit_tree",
            "command":format!("ait commit show {id} --files")
        });
        data.as_object_mut().unwrap().remove("files");
    }
    data["tree_inventory"] = collection;
    Ok(())
}

/// Runs after native outcome/exit/schema validation and vocabulary projection.
/// Raw SDK values and persisted recovery receipts never pass through this step.
pub(crate) fn compact_public(command: Option<&str>, data: &mut JsonValue) {
    if let Some(phase) = data.get_mut("automatic_reconciliation") {
        task::compact_automatic_reconciliation(phase);
    }
    if matches!(command, Some("task.start" | "task.quick")) {
        task::compact_admission(data);
    }
    if command == Some("commit.create") {
        compact_capture(data);
    }
    if matches!(command, Some("task.finish" | "workflow.finish")) {
        if let Some(capture) = data.get_mut("auto_commit") {
            compact_capture(capture);
        }
        task::compact_finish(data);
    }
    if command == Some("workflow.ready") && data["package_execution"]["ci_state"] == "passed" {
        if let Some(runner) = data.get_mut("ci_runner_once") {
            if runner["status"] == "succeeded" && runner["exit_code"] == 0 {
                // Actual CI identity/state remains in the native Job projection.
                // Failed or unconfirmed delivery keeps the original diagnostics.
                if let Some(runner) = runner.as_object_mut() {
                    for field in ["command", "stdout_tail", "stderr_tail"] {
                        runner.remove(field);
                    }
                }
            }
        }
    }
}

fn compact_capture(data: &mut JsonValue) {
    // Remote acknowledged captures retain their complete original evidence.
    // Local captures have the existing immutable history queries below.
    if data.get("capture_binding").is_some() {
        return;
    }
    let Some(files) = data["files"].as_array() else {
        return;
    };
    let total = files.len();
    let Some(commit) = data["commit_id"].as_str().map(str::to_owned) else {
        return;
    };
    let parent = data["parent_commit_id"].as_str().map(str::to_owned);
    let unchanged = data["newly_created"] == false;
    if parent.is_none() && !unchanged {
        data["tree_inventory"] = json!({"shown":total,"total":total,"completeness":"complete"});
        return;
    }
    data.as_object_mut().unwrap().remove("files");
    data["tree_inventory"] = json!({
        "shown":0,"total":total,"completeness":"bounded",
        "omitted_scope":{"kind":"complete_commit_tree"},
        "continuation":{"code":"inspect_commit_tree","command":format!("ait commit show {commit} --files")}
    });
    data["capture_changes"] = if unchanged {
        json!({"shown":0,"total":0,"completeness":"complete"})
    } else {
        json!({"shown":0,"total":null,"completeness":"bounded",
            "omitted_scope":{"kind":"primary_parent_changes"},
            "continuation":{"code":"inspect_captured_changes",
                "command":format!("ait commit diff {} {commit}", parent.unwrap())}})
    };
}

pub(crate) fn public_descriptor(command: &str) -> JsonValue {
    let mut descriptor = match command {
        "task.start" | "task.quick" => json!({
            "kind":"task_admission_summary",
            "retained":"task_plan_binding_edit_root_source_heads_seed_identity_warnings_and_next_action",
            "profiling":"omit_internal_phase_timings",
            "raw_sdk":"unchanged"
        }),
        "commit.create" => json!({
            "kind":"capture_result",
            "tree_collection":"tree_inventory",
            "changes_collection":"capture_changes",
            "continuations":"immutable_commit_show_and_primary_parent_diff",
            "remote_acknowledged_capture":"retain_original_evidence",
            "raw_sdk":"unchanged"
        }),
        "commit.show" => json!({
            "kind":"commit_inspection",
            "tree_collection":"tree_inventory",
            "default":"identity_tree_counts_and_primary_parent_changes",
            "complete_tree_selector":"--files",
            "parentless_commit":"complete_tree",
            "raw_sdk":"unchanged"
        }),
        "task.finish" | "workflow.finish" => json!({
            "kind":"terminal_phase_summaries",
            "outcome_exit":"classify_before_summary",
            "failed_phases":"retain_errors_and_recovery",
            "successful_hooks":"status_without_repeated_child_logs",
            "reconciliation":"findings_actions_counts_without_scan_lease_cache_details",
            "raw_sdk":"unchanged"
        }),
        "workflow.ready" => json!({
            "kind":"verified_ci_runner_summary",
            "condition":"package_ci_passed_and_runner_succeeded_with_exit_zero",
            "retained":"worker_status_exit_duration_attempt_root_and_guarded_job_identity",
            "failed_or_unconfirmed":"complete_native_diagnostics",
            "raw_sdk":"unchanged"
        }),
        _ => json!({"kind":"native_dto"}),
    };
    descriptor["automatic_reconciliation"] = json!("summarize_completed_owned_phase_when_present");
    descriptor
}

pub(crate) fn adapts(command: Option<&str>) -> bool {
    matches!(
        command,
        Some(
            "task.start"
                | "task.quick"
                | "blame"
                | "commit.diff"
                | "diff"
                | "review.show"
                | "policy.show"
        )
    )
}

pub(crate) fn project(command: Option<&str>, mut data: JsonValue) -> Result<JsonValue, String> {
    match command {
        Some("task.start" | "task.quick") => {
            if data.get("next_action").is_none() {
                if let Some(path) = data["worktree"]["path"].as_str() {
                    data["next_action"] = json!({"code":"enter_worktree","command":format!("cd '{}'",path.replace('\'',"'\\''"))});
                }
            }
        }
        Some("blame") => {
            if data.get("lines").is_some() {
                if !data["hunks"].is_array() {
                    return Err("Blame attribution has lines without grouped hunks.".into());
                }
                data.as_object_mut()
                    .ok_or("Blame data must be an object.")?
                    .remove("lines");
            }
        }
        Some("commit.diff" | "diff") => project_diff(&mut data)?,
        Some("review.show") => return Ok(crate::main_app::compact_review_show_payload(&data)),
        Some("policy.show") => return Ok(crate::main_app::compact_policy_show_payload(&data)),
        _ => {}
    }
    Ok(data)
}

fn project_diff(data: &mut JsonValue) -> Result<(), String> {
    let root = data.as_object_mut().ok_or("Diff data must be an object.")?;
    let mode_paths = root
        .get("mode_changed")
        .and_then(JsonValue::as_array)
        .cloned()
        .unwrap_or_default();
    let files = root
        .get_mut("files")
        .and_then(JsonValue::as_array_mut)
        .ok_or("Diff files must be an array.")?;
    for value in files.iter_mut() {
        let file = value
            .as_object_mut()
            .ok_or("Diff file must be an object.")?;
        let status = file
            .remove("status")
            .ok_or("Diff file status is missing.")?;
        let kind = match status.as_str() {
            Some("missing") => json!("deleted"),
            Some("untracked") => json!("added"),
            _ => status.clone(),
        };
        file.insert("change_kind".into(), kind);
        if matches!(status.as_str(), Some("missing" | "untracked")) {
            file.insert("workspace_status".into(), status);
        }
        if mode_paths.iter().any(|path| file.get("path") == Some(path)) {
            file.insert("mode_changed".into(), json!(true));
        }
        for side in ["old", "new"] {
            if let Some(metadata) = file.remove(side) {
                let mut metadata = metadata
                    .as_object()
                    .cloned()
                    .ok_or("Diff object metadata must be an object.")?;
                for (source, suffix) in [
                    ("mode", "mode"),
                    ("blob_id", "blob_id"),
                    ("size_bytes", "size_bytes"),
                ] {
                    if let Some(value) = metadata.remove(source) {
                        file.insert(format!("{side}_{suffix}"), value);
                    }
                }
                if !metadata.is_empty() {
                    file.insert(format!("{side}_metadata"), JsonValue::Object(metadata));
                }
            }
        }
        let diff = file
            .remove("diff")
            .unwrap_or_else(|| json!({"status":"unavailable"}));
        let mut diff = diff
            .as_object()
            .cloned()
            .ok_or("Native text diff must be an object.")?;
        let status = diff
            .remove("status")
            .ok_or("Native text status is missing.")?;
        let text_status = match status.as_str() {
            Some("text") => "available",
            Some("binary") => "binary",
            Some("invalid_encoding") => "invalid_encoding",
            Some("too_large") => "oversized",
            _ => "unavailable",
        };
        let mut text = json!({"status":text_status});
        if let Some(body) = diff.remove("text").filter(|body| !body.is_null()) {
            text["diff"] = body;
        }
        if text_status == "unavailable" {
            text["reason"] = status;
        }
        for field in ["insertions", "deletions"] {
            if let Some(count) = diff.remove(field) {
                file.insert(field.into(), count);
            }
        }
        if !diff.is_empty() {
            text["native_details"] = JsonValue::Object(diff);
        }
        file.insert("text".into(), text);
    }
    // These path-only inventories duplicate the now complete per-path entries.
    for field in [
        "added",
        "deleted",
        "modified",
        "mode_changed",
        "missing",
        "untracked",
        "changed_paths",
    ] {
        if let Some(paths) = root.get(field).and_then(JsonValue::as_array) {
            let files = root["files"].as_array().unwrap();
            if !paths
                .iter()
                .all(|path| files.iter().any(|file| file.get("path") == Some(path)))
            {
                return Err(format!(
                    "Diff {field} contains a path absent from its file entries."
                ));
            }
            root.remove(field);
        }
    }
    for field in ["old_snapshot_id", "new_snapshot_id"] {
        let root_value = root.get(field).cloned();
        if let Some(summary) = root.get_mut("summary").and_then(JsonValue::as_object_mut) {
            if root_value.as_ref() == summary.get(field) {
                summary.remove(field);
            }
        }
    }
    Ok(())
}
