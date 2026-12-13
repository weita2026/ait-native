mod read_model;
pub use read_model::{project_finish_read_model, FinishReadModel};

use crate::json_support::{json, JsonMap, JsonValue};
use crate::plan_http_client::{
    build_plan_http_request_spec, configured_repository_authority_path_segment,
    encode_path_segment, PlanHttpClientConfig, PlanHttpClientError, PlanHttpClientResult,
    PlanHttpRequestSpec,
};
use crate::text_normalization::normalize_optional_text;
use reqwest::Method;

pub struct FinishJson<S> {
    store: S,
}

impl<S> FinishJson<S> {
    #[expect(
        clippy::too_many_arguments,
        reason = "legacy request ports plus optional exact candidate"
    )]
    pub fn build_submit_task_finish_guarded_request_spec(
        &self,
        config: &PlanHttpClientConfig,
        task_or_change_ref: &str,
        target_branch: Option<&str>,
        mode: &str,
        idempotency_key: &str,
        repo_name: Option<&str>,
        expected: Option<&crate::workflow_expected_identity::WorkflowExpectedIdentity>,
    ) -> PlanHttpClientResult<PlanHttpRequestSpec> {
        let mut spec = self.build_submit_task_finish_request_spec(
            config,
            task_or_change_ref,
            target_branch,
            mode,
            idempotency_key,
            repo_name,
        )?;
        if let Some(expected) = expected {
            expected.validate().map_err(PlanHttpClientError::Invalid)?;
            if config.repository_index.map(|index| index.get()) != Some(expected.repository_index) {
                return Err(PlanHttpClientError::Invalid(
                    "Expected candidate Repository disagrees with numeric HTTP authority."
                        .to_string(),
                ));
            }
            let body = spec.body.as_mut().expect("atomic request has a body");
            body["contract"] =
                json!(crate::workflow_expected_identity::GUARDED_TASK_FINISH_CONTRACT);
            body["expected_identity"] = serde_json::to_value(expected)
                .map_err(|error| PlanHttpClientError::Invalid(error.to_string()))?;
        }
        Ok(spec)
    }

    pub fn new(store: S) -> Self {
        Self { store }
    }
}

impl FinishJson<()> {
    pub fn stateless() -> Self {
        Self::new(())
    }
}

impl<S> FinishJson<S> {
    pub fn task_successful_receipt(
        &self,
        task: &JsonValue,
        task_id: &str,
        repository_index: Option<u32>,
    ) -> Result<Option<JsonValue>, String> {
        let normalized = crate::plan_http_client::normalize_task_finish_model(task)?;
        let task = &normalized;
        if task["task_id"].as_str() != Some(task_id) {
            return Err("Task readback returned another owner".into());
        }
        let receipt = task.get("successful_land").ok_or(
            "Task readback requires successful_finish or its supported legacy receipt field",
        )?;
        if receipt.is_null() {
            return Ok(None);
        }
        let text = |field: &str| {
            receipt[field]
                .as_str()
                .filter(|s| !s.is_empty() && s.trim() == *s)
                .ok_or_else(|| format!("Task receipt requires exact {field}"))
        };
        if text("task_id")? != task_id || text("status")? != "succeeded" {
            return Err("Task receipt is not its actual successful acceptance".into());
        }
        let actual_repo = receipt["repository_index"]
            .as_u64()
            .and_then(|v| u32::try_from(v).ok())
            .ok_or("Task receipt has no numeric Repository")?;
        if repository_index.is_some_and(|expected| actual_repo != expected) {
            return Err("Task receipt belongs to another Repository".into());
        }
        let optional = |field: &str| -> Result<Option<&str>, String> {
            match receipt.get(field) {
                Some(JsonValue::Null) => Ok(None),
                Some(JsonValue::String(s)) if !s.is_empty() && s.trim() == s => Ok(Some(s)),
                _ => Err(format!("Task receipt requires nullable exact {field}")),
            }
        };
        let change = optional("change_ref")?;
        let child = optional("change_id")?;
        if change.is_some() != child.is_some()
            || change.is_some_and(|reference| {
                reference.rsplit_once('/') != Some((task_id, child.unwrap_or_default()))
            })
        {
            return Err("Task receipt optional Change identity disagrees".into());
        }
        crate::workflow_expected_identity::validate_patchset_reference_owner(
            text("patchset_id")?,
            task_id,
            change,
        )?;
        let (owner, ordinal) = text("submission_id")?
            .rsplit_once("/L-")
            .ok_or("Task receipt has no Task-scoped submission")?;
        let number = ordinal
            .parse::<u8>()
            .map_err(|_| "Invalid Task receipt ordinal")?;
        if owner != task_id || !(1..=64).contains(&number) || ordinal != format!("{number:02}") {
            return Err("Task receipt submission has a foreign owner or ordinal".into());
        }
        for field in [
            "base_snapshot_id",
            "revision_snapshot_id",
            "target_line",
            "landed_snapshot_id",
            "created_at",
            "updated_at",
        ] {
            text(field)?;
        }
        optional("pre_land_target_snapshot_id")?;
        if receipt["target_line_index"]
            .as_u64()
            .and_then(|value| u32::try_from(value).ok())
            .is_none()
        {
            return Err("Task receipt requires numeric target Branch".into());
        }
        if !matches!(text("mode")?, "direct" | "merge" | "ff-only") {
            return Err("Task receipt has invalid mode".into());
        }
        Ok(Some(receipt.clone()))
    }

