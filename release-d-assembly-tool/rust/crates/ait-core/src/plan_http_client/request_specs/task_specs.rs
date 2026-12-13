use super::*;

pub fn build_list_tasks_request_spec(
    config: &PlanHttpClientConfig,
    repo_name: &str,
) -> PlanHttpClientResult<PlanHttpRequestSpec> {
    TaskJson::stateless().build_list_tasks_request_spec(config, repo_name)
}

pub fn build_get_task_request_spec(
    config: &PlanHttpClientConfig,
    task_id: &str,
    repo_name: Option<&str>,
) -> PlanHttpClientResult<PlanHttpRequestSpec> {
    TaskJson::stateless().build_get_task_request_spec(config, task_id, repo_name)
}

pub fn build_read_task_audit_request_spec(
    config: &PlanHttpClientConfig,
    repo_name: &str,
    task_id: &str,
    target_branch: &str,
) -> PlanHttpClientResult<PlanHttpRequestSpec> {
    TaskJson::stateless().build_read_task_audit_request_spec(
        config,
        repo_name,
        task_id,
        target_branch,
    )
}

pub fn build_read_task_queue_request_spec(
    config: &PlanHttpClientConfig,
    repo_name: &str,
    status: Option<&str>,
) -> PlanHttpClientResult<PlanHttpRequestSpec> {
    TaskJson::stateless().build_read_task_queue_request_spec(config, repo_name, status)
}

pub fn build_read_reviewer_inbox_request_spec(
    config: &PlanHttpClientConfig,
    repo_name: &str,
) -> PlanHttpClientResult<PlanHttpRequestSpec> {
    TaskJson::stateless().build_read_reviewer_inbox_request_spec(config, repo_name)
}

pub fn build_read_queue_summary_bundle_request_spec(
    config: &PlanHttpClientConfig,
    repo_name: &str,
    status: Option<&str>,
) -> PlanHttpClientResult<PlanHttpRequestSpec> {
    TaskJson::stateless().build_read_queue_summary_bundle_request_spec(config, repo_name, status)
}

pub fn build_close_branch_request_spec(
    config: &PlanHttpClientConfig,
    _repo_name: &str,
    branch_name: &str,
    status: &str,
) -> PlanHttpClientResult<PlanHttpRequestSpec> {
    build_close_branch_request_spec_for_collection(
        config,
        branch_name,
        status,
        "branches",
        "branch_name",
    )
}

/// Preserve the prepared legacy route for stable direct Rust callers.
pub fn build_close_line_request_spec(
    config: &PlanHttpClientConfig,
    _repo_name: &str,
    branch_name: &str,
    status: &str,
) -> PlanHttpClientResult<PlanHttpRequestSpec> {
    build_close_branch_request_spec_for_collection(
        config,
        branch_name,
        status,
        "lines",
        "line_name",
    )
}

fn build_close_branch_request_spec_for_collection(
    config: &PlanHttpClientConfig,
    branch_name: &str,
    status: &str,
    collection: &str,
    field: &str,
) -> PlanHttpClientResult<PlanHttpRequestSpec> {
    let repository_index = configured_repository_authority_path_segment(config)?;
    let branch_name = require_non_empty_text(branch_name, field)?;
    let status = require_non_empty_text(status, "status")?;
    let mut body = Map::new();
    body.insert("status".to_string(), Value::String(status));
    plan_http_transport::build_request_spec(
        config,
        Method::POST,
        &format!(
            "/v1/native/repository-authorities/{repository_index}/{collection}/{}:close",
            encode_path_segment(&branch_name)
        ),
        Vec::new(),
        Some(Value::Object(body)),
    )
}

pub fn build_start_plan_bound_task_request_spec(
    config: &PlanHttpClientConfig,
    actor_key_index: u32,
    _repo_name: &str,
    payload: &Value,
) -> PlanHttpClientResult<PlanHttpRequestSpec> {
    let repository_index = configured_repository_authority_path_segment(config)?;
    let body = payload.as_object().ok_or_else(|| {
        PlanHttpClientError::Invalid(
            "Plan HTTP atomic task-start payload must be an object.".to_string(),
        )
    })?;
    if body.get("contract").and_then(Value::as_str) != Some("task-start-atomic/v2") {
        return Err(PlanHttpClientError::Invalid(
            "Plan HTTP atomic task-start contract must be `task-start-atomic/v2`.".to_string(),
        ));
    }
    super::super::actor_registration::validate_actor_key_index(actor_key_index)?;
    let mut body = body.clone();
    body.insert("actor_key_index".into(), Value::from(actor_key_index));
    plan_http_transport::build_request_spec(
        config,
        Method::POST,
        &format!("/v1/native/repository-authorities/{repository_index}/task-start"),
        Vec::new(),
        Some(Value::Object(body)),
    )
}

