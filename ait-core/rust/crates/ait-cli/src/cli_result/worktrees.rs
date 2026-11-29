use super::{execute, requests::*, CliCommandId as Command, CliCompletion};
use crate::{binding_worktrees as services, primitives};
use ait_core::json_support::{json, JsonValue};

fn value(payload: JsonValue) -> Result<(JsonValue, u8), String> {
    Ok((payload, 0))
}
pub fn cli_worktree_status(
    root: impl AsRef<std::path::Path>,
    request: WorktreeStatusRequest,
) -> CliCompletion {
    execute(root, Command::WorktreeStatus, |repo| {
        value(primitives::worktree_status(
            repo,
            request.name.as_deref(),
            request.commit_id.as_deref(),
            request.branch_name.as_deref(),
        )?)
    })
}
pub fn cli_worktree_restore(
    root: impl AsRef<std::path::Path>,
    request: PublicWorktreeRestoreRequest,
) -> CliCompletion {
    execute(root, Command::WorktreeRestore, |repo| {
        value(services::restore_worktree(
            repo,
            &services::WorktreeRestoreRequest {
                name: request.name,
                snapshot_id: request.commit_id,
                line_name: request.branch_name,
                paths: request.paths,
                force: request.force,
                dry_run: request.dry_run,
            },
        )?)
    })
}
pub fn cli_worktree_show(
    root: impl AsRef<std::path::Path>,
    request: WorktreeNameRequest,
) -> CliCompletion {
    execute(root, Command::WorktreeShow, |repo| {
        value(services::show_worktree(repo, request.name.as_deref())?)
    })
}
pub fn cli_worktree_path(
    root: impl AsRef<std::path::Path>,
    request: WorktreeNameRequest,
) -> CliCompletion {
    execute(root, Command::WorktreePath, |repo| {
        let payload = services::open_worktree_path(repo, request.name.as_deref())?;
        value(crate::binding_output::project_worktree_path(&payload)?)
    })
}
pub fn cli_worktree_doctor(
    root: impl AsRef<std::path::Path>,
    request: WorktreeRefreshRequest,
) -> CliCompletion {
    execute(root, Command::WorktreeDoctor, |repo| {
        value(primitives::worktree_doctor(repo, request.refresh)?)
    })
}
pub fn cli_worktree_list(
    root: impl AsRef<std::path::Path>,
    request: WorktreeRefreshRequest,
) -> CliCompletion {
    execute(root, Command::WorktreeList, |repo| {
        let payload = primitives::worktree_list(repo, request.refresh)?;
        let items = payload
            .as_array()
            .ok_or("Worktree inventory must be an array")?;
        value(
            json!({"items":items,"shown":items.len(),"total":items.len(),"completeness":"complete"}),
        )
    })
}
pub fn cli_worktree_cleanup_candidates(
    root: impl AsRef<std::path::Path>,
    request: WorktreeCleanupCandidatesRequest,
) -> CliCompletion {
    execute(root, Command::WorktreeCleanupCandidates, |repo| {
        value(primitives::worktree_cleanup_candidates(
            repo,
            Some(&request.older_than),
            request.cleanup_policy.as_deref(),
            request.include_protected,
            request.allow_manual_only,
        )?)
    })
}
pub fn cli_worktree_cleanup(
    root: impl AsRef<std::path::Path>,
    request: PublicWorktreeCleanupRequest,
) -> CliCompletion {
    execute(root, Command::WorktreeCleanup, |repo| {
        value(services::cleanup_worktrees(
            repo,
            &services::WorktreeCleanupRequest {
                older_than: Some(request.older_than),
                cleanup_policy: request.cleanup_policy,
                allow_manual_only: request.allow_manual_only,
                limit: request.limit,
                dry_run: request.dry_run,
                yes: request.apply,
            },
        )?)
    })
}
pub fn cli_worktree_prune_stale(
    root: impl AsRef<std::path::Path>,
    request: WorktreePruneRequest,
) -> CliCompletion {
    execute(root, Command::WorktreePruneStale, |repo| {
        value(services::prune_stale_worktrees(
            repo,
            request.dry_run,
            request.apply,
        )?)
    })
}
pub fn cli_worktree_sync(
    root: impl AsRef<std::path::Path>,
    request: PublicWorktreeSyncRequest,
) -> CliCompletion {
    execute(root, Command::WorktreeSync, |repo| {
        let payload = services::sync_worktree(
            repo,
            &services::WorktreeSyncRequest {
                name: request.name,
                line_name: request.branch_name,
                all_worktrees: request.all_worktrees,
                force: request.force,
                dry_run: request.dry_run,
            },
        )?;
        let exit = services::worktree_sync_exit_code(&payload, request.all_worktrees);
        Ok((payload, exit))
    })
}
pub fn cli_worktree_recreate(
    root: impl AsRef<std::path::Path>,
    request: WorktreeNamePreviewRequest,
) -> CliCompletion {
    execute(root, Command::WorktreeRecreate, |repo| {
        value(services::recreate_worktree(
            repo,
            request.name.as_deref(),
            request.dry_run,
        )?)
    })
}
pub fn cli_worktree_recover_task(
    root: impl AsRef<std::path::Path>,
    request: WorktreeRecoverTaskRequest,
) -> CliCompletion {
    execute(root, Command::WorktreeRecoverTask, |repo| {
        value(services::recover_task_worktree(
            repo,
            &request.task_id,
            request.change_ref.as_deref(),
            request.remote_name.as_deref(),
            request.dry_run,
        )?)
    })
}
pub fn cli_worktree_restore_owned_head(
    root: impl AsRef<std::path::Path>,
    request: WorktreeNamePreviewRequest,
) -> CliCompletion {
    execute(root, Command::WorktreeRestoreOwnedHead, |repo| {
        value(services::restore_worktree_owned_head(
            repo,
            request.name.as_deref(),
            request.dry_run,
        )?)
    })
}
pub fn cli_worktree_rebase(
    root: impl AsRef<std::path::Path>,
    request: PublicWorktreeRebaseRequest,
) -> CliCompletion {
    execute(root, Command::WorktreeRebase, |repo| {
        value(services::rebase_worktree(
            repo,
            &services::WorktreeRebaseRequest {
                name: request.name,
                onto_line: request.onto_branch,
                continue_rebase: request.continue_rebase,
                abort_rebase: request.abort_rebase,
                dry_run: request.dry_run,
            },
        )?)
    })
}
pub fn cli_worktree_remove(
    root: impl AsRef<std::path::Path>,
    request: PublicWorktreeRemoveRequest,
) -> CliCompletion {
    execute(root, Command::WorktreeRemove, |repo| {
        value(services::remove_worktrees(
            repo,
            &services::WorktreeRemoveRequest {
                names: request.names,
                all_stale: request.all_stale,
                delete_path: request.delete_path,
                force: request.force,
                dry_run: request.dry_run,
                yes: request.apply,
            },
        )?)
    })
}
