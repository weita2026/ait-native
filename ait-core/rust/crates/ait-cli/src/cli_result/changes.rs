use super::{execute, requests::*, CliCommandId as Command, CliCompletion};
use crate::{binding_changes as services, primitives};
use ait_core::json_support::{json, JsonValue};
fn value(payload: JsonValue) -> Result<(JsonValue, u8), String> {
    Ok((payload, 0))
}
pub fn cli_review_code_template(
    root: impl AsRef<std::path::Path>,
    style: Option<&str>,
) -> CliCompletion {
    execute(root, Command::ReviewCodeTemplate, |_| {
        value(primitives::review_code_template(style)?)
    })
}

fn scope(local: bool, remote_name: Option<String>) -> services::ChangeScope {
    services::ChangeScope { local, remote_name }
}
pub fn cli_change_create(
    root: impl AsRef<std::path::Path>,
    request: PublicChangeCreateRequest,
) -> CliCompletion {
    execute(root, Command::ChangeCreate, |repo| {
        value(services::create_change(
            repo,
            &services::ChangeCreateRequest {
                task_id: request.task_id,
                title: request.title,
                base_line: request.base_branch,
                fork_snapshot: request.fork_commit_id,
                scope: scope(request.local, request.remote_name),
            },
        )?)
    })
}
pub fn cli_change_list(
    root: impl AsRef<std::path::Path>,
    request: TaskListRequest,
) -> CliCompletion {
    execute(root, Command::ChangeList, |repo| {
        let remote = request.remote_name.as_deref();
        let payload = primitives::change_list(repo, request.local, remote)?;
        value(crate::main_app::change_inventory_result_data(
            &payload,
            request.all,
            repo.change_uses_local_scope(request.local, remote),
            remote,
        )?)
    })
}
pub fn cli_change_show(
    root: impl AsRef<std::path::Path>,
    request: ChangeReferenceRequest,
) -> CliCompletion {
    execute(root, Command::ChangeShow, |repo| {
        value(services::inspect_change(
            repo,
            &request.reference,
            &scope(request.local, request.remote_name),
        )?)
    })
}
pub fn cli_change_revert(
    root: impl AsRef<std::path::Path>,
    request: ChangeMutationRequest,
) -> CliCompletion {
    execute(root, Command::ChangeRevert, |repo| {
        value(services::revert_change(
            repo,
            &request.reference,
            &services::ChangeMutationOptions {
                force: request.force,
                dry_run: request.dry_run,
                scope: scope(request.local, request.remote_name),
            },
        )?)
    })
}
pub fn cli_change_replay(
    root: impl AsRef<std::path::Path>,
    request: ChangeReplayRequest,
) -> CliCompletion {
    execute(root, Command::ChangeReplay, |repo| {
        value(services::replay_change(
            repo,
            &request.reference,
            request.onto_branch.as_deref(),
            &services::ChangeMutationOptions {
                force: request.force,
                dry_run: request.dry_run,
                scope: scope(request.local, request.remote_name),
            },
        )?)
    })
}
pub fn cli_change_close(
    root: impl AsRef<std::path::Path>,
    request: ChangeReferenceRequest,
) -> CliCompletion {
    execute(root, Command::ChangeClose, |repo| {
        value(services::close_change(
            repo,
            &request.reference,
            &scope(request.local, request.remote_name),
        )?)
    })
}
pub fn cli_change_publish(
    root: impl AsRef<std::path::Path>,
    request: ChangePublishRequest,
) -> CliCompletion {
    execute(root, Command::ChangePublish, |repo| {
        value(services::publish_change(
            repo,
            &request.reference,
            request.remote_name.as_deref(),
        )?)
    })
}
pub fn cli_patchset_publish(
    root: impl AsRef<std::path::Path>,
    request: PatchsetPublishRequest,
) -> CliCompletion {
    execute(root, Command::PatchsetPublish, |repo| {
        value(services::publish_patchset(
            repo,
            &request.reference,
            &request.summary,
            request.author_mode.as_deref(),
            request.remote_name.as_deref(),
        )?)
    })
}
pub fn cli_patchset_list(
    root: impl AsRef<std::path::Path>,
    request: ChangePublishRequest,
) -> CliCompletion {
    execute(root, Command::PatchsetList, |repo| {
        let payload =
            services::list_patchsets(repo, &request.reference, request.remote_name.as_deref())?;
        let items = payload
            .as_array()
            .ok_or("Patchset inventory must be an array")?;
        value(
            json!({"items":items,"shown":items.len(),"total":items.len(),"completeness":"complete"}),
        )
    })
}
pub fn cli_patchset_show(
    root: impl AsRef<std::path::Path>,
    request: PatchsetReferenceRequest,
) -> CliCompletion {
    execute(root, Command::PatchsetShow, |repo| {
        value(primitives::patchset_show(
            repo,
            &request.patchset_id,
            request.remote_name.as_deref(),
        )?)
    })
}
pub fn cli_patchset_select(
    root: impl AsRef<std::path::Path>,
    request: PatchsetReferenceRequest,
) -> CliCompletion {
    execute(root, Command::PatchsetSelect, |repo| {
        value(primitives::patchset_select(
            repo,
            &request.patchset_id,
            request.remote_name.as_deref(),
        )?)
    })
}
pub fn cli_patchset_ci_status(
    root: impl AsRef<std::path::Path>,
    request: PatchsetReferenceRequest,
) -> CliCompletion {
    execute(root, Command::PatchsetCiStatus, |repo| {
        value(primitives::patchset_ci_status(
            repo,
            &request.patchset_id,
            request.remote_name.as_deref(),
        )?)
    })
}
pub fn cli_patchset_rerun_ci(
    root: impl AsRef<std::path::Path>,
    request: PatchsetReferenceRequest,
) -> CliCompletion {
    execute(root, Command::PatchsetRerunCi, |repo| {
        value(primitives::patchset_rerun_ci(
            repo,
            &request.patchset_id,
            request.remote_name.as_deref(),
        )?)
    })
}
