//! Declared ordinary read-model fields. Opaque and versioned children are not traversed.
use crate::json_support::JsonValue as Value;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FinishReadModel {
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

#[derive(Clone, Copy)]
struct Direction {
    canonical: bool,
    strict_reply: bool,
}

impl Direction {
    fn rename(self, value: &mut Value, old: &str, new: &str) -> Result<(), String> {
        let Some(object) = value.as_object_mut() else {
            return Ok(());
        };
        if object.contains_key(old) && object.contains_key(new) {
            return Err(format!("Conflicting Finish fields {old:?} and {new:?}"));
        }
        if self.strict_reply && !self.canonical && object.contains_key(old) {
            return Err(format!(
                "Legacy Finish field {old:?} in canonical Server response"
            ));
        }
        let (source, destination) = if self.canonical {
            (old, new)
        } else {
            (new, old)
        };
        if let Some(value) = object.remove(source) {
            object.insert(destination.into(), value);
        }
        Ok(())
    }

    fn token(self, value: &mut Value, path: &str, old: &str, new: &str) -> Result<(), String> {
        let Some(value) = value.pointer_mut(path) else {
            return Ok(());
        };
        if self.strict_reply && !self.canonical && value.as_str() == Some(old) {
            return Err(format!(
                "Legacy Finish value at {path:?} in canonical Server response"
            ));
        }
        let (source, destination) = if self.canonical {
            (old, new)
        } else {
            (new, old)
        };
        if value.as_str() == Some(source) {
            *value = Value::String(destination.into());
        }
        Ok(())
    }

    fn at(
        self,
        value: &mut Value,
        path: &str,
        operation: fn(Self, &mut Value) -> Result<(), String>,
    ) -> Result<(), String> {
        if let Some(value) = value.pointer_mut(path) {
            operation(self, value)?;
        }
        Ok(())
    }

    fn rows(
        self,
        value: &mut Value,
        operation: fn(Self, &mut Value) -> Result<(), String>,
    ) -> Result<(), String> {
        let values = if value.is_array() {
            value.as_array_mut()
        } else {
            value.get_mut("items").and_then(Value::as_array_mut)
        };
        if let Some(values) = values {
            for value in values {
                operation(self, value)?;
            }
        }
        Ok(())
    }

    fn receipt(self, value: &mut Value) -> Result<(), String> {
        self.rename(value, "target_line_index", "target_branch_index")?;
        self.rename(value, "land_seq", "finish_seq")?;
        self.rename(value, "line_action", "branch_action")?;
        if let Some(result) = value.get_mut("result").filter(|value| value.is_object()) {
            self.rename(
                result,
                "selected_revision_snapshot_id",
                "selected_revision_commit_id",
            )?;
            self.rename(result, "line_action", "branch_action")?;
            self.rename(result, "snapshot_action", "commit_action")?;
        }
        Ok(())
    }
    fn summary(self, value: &mut Value) -> Result<(), String> {
        self.rename(value, "landed_change_count", "finished_change_count")
    }
    fn task(self, value: &mut Value) -> Result<(), String> {
        self.token(value, "/workflow_state", "ready_to_land", "ready_to_finish")?;
        self.token(value, "/next_action", "land", "finish")?;
        self.at(value, "/successful_land", Self::receipt)?;
        self.at(value, "/successful_finish", Self::receipt)?;
        self.at(value, "/summary", Self::summary)
    }
    fn change(self, value: &mut Value) -> Result<(), String> {
        self.token(value, "/status", "landed", "finished")?;
        self.rename(value, "landing_summary", "finish_summary")?;
        self.at(
            value,
            if self.canonical {
                "/finish_summary"
            } else {
                "/landing_summary"
            },
            Self::receipt,
        )?;
        self.at(value, "/successful_land", Self::receipt)?;
        self.at(value, "/successful_finish", Self::receipt)
    }
    fn change_entry(self, value: &mut Value) -> Result<(), String> {
        // Mounted remote audit rows are Changes. The local CLI also owns a
        // wrapped Change view; apply each declared object exactly once.
        self.change(value)?;
        self.at(value, "/change", Self::change)
    }
    fn inbox_entry(self, value: &mut Value) -> Result<(), String> {
        self.token(value, "/change_status", "landed", "finished")?;
        self.token(value, "/workflow_state", "ready_to_land", "ready_to_finish")?;
        self.at(value, "/task", Self::task)?;
        self.rename(value, "landing_summary", "finish_summary")?;
        self.at(
            value,
            if self.canonical {
                "/finish_summary"
            } else {
                "/landing_summary"
            },
            Self::receipt,
        )
    }
    fn inbox(self, value: &mut Value) -> Result<(), String> {
        self.rows(value, Self::inbox_entry)
    }
    fn queue_entry(self, value: &mut Value) -> Result<(), String> {
        self.at(value, "/task", Self::task)?;
        self.token(value, "/workflow/state", "ready_to_land", "ready_to_finish")?;
        self.token(value, "/next_action", "land", "finish")?;
        if let Some(counts) = value.get_mut("changes") {
            self.rename(counts, "landed", "finished")?;
        }
        if let Some(counts) = value.get_mut("attention") {
            self.rename(counts, "ready_to_land", "ready_to_finish")?;
        }
        Ok(())
    }
    fn queue(self, value: &mut Value) -> Result<(), String> {
        self.rows(value, Self::queue_entry)?;
        if let Some(counts) = value.get_mut("summary") {
            self.rename(counts, "ready_to_land", "ready_to_finish")?;
        }
        Ok(())
    }
    fn audit(self, value: &mut Value) -> Result<(), String> {
        self.at(value, "/task", Self::task)?;
        if let Some(changes) = value.get_mut("changes") {
            self.rows(changes, Self::change_entry)?;
        }
        self.at(value, "/successful_land", Self::receipt)?;
        self.at(value, "/successful_finish", Self::receipt)?;
        self.at(value, "/land", Self::receipt)?;
        self.at(value, "/finish", Self::receipt)?;
        self.at(value, "/summary", Self::summary)?;
        if let Some(summary) = value.get_mut("summary") {
            self.rename(summary, "landed_changes", "finished_changes")?;
        }
        for path in ["/summary/verdict", "/verdict/code", "/verdict/status"] {
            self.token(value, path, "ready_to_land", "ready_to_finish")?;
        }
        for path in [
            "/task_review/suggested_next_action",
            "/code_review/promotion_recommendation",
            "/combined_recommendation/action",
        ] {
            self.token(value, path, "land", "finish")?;
        }
        Ok(())
    }
}

/// Project only the selected ordinary model. `strict_canonical_reply` rejects a
/// peer's legacy fields at these declared paths after canonical negotiation.
pub fn project_finish_read_model(
    value: &mut Value,
    model: FinishReadModel,
    canonical: bool,
    strict_canonical_reply: bool,
) -> Result<(), String> {
    if value
        .get("contract")
        .and_then(Value::as_str)
        .is_some_and(|contract| {
            contract.starts_with("ait.runner.")
                || contract.starts_with("ait.server.worker-job.")
                || contract.starts_with("ait.workflow.package.")
        })
    {
        return Ok(());
    }
    let direction = Direction {
        canonical,
        strict_reply: strict_canonical_reply,
    };
    match model {
        FinishReadModel::Task => {
            direction.task(value)?;
            direction.at(value, "/task", Direction::task)
        }
        FinishReadModel::Tasks => direction.rows(value, Direction::task),
        FinishReadModel::Change => {
            direction.change(value)?;
            direction.at(value, "/change", Direction::change)
        }
        FinishReadModel::Changes => direction.rows(value, Direction::change),
        FinishReadModel::Audit => direction.audit(value),
        FinishReadModel::Queue => direction.queue(value),
        FinishReadModel::QueueSummary => {
            direction.at(value, "/task_queue", Direction::queue)?;
            direction.at(value, "/reviewer_inbox", Direction::inbox)?;
            if let Some(rows) = value.pointer_mut("/change_inventory/items") {
                direction.rows(rows, Direction::change)?;
            }
            Ok(())
        }
        FinishReadModel::Inbox => direction.inbox(value),
        FinishReadModel::Receipt => direction.receipt(value),
        FinishReadModel::Atomic => {
            direction.token(value, "/change_status", "landed", "finished")?;
            direction.at(value, "/task", Direction::task)?;
            direction.at(value, "/change", Direction::change)?;
            direction.at(value, "/land", Direction::receipt)?;
            direction.at(value, "/finish", Direction::receipt)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json_support::json;

    #[test]
    fn audit_projection_is_reversible_and_preserves_opaque_values_and_outcomes() {
        let native = json!({"task":{"status":"completed","workflow_state":"ready_to_land", "metadata":{"status":"landed"}},
            "changes":[{"change":{"status":"landed"},"landing_summary":{"status":"succeeded","target_line_index":0}}],
            "summary":{"landed_change_count":2},"successful_land":{"status":"succeeded","target_line_index":null},
            "task_review":{"suggested_next_action":"land"},"code_review":{"promotion_recommendation":"land"},"combined_recommendation":{"action":"land"},
            "policy":{"action":"land","status":"landed"},"expected_identity":{"target_line_index":7},"land_requests":[{"target_line_index":7}]});
        let mut current = native.clone();
        project_finish_read_model(&mut current, FinishReadModel::Audit, true, false).unwrap();
        assert_eq!(current["task"]["status"], "completed");
        assert_eq!(current["task"]["workflow_state"], "ready_to_finish");
        assert_eq!(current["changes"][0]["change"]["status"], "finished");
        assert_eq!(
            current["changes"][0]["finish_summary"]["target_branch_index"],
            0
        );
        assert_eq!(
            current["changes"][0]["finish_summary"]["status"],
            "succeeded"
        );
        assert!(current["successful_land"]["target_branch_index"].is_null());
        assert_eq!(current["summary"]["finished_change_count"], 2);
        assert_eq!(current["combined_recommendation"]["action"], "finish");
        for key in ["policy", "expected_identity", "land_requests"] {
            assert_eq!(current[key], native[key]);
        }
        assert_eq!(current["task"]["metadata"], native["task"]["metadata"]);
        project_finish_read_model(&mut current, FinishReadModel::Audit, false, true).unwrap();
        assert_eq!(current, native);
    }

    #[test]
    fn queue_and_inbox_have_separate_owned_paths_and_reject_conflicting_aliases() {
        let mut value = json!({"task_queue":{"items":[{"workflow":{"state":"ready_to_land"},"attention":{"ready_to_land":true},"changes":{"landed":2},"next_action":"land","status":"landed"}],"summary":{"ready_to_land":1}},
            "reviewer_inbox":{"items":[{"change_status":"landed","workflow_state":"ready_to_land","landing_summary":{"target_line_index":3}}]},
            "change_inventory":{"items":[{"status":"landed"}]},"metadata":{"ready_to_land":9}});
        project_finish_read_model(&mut value, FinishReadModel::QueueSummary, true, false).unwrap();
        assert_eq!(value["task_queue"]["summary"]["ready_to_finish"], 1);
        assert_eq!(value["task_queue"]["items"][0]["changes"]["finished"], 2);
        assert_eq!(value["task_queue"]["items"][0]["next_action"], "finish");
        assert_eq!(value["task_queue"]["items"][0]["status"], "landed");
        assert_eq!(
            value["reviewer_inbox"]["items"][0]["change_status"],
            "finished"
        );
        assert_eq!(
            value["reviewer_inbox"]["items"][0]["finish_summary"]["target_branch_index"],
            3
        );
        assert_eq!(value["change_inventory"]["items"][0]["status"], "finished");
        assert_eq!(value["metadata"]["ready_to_land"], 9);
        assert!(project_finish_read_model(
            &mut json!({"summary":{"ready_to_land":1,"ready_to_finish":1}}),
            FinishReadModel::Queue,
            true,
            false
        )
        .is_err());
        assert!(project_finish_read_model(
            &mut json!({"status":"landed"}),
            FinishReadModel::Change,
            false,
            true
        )
        .is_err());
    }
}
