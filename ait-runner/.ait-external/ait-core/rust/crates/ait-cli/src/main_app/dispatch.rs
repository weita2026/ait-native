fn dispatch_with_args(args: Vec<OsString>) -> ExitCode {
    let (operation, invocation) = crate::cli_result::with_invocation(|| {
        crate::closeout_context::with_cli_closeout(|| run(args))
    });
    let completion = crate::cli_result::finish_invocation(invocation, operation.map(exit_code_value));
    if let Err(error) = completion.write_stdout() {
        let _ = crate::cli_result::diagnostic_for(
            completion.result["command"].as_str(), "error", "result_output", &error, None,
        );
    }
    ExitCode::from(completion.exit_code)
}

fn run(mut argv: Vec<OsString>) -> Result<ExitCode, String> {
    let _run_range = perfetto_range!("ait.cli.run");
    if argv.is_empty() {
        argv.push(OsString::from("ait"));
    }
    if argv.len() == 1 {
        argv.push(OsString::from("--help"));
    }
    #[cfg(feature = "perfetto-tracing")]
    let mut forwarded_current_source_cli = false;
    let command = loop {
        argv = canonical_parser_argv(&argv);
        let parsed_cli = {
            let _range = perfetto_range!("ait.cli.parse_args");
            parse_cli_from(&argv)
        };
        let cli = match parsed_cli {
            Ok(cli) => cli,
            Err(error) => return emit_cli_completion(cli_metadata::parse_failure(&argv, &error)),
        };
        if let Ok(matches) = cli_metadata::parser().try_get_matches_from(&argv) {
            crate::cli_result::set_command(&cli_metadata::canonical_matches(&matches));
        }
        match cli.command {
            Commands::CurrentSourceCache {
                command: CurrentSourceCacheCommand::RunCli(args),
            } => {
                argv = validated_forwarded_cli_argv(args)?;
                #[cfg(feature = "perfetto-tracing")]
                {
                    forwarded_current_source_cli = true;
                }
            }
            command => break command,
        }
    };
    #[cfg(feature = "perfetto-tracing")]
    let _forwarded_command_range = forwarded_current_source_cli
        .then(|| perfetto_range!("ait.cli.current_source_bootstrap.forwarded_command"));
    let command = match command {
        Commands::Init(args) => {
            run_init(args)?;
            return Ok(ExitCode::SUCCESS);
        }
        Commands::BinaryDb { command } => {
            run_binary_db_command(command)?;
            return Ok(ExitCode::SUCCESS);
        }
        Commands::Doctor { command } => return run_doctor(command),
        Commands::CurrentSourceCache { command } => {
            run_current_source_cache(command)?;
            return Ok(ExitCode::SUCCESS);
        }
        Commands::Remote {
            command: RemoteCommand::RecoverHead(args),
        } => {
            run_remote_head_recovery(args)?;
            return Ok(ExitCode::SUCCESS);
        }
        command => command,
    };
    let repo = {
        let _range = perfetto_range!("ait.cli.repo_discover");
        if let Commands::Team {
            command:
                TeamCommand::Session {
                    command: TeamSessionCommand::Ensure { agent, json, .. },
                },
        } = &command
        {
            match RepoRuntime::discover_for_session_ensure() {
                Ok(repo) => repo,
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    let result =
                        crate::binding_team::pending_team_session(*agent, error.to_string());
                    if *json {
                        print_json(&result.payload)?;
                    } else {
                        println!(
                            "{}",
                            crate::binding_team::format_team_session_ensure(
                                &result.payload,
                                *agent
                            )
                        );
                    }
                    return Ok(ExitCode::from(result.exit_code));
                }
                Err(error) => return Err(error.to_string()),
            }
        } else {
            match RepoRuntime::discover() {
                Ok(repo) => repo,
                Err(error) => {
                    if let Some(command) = public_vocabulary_json_command(&command) {
                        return emit_cli_completion(crate::cli_result::CliCompletion::error(
                            command,
                            "REPOSITORY_UNAVAILABLE",
                            error.to_string(),
                            command.query_error_exit(),
                        ));
                    }
                    return Err(error.to_string());
                }
            }
        }
    };
    if let Some(completion) = run_other_vocabulary_json(&repo, &command) {
        return emit_cli_completion(completion);
    }
    match command {
        Commands::Init(_) => unreachable!("init is handled before repo discovery"),
        Commands::BinaryDb { .. } => {
            unreachable!("binary-db is handled before repo discovery")
        }
        Commands::Doctor { .. } => unreachable!("doctor is handled before repo discovery"),
        Commands::CurrentSourceCache { .. } => {
            unreachable!("current-source-cache is handled before repo discovery")
        }
        Commands::Line { command } => run_line(repo, command),
        Commands::Git { command } => {
            run_git_command(repo, command)?;
            Ok(ExitCode::SUCCESS)
        }
        Commands::Blame(args) => {
            run_blame(repo, args)?;
            Ok(ExitCode::SUCCESS)
        }
        Commands::Queue { command } => run_queue(repo, command),
        Commands::Remote { command } => {
            run_remote(repo, command)?;
            Ok(ExitCode::SUCCESS)
        }
        Commands::Release { command } => {
            run_release(repo, command)?;
            Ok(ExitCode::SUCCESS)
        }
        Commands::Repo { command } => {
            run_repo(repo, command)?;
            Ok(ExitCode::SUCCESS)
        }
        Commands::Auth { command } => {
            run_auth(repo, command)?;
            Ok(ExitCode::SUCCESS)
        }
        Commands::Config { command } => {
            run_config(repo, command)?;
            Ok(ExitCode::SUCCESS)
        }
        Commands::External { command } => run_external(repo, command),
        Commands::Team {
            command:
                TeamCommand::Session {
                    command: TeamSessionCommand::Acknowledge { activation, json },
                },
        } => {
            let result = crate::binding_team::acknowledge_team_session(&repo, &activation);
            if json {
                print_json(&result.payload)?;
            } else {
                println!(
                    "{}",
                    crate::binding_team::format_team_session_acknowledge(&result.payload)
                );
            }
            Ok(ExitCode::from(result.exit_code))
        }
        Commands::Team {
            command:
                TeamCommand::Session {
                    command: TeamSessionCommand::Ensure { agent, role, json },
                },
        } => {
            let result = crate::binding_team::ensure_team_session(&repo, agent, role);
            if json {
                print_json(&result.payload)?;
            } else {
                println!(
                    "{}",
                    crate::binding_team::format_team_session_ensure(&result.payload, agent)
                );
            }
            Ok(ExitCode::from(result.exit_code))
        }
        Commands::Team {
            command: TeamCommand::Contacts { json },
        } => {
            let result = crate::binding_team::team_contacts(&repo);
            if json {
                print_json(&result.payload)?;
            } else {
                println!(
                    "{}",
                    crate::binding_team::format_team_contacts(&result.payload)
                );
            }
            Ok(ExitCode::from(result.exit_code))
        }
        Commands::Status(args) => {
            run_status(repo, args)?;
            Ok(ExitCode::SUCCESS)
        }
        Commands::Diff(args) => {
            run_diff(repo, args)?;
            Ok(ExitCode::SUCCESS)
        }
        Commands::Pull(args) => {
            run_pull(repo, args)?;
            Ok(ExitCode::SUCCESS)
        }
        Commands::Push(args) => {
            run_push(repo, args)?;
            Ok(ExitCode::SUCCESS)
        }
        Commands::Gc { command } => run_gc(repo, command),
        Commands::Stash { command } => {
            run_stash(repo, command)?;
            Ok(ExitCode::SUCCESS)
        }
        Commands::Plan { command } => {
            run_plan(repo, command)?;
            Ok(ExitCode::SUCCESS)
        }
        Commands::Task { command } => run_task(repo, command),
        Commands::Change { command } => {
            run_change(repo, command)?;
            Ok(ExitCode::SUCCESS)
        }
        Commands::Snapshot { command } => run_snapshot(repo, command),
        Commands::Commit(args) => run_snapshot(repo, commit_native_command(args)?),
        Commands::Tag { command } => {
            run_tag(repo, command)?;
            Ok(ExitCode::SUCCESS)
        }
        Commands::Patchset { command } => {
            run_patchset(repo, command)?;
            Ok(ExitCode::SUCCESS)
        }
        Commands::Review { command } => {
            run_review(repo, command)?;
            Ok(ExitCode::SUCCESS)
        }
        Commands::Attest { command } => {
            run_attest(repo, command)?;
            Ok(ExitCode::SUCCESS)
        }
        Commands::Policy { command } => {
            run_policy(repo, command)?;
            Ok(ExitCode::SUCCESS)
        }
        Commands::Worktree { command } => run_worktree(repo, command),
        Commands::Workflow { command } => run_workflow(repo, command),
    }
}