pub fn build_prepare_history_promotion_request_spec(
    config: &PlanHttpClientConfig,
    _repo_name: &str,
    payload: &Value,
) -> PlanHttpClientResult<PlanHttpRequestSpec> {
    let body = payload.as_object().ok_or_else(|| {
        PlanHttpClientError::Invalid(
            "Plan HTTP history promotion payload must be an object.".to_string(),
        )
    })?;
    if let Some(summary) = body.get("summary") {
        crate::patchset_summary::validate_patchset_summary(summary.as_str().ok_or_else(|| {
            PlanHttpClientError::Invalid(
                "History promotion summary must be description text".into(),
            )
        })?)
        .map_err(PlanHttpClientError::Invalid)?;
    }
    if !matches!(
        body.get("contract").and_then(Value::as_str),
        Some("history-promotion-prepare/v3" | "history-promotion-correction-prepare/v2")
    ) {
        return Err(PlanHttpClientError::Invalid(
            "Plan HTTP history promotion contract is unsupported.".to_string(),
        ));
    }
    let idempotency_key = body
        .get("idempotency_key")
        .and_then(Value::as_str)
        .and_then(|value| normalize_optional_text(Some(value)))
        .ok_or_else(|| {
            PlanHttpClientError::Invalid(
                "Plan HTTP history promotion idempotency_key must be non-empty.".to_string(),
            )
        })?;
    if idempotency_key.len() > 256 {
        return Err(PlanHttpClientError::Invalid(
            "Plan HTTP history promotion idempotency_key must not exceed 256 bytes.".to_string(),
        ));
    }
    let repository_index = configured_repository_authority_path_segment(config)?;
    if body.get("contract").and_then(Value::as_str)
        == Some("history-promotion-correction-prepare/v2")
        && body
            .get("expected_identity")
            .and_then(|v| v.get("repository_index"))
            .and_then(Value::as_u64)
            .map(|v| v.to_string())
            .as_deref()
            != Some(repository_index.as_str())
    {
        return Err(PlanHttpClientError::Invalid(
            "Aggregate correction expected Repository differs from numeric routing authority."
                .to_string(),
        ));
    }
    let path =
        format!("/v1/native/repository-authorities/{repository_index}/history-promotion:prepare");
    plan_http_transport::build_request_spec(
        config,
        Method::POST,
        &path,
        Vec::new(),
        Some(Value::Object(body.clone())),
    )
}

#[allow(clippy::too_many_arguments)]
pub fn build_create_task_request_spec(
    config: &PlanHttpClientConfig,
    repo_name: &str,
    title: &str,
    intent: &str,
    task_id: Option<&str>,
    plan_id: Option<&str>,
    origin_plan_revision_id: Option<&str>,
    plan_item_ref: Option<&str>,
) -> PlanHttpClientResult<PlanHttpRequestSpec> {
    TaskJson::stateless().build_create_task_request_spec(
        config,
        repo_name,
        title,
        intent,
        task_id,
        plan_id,
        origin_plan_revision_id,
        plan_item_ref,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn build_create_change_request_spec(
    config: &PlanHttpClientConfig,
    repo_name: &str,
    task_id: &str,
    title: &str,
    base_branch: &str,
    change_id: Option<&str>,
    fork_commit_id: Option<&str>,
    forked_from_branch: Option<&str>,
) -> PlanHttpClientResult<PlanHttpRequestSpec> {
    ChangeJson::stateless().build_create_change_request_spec(
        config,
        repo_name,
        task_id,
        title,
        base_branch,
        change_id,
        fork_commit_id,
        forked_from_branch,
    )
}

pub fn build_list_changes_request_spec(
    config: &PlanHttpClientConfig,
    repo_name: &str,
) -> PlanHttpClientResult<PlanHttpRequestSpec> {
    ChangeJson::stateless().build_list_changes_request_spec(config, repo_name)
}

pub fn build_get_change_detail_request_spec(
    config: &PlanHttpClientConfig,
    change_ref: &str,
    repo_name: Option<&str>,
) -> PlanHttpClientResult<PlanHttpRequestSpec> {
    ChangeJson::stateless().build_get_change_detail_request_spec(config, change_ref, repo_name)
}

pub fn build_get_change_request_spec(
    config: &PlanHttpClientConfig,
    change_ref: &str,
    repo_name: Option<&str>,
) -> PlanHttpClientResult<PlanHttpRequestSpec> {
    ChangeJson::stateless().build_get_change_request_spec(config, change_ref, repo_name)
}

pub fn build_close_change_request_spec(
    config: &PlanHttpClientConfig,
    change_id: &str,
    status: &str,
) -> PlanHttpClientResult<PlanHttpRequestSpec> {
    ChangeJson::stateless().build_close_change_request_spec(config, change_id, status)
}

pub fn build_close_task_request_spec(
    config: &PlanHttpClientConfig,
    task_id: &str,
    status: &str,
) -> PlanHttpClientResult<PlanHttpRequestSpec> {
    TaskJson::stateless().build_close_task_request_spec(config, task_id, status)
}
