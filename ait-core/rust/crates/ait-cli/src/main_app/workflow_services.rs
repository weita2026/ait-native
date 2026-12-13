// Native workflow orchestration shared by typed bindings and the CLI.
fn attach_formal_process_pin(repo: &RepoRuntime, state: &mut JsonValue) {
    use ait_core::workflow_expected_identity::{
        WorkflowExpectedIdentity, WorkflowProcessPatchsetExpectedIdentity, WorkflowTargetIdentity,
    };
    let patchset = &state["patchset"];
    let (Some(index), Some(patchset_id), Some(base), Some(revision), Some("main"), Some(target_id)) = (
        repo.repository_index(),
        patchset["patchset_id"].as_str(),
        patchset["base_snapshot_id"].as_str(),
        patchset["revision_snapshot_id"].as_str(),
        state["target_line"].as_str(),
        state["target_line_id"].as_str(),
    ) else {
        return;
    };
    let identity = WorkflowExpectedIdentity {
        repository_index: index.get(),
        patchset_id: patchset_id.into(),
        base_snapshot_id: base.into(),
        revision_snapshot_id: revision.into(),
    };
    let target = WorkflowTargetIdentity {
        target_line: "main".into(),
        target_line_id: target_id.into(),
    };
    if let Ok(pin) = WorkflowProcessPatchsetExpectedIdentity::bind(identity, target) {
        state["expected_identity"] = json!(pin);
    }
}

fn retain_package_source_availability(payload: &mut JsonValue) {
    if payload["package_preview"].is_object()
        || payload["source_history"].is_array()
        || (payload["source_history"].is_null() && payload["source_history_error"].is_string())
    {
        return;
    }
    payload["source_history"] = JsonValue::Null;
    payload["source_history_error"] =
        json!("The original sealed Local source membership is unavailable from retained evidence.");
}

// RepoRuntime's repository authority is cached. This projection uses that
// retained context and the returned native state, without reopening edit_root
// or reading a later Patchset after finish removes the worktree.
fn retain_formal_workflow_context(
    repo: &RepoRuntime,
    payload: &mut JsonValue,
    remote: Option<&str>,
) {
    payload["identity"] = workflow_identity_payload(repo, payload);
    if payload.get("remote_name").is_none() {
        payload["remote_name"] = json!(remote
            .map(str::to_string)
            .or_else(|| repo.default_remote_name()));
    }
}