    pub fn task_has_successful_receipt(&self, task: &JsonValue) -> bool {
        task["task_id"].as_str().is_some_and(|id| {
            self.task_successful_receipt(task, id, None)
                .is_ok_and(|receipt| receipt.is_some())
        })
    }

    pub fn build_submit_task_finish_request_spec(
        &self,
        config: &PlanHttpClientConfig,
        task_or_change_ref: &str,
        target_branch: Option<&str>,
        mode: &str,
        idempotency_key: &str,
        repo_name: Option<&str>,
    ) -> PlanHttpClientResult<PlanHttpRequestSpec> {
        let _ = &self.store;
        let _ = repo_name;
        let task_or_change_ref =
            require_plan_http_non_empty_text(task_or_change_ref, "task_or_change_ref")?;
        let mode = require_plan_http_non_empty_text(mode, "mode")?;
        let idempotency_key = require_plan_http_non_empty_text(idempotency_key, "idempotency_key")?;
        if idempotency_key.len() > 256 {
            return Err(PlanHttpClientError::Invalid(
                "Plan HTTP idempotency_key must not exceed 256 bytes.".to_string(),
            ));
        }
        let mut body = JsonMap::new();
        body.insert(
            "contract".to_string(),
            JsonValue::String("task-land-atomic/v2".to_string()),
        );
        body.insert(
            "idempotency_key".to_string(),
            JsonValue::String(idempotency_key),
        );
        body.insert(
            "task_or_change_ref".to_string(),
            JsonValue::String(task_or_change_ref),
        );
        body.insert("mode".to_string(), JsonValue::String(mode));
        if let Some(target_branch) = normalize_optional_text(target_branch) {
            body.insert("target_line".to_string(), JsonValue::String(target_branch));
        }
        let repository_index = configured_repository_authority_path_segment(config)?;
        let path = format!("/v1/native/repository-authorities/{repository_index}/task-land");
        build_plan_http_request_spec(
            config,
            Method::POST,
            &path,
            Vec::new(),
            Some(JsonValue::Object(body)),
        )
    }

    pub fn build_submit_finish_request_spec(
        &self,
        config: &PlanHttpClientConfig,
        change_id: &str,
        patchset_id: Option<&str>,
        target_branch: &str,
        mode: &str,
        repo_name: Option<&str>,
    ) -> PlanHttpClientResult<PlanHttpRequestSpec> {
        let _ = &self.store;
        let _ = repo_name;
        let change_id =
            encode_path_segment(&require_plan_http_non_empty_text(change_id, "change_id")?);
        let body = self.build_submit_finish_body(patchset_id, target_branch, mode)?;
        let repository_index = configured_repository_authority_path_segment(config)?;
        let path = format!(
            "/v1/native/repository-authorities/{repository_index}/changes/{change_id}:submit"
        );
        build_plan_http_request_spec(config, Method::POST, &path, Vec::new(), Some(body))
    }

