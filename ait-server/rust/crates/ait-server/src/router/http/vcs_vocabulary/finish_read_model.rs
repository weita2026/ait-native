//! Only mounted ordinary workflow responses select these typed projections.
use super::*;

#[derive(Clone, Copy)]
pub(super) enum FinishView {
    Task,
    Tasks,
    Change,
    Changes,
    Audit,
    Queue,
    QueueSummary,
    Inbox,
    Receipt,
    Atomic,
}

pub(super) fn mounted_view<B>(request: &Request<B>) -> Option<FinishView> {
    let path = request
        .extensions()
        .get::<axum::extract::MatchedPath>()?
        .as_str();
    let tail = path.strip_prefix("/v1/native/repository-authorities/:repository_index/")?;
    match (request.method(), tail) {
        (&Method::GET, "tasks") => Some(FinishView::Tasks),
        (&Method::GET | &Method::POST, "tasks/:task_ref") => Some(FinishView::Task),
        (&Method::POST, "tasks" | "task-start") => Some(FinishView::Task),
        (&Method::GET, "changes") => Some(FinishView::Changes),
        (&Method::GET | &Method::POST, "changes/:change_tail") => Some(FinishView::Change),
        (&Method::POST, "changes") => Some(FinishView::Change),
        (&Method::GET, "read/tasks/:task_id/audit") => Some(FinishView::Audit),
        (&Method::GET, "read/task-queue") => Some(FinishView::Queue),
        (&Method::GET, "read/queue-summary") => Some(FinishView::QueueSummary),
        (&Method::GET, "read/reviewer-inbox") => Some(FinishView::Inbox),
        (&Method::GET, "finishes/:submission_id" | "lands/:submission_id") => {
            Some(FinishView::Receipt)
        }
        (&Method::POST, "task-finish" | "task-land") => Some(FinishView::Atomic),
        _ => None,
    }
}

fn rename(value: &mut JsonValue, old: &str, new: &str) -> Result<(), ApiError> {
    let Some(object) = value.as_object_mut() else {
        return Ok(());
    };
    if let Some(value) = object.remove(old) {
        if object.insert(new.to_string(), value).is_some() {
            return Err(ApiError::internal(
                "Native Finish response has conflicting fields",
            ));
        }
    }
    Ok(())
}

fn replace_at(value: &mut JsonValue, pointer: &str, old: &str, new: &str) {
    if let Some(value) = value.pointer_mut(pointer) {
        if value.as_str() == Some(old) {
            *value = json!(new);
        }
    }
}

fn at(
    value: &mut JsonValue,
    pointer: &str,
    project: fn(&mut JsonValue) -> Result<(), ApiError>,
) -> Result<(), ApiError> {
    if let Some(value) = value.pointer_mut(pointer) {
        project(value)?;
    }
    Ok(())
}

fn rows(
    value: &mut JsonValue,
    project: fn(&mut JsonValue) -> Result<(), ApiError>,
) -> Result<(), ApiError> {
    if let Some(values) = value.as_array_mut() {
        for value in values {
            project(value)?;
        }
    } else if let Some(values) = value.get_mut("items").and_then(JsonValue::as_array_mut) {
        for value in values {
            project(value)?;
        }
    }
    Ok(())
}

fn receipt(value: &mut JsonValue) -> Result<(), ApiError> {
    rename(value, "target_line_index", "target_branch_index")?;
    rename(value, "land_seq", "finish_seq")?;
    rename(value, "line_action", "branch_action")?;
    if let Some(result) = value.get_mut("result") {
        rename(result, "line_action", "branch_action")?;
        rename(result, "snapshot_action", "commit_action")?;
        rename(
            result,
            "selected_revision_snapshot_id",
            "selected_revision_commit_id",
        )?;
    }
    Ok(())
}

fn summary(value: &mut JsonValue) -> Result<(), ApiError> {
    rename(value, "landed_change_count", "finished_change_count")
}