pub(crate) fn workflow_ready_service(
    repo: &RepoRuntime,
    request: &crate::binding_services::WorkflowReadyRequest,
) -> Result<crate::binding_services::WorkflowOperationResult, String> {
    use ait_core::workflow_expected_identity::WorkflowProcessExpectedIdentityInput as Expected;
    let expected_path = request
        .expected_identity
        .as_deref()
        .map(std::fs::canonicalize)
        .transpose()
        .map_err(|error| format!("Resolve expected identity: {error}"))?;
    let preview = expected_path
        .as_deref()
        .map(|path| {
            let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
            crate::primitives::read_preview_identity(&bytes)
        })
        .transpose()?
        .flatten();
    let input = if preview.is_some() {
        None
    } else {
        read_workflow_expected_identity_input(expected_path.as_deref())?
    };
    let mut runner_outcome = None;
    let mut ci_wait_hook = |pending: &mut JsonValue| {
        let outcome = crate::runner_hint::run_ci_once_for_repository(
            repo,
            pending,
            request.remote_name.as_deref(),
        );
        let wait = outcome["wait_for_ci"].as_bool() == Some(true);
        runner_outcome = Some(outcome);
        Ok(wait)
    };
    if preview.is_some()
        || matches!(
            input,
            Some(Expected::Package(_) | Expected::PackageBound(_))
        )
        || (input.is_none()
            && crate::primitives::workflow_package_source_requested(repo, &request.task_id)?)
    {
        if request.snapshot_message.is_some() {
            return Err("Completed package history retains its existing commit messages. Omit --commit-message and use --summary for the package description.".into());
        }
        let expected = match &input {
            Some(Expected::Package(identity)) => Some(identity),
            _ => None,
        };
        let bound = match &input {
            Some(Expected::PackageBound(identity)) => Some(identity),
            _ => None,
        };
        let accepted = if preview.is_some() {
            None
        } else if let Some(bound) = bound {
            crate::primitives::workflow_package_accepted_retry_with_target(
                repo,
                &request.task_id,
                request.remote_name.as_deref(),
                bound,
                request.author_mode.as_deref(),
                request.apply,
                false,
            )?
        } else {
            crate::primitives::workflow_package_accepted_retry(
                repo,
                &request.task_id,
                request.remote_name.as_deref(),
                expected,
                request.author_mode.as_deref(),
                request.apply,
                false,
            )?
        };
        let mut payload = if let Some(payload) = accepted {
            payload
        } else {
            let result = run_task_scoped_workspace_command(
                repo,
                &request.task_id,
                true,
                true,
                request.remote_name.as_deref(),
                "ait-cli workflow ready",
                |execution_repo| {
                    let options = crate::primitives::PackageReadyOptions {
                        summary: request.summary.as_deref(),
                        tests: request.tests.as_deref(),
                        lint: request.lint.as_deref(),
                        security: request.security.as_deref(),
                        license: request.license.as_deref(),
                        author_mode: request.author_mode.as_deref(),
                        model: request.model.as_deref(),
                    };
                    let hook = request.run_ci_once.then_some(&mut ci_wait_hook);
                    if let Some(preview) = preview.as_ref() {
                        crate::primitives::workflow_package_preview_ready(
                            execution_repo,
                            &request.task_id,
                            request.remote_name.as_deref(),
                            preview,
                            request.apply,
                            options,
                            hook,
                        )
                    } else if let Some(expected) = expected {
                        crate::primitives::workflow_package_ready(
                            execution_repo,
                            &request.task_id,
                            request.remote_name.as_deref(),
                            Some(expected),
                            request.apply,
                            options,
                            hook,
                        )
                    } else {
                        crate::primitives::workflow_package_ready_with_target(
                            execution_repo,
                            &request.task_id,
                            request.remote_name.as_deref(),
                            bound,
                            request.apply,
                            options,
                            hook,
                        )
                    }
                },
            );
            workflow_ready_result_with_runner_diagnostics(result, runner_outcome.as_ref())?
        };
        attach_runner_hint_best_effort(repo, request.remote_name.as_deref(), &mut payload);
        if let Some(path) = expected_path.as_deref().filter(|_| preview.is_none()) {
            payload["expected_identity_path"] = json!(path);
        }
        if request.run_ci_once {
            payload[CI_RUNNER_ONCE_PAYLOAD_KEY] = runner_outcome.unwrap_or_else(|| {
                crate::runner_hint::no_runner_hint_for_repository(
                    repo,
                    &payload,
                    request.remote_name.as_deref(),
                )
            });
        }

        retain_package_source_availability(&mut payload);
        return Ok(crate::binding_services::WorkflowOperationResult {
            payload,
            exit_code: 0,
        });
    }
    if !request.apply && (request.summary.is_some() || request.author_mode.is_some()) {
        return Err("Read-only --summary and --author-mode require a completed Local package source; formal candidate preparation requires --apply".into());
    }
    let expected = match &input {
        Some(Expected::Patchset(identity)) => Some(identity),
        _ => None,
    };
    let bound = match &input {
        Some(Expected::PatchsetBound(identity)) => Some(identity),
        _ => None,
    };
    if let Some(bound) = bound {
        bound.main_only_native_identity()?;
    }
    let mut apply_once = || {
        run_task_scoped_workspace_command(
            repo,
            &request.task_id,
            true,
            true,
            request.remote_name.as_deref(),
            "ait-cli workflow ready --apply",
            |execution_repo| {
                let hook = request.run_ci_once.then_some(&mut ci_wait_hook);
                if let Some(bound) = bound {
                    return crate::primitives::workflow_ready_apply_guarded_with_target_and_ci_wait_hook(
                        execution_repo, &request.task_id, request.snapshot_message.as_deref(),
                        request.summary.as_deref(), request.tests.as_deref(), request.lint.as_deref(),
                        request.security.as_deref(), request.license.as_deref(), request.author_mode.as_deref(),
                        request.model.as_deref(), request.remote_name.as_deref(), bound,
                        None::<fn(&JsonValue) -> Result<(), String>>, hook,
                    );
                }
                workflow_ready_apply_guarded_with_ci_wait_hook(
                    execution_repo,
                    &request.task_id,
                    request.snapshot_message.as_deref(),
                    request.summary.as_deref(),
                    request.tests.as_deref(),
                    request.lint.as_deref(),
                    request.security.as_deref(),
                    request.license.as_deref(),
                    request.author_mode.as_deref(),
                    request.model.as_deref(),
                    request.remote_name.as_deref(),
                    expected,
                    None::<fn(&JsonValue) -> Result<(), String>>,
                    hook,
                )
            },
        )
    };
    let mut payload = if request.apply {
        let result = apply_once();
        workflow_ready_result_with_runner_diagnostics(result, runner_outcome.as_ref())?
    } else {
        let execution_repo = resolve_task_scoped_execution_repo(
            repo,
            &request.task_id,
            true,
            true,
            request.remote_name.as_deref(),
            "ait-cli workflow ready",
        )?;
        let state = workflow_ready_payload(
            &execution_repo,
            &request.task_id,
            request.remote_name.as_deref(),
        )?;
        if let Some(bound) = bound {
            crate::primitives::validate_workflow_process_expected_identity(
                &execution_repo,
                &state,
                bound,
            )?;
            validate_workflow_expected_identity(
                &execution_repo,
                &state,
                Some(&bound.native_identity()),
            )?;
        } else {
            validate_workflow_expected_identity(&execution_repo, &state, expected)?;
        }
        state
    };
    attach_formal_process_pin(repo, &mut payload);
    attach_runner_hint_best_effort(repo, request.remote_name.as_deref(), &mut payload);
    if request.run_ci_once {
        let outcome = runner_outcome.unwrap_or_else(|| {
            crate::runner_hint::no_runner_hint_for_repository(
                repo,
                &payload,
                request.remote_name.as_deref(),
            )
        });
        if let Some(object) = payload.as_object_mut() {
            object.insert(CI_RUNNER_ONCE_PAYLOAD_KEY.to_string(), outcome);
        }
    }

    retain_formal_workflow_context(repo, &mut payload, request.remote_name.as_deref());
    Ok(crate::binding_services::WorkflowOperationResult {
        payload,
        exit_code: 0,
    })
}