fn commit_native_command(args: CommitArgs) -> Result<SnapshotCommand, String> {
    Ok(match args.command {
        Some(command) => match command {
            CommitHistoryCommand::List(args) => SnapshotCommand::List(args),
            CommitHistoryCommand::Show(args) => SnapshotCommand::Show(args),
            CommitHistoryCommand::Diff(args) => SnapshotCommand::Diff(args),
            CommitHistoryCommand::RestoreLines(args) => SnapshotCommand::RestoreLines(args),
            CommitHistoryCommand::Revert(args) => SnapshotCommand::Revert(args),
            CommitHistoryCommand::Replay(args) => SnapshotCommand::Replay(args),
            CommitHistoryCommand::Ancestry(args) => SnapshotCommand::Ancestry(args),
            CommitHistoryCommand::IsAncestor(args) => SnapshotCommand::IsAncestor(args),
            CommitHistoryCommand::MergeBase(args) => SnapshotCommand::MergeBase(args),
        },
        None => SnapshotCommand::Create(SnapshotCreateArgs {
            change_id: args
                .change_id
                .ok_or("ait commit requires the active Task ID")?,
            message: args.message,
            resume_snapshot_id: args.resume_snapshot_id,
            json: args.json,
            full: args.full,
        }),
    })
}

fn canonical_parser_argv(args: &[OsString]) -> Vec<OsString> {
    let mut public_args = args.to_vec();
    if let Some(binary_name) = public_args.first_mut() {
        *binary_name = OsString::from("ait");
    } else {
        public_args.push(OsString::from("ait"));
    }
    // Normalize only the command tokens. Message text, paths, branch names,
    // IDs and every semantic argument are passed through unchanged.
    if public_args.get(1).is_some_and(|value| value == "snapshot") {
        public_args[1] = OsString::from("commit");
        if public_args.get(2).is_some_and(|value| value == "create") {
            public_args.remove(2);
        }
    }
    public_args
}