fn task(value: &mut JsonValue) -> Result<(), ApiError> {
    replace_at(value, "/workflow_state", "ready_to_land", "ready_to_finish");
    replace_at(value, "/next_action", "land", "finish");
    at(value, "/successful_land", receipt)?;
    at(value, "/summary", summary)?;
    Ok(())
}

fn change(value: &mut JsonValue) -> Result<(), ApiError> {
    replace_at(value, "/status", "landed", "finished");
    rename(value, "landing_summary", "finish_summary")?;
    at(value, "/finish_summary", receipt)?;
    at(value, "/successful_land", receipt)?;
    Ok(())
}

fn inbox_entry(value: &mut JsonValue) -> Result<(), ApiError> {
    replace_at(value, "/change_status", "landed", "finished");
    replace_at(value, "/workflow_state", "ready_to_land", "ready_to_finish");
    at(value, "/task", task)?;
    rename(value, "landing_summary", "finish_summary")?;
    at(value, "/finish_summary", receipt)
}

fn inbox(value: &mut JsonValue) -> Result<(), ApiError> {
    rows(value, inbox_entry)
}

fn queue_entry(value: &mut JsonValue) -> Result<(), ApiError> {
    at(value, "/task", task)?;
    replace_at(value, "/workflow/state", "ready_to_land", "ready_to_finish");
    replace_at(value, "/next_action", "land", "finish");
    if let Some(counts) = value.get_mut("changes") {
        rename(counts, "landed", "finished")?;
    }
    if let Some(counts) = value.get_mut("attention") {
        rename(counts, "ready_to_land", "ready_to_finish")?;
    }
    Ok(())
}

fn queue(value: &mut JsonValue) -> Result<(), ApiError> {
    rows(value, queue_entry)?;
    if let Some(counts) = value.get_mut("summary") {
        rename(counts, "ready_to_land", "ready_to_finish")?;
    }
    Ok(())
}

fn audit(value: &mut JsonValue) -> Result<(), ApiError> {
    at(value, "/task", task)?;
    if let Some(changes) = value.get_mut("changes") {
        rows(changes, change)?;
    }
    at(value, "/land", receipt)?;
    if let Some(summary) = value.get_mut("summary") {
        rename(summary, "landed_changes", "finished_changes")?;
    }
    for pointer in ["/summary/verdict", "/verdict/code", "/verdict/status"] {
        replace_at(value, pointer, "ready_to_land", "ready_to_finish");
    }
    Ok(())
}

