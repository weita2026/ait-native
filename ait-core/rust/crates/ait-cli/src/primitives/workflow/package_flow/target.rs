use super::*;
use ait_core::plan_http_client::{PlanHttpClientError, PlanHttpClientResult};

pub(super) fn remote_target(
    line: &JsonValue,
    repo_name: &str,
    target_line: &str,
) -> Result<WorkflowTargetIdentity, String> {
    // Read name, ID, lifecycle and head from the same Server response. Never
    // substitute a same-named Local Line or a later remote lookup on retry.
    workflow_remote_line_head(line, target_line)?;
    workflow_native_target_identity(line, repo_name, target_line)
}

pub(super) fn validate_target(
    target_line: &str,
    target: Option<&WorkflowTargetIdentity>,
    evidence: bool,
) -> Result<(), String> {
    if let Some(target) = target {
        target.validate()?;
        if target.target_line != target_line {
            return Err("EXPECTED_CANDIDATE_MISMATCH: supplied target pair differs from the original source target".into());
        }
    } else if target_line != "main" {
        let code = if evidence {
            "TARGET_BINDING_UNAVAILABLE"
        } else {
            "TARGET_IDENTITY_REQUIRED"
        };
        return Err(format!("{code}: retain the original target-bound process identity for a non-main package; do not reconstruct it from a current Branch lookup"));
    }
    Ok(())
}

pub(super) fn project_process_identity(
    result: &mut JsonValue,
    target: Option<&WorkflowTargetIdentity>,
) -> Result<(), String> {
    if let (Some(target), Some(identity)) = (target, result.get("expected_identity")) {
        // A null identity on partial native acceptance is intentional. It does
        // not become a packet seal merely because the caller retained a pair.
        if !identity.is_null() {
            let native = PackageWorkflowExpectedIdentity::from_value(identity)?;
            result["expected_identity"] = json!(WorkflowProcessPackageExpectedIdentity::bind(
                native,
                target.clone()
            )?);
        }
    }
    Ok(())
}

pub(super) fn finish(
    client: &mut PlanHttpClientManager,
    identity: &PackageWorkflowExpectedIdentity,
    target_line: &str,
    target: Option<&WorkflowTargetIdentity>,
) -> PlanHttpClientResult<JsonValue> {
    validate_target(target_line, target, false).map_err(PlanHttpClientError::Invalid)?;
    if let Some(target) = target {
        let identity =
            WorkflowProcessPackageExpectedIdentity::bind(identity.clone(), target.clone())
                .map_err(PlanHttpClientError::Invalid)?;
        client.finish_workflow_package_with_target(&identity, "direct")
    } else {
        client.finish_workflow_package(identity, target_line, "direct")
    }
}

pub(super) fn evidence(
    client: &mut PlanHttpClientManager,
    identity: &PackageWorkflowExpectedIdentity,
    target: Option<&WorkflowTargetIdentity>,
    operation: &str,
    key: &str,
    payload: JsonValue,
) -> PlanHttpClientResult<JsonValue> {
    if let Some(target) = target {
        let identity =
            WorkflowProcessPackageExpectedIdentity::bind(identity.clone(), target.clone())
                .map_err(PlanHttpClientError::Invalid)?;
        client.record_workflow_package_evidence_with_target(&identity, operation, key, payload)
    } else {
        client.record_workflow_package_evidence(identity, operation, key, payload)
    }
}

pub(super) fn abandon(
    client: &mut PlanHttpClientManager,
    identity: &PackageWorkflowExpectedIdentity,
    target: Option<&WorkflowTargetIdentity>,
) -> PlanHttpClientResult<JsonValue> {
    if let Some(target) = target {
        let identity =
            WorkflowProcessPackageExpectedIdentity::bind(identity.clone(), target.clone())
                .map_err(PlanHttpClientError::Invalid)?;
        client.abandon_workflow_package_with_target(&identity)
    } else {
        // Legacy exact Job/hash/Actor cleanup is valid on either target. It
        // grants no apply/evidence authority and requires no current Line read.
        client.abandon_workflow_package(identity)
    }
}

pub fn workflow_package_ready_with_target<C>(
    repo: &RepoRuntime,
    reference: &str,
    remote_name: Option<&str>,
    expected: Option<&WorkflowProcessPackageExpectedIdentity>,
    apply: bool,
    options: apply::PackageReadyOptions<'_>,
    ci_wait_hook: Option<C>,
) -> Result<JsonValue, String>
where
    C: FnMut(&mut JsonValue) -> Result<bool, String>,
{
    if let Some(expected) = expected {
        expected.validate()?;
    }
    let native = expected.map(WorkflowProcessPackageExpectedIdentity::native_identity);
    let target = expected.map(WorkflowProcessPackageExpectedIdentity::target_identity);
    apply::workflow_package_ready_impl(
        repo,
        reference,
        remote_name,
        native.as_ref(),
        target.as_ref(),
        None,
        apply,
        options,
        ci_wait_hook,
    )
}