    pub fn build_get_finish_request_spec(
        &self,
        config: &PlanHttpClientConfig,
        submission_id: &str,
        repo_name: Option<&str>,
    ) -> PlanHttpClientResult<PlanHttpRequestSpec> {
        let _ = &self.store;
        let _ = repo_name;
        let submission_id = encode_path_segment(&require_plan_http_non_empty_text(
            submission_id,
            "submission_id",
        )?);
        let repository_index = configured_repository_authority_path_segment(config)?;
        let path =
            format!("/v1/native/repository-authorities/{repository_index}/lands/{submission_id}");
        build_plan_http_request_spec(config, Method::GET, &path, Vec::new(), None)
    }

    pub fn build_retry_finish_request_spec(
        &self,
        config: &PlanHttpClientConfig,
        submission_id: &str,
        reason: Option<&str>,
        repo_name: Option<&str>,
    ) -> PlanHttpClientResult<PlanHttpRequestSpec> {
        let _ = &self.store;
        let _ = repo_name;
        let submission_id = encode_path_segment(&require_plan_http_non_empty_text(
            submission_id,
            "submission_id",
        )?);
        let repository_index = configured_repository_authority_path_segment(config)?;
        let path = format!(
            "/v1/native/repository-authorities/{repository_index}/lands/{submission_id}:retry"
        );
        build_plan_http_request_spec(
            config,
            Method::POST,
            &path,
            Vec::new(),
            Some(self.build_retry_finish_body(reason)),
        )
    }

    pub fn build_submit_finish_body(
        &self,
        patchset_id: Option<&str>,
        target_branch: &str,
        mode: &str,
    ) -> PlanHttpClientResult<JsonValue> {
        let _ = &self.store;
        let target_branch = require_plan_http_non_empty_text(target_branch, "target_line")?;
        let mode = require_plan_http_non_empty_text(mode, "mode")?;
        Ok(json!({
            "patchset_id": optional_json_string_value(patchset_id),
            "target_line": target_branch,
            "mode": mode,
        }))
    }

    pub fn build_retry_finish_body(&self, reason: Option<&str>) -> JsonValue {
        let _ = &self.store;
        json!({ "reason": optional_json_string_value(reason) })
    }

    pub fn normalize_finish_submission_payload(
        &self,
        payload: &JsonValue,
    ) -> Result<JsonValue, String> {
        let _ = &self.store;
        Ok(JsonValue::Object(
            require_object(Some(payload), "land submission payload")?.clone(),
        ))
    }

    pub fn normalize_finish_summary_payload(
        &self,
        payload: &JsonValue,
    ) -> Result<JsonValue, String> {
        let _ = &self.store;
        Ok(JsonValue::Object(
            require_object(Some(payload), "landing summary payload")?.clone(),
        ))
    }

    pub fn finish_result(&self, payload: &JsonValue) -> JsonMap<String, JsonValue> {
        let _ = &self.store;
        payload
            .get("result")
            .and_then(JsonValue::as_object)
            .cloned()
            .unwrap_or_default()
    }

    pub fn finish_status_is_success(&self, status: &str) -> bool {
        let _ = &self.store;
        matches!(
            status.trim().to_ascii_lowercase().as_str(),
            "succeeded" | "landed" | "complete" | "completed"
        )
    }

    pub fn finish_status_has_finish_evidence(&self, status: &str) -> bool {
        let _ = &self.store;
        self.finish_status_is_success(status) || status.trim().eq_ignore_ascii_case("applied")
    }

    pub fn finish_status_is_blocked(&self, status: &str) -> bool {
        let _ = &self.store;
        status.trim().eq_ignore_ascii_case("blocked")
    }

    pub fn change_effectively_finished(
        &self,
        change: &JsonMap<String, JsonValue>,
        finish_summary: Option<&JsonMap<String, JsonValue>>,
    ) -> bool {
        let _ = &self.store;
        if optional_json_text(change.get("status")).as_deref() == Some("landed")
            || optional_json_text(change.get("landed_snapshot_id")).is_some()
            || optional_json_text(change.get("landed_at")).is_some()
        {
            return true;
        }
        let Some(finish_summary) = finish_summary else {
            return false;
        };
        let landing_status = self.finish_summary_status(Some(finish_summary));
        self.finish_status_is_success(&landing_status)
            && self
                .finish_summary_result(Some(finish_summary))
                .get("landed_snapshot_id")
                .and_then(|value| optional_json_text(Some(value)))
                .is_some()
    }