pub(super) fn project(value: &mut JsonValue, view: FinishView) -> Result<(), ApiError> {
    match view {
        FinishView::Task => {
            task(value)?;
            at(value, "/task", task)?;
        }
        FinishView::Tasks => rows(value, task)?,
        FinishView::Change => {
            change(value)?;
            at(value, "/change", change)?;
        }
        FinishView::Changes => rows(value, change)?,
        FinishView::Audit => audit(value)?,
        FinishView::Queue => queue(value)?,
        FinishView::QueueSummary => {
            at(value, "/task_queue", queue)?;
            at(value, "/reviewer_inbox", inbox)?;
            if let Some(inventory) = value.pointer_mut("/change_inventory/items") {
                rows(inventory, change)?;
            }
        }
        FinishView::Inbox => inbox(value)?,
        FinishView::Receipt => receipt(value)?,
        FinishView::Atomic => {
            replace_at(value, "/change_status", "landed", "finished");
            at(value, "/task", task)?;
            at(value, "/change", change)?;
            at(value, "/land", receipt)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_audit_finish_fields_preserve_unrelated_statuses_values_and_null() {
        let mut value = json!({
            "task":{"status":"completed","workflow_state":"ready_to_land",
                "metadata":{"workflow_state":"ready_to_land","status":"landed"}},
            "changes":[{"status":"landed","landing_summary":{"status":"succeeded","target_line_index":2}}],
            "summary":{"landed_changes":3,"other":4,"verdict":"ready_to_land"},
            "verdict":{"code":"ready_to_land","status":"ready_to_land"},
            "land":{"status":"succeeded","target_line_index":null,"land_seq":3,
                "line_action":null,"result":{"selected_revision_snapshot_id":"SNP-0000000000A1",
                    "line_action":"moved","snapshot_action":"selected_patchset_revision"},
                "result_json":"{\"selected_revision_snapshot_id\":\"SNP-0000000000A1\"}"},
            "policy":{"action":"land","status":"landed"},
            "expected_identity":{"target_line_index":2},
            "land_requests":[{"target_line_index":2}]
        });
        project(&mut value, FinishView::Audit).unwrap();
        assert_eq!(value["task"]["status"], "completed");
        assert_eq!(value["task"]["workflow_state"], "ready_to_finish");
        assert_eq!(value["task"]["metadata"]["status"], "landed");
        assert_eq!(value["changes"][0]["status"], "finished");
        assert_eq!(
            value["changes"][0]["finish_summary"]["target_branch_index"],
            2
        );
        assert_eq!(value["changes"][0]["finish_summary"]["status"], "succeeded");
        assert_eq!(
            value["summary"],
            json!({"finished_changes":3,"other":4,"verdict":"ready_to_finish"})
        );
        assert!(value["land"].get("target_branch_index").unwrap().is_null());
        assert_eq!(value["land"]["finish_seq"], 3);
        assert!(value["land"].get("branch_action").unwrap().is_null());
        assert_eq!(value["land"]["result"]["branch_action"], "moved");
        assert_eq!(
            value["land"]["result"]["commit_action"],
            "selected_patchset_revision"
        );
        let canonical = translate(
            value.clone(),
            false,
            Vocabulary::Canonical,
            Surface::Workflow,
        )
        .unwrap();
        assert_eq!(
            canonical["finish"]["result"]["selected_revision_commit_id"],
            "CMT-0000000000A1"
        );
        assert_eq!(
            canonical["finish"]["result_json"],
            "{\"selected_revision_snapshot_id\":\"SNP-0000000000A1\"}"
        );
        assert_eq!(value["verdict"]["code"], "ready_to_finish");
        assert_eq!(value["verdict"]["status"], "ready_to_finish");
        assert!(canonical.get("land").is_none());
        assert_eq!(value["policy"], json!({"action":"land","status":"landed"}));
        assert_eq!(value["expected_identity"]["target_line_index"], 2);
        assert_eq!(value["land_requests"][0]["target_line_index"], 2);
    }

    #[test]
    fn typed_queue_projection_preserves_counts_and_non_workflow_values() {
        let mut value = json!({"summary":{"ready_to_land":2,"completed":3},
            "items":[{"task":{"status":"completed"},
                "workflow":{"state":"ready_to_land"},"changes":{"landed":4,"open":5},
                "attention":{"ready_to_land":6},"next_action":"land",
                "metadata":{"ready_to_land":7,"landed":8,"state":"ready_to_land"}}]});
        project(&mut value, FinishView::Queue).unwrap();
        assert_eq!(value["summary"], json!({"ready_to_finish":2,"completed":3}));
        assert_eq!(value["items"][0]["workflow"]["state"], "ready_to_finish");
        assert_eq!(value["items"][0]["changes"], json!({"finished":4,"open":5}));
        assert_eq!(value["items"][0]["attention"]["ready_to_finish"], 6);
        assert_eq!(value["items"][0]["next_action"], "finish");
        assert_eq!(value["items"][0]["metadata"]["landed"], 8);
        let mut conflict = json!({"target_line_index":1,"target_branch_index":2});
        assert!(project(&mut conflict, FinishView::Receipt).is_err());
        assert!(mounted_view(&Request::new(())).is_none());
    }
}
