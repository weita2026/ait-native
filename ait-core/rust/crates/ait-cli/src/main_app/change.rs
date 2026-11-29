fn run_change(repo: RepoRuntime, command: ChangeCommand) -> Result<(), String> {
    match command {
        ChangeCommand::Create(args) => {
            let payload = crate::binding_changes::create_change(
                &repo,
                &crate::binding_changes::ChangeCreateRequest {
                    task_id: args.task_id,
                    title: args.title,
                    base_line: args.base_line,
                    fork_snapshot: args.fork_snapshot,
                    scope: crate::binding_changes::ChangeScope {
                        local: args.local,
                        remote_name: args.remote,
                    },
                },
            )?;
            {
                print_json(&payload)?;
            }
            Ok(())
        }
        ChangeCommand::List(args) => {
            let completion = crate::cli_result::cli_change_list(
                &repo.root,
                crate::cli_result::requests::TaskListRequest {
                    local: args.local,
                    remote_name: args.remote,
                    all: args.all,
                },
            );
            crate::cli_result::retain_completion(completion);
            Ok(())
        }
        ChangeCommand::Show(args) => {
            let payload = crate::binding_changes::inspect_change(
                &repo,
                &args.change_id,
                &crate::binding_changes::ChangeScope {
                    local: args.local,
                    remote_name: args.remote,
                },
            )?;
            {
                print_json(&payload)?;
            }
            Ok(())
        }
        ChangeCommand::Revert(args) => {
            let payload = crate::binding_changes::revert_change(
                &repo,
                &args.change_id,
                &crate::binding_changes::ChangeMutationOptions {
                    force: args.force,
                    dry_run: args.dry_run,
                    scope: crate::binding_changes::ChangeScope {
                        local: args.local,
                        remote_name: args.remote,
                    },
                },
            )?;
            {
                print_json(&payload)?;
            }
            Ok(())
        }
        ChangeCommand::Replay(args) => {
            let payload = crate::binding_changes::replay_change(
                &repo,
                &args.change_id,
                args.onto.as_deref(),
                &crate::binding_changes::ChangeMutationOptions {
                    force: args.force,
                    dry_run: args.dry_run,
                    scope: crate::binding_changes::ChangeScope {
                        local: args.local,
                        remote_name: args.remote,
                    },
                },
            )?;
            {
                print_json(&payload)?;
            }
            Ok(())
        }
        ChangeCommand::Close(args) => {
            let payload = crate::binding_changes::close_change(
                &repo,
                &args.change_id,
                &crate::binding_changes::ChangeScope {
                    local: args.local,
                    remote_name: args.remote,
                },
            )?;
            {
                print_json(&payload)?;
            }
            Ok(())
        }
        ChangeCommand::Publish(args) => {
            let payload = crate::binding_changes::publish_change(
                &repo,
                &args.change_id,
                args.remote.as_deref(),
            )?;
            {
                print_json(&payload)?;
            }
            Ok(())
        }
    }
}
