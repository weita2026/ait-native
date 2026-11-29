fn change_vocabulary_json_command(command: &Commands) -> Option<crate::cli_result::CliCommandId> {
    use crate::cli_result::CliCommandId as Id;
    match command {
        Commands::Change { command } => match command {
            ChangeCommand::Create(a) if a.json => Some(Id::ChangeCreate),
            ChangeCommand::List(a) if a.json => Some(Id::ChangeList),
            ChangeCommand::Show(a) if a.json => Some(Id::ChangeShow),
            ChangeCommand::Revert(a) if a.json => Some(Id::ChangeRevert),
            ChangeCommand::Replay(a) if a.json => Some(Id::ChangeReplay),
            ChangeCommand::Close(a) if a.json => Some(Id::ChangeClose),
            ChangeCommand::Publish(a) if a.json => Some(Id::ChangePublish),
            _ => None,
        },
        Commands::Patchset { command } => match command {
            PatchsetCommand::Publish(a) if a.json => Some(Id::PatchsetPublish),
            PatchsetCommand::List(a) if a.json => Some(Id::PatchsetList),
            PatchsetCommand::Show(a) if a.json => Some(Id::PatchsetShow),
            PatchsetCommand::Select(a) if a.json => Some(Id::PatchsetSelect),
            PatchsetCommand::CiStatus(a) if a.json => Some(Id::PatchsetCiStatus),
            PatchsetCommand::RerunCi(a) if a.json => Some(Id::PatchsetRerunCi),
            _ => None,
        },
        _ => None,
    }
}
fn run_change_vocabulary_json(
    repo: &RepoRuntime,
    command: &Commands,
) -> crate::cli_result::CliCompletion {
    use crate::cli_result::{self as service, requests::*};
    let root = repo.workspace_root();
    match command {
        Commands::Change { command } => match command {
            ChangeCommand::Create(a) => service::cli_change_create(
                &root,
                PublicChangeCreateRequest {
                    task_id: a.task_id.clone(),
                    title: a.title.clone(),
                    base_branch: a.base_line.clone(),
                    fork_commit_id: a.fork_snapshot.clone(),
                    local: a.local,
                    remote_name: a.remote.clone(),
                },
            ),
            ChangeCommand::List(a) => service::cli_change_list(
                &root,
                TaskListRequest {
                    all: a.all,
                    local: a.local,
                    remote_name: a.remote.clone(),
                },
            ),
            ChangeCommand::Show(a) => service::cli_change_show(
                &root,
                ChangeReferenceRequest {
                    reference: a.change_id.clone(),
                    local: a.local,
                    remote_name: a.remote.clone(),
                },
            ),
            ChangeCommand::Revert(a) => service::cli_change_revert(
                &root,
                ChangeMutationRequest {
                    reference: a.change_id.clone(),
                    local: a.local,
                    remote_name: a.remote.clone(),
                    force: a.force,
                    dry_run: a.dry_run,
                },
            ),
            ChangeCommand::Replay(a) => service::cli_change_replay(
                &root,
                ChangeReplayRequest {
                    reference: a.change_id.clone(),
                    onto_branch: a.onto.clone(),
                    local: a.local,
                    remote_name: a.remote.clone(),
                    force: a.force,
                    dry_run: a.dry_run,
                },
            ),
            ChangeCommand::Close(a) => service::cli_change_close(
                &root,
                ChangeReferenceRequest {
                    reference: a.change_id.clone(),
                    local: a.local,
                    remote_name: a.remote.clone(),
                },
            ),
            ChangeCommand::Publish(a) => service::cli_change_publish(
                &root,
                ChangePublishRequest {
                    reference: a.change_id.clone(),
                    remote_name: a.remote.clone(),
                },
            ),
        },
        Commands::Patchset { command } => match command {
            PatchsetCommand::Publish(a) => service::cli_patchset_publish(
                &root,
                PatchsetPublishRequest {
                    reference: a.change.clone(),
                    summary: a.summary.clone(),
                    author_mode: a.author_mode.map(|mode| mode.as_str().to_string()),
                    remote_name: a.remote.clone(),
                },
            ),
            PatchsetCommand::List(a) => service::cli_patchset_list(
                &root,
                ChangePublishRequest {
                    reference: a.change.clone(),
                    remote_name: a.remote.clone(),
                },
            ),
            PatchsetCommand::Show(a) => service::cli_patchset_show(
                &root,
                PatchsetReferenceRequest {
                    patchset_id: a.patchset_id.clone(),
                    remote_name: a.remote.clone(),
                },
            ),
            PatchsetCommand::Select(a) => service::cli_patchset_select(
                &root,
                PatchsetReferenceRequest {
                    patchset_id: a.patchset_id.clone(),
                    remote_name: a.remote.clone(),
                },
            ),
            PatchsetCommand::CiStatus(a) => service::cli_patchset_ci_status(
                &root,
                PatchsetReferenceRequest {
                    patchset_id: a.patchset_id.clone(),
                    remote_name: a.remote.clone(),
                },
            ),
            PatchsetCommand::RerunCi(a) => service::cli_patchset_rerun_ci(
                &root,
                PatchsetReferenceRequest {
                    patchset_id: a.patchset_id.clone(),
                    remote_name: a.remote.clone(),
                },
            ),
        },
        _ => unreachable!("only declared Change/Patchset JSON operations are routed here"),
    }
}
