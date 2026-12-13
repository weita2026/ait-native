//! Atomic Finish keeps the existing sealed contracts and persisted receipt.
use super::*;

pub(super) const ATOMIC_CONTRACT: &str = "task-land-atomic/v2";
pub(super) const GUARDED_CONTRACT: &str = "task-land-atomic-guarded/v2";

#[derive(serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct ExpectedIdentity {
    repository_index: u32,
    patchset_id: String,
    #[serde(rename = "revision_snapshot_id")]
    revision_commit_id: String,
    #[serde(rename = "base_snapshot_id")]
    base_commit_id: String,
}

fn original_expected_identity(value: &JsonValue) -> Result<ExpectedIdentity, String> {
    serde_json::from_value(value.clone())
        .map_err(|error| format!("Invalid guarded expected_identity: {error}"))
}

impl<D> BinaryDbServerWorkflowV0Store<D>
where
    D: ServerRemoteBinaryDb + BinaryDbIndexAppender + Clone + Send + Sync + 'static,
{
    pub(super) fn validate_expected_patchset_in_read<A: ReadV0>(
        &self,
        read: &A,
        patchset_index: u32,
        expected: Option<&JsonValue>,
    ) -> Result<(), String> {
        let Some(value) = expected else {
            return Ok(());
        };
        let expected = original_expected_identity(value)?;
        if self.repository_index != Some(expected.repository_index) {
            return Err("EXPECTED_CANDIDATE_MISMATCH: numeric Repository authority differs or is unavailable".to_string());
        }
        let patchset = self
            .read_patchset(read, patchset_index)
            .map_err(|e| e.to_string())?;
        self.patchset_owner(read, patchset)?;
        if self.patchset_index_for_id(read, &expected.patchset_id).ok() != Some(patchset_index)
            || self.content_commit_id(read, patchset.base_snapshot_index)?
                != expected.base_commit_id
            || self.content_commit_id(read, patchset.revision_snapshot_index)?
                != expected.revision_commit_id
        {
            return Err(
                "EXPECTED_CANDIDATE_MISMATCH: Patchset, revision or base changed".to_string(),
            );
        }
        Ok(())
    }

    pub(super) fn validate_finish_target<A: ReadV0>(
        &self,
        read: &A,
        owner: WorkflowOwner,
        target: &str,
        target_index: u32,
        accepted_target: Option<u32>,
        package: bool,
    ) -> Result<(), String> {
        if let Some(original) = accepted_target {
            if original != target_index {
                return Err(
                    "TASK_LAND_IDEMPOTENCY_CONFLICT: accepted target Branch differs".into(),
                );
            }
            return Ok(());
        }
        if package {
            // Only the internal package publisher supplies this path, after
            // checking its original managed association under the same lock.
            return Ok(());
        }
        if let Some((change_index, _)) = owner.change {
            let change = self
                .read_change(read, change_index)
                .map_err(|e| e.to_string())?;
            if change.base_line_index_plus1.checked_sub(1) != Some(target_index) {
                return Err(
                    "EXPECTED_TARGET_MISMATCH: target differs from the original Change base Branch"
                        .into(),
                );
            }
        } else if target != "main" {
            return Err("TARGET_BINDING_UNAVAILABLE: Task-only formal candidate has no original non-main target authority".into());
        }
        Ok(())
    }

    pub(super) fn resolve_task_finish_change_ref_in_read<A: ReadV0>(
        &self,
        read: &A,
        task_or_change_ref: &str,
    ) -> Result<String, String> {
        Ok(self.owner_ref(self.workflow_owner(read, task_or_change_ref.trim())?))
    }

    pub(super) fn resolve_task_finish_change_ref_from_store(
        &self,
        reference: &str,
    ) -> Result<String, String> {
        self.resolve_task_finish_change_ref_in_read(&BinaryDbReadTxn::new(&self.db), reference)
    }

    #[cfg(test)]
    pub(crate) fn submit_task_finish_after_prepare_for_test<F>(
        &self,
        reference: &str,
        payload: &JsonValue,
        competing_update: F,
    ) -> Result<JsonValue, String>
    where
        F: FnOnce() -> Result<(), String>,
    {
        let (owner_ref, prepared) = self.prepare_atomic_task_finish_payload(reference, payload)?;
        competing_update()?;
        self.submit_finish(&owner_ref, &prepared)
    }

    pub(super) fn prepare_atomic_task_finish_payload(
        &self,
        task_or_change_ref: &str,
        payload: &JsonValue,
    ) -> Result<(String, JsonValue), String> {
        let payload = Self::required_object(payload, "atomic Task Finish payload")?;
        self.request_actor(payload)?;
        let contract = Self::required_text(payload, "contract")?;
        if contract != ATOMIC_CONTRACT && contract != GUARDED_CONTRACT {
            return Err(format!(
                "Atomic Task Finish contract must be {ATOMIC_CONTRACT:?} or {GUARDED_CONTRACT:?}"
            ));
        }
        let expected = if contract == GUARDED_CONTRACT {
            Some(
                payload
                    .get("expected_identity")
                    .ok_or("Guarded atomic Task Finish requires expected_identity")?,
            )
        } else {
            if payload.contains_key("expected_identity") {
                return Err(format!("expected_identity requires {GUARDED_CONTRACT}"));
            }
            None
        };
        let key = Self::required_text(payload, "idempotency_key")?;
        if key.len() > 256 {
            return Err("Atomic Task Finish idempotency_key exceeds 256 bytes".to_string());
        }
        if Self::optional_text(payload, "task_or_change_ref")
            .is_some_and(|reference| reference != task_or_change_ref.trim())
        {
            return Err(
                "Atomic Task Finish path and payload task_or_change_ref disagree".to_string(),
            );
        }
        let read = BinaryDbReadTxn::new(&self.db);
        let requested = self.workflow_owner(&read, task_or_change_ref.trim())?;
        // Resolve accepted identity before current candidate or target freshness.
        let index = match self.task_successful_receipt(&read, requested.task_index)? {
            Some((_, receipt)) => receipt.patchset_index,
            None => {
                self.current_task_patchset(&read, requested.task_index)?
                    .ok_or("Task has no current Patchset")?
                    .0
            }
        };
        let patchset = self
            .read_patchset(&read, index)
            .map_err(|e| e.to_string())?;
        self.require_patchset_owner(&read, task_or_change_ref, patchset)?;
        self.validate_expected_patchset_in_read(&read, index, expected)?;
        let mut prepared = payload.clone();
        prepared.insert(
            "task_or_change_ref".to_string(),
            json!(task_or_change_ref.trim()),
        );
        if Self::optional_text(&prepared, "target_line").is_none() {
            let Some((change_index, _)) = requested.change else {
                return Err("Task-only atomic Finish requires target_line".to_string());
            };
            prepared.insert(
                "target_line".to_string(),
                self.change_at(&read, change_index)?["base_line"].clone(),
            );
        }
        Ok((self.owner_ref(requested), JsonValue::Object(prepared)))
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn atomic_task_finish_result_in_write<F: BinaryDbFsyncPolicy>(
        &self,
        write: &BinaryDbWriteTxn<'_, D, F>,
        task_index: u32,
        patchset_index: u32,
        finish_index: u32,
        key: &str,
        replayed: bool,
        expected: Option<&JsonValue>,
    ) -> Result<JsonValue, String> {
        let record = self
            .read_patchset(write, patchset_index)
            .map_err(|e| e.to_string())?;
        let owner = self.patchset_owner(write, record)?;
        if owner.task_index != task_index {
            return Err("Receipt Task identity disagrees".to_string());
        }
        let task = self.task_at_in_write(write, task_index)?;
        let change = owner
            .change
            .map(|(index, _)| self.change_at(write, index))
            .transpose()?
            .unwrap_or(JsonValue::Null);
        let patchset = self.patchset_at_in_write(write, patchset_index)?;
        let finish = self.finish_at(write, finish_index)?;
        self.validate_expected_patchset_in_read(write, patchset_index, expected)?;
        let mut result = json!({
            "contract": ATOMIC_CONTRACT, "repo_name": self.db.repo_name().as_str(),
            "repo_id": self.db.repo_id().as_str(), "idempotency_key": key,
            "replayed": replayed, "status": finish["status"], "task_id": task["task_id"],
            "task_status": task["status"], "change_id": change["change_id"],
            "change_ref": change["change_ref"], "change_status": change["status"],
            "patchset_id": patchset["patchset_id"], "target_line": finish["target_line"],
            "landed_snapshot_id": finish["landed_snapshot_id"],
            "history_promotion": JsonValue::Null,
            "task": task, "change": change, "patchset": patchset, "land": finish,
        });
        if let Some(expected) = expected {
            result["contract"] = json!(GUARDED_CONTRACT);
            result["repository_index"] = json!(self.repository_index);
            let original = original_expected_identity(expected)?;
            result["expected_identity"] =
                serde_json::to_value(original).map_err(|e| e.to_string())?;
        }
        Ok(result)
    }
}