pub fn workflow_package_finish_with_target(
    repo: &RepoRuntime,
    reference: &str,
    remote_name: Option<&str>,
    identity: &WorkflowProcessPackageExpectedIdentity,
    apply: bool,
    reviewer: Option<&str>,
    review_message: Option<&str>,
) -> Result<JsonValue, String> {
    identity.validate()?;
    let target = identity.target_identity();
    let mut result = apply::workflow_package_finish_impl(
        repo,
        reference,
        remote_name,
        &identity.native_identity(),
        Some(&target),
        apply,
        reviewer,
        review_message,
    )?;
    project_process_identity(&mut result, Some(&target))?;
    source_history_unavailable(&mut result);
    Ok(result)
}

pub fn workflow_package_task_review_with_target(
    repo: &RepoRuntime,
    reference: &str,
    identity: &WorkflowProcessPackageExpectedIdentity,
    action: &str,
    message: Option<&str>,
    remote_name: Option<&str>,
) -> Result<JsonValue, String> {
    identity.validate()?;
    let target = identity.target_identity();
    let mut result = apply::workflow_package_task_review_impl(
        repo,
        reference,
        &identity.native_identity(),
        Some(&target),
        action,
        message,
        remote_name,
    )?;
    project_process_identity(&mut result, Some(&target))?;
    Ok(result)
}

pub fn workflow_package_abandon_with_target(
    repo: &RepoRuntime,
    remote_name: &str,
    identity: &WorkflowProcessPackageExpectedIdentity,
) -> Result<JsonValue, String> {
    identity.validate()?;
    let target = identity.target_identity();
    let mut result = apply::workflow_package_abandon_impl(
        repo,
        remote_name,
        &identity.native_identity(),
        Some(&target),
    )?;
    project_process_identity(&mut result, Some(&target))?;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn process_projection_preserves_nested_native_identity_and_unknown_packet_proof() {
        let native = PackageWorkflowExpectedIdentity {
            repository_index: 0,
            package_hash: "ab".repeat(32),
            worker_job_index: 0,
            base_snapshot_id: "SNP-000000000001".into(),
            revision_snapshot_id: "SNP-000000000002".into(),
        };
        let target = WorkflowTargetIdentity {
            target_line: "A".into(),
            target_line_id: "LNE-00000001".into(),
        };
        let mut ready =
            json!({"expected_identity":native,"package_execution":{"expected_identity":native}});
        project_process_identity(&mut ready, Some(&target)).unwrap();
        assert_eq!(ready["expected_identity"]["target_line_id"], "LNE-00000001");
        assert_eq!(
            ready["package_execution"]["expected_identity"],
            json!(native)
        );
        let mut partial = json!({"expected_identity":null,"package_identity_verified":false,"completion":{"expected_identity":native}});
        let before = partial.clone();
        project_process_identity(&mut partial, Some(&target)).unwrap();
        assert_eq!(partial, before);
    }

    #[test]
    fn remote_target_uses_one_exact_server_projection_and_rejects_missing_or_changed_authority() {
        let line = json!({"repo_name":"core","line_name":"A","line_id":"LNE-00000001",
            "head_snapshot_id":"SNP-000000000001","status":"active","archived_at":null});
        let expected = remote_target(&line, "core", "A").unwrap();
        assert_eq!(expected.target_line_id, "LNE-00000001");
        for (field, value) in [
            ("repo_name", json!("other")),
            ("line_name", json!("other")),
            ("line_id", JsonValue::Null),
            ("line_id", json!("LNE-00000000")),
            ("status", json!("archived")),
            ("archived_at", json!("1792052112")),
            ("head_snapshot_id", json!("")),
        ] {
            let mut changed = line.clone();
            changed[field] = value;
            assert!(remote_target(&changed, "core", "A").is_err(), "{field}");
        }
        let mut reused = line;
        reused["line_id"] = json!("LNE-00000002");
        assert_ne!(remote_target(&reused, "core", "A").unwrap(), expected);
        assert!(validate_target("A", None, false)
            .unwrap_err()
            .contains("TARGET_IDENTITY_REQUIRED"));
        assert!(validate_target("A", None, true)
            .unwrap_err()
            .contains("TARGET_BINDING_UNAVAILABLE"));
        assert!(validate_target("main", None, false).is_ok());
        assert!(validate_target("main", Some(&expected), false).is_err());
    }
}