fn workflow_ready_result_with_runner_diagnostics<T>(
    result: Result<T, String>,
    runner_outcome: Option<&JsonValue>,
) -> Result<T, String> {
    result.map_err(|error| match runner_outcome {
        Some(outcome) => format!("{error}\nCaptured one-shot runner diagnostics:\n{outcome:#}"),
        None => error,
    })
}

pub(crate) fn workflow_finish_service(
    repo: &RepoRuntime,
    request: &crate::binding_services::WorkflowFinishRequest,
) -> Result<crate::binding_services::WorkflowOperationResult, String> {
    let expected_path = request
        .expected_identity
        .as_deref()
        .map(|path| {
            std::fs::canonicalize(path)
                .map_err(|error| format!("Resolve expected identity {}: {error}", path.display()))
        })
        .transpose()?;
    use ait_core::workflow_expected_identity::WorkflowProcessExpectedIdentityInput as Expected;
    let input = read_workflow_expected_identity_input(expected_path.as_deref())?;
    if matches!(
        input,
        Some(Expected::Package(_) | Expected::PackageBound(_))
    ) || (input.is_none()
        && crate::primitives::workflow_package_source_requested(repo, &request.task_id)?)
    {
        let expected = match &input {
            Some(Expected::Package(identity)) => Some(identity),
            _ => None,
        };
        let bound = match &input {
            Some(Expected::PackageBound(identity)) => Some(identity),
            _ => None,
        };
        let accepted = if let Some(bound) = bound {
            crate::primitives::workflow_package_accepted_retry_with_target(
                repo,
                &request.task_id,
                request.remote_name.as_deref(),
                bound,
                None,
                false,
                request.apply,
            )?
        } else {
            crate::primitives::workflow_package_accepted_retry(
                repo,
                &request.task_id,
                request.remote_name.as_deref(),
                expected,
                None,
                false,
                request.apply,
            )?
        };
        let mut payload = if let Some(payload) = accepted {
            payload
        } else {
            if expected.is_none() && bound.is_none() {
                return Err("Package finish requires --expected-identity <PATH> containing the exact identity returned by ready".into());
            }
            run_task_scoped_workspace_command(
                repo,
                &request.task_id,
                true,
                true,
                request.remote_name.as_deref(),
                "ait-cli workflow finish",
                |execution_repo| {
                    if let Some(bound) = bound {
                        return crate::primitives::workflow_package_finish_with_target(
                            execution_repo,
                            &request.task_id,
                            request.remote_name.as_deref(),
                            bound,
                            request.apply,
                            request.reviewer.as_deref(),
                            request.review_message.as_deref(),
                        );
                    }
                    crate::primitives::workflow_package_finish(
                        execution_repo,
                        &request.task_id,
                        request.remote_name.as_deref(),
                        expected.expect("validated package selector"),
                        request.apply,
                        request.reviewer.as_deref(),
                        request.review_message.as_deref(),
                    )
                },
            )?
        };
        let done = payload["next_action"]["code"].as_str() == Some("done");
        if let Some(path) = expected_path.as_deref() {
            payload["expected_identity_path"] = json!(path);
        }

        retain_package_source_availability(&mut payload);
        return Ok(crate::binding_services::WorkflowOperationResult {
            payload,
            exit_code: u8::from(request.apply && !done),
        });
    }
    let expected = match &input {
        Some(Expected::Patchset(identity)) => Some(identity),
        _ => None,
    };
    let bound = match &input {
        Some(Expected::PatchsetBound(identity)) => Some(identity),
        _ => None,
    };
    if let Some(bound) = bound {
        bound.main_only_native_identity()?;
    }
    let mut payload = if request.apply {
        run_task_scoped_workspace_command(
            repo,
            &request.task_id,
            true,
            true,
            request.remote_name.as_deref(),
            "ait-cli workflow finish --apply",
            |execution_repo| {
                if let Some(bound) = bound {
                    return crate::primitives::workflow_finish_apply_guarded_with_target_and_reviewer(
                        execution_repo, &request.task_id, request.review_message.as_deref(),
                        request.reviewer.as_deref(), request.remote_name.as_deref(), bound,
                        None::<fn(&JsonValue) -> Result<(), String>>,
                    );
                }
                workflow_finish_apply_guarded_with_reviewer(
                    execution_repo,
                    &request.task_id,
                    request.review_message.as_deref(),
                    request.reviewer.as_deref(),
                    request.remote_name.as_deref(),
                    expected,
                    None::<fn(&JsonValue) -> Result<(), String>>,
                )
            },
        )?
    } else {
        let execution_repo = resolve_task_scoped_execution_repo(
            repo,
            &request.task_id,
            true,
            true,
            request.remote_name.as_deref(),
            "ait-cli workflow finish",
        )?;
        let state = workflow_task_finish_payload(
            &execution_repo,
            &request.task_id,
            request.remote_name.as_deref(),
        )?;
        if let Some(bound) = bound {
            crate::primitives::validate_workflow_process_expected_identity(
                &execution_repo,
                &state,
                bound,
            )?;
            validate_workflow_expected_identity(
                &execution_repo,
                &state,
                Some(&bound.native_identity()),
            )?;
        } else {
            validate_workflow_expected_identity(&execution_repo, &state, expected)?;
        }
        state
    };
    attach_formal_process_pin(repo, &mut payload);
    attach_runner_hint_best_effort(repo, request.remote_name.as_deref(), &mut payload);
    if request.apply && payload["closeout_status"].as_str() == Some("partial") {
        if let Some(path) = expected_path.as_deref() {
            let task =
                workflow_payload_task_id(&payload).unwrap_or_else(|| request.task_id.clone());
            let remote = payload["remote_name"]
                .as_str()
                .or(request.remote_name.as_deref());
            let remote_flag = remote
                .map(|name| format!(" --remote {}", shell_quote_text(name)))
                .unwrap_or_default();
            payload["closeout_recovery"]["command"] = json!(format!(
                "ait workflow finish {} --apply --expected-identity {}{remote_flag}",
                shell_quote_text(&task),
                shell_quote_text(&path.to_string_lossy())
            ));
            payload["closeout_recovery"]["detail"] = json!("Repair the reported closeout condition and replay this guarded finish with the same frozen expected identity; the original apply receipt is reused.");
        }
    }
    if request.apply {
        crate::team_remote::attach_finish_handoff(
            crate::agent_teams::enabled(repo),
            &repo.authoritative_repo_root(),
            crate::team_remote::FinishScope::Remote,
            &mut payload,
            &crate::agent_teams::CoordinatorSource,
        );
    }

    retain_formal_workflow_context(repo, &mut payload, request.remote_name.as_deref());
    let exit_code = if request.apply {
        task_finish_exit_code(&payload)
    } else {
        0
    };
    Ok(crate::binding_services::WorkflowOperationResult { payload, exit_code })
}