    pub fn change_has_finished_status(&self, change: &JsonValue) -> bool {
        let _ = &self.store;
        change_payload_text(change, "status")
            .is_some_and(|status| status.eq_ignore_ascii_case("landed"))
    }

    pub fn change_has_finish_evidence(&self, change: &JsonValue) -> bool {
        let _ = &self.store;
        if self.change_has_finished_status(change) {
            return true;
        }
        if change_payload_text(change, "landed_snapshot_id").is_some()
            || change_payload_text(change, "landed_at").is_some()
        {
            return true;
        }
        let Some(finish_summary) = change_payload_object(change, "landing_summary") else {
            return false;
        };
        let landing_status = self.finish_summary_status(Some(finish_summary));
        if self.finish_status_has_finish_evidence(&landing_status) {
            return true;
        }
        let finish_result = self.finish_summary_result(Some(finish_summary));
        optional_json_text(finish_result.get("landed_snapshot_id")).is_some()
            || optional_json_text(finish_result.get("target_line_head_snapshot_id")).is_some()
    }

    pub fn finish_summary_status(
        &self,
        finish_summary: Option<&JsonMap<String, JsonValue>>,
    ) -> String {
        let _ = &self.store;
        finish_summary
            .and_then(|value| optional_json_text(value.get("status")))
            .unwrap_or_default()
            .to_ascii_lowercase()
    }

    pub fn finish_summary_submission_id(
        &self,
        finish_summary: Option<&JsonMap<String, JsonValue>>,
    ) -> Option<String> {
        let _ = &self.store;
        finish_summary.and_then(|value| optional_json_text(value.get("submission_id")))
    }

    pub fn finish_summary_result(
        &self,
        finish_summary: Option<&JsonMap<String, JsonValue>>,
    ) -> JsonMap<String, JsonValue> {
        let _ = &self.store;
        finish_summary
            .and_then(|value| value.get("result"))
            .and_then(JsonValue::as_object)
            .cloned()
            .unwrap_or_default()
    }

    pub fn finish_result_blocker_class(&self, result: &JsonMap<String, JsonValue>) -> String {
        let _ = &self.store;
        optional_json_text(result.get("blocker_class"))
            .unwrap_or_default()
            .to_ascii_uppercase()
    }

    pub fn stale_policy_blocker_cleared(
        &self,
        landing_status: &str,
        landing_blocker_class: &str,
        policy_decision: &str,
    ) -> bool {
        let _ = &self.store;
        self.finish_status_is_blocked(landing_status)
            && landing_blocker_class.eq_ignore_ascii_case("POLICY_BLOCKED")
            && policy_decision == "pass"
    }

    pub fn recover_finish_submission_from_change_state(
        &self,
        change: &JsonValue,
        fallback_change_id: &str,
    ) -> Option<JsonValue> {
        let _ = &self.store;
        let change_map = change.as_object()?;
        let finish_summary = change_map
            .get("landing_summary")
            .and_then(JsonValue::as_object)
            .cloned()
            .unwrap_or_default();
        let submission_id = optional_json_text(
            finish_summary
                .get("submission_id")
                .or_else(|| change_map.get("landing_submission_id")),
        );
        let mut status = optional_json_text(finish_summary.get("status"));
        if status.is_none()
            && optional_json_text(change_map.get("status"))
                .map(|value| value.eq_ignore_ascii_case("landed"))
                .unwrap_or(false)
        {
            status = Some("succeeded".to_string());
        }
        let status = status?;
        let change_id = optional_json_text(change_map.get("change_id"))
            .unwrap_or_else(|| fallback_change_id.to_string());
        let finish_result = finish_summary
            .get("result")
            .and_then(JsonValue::as_object)
            .cloned();
        let mut recovered = JsonMap::new();
        recovered.insert("status".to_string(), JsonValue::String(status));
        if let Some(submission_id) = &submission_id {
            recovered.insert(
                "submission_id".to_string(),
                JsonValue::String(submission_id.clone()),
            );
        }
        if let Some(result) = finish_result {
            recovered.insert("result".to_string(), JsonValue::Object(result));
        }
        recovered.insert(
            "response_recovery".to_string(),
            json!({
                "action": "submit_land",
                "state": "recovered_from_remote_land_state",
                "submission_id": submission_id,
                "change_id": change_id,
            }),
        );
        Some(JsonValue::Object(recovered))
    }
    /// Released Rust spelling; delegates to the same Finish operation.
    #[allow(clippy::too_many_arguments)]
    pub fn build_submit_task_land_guarded_request_spec(
        &self,
        config: &PlanHttpClientConfig,
        task_or_change_ref: &str,
        target_branch: Option<&str>,
        mode: &str,
        idempotency_key: &str,
        repo_name: Option<&str>,
        expected: Option<&crate::workflow_expected_identity::WorkflowExpectedIdentity>,
    ) -> PlanHttpClientResult<PlanHttpRequestSpec> {
        self.build_submit_task_finish_guarded_request_spec(
            config,
            task_or_change_ref,
            target_branch,
            mode,
            idempotency_key,
            repo_name,
            expected,
        )
    }

