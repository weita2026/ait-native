fn run_review(repo: RepoRuntime, command: ReviewCommand) -> Result<(), String> {
    use crate::binding_review as service;
    match command {
        ReviewCommand::Show(args) => {
            let payload = service::inspect_review(&repo, &args.change_id, args.remote.as_deref())?;
            print_json(&payload)
        }
        ReviewCommand::Team { command } => match command {
            ReviewTeamCommand::Request(args) => {
                let payload = service::request_team_review(
                    &repo,
                    &args.change_id,
                    &args.reviewer_groups,
                    &service::ReviewRequestOptions {
                        patchset_id: args.patchset_id,
                        note: args.note,
                        remote_name: args.remote,
                    },
                )?;
                {
                    print_json(&payload)
                }
            }
            ReviewTeamCommand::Approve(args) => {
                let payload = service::approve_team_review(
                    &repo,
                    &args.change_id,
                    &service::TeamReviewOptions {
                        patchset_id: args.patchset_id,
                        reviewer: args.reviewer,
                        message: args.message,
                        remote_name: args.remote,
                    },
                )?;
                {
                    print_json(&payload)
                }
            }
            ReviewTeamCommand::RequestChanges(args) => {
                let payload = service::request_team_changes(
                    &repo,
                    &args.change_id,
                    &service::TeamReviewOptions {
                        patchset_id: args.patchset_id,
                        reviewer: args.reviewer,
                        message: args.message,
                        remote_name: args.remote,
                    },
                )?;
                {
                    print_json(&payload)
                }
            }
            ReviewTeamCommand::Comment(args) => {
                let payload = service::comment_team_review(
                    &repo,
                    &args.change_id,
                    &service::TeamReviewOptions {
                        patchset_id: args.patchset_id,
                        reviewer: args.reviewer,
                        message: args.message,
                        remote_name: args.remote,
                    },
                )?;
                {
                    print_json(&payload)
                }
            }
            ReviewTeamCommand::Defer(args) => {
                let payload = service::defer_team_review(
                    &repo,
                    &args.change_id,
                    &service::TeamReviewOptions {
                        patchset_id: args.patchset_id,
                        reviewer: args.reviewer,
                        message: args.message,
                        remote_name: args.remote,
                    },
                )?;
                {
                    print_json(&payload)
                }
            }
        },
        ReviewCommand::Task { command } => match command {
            ReviewTaskCommand::Approve(args) => {
                let operation = service::approve_task_review(
                    &repo,
                    &args.change_id,
                    &args.patchset_id,
                    &args.message,
                    args.remote.as_deref(),
                )?;
                {
                    print_json(&operation)
                }
            }
            ReviewTaskCommand::RequestChanges(args) => {
                let operation = service::request_task_changes(
                    &repo,
                    &args.change_id,
                    &service::TaskReviewOptions {
                        patchset_id: args.patchset_id,
                        message: args.message,
                        remote_name: args.remote,
                    },
                )?;
                {
                    print_json(&operation)
                }
            }
            ReviewTaskCommand::Comment(args) => {
                let operation = service::comment_task_review(
                    &repo,
                    &args.change_id,
                    &service::TaskReviewOptions {
                        patchset_id: args.patchset_id,
                        message: args.message,
                        remote_name: args.remote,
                    },
                )?;
                {
                    print_json(&operation)
                }
            }
            ReviewTaskCommand::Defer(args) => {
                let operation = service::defer_task_review(
                    &repo,
                    &args.change_id,
                    &service::TaskReviewOptions {
                        patchset_id: args.patchset_id,
                        message: args.message,
                        remote_name: args.remote,
                    },
                )?;
                {
                    print_json(&operation)
                }
            }
        },
        ReviewCommand::Code { command } => match command {
            ReviewCodeCommand::Submit(args) => {
                let payload = service::submit_code_review(
                    &repo,
                    &args.change_id,
                    &args.patchset_id,
                    &args.message,
                    args.reviewer.as_deref(),
                    args.remote.as_deref(),
                )?;
                emit_review_code_submit_result(&payload, true)
            }
            ReviewCodeCommand::Template(_) => unreachable!("template uses shared CLI completion"),
        },
    }
}

pub(crate) fn read_package_review_identity(
    selector: &str,
) -> Result<
    Option<ait_core::workflow_expected_identity::WorkflowProcessExpectedIdentityInput>,
    String,
> {
    let Some(path) = selector.strip_prefix('@') else {
        return Ok(None);
    };
    if !std::path::Path::new(path).is_absolute() {
        return Err("Package review selector path must be absolute".into());
    }
    let resolved = std::fs::canonicalize(path)
        .map_err(|error| format!("Resolve package review identity: {error}"))?;
    use ait_core::workflow_expected_identity::WorkflowProcessExpectedIdentityInput as Expected;
    match read_workflow_expected_identity_input(Some(&resolved))? {
        Some(identity @ (Expected::Package(_) | Expected::PackageBound(_))) => Ok(Some(identity)),
        _ => Err("Package review selector requires an exact package process identity".into()),
    }
}
