//! Explicit reviewed exceptions to native DTO retention.
use ait_core::json_support::{json, JsonValue};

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