    /// Released Rust spelling; delegates to the same Finish operation.
    pub fn build_submit_task_land_request_spec(
        &self,
        config: &PlanHttpClientConfig,
        task_or_change_ref: &str,
        target_branch: Option<&str>,
        mode: &str,
        idempotency_key: &str,
        repo_name: Option<&str>,
    ) -> PlanHttpClientResult<PlanHttpRequestSpec> {
        self.build_submit_task_finish_request_spec(
            config,
            task_or_change_ref,
            target_branch,
            mode,
            idempotency_key,
            repo_name,
        )
    }

    /// Released Rust spelling; delegates to the same Finish operation.
    pub fn build_submit_land_request_spec(
        &self,
        config: &PlanHttpClientConfig,
        change_id: &str,
        patchset_id: Option<&str>,
        target_branch: &str,
        mode: &str,
        repo_name: Option<&str>,
    ) -> PlanHttpClientResult<PlanHttpRequestSpec> {
        self.build_submit_finish_request_spec(
            config,
            change_id,
            patchset_id,
            target_branch,
            mode,
            repo_name,
        )
    }

    /// Released Rust spelling; delegates to the same Finish operation.
    pub fn build_get_land_request_spec(
        &self,
        config: &PlanHttpClientConfig,
        submission_id: &str,
        repo_name: Option<&str>,
    ) -> PlanHttpClientResult<PlanHttpRequestSpec> {
        self.build_get_finish_request_spec(config, submission_id, repo_name)
    }

    /// Released Rust spelling; delegates to the same Finish operation.
    pub fn build_retry_land_request_spec(
        &self,
        config: &PlanHttpClientConfig,
        submission_id: &str,
        reason: Option<&str>,
        repo_name: Option<&str>,
    ) -> PlanHttpClientResult<PlanHttpRequestSpec> {
        self.build_retry_finish_request_spec(config, submission_id, reason, repo_name)
    }

    /// Released Rust spelling; delegates to the same Finish operation.
    pub fn build_submit_land_body(
        &self,
        patchset_id: Option<&str>,
        target_branch: &str,
        mode: &str,
    ) -> PlanHttpClientResult<JsonValue> {
        self.build_submit_finish_body(patchset_id, target_branch, mode)
    }

    /// Released Rust spelling; delegates to the same Finish operation.
    pub fn build_retry_land_body(&self, reason: Option<&str>) -> JsonValue {
        self.build_retry_finish_body(reason)
    }

    /// Released Rust spelling; delegates to the same Finish operation.
    pub fn normalize_land_submission_payload(
        &self,
        payload: &JsonValue,
    ) -> Result<JsonValue, String> {
        self.normalize_finish_submission_payload(payload)
    }

    /// Released Rust spelling; delegates to the same Finish operation.
    pub fn normalize_landing_summary_payload(
        &self,
        payload: &JsonValue,
    ) -> Result<JsonValue, String> {
        self.normalize_finish_summary_payload(payload)
    }

    /// Released Rust spelling; delegates to the same Finish operation.
    pub fn landing_result(&self, payload: &JsonValue) -> JsonMap<String, JsonValue> {
        self.finish_result(payload)
    }

    /// Released Rust spelling; delegates to the same Finish operation.
    pub fn land_status_is_success(&self, status: &str) -> bool {
        self.finish_status_is_success(status)
    }

