fn worktree_vocabulary_json_command(
    command: &WorktreeCommand,
) -> Option<crate::cli_result::CliCommandId> {
    use crate::cli_result::CliCommandId as Id;
    match command {
        WorktreeCommand::Status(a) if a.json => Some(Id::WorktreeStatus),
        WorktreeCommand::Restore(a) if a.json => Some(Id::WorktreeRestore),
        WorktreeCommand::Show(a) if a.json => Some(Id::WorktreeShow),
        WorktreeCommand::Path(a) if a.json => Some(Id::WorktreePath),
        WorktreeCommand::Doctor(a) if a.json => Some(Id::WorktreeDoctor),
        WorktreeCommand::CleanupCandidates(a) if a.json => Some(Id::WorktreeCleanupCandidates),
        WorktreeCommand::Cleanup(a) if a.json => Some(Id::WorktreeCleanup),
        WorktreeCommand::PruneStale(a) if a.json => Some(Id::WorktreePruneStale),
        WorktreeCommand::List(a) if a.json => Some(Id::WorktreeList),
        WorktreeCommand::Sync(a) if a.json => Some(Id::WorktreeSync),
        WorktreeCommand::Recreate(a) if a.json => Some(Id::WorktreeRecreate),
        WorktreeCommand::RecoverTask(a) if a.json => Some(Id::WorktreeRecoverTask),
        WorktreeCommand::RestoreOwnedHead(a) if a.json => Some(Id::WorktreeRestoreOwnedHead),
        WorktreeCommand::Rebase(a) if a.json => Some(Id::WorktreeRebase),
        WorktreeCommand::Remove(a) if a.json => Some(Id::WorktreeRemove),
        _ => None,
    }
}
fn run_worktree_vocabulary_json(
    repo: &RepoRuntime,
    command: WorktreeCommand,
) -> Result<ExitCode, String> {
    use crate::cli_result::{self as service, requests::*};
    let root = repo.workspace_root();
    let completion = match command {
        WorktreeCommand::Status(a) => service::cli_worktree_status(
            &root,
            WorktreeStatusRequest {
                name: a.name,
                commit_id: a.commit_id,
                branch_name: a.branch_name,
            },
        ),
        WorktreeCommand::Restore(a) => service::cli_worktree_restore(
            &root,
            PublicWorktreeRestoreRequest {
                name: a.name,
                commit_id: a.commit_id,
                branch_name: a.branch_name,
                paths: a.paths,
                force: a.force,
                dry_run: a.dry_run,
            },
        ),
        WorktreeCommand::Show(a) => {
            service::cli_worktree_show(&root, WorktreeNameRequest { name: a.name })
        }
        WorktreeCommand::Path(a) => {
            service::cli_worktree_path(&root, WorktreeNameRequest { name: a.name })
        }
        WorktreeCommand::Doctor(a) => {
            service::cli_worktree_doctor(&root, WorktreeRefreshRequest { refresh: a.refresh })
        }
        WorktreeCommand::CleanupCandidates(a) => service::cli_worktree_cleanup_candidates(
            &root,
            WorktreeCleanupCandidatesRequest {
                older_than: a.older_than,
                cleanup_policy: a.cleanup_policy,
                include_protected: a.include_protected,
                allow_manual_only: a.allow_manual_only,
            },
        ),
        WorktreeCommand::Cleanup(a) => service::cli_worktree_cleanup(
            &root,
            PublicWorktreeCleanupRequest {
                older_than: a.older_than,
                cleanup_policy: a.cleanup_policy,
                allow_manual_only: a.allow_manual_only,
                limit: a.limit,
                dry_run: a.dry_run,
                apply: a.yes,
            },
        ),
        WorktreeCommand::PruneStale(a) => service::cli_worktree_prune_stale(
            &root,
            WorktreePruneRequest {
                dry_run: a.dry_run,
                apply: a.yes,
            },
        ),
        WorktreeCommand::List(a) => {
            service::cli_worktree_list(&root, WorktreeRefreshRequest { refresh: a.refresh })
        }
        WorktreeCommand::Sync(a) => service::cli_worktree_sync(
            &root,
            PublicWorktreeSyncRequest {
                name: a.name,
                branch_name: a.branch_name,
                all_worktrees: a.all_worktrees,
                force: a.force,
                dry_run: a.dry_run,
            },
        ),
        WorktreeCommand::Recreate(a) => service::cli_worktree_recreate(
            &root,
            WorktreeNamePreviewRequest {
                name: a.name,
                dry_run: a.dry_run,
            },
        ),
        WorktreeCommand::RecoverTask(a) => service::cli_worktree_recover_task(
            &root,
            WorktreeRecoverTaskRequest {
                task_id: a.task_id,
                change_ref: a.change,
                remote_name: a.remote,
                dry_run: a.dry_run,
            },
        ),
        WorktreeCommand::RestoreOwnedHead(a) => service::cli_worktree_restore_owned_head(
            &root,
            WorktreeNamePreviewRequest {
                name: a.name,
                dry_run: a.dry_run,
            },
        ),
        WorktreeCommand::Rebase(a) => service::cli_worktree_rebase(
            &root,
            PublicWorktreeRebaseRequest {
                name: a.name,
                onto_branch: a.onto_branch,
                continue_rebase: a.continue_rebase,
                abort_rebase: a.abort_rebase,
                dry_run: a.dry_run,
            },
        ),
        WorktreeCommand::Remove(a) => service::cli_worktree_remove(
            &root,
            PublicWorktreeRemoveRequest {
                names: a.names,
                all_stale: a.all_stale,
                delete_path: a.delete_path,
                force: a.force,
                dry_run: a.dry_run,
                apply: a.yes,
            },
        ),
    };
    emit_cli_completion(completion)
}