fn parse_cli_from(args: &[OsString]) -> Result<Cli, clap::Error> {
    let public_args = canonical_parser_argv(args);
    match Cli::try_parse_from(&public_args) {
        Ok(cli) => Ok(cli),
        Err(mut error) => {
            if is_retired_workflow_json_invocation(&public_args) {
                for context in [
                    ContextKind::Suggested,
                    ContextKind::SuggestedArg,
                    ContextKind::SuggestedSubcommand,
                    ContextKind::SuggestedValue,
                ] {
                    error.remove(context);
                }
            }
            Err(error)
        }
    }
}

fn exit_code_value(code: ExitCode) -> u8 {
    (0..=u8::MAX)
        .find(|value| code == ExitCode::from(*value))
        .unwrap_or(1)
}

fn validated_forwarded_cli_argv(args: CurrentSourceRunCliArgs) -> Result<Vec<OsString>, String> {
    let _range = perfetto_range!("ait.cli.current_source_bootstrap.validate");
    let Some(namespace) = args.command.first().and_then(|value| value.to_str()) else {
        return Err(
            "current-source-cache run-cli requires a UTF-8 public command namespace after `--`."
                .to_string(),
        );
    };
    if namespace == "current-source-cache" {
        return Err(
            "current-source-cache run-cli refuses recursive internal command dispatch.".to_string(),
        );
    }
    let executable_path = env::current_exe()
        .map_err(|err| format!("Failed to resolve the current ait-cli executable: {err}"))?;
    validate_current_source_cli_bootstrap(&CurrentSourceCliBootstrapRequest {
        core_repo_root: args.core_repo_root,
        metadata_path: args.metadata_path,
        executable_path: executable_path.clone(),
    })?;
    let mut argv = Vec::with_capacity(args.command.len() + 1);
    argv.push(executable_path.into_os_string());
    argv.extend(args.command);
    Ok(argv)
}

fn is_retired_workflow_json_invocation(args: &[std::ffi::OsString]) -> bool {
    matches!(
        args.get(1).and_then(|value| value.to_str()),
        Some("workflow")
    ) && matches!(
        args.get(2).and_then(|value| value.to_str()),
        Some("ready" | "finish")
    ) && args.iter().skip(3).any(|value| {
        value
            .to_str()
            .is_some_and(|value| value == "--json" || value.starts_with("--json="))
    })
}