    /// Released Rust spelling; delegates to the same Finish operation.
    pub fn land_status_has_landing_evidence(&self, status: &str) -> bool {
        self.finish_status_has_finish_evidence(status)
    }

    /// Released Rust spelling; delegates to the same Finish operation.
    pub fn land_status_is_blocked(&self, status: &str) -> bool {
        self.finish_status_is_blocked(status)
    }

    /// Released Rust spelling; delegates to the same Finish operation.
    pub fn change_effectively_landed(
        &self,
        change: &JsonMap<String, JsonValue>,
        finish_summary: Option<&JsonMap<String, JsonValue>>,
    ) -> bool {
        self.change_effectively_finished(change, finish_summary)
    }

    /// Released Rust spelling; delegates to the same Finish operation.
    pub fn change_has_landed_status(&self, change: &JsonValue) -> bool {
        self.change_has_finished_status(change)
    }

    /// Released Rust spelling; delegates to the same Finish operation.
    pub fn change_has_landing_evidence(&self, change: &JsonValue) -> bool {
        self.change_has_finish_evidence(change)
    }

    /// Released Rust spelling; delegates to the same Finish operation.
    pub fn landing_summary_status(
        &self,
        finish_summary: Option<&JsonMap<String, JsonValue>>,
    ) -> String {
        self.finish_summary_status(finish_summary)
    }

    /// Released Rust spelling; delegates to the same Finish operation.
    pub fn landing_summary_submission_id(
        &self,
        finish_summary: Option<&JsonMap<String, JsonValue>>,
    ) -> Option<String> {
        self.finish_summary_submission_id(finish_summary)
    }

    /// Released Rust spelling; delegates to the same Finish operation.
    pub fn landing_summary_result(
        &self,
        finish_summary: Option<&JsonMap<String, JsonValue>>,
    ) -> JsonMap<String, JsonValue> {
        self.finish_summary_result(finish_summary)
    }

    /// Released Rust spelling; delegates to the same Finish operation.
    pub fn landing_result_blocker_class(&self, result: &JsonMap<String, JsonValue>) -> String {
        self.finish_result_blocker_class(result)
    }

    /// Released Rust spelling; delegates to the same Finish operation.
    pub fn recover_land_submission_from_change_state(
        &self,
        change: &JsonValue,
        fallback_change_id: &str,
    ) -> Option<JsonValue> {
        self.recover_finish_submission_from_change_state(change, fallback_change_id)
    }
}

fn require_plan_http_non_empty_text(value: &str, field: &str) -> PlanHttpClientResult<String> {
    normalize_optional_text(Some(value)).ok_or_else(|| {
        PlanHttpClientError::Invalid(format!("Plan HTTP {field} must not be empty."))
    })
}

fn optional_json_text(value: Option<&JsonValue>) -> Option<String> {
    value
        .and_then(JsonValue::as_str)
        .and_then(|value| normalize_optional_text(Some(value)))
}

fn optional_json_string_value(value: Option<&str>) -> JsonValue {
    match normalize_optional_text(value) {
        Some(value) => JsonValue::String(value),
        None => JsonValue::Null,
    }
}

fn require_object<'a>(
    value: Option<&'a JsonValue>,
    label: &str,
) -> Result<&'a JsonMap<String, JsonValue>, String> {
    value
        .and_then(JsonValue::as_object)
        .ok_or_else(|| format!("{label} must be an object."))
}

fn change_payload_field<'a>(change: &'a JsonValue, field: &str) -> Option<&'a JsonValue> {
    change.get(field).or_else(|| {
        change
            .get("change")
            .and_then(JsonValue::as_object)
            .and_then(|object| object.get(field))
    })
}

fn change_payload_text(change: &JsonValue, field: &str) -> Option<String> {
    change_payload_field(change, field)
        .and_then(JsonValue::as_str)
        .and_then(|value| normalize_optional_text(Some(value)))
}

fn change_payload_object<'a>(
    change: &'a JsonValue,
    field: &str,
) -> Option<&'a JsonMap<String, JsonValue>> {
    change_payload_field(change, field).and_then(JsonValue::as_object)
}

#[cfg(test)]
mod tests;

/// Released Rust name for the unchanged native receipt codec.
pub use FinishJson as LandJson;
