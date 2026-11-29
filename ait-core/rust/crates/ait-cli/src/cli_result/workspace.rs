use super::{execute, requests::*, CliCommandId as Command, CliCompletion};
use crate::{binding_services as services, primitives};
use ait_core::json_support::{json, JsonValue};

fn value(payload: JsonValue) -> Result<(JsonValue, u8), String> {
    Ok((payload, 0))
}

pub fn cli_queue_summary(
    root: impl AsRef<std::path::Path>,
    request: RemoteOnlyRequest,
) -> CliCompletion {
    let _command_range = crate::perfetto_range!("ait.cli.queue.command");
    execute(root, Command::QueueSummary, |repo| {
        let _range = crate::perfetto_range!("ait.cli.queue.compute");
        value(primitives::queue_summary(
            repo,
            request.remote_name.as_deref(),
        )?)
    })
}
fn collection(payload: JsonValue) -> Result<(JsonValue, u8), String> {
    let items = payload
        .as_array()
        .ok_or("Native inventory must be an array")?;
    value(json!({"items":items,"shown":items.len(),"total":items.len(),"completeness":"complete"}))
}
pub fn cli_status(root: impl AsRef<std::path::Path>, _: EmptyRequest) -> CliCompletion {
    let _command_range = crate::perfetto_range!("ait.cli.status.command");
    execute(root, Command::Status, |repo| {
        let _range = crate::perfetto_range!("ait.cli.status.compute");
        value(primitives::repo_status(repo)?)
    })
}
pub fn cli_diff(root: impl AsRef<std::path::Path>, request: WorkspaceDiffRequest) -> CliCompletion {
    let _command_range = crate::perfetto_range!("ait.cli.diff.command");
    execute(root, Command::Diff, |repo| {
        let _range = crate::perfetto_range!("ait.cli.diff.compute");
        value(primitives::workspace_dirty_diff(
            repo,
            &request.paths,
            128_000,
        )?)
    })
}
pub fn cli_blame(root: impl AsRef<std::path::Path>, request: PublicBlameRequest) -> CliCompletion {
    let _command_range = crate::perfetto_range!("ait.cli.blame.command");
    execute(root, Command::Blame, |repo| {
        let _range = crate::perfetto_range!("ait.cli.blame.compute");
        value(crate::blame_surface::blame(
            repo,
            &crate::blame_surface::BlameRequest {
                path: request.path,
                line: request.line,
                start_line: request.start_line,
                end_line: request.end_line,
                snapshot_id: request.commit_id,
                via_parent_snapshot_id: request.via_parent_commit_id,
                patchset_id: request.patchset_id,
                remote_name: request.remote_name,
                plan_id: request.plan_id,
                plan_ref: request.plan_ref,
            },
        )?)
    })
}
pub fn cli_pull(root: impl AsRef<std::path::Path>, request: PublicPullRequest) -> CliCompletion {
    execute(root, Command::Pull, |repo| {
        value(services::pull_repository(
            repo,
            &services::PullRequest {
                remote_name: request.remote_name,
                line_name: request.branch_name,
                merge: request.merge,
                restore: request.restore,
                force: request.force,
            },
        )?)
    })
}
pub fn cli_push(root: impl AsRef<std::path::Path>, request: PublicPushRequest) -> CliCompletion {
    execute(root, Command::Push, |repo| {
        value(services::push_repository(
            repo,
            &services::RemoteSyncRequest {
                remote_name: request.remote_name,
                line_name: request.branch_name,
            },
        )?)
    })
}
pub fn cli_tag_create(
    root: impl AsRef<std::path::Path>,
    request: PublicTagCreateRequest,
) -> CliCompletion {
    execute(root, Command::TagCreate, |repo| {
        value(crate::tag_surface::tag_create(
            repo,
            crate::tag_surface::TagCreateRequest {
                name: request.name,
                snapshot_id: request.commit_id,
                message: request.message,
            },
        )?)
    })
}
pub fn cli_tag_list(root: impl AsRef<std::path::Path>, _: EmptyRequest) -> CliCompletion {
    execute(root, Command::TagList, |repo| {
        collection(crate::tag_surface::tag_list(repo)?)
    })
}
pub fn cli_tag_show(root: impl AsRef<std::path::Path>, request: TagNameRequest) -> CliCompletion {
    execute(root, Command::TagShow, |repo| {
        value(crate::tag_surface::tag_show(repo, &request.name)?)
    })
}
pub fn cli_tag_delete(root: impl AsRef<std::path::Path>, request: TagNameRequest) -> CliCompletion {
    execute(root, Command::TagDelete, |repo| {
        value(crate::tag_surface::tag_delete(repo, &request.name)?)
    })
}
pub fn cli_stash_save(
    root: impl AsRef<std::path::Path>,
    request: StashSaveRequest,
) -> CliCompletion {
    execute(root, Command::StashSave, |repo| {
        value(services::save_stash(
            repo,
            request.message.as_deref(),
            request.keep_workspace,
        )?)
    })
}
pub fn cli_stash_list(root: impl AsRef<std::path::Path>, _: EmptyRequest) -> CliCompletion {
    execute(root, Command::StashList, |repo| {
        collection(primitives::stash_list(repo)?)
    })
}
pub fn cli_stash_show(
    root: impl AsRef<std::path::Path>,
    request: StashReferenceRequest,
) -> CliCompletion {
    execute(root, Command::StashShow, |repo| {
        value(primitives::stash_show(repo, &request.stash_id)?)
    })
}
pub fn cli_stash_apply(
    root: impl AsRef<std::path::Path>,
    request: StashRestoreRequest,
) -> CliCompletion {
    execute(root, Command::StashApply, |repo| {
        value(services::apply_stash(
            repo,
            &request.stash_id,
            request.force,
        )?)
    })
}
pub fn cli_stash_pop(
    root: impl AsRef<std::path::Path>,
    request: StashRestoreRequest,
) -> CliCompletion {
    execute(root, Command::StashPop, |repo| {
        value(services::pop_stash(repo, &request.stash_id, request.force)?)
    })
}
pub fn cli_stash_drop(
    root: impl AsRef<std::path::Path>,
    request: StashReferenceRequest,
) -> CliCompletion {
    execute(root, Command::StashDrop, |repo| {
        value(services::drop_stash(repo, &request.stash_id)?)
    })
}

pub fn cli_external_status(root: impl AsRef<std::path::Path>, _: EmptyRequest) -> CliCompletion {
    execute(root, Command::ExternalStatus, |repo| {
        value(crate::external_surface::external_status(repo)?)
    })
}
pub fn cli_external_update(
    root: impl AsRef<std::path::Path>,
    request: PublicExternalUpdateRequest,
) -> CliCompletion {
    execute(root, Command::ExternalUpdate, |repo| {
        let options = crate::binding_external::public_external_update_options(
            &crate::binding_external::ExternalUpdateRequest {
                name: request.name,
                snapshot: request.commit_id,
                latest: request.latest,
                locked: request.locked,
                validate: request.validate,
                no_recursive: request.no_recursive,
            },
        )?;
        value(crate::external_surface::external_update(repo, options)?)
    })
}
pub fn cli_external_unlink(
    root: impl AsRef<std::path::Path>,
    request: TagNameRequest,
) -> CliCompletion {
    execute(root, Command::ExternalUnlink, |repo| {
        value(crate::external_surface::external_unlink(
            repo,
            &request.name,
        )?)
    })
}
