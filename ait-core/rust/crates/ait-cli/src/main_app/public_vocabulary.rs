fn emit_cli_completion(completion: crate::cli_result::CliCompletion) -> Result<ExitCode, String> {
    #[cfg(feature = "perfetto-tracing")]
    let _render_range = match completion.result["command"].as_str() {
        Some("commit.create") => Some(perfetto_range!("ait.cli.snapshot_create.render")),
        Some("commit.list") => Some(perfetto_range!("ait.cli.snapshot_list.render")),
        Some("status") => Some(perfetto_range!("ait.cli.status.render")),
        Some("diff") => Some(perfetto_range!("ait.cli.diff.render")),
        Some("blame") => Some(perfetto_range!("ait.cli.blame.render")),
        Some("queue.summary") => Some(perfetto_range!("ait.cli.queue.render")),
        _ => None,
    };
    let exit_code = completion.exit_code;
    crate::cli_result::retain_completion(completion);
    Ok(ExitCode::from(exit_code))
}

fn public_vocabulary_json_command(command: &Commands) -> Option<crate::cli_result::CliCommandId> {
    use crate::cli_result::CliCommandId as Id;
    match command {
        Commands::Commit(args)
            if args.json
                || args.command.as_ref().is_some_and(|command| match command {
                    CommitHistoryCommand::List(args) => args.json,
                    CommitHistoryCommand::Show(args) => args.json,
                    CommitHistoryCommand::Diff(args) => args.json,
                    CommitHistoryCommand::RestoreLines(args) => args.json,
                    CommitHistoryCommand::Revert(args) => args.json,
                    CommitHistoryCommand::Replay(args) => args.json,
                    CommitHistoryCommand::Ancestry(args) => args.json,
                    CommitHistoryCommand::IsAncestor(args) => args.json,
                    CommitHistoryCommand::MergeBase(args) => args.json,
                }) =>
        {
            Some(match args.command.as_ref() {
                None => Id::CommitCreate,
                Some(CommitHistoryCommand::List(_)) => Id::CommitList,
                Some(CommitHistoryCommand::Show(_)) => Id::CommitShow,
                Some(CommitHistoryCommand::Diff(_)) => Id::CommitDiff,
                Some(CommitHistoryCommand::RestoreLines(_)) => Id::CommitRestoreLines,
                Some(CommitHistoryCommand::Revert(_)) => Id::CommitRevert,
                Some(CommitHistoryCommand::Replay(_)) => Id::CommitReplay,
                Some(CommitHistoryCommand::Ancestry(_)) => Id::CommitAncestry,
                Some(CommitHistoryCommand::IsAncestor(_)) => Id::CommitIsAncestor,
                Some(CommitHistoryCommand::MergeBase(_)) => Id::CommitMergeBase,
            })
        }
        Commands::Line { command } if branch_json_requested(command) => Some(match command {
            LineCommand::List(_) => Id::BranchList,
            LineCommand::Show(_) => Id::BranchShow,
            LineCommand::Create(_) => Id::BranchCreate,
            LineCommand::Switch(_) => Id::BranchSwitch,
            LineCommand::Archive(_) => Id::BranchArchive,
            LineCommand::Rename(_) => Id::BranchRename,
            LineCommand::Delete(_) => Id::BranchDelete,
            LineCommand::Merge(_) => Id::BranchMerge,
            LineCommand::Cleanup(_) => Id::BranchCleanup,
        }),
        Commands::Task { command } if task_json_requested(command) => Some(match command {
            TaskCommand::Start(_) => Id::TaskStart,
            TaskCommand::Quick(_) => Id::TaskQuick,
            TaskCommand::List(_) => Id::TaskList,
            TaskCommand::Show(_) => Id::TaskShow,
            TaskCommand::Audit(_) => Id::TaskAudit,
            TaskCommand::Finish(_) => Id::TaskFinish,
            TaskCommand::Abandon(_) => Id::TaskAbandon,
        }),
        Commands::Workflow { command } if workflow_vocabulary_json_requested(command) => {
            match command {
                WorkflowCommand::Ready(_) => Some(Id::WorkflowReady),
                WorkflowCommand::Finish(_) => Some(Id::WorkflowFinish),
                _ => None,
            }
        }
        Commands::Worktree { command } => worktree_vocabulary_json_command(command),
        _ => other_vocabulary_json_command(command),
    }
}

fn commit_json_requested(command: &SnapshotCommand) -> bool {
    match command {
        SnapshotCommand::Create(args) => args.json,
        SnapshotCommand::List(args) => args.json,
        SnapshotCommand::Show(args) => args.json,
        SnapshotCommand::Diff(args) => args.json,
        SnapshotCommand::RestoreLines(args) => args.json,
        SnapshotCommand::Revert(args) => args.json,
        SnapshotCommand::Replay(args) => args.json,
        SnapshotCommand::Ancestry(args) => args.json,
        SnapshotCommand::IsAncestor(args) => args.json,
        SnapshotCommand::MergeBase(args) => args.json,
    }
}

fn run_commit_json(repo: &RepoRuntime, command: SnapshotCommand) -> Result<ExitCode, String> {
    use crate::cli_result::{self as service, requests::*};
    let root = repo.workspace_root();
    let completion = match command {
        SnapshotCommand::Create(args) => service::cli_commit_create(
            &root,
            CommitCreateRequest {
                task_ref: args.change_id,
                message: args.message,
                resume_commit_id: args.resume_snapshot_id,
            },
        ),
        SnapshotCommand::List(args) => {
            service::cli_commit_list(&root, CommitListRequest { all: args.all })
        }
        SnapshotCommand::Show(args) => service::cli_commit_show(
            &root,
            CommitShowRequest {
                commit_id: args.snapshot_id,
                files: args.files,
            },
        ),
        SnapshotCommand::Diff(args) => service::cli_commit_diff(
            &root,
            CommitDiffRequest {
                old_commit_id: args.old_snapshot_id,
                new_commit_id: args.new_snapshot_id,
                max_bytes: args.max_bytes,
            },
        ),
        SnapshotCommand::RestoreLines(args) => service::cli_commit_restore_lines(
            &root,
            CommitRestoreLinesRequest {
                commit_id: args.snapshot_id,
                path: args.path,
                line: args.line,
                start_line: args.start_line,
                end_line: args.end_line,
                apply: args.yes,
            },
        ),
        SnapshotCommand::Revert(args) => service::cli_commit_revert(
            &root,
            CommitRevertRequest {
                commit_id: args.snapshot_id,
                force: args.force,
                dry_run: args.dry_run,
            },
        ),
        SnapshotCommand::Replay(args) => service::cli_commit_replay(
            &root,
            CommitReplayRequest {
                commit_id: args.snapshot_id,
                onto_branch: args.onto,
                force: args.force,
                dry_run: args.dry_run,
            },
        ),
        SnapshotCommand::Ancestry(args) => service::cli_commit_ancestry(
            &root,
            CommitAncestryRequest {
                commit_id: args.snapshot_id,
                descendants: args.descendants,
                first_parent: args.first_parent,
                max_depth: args.max_depth,
                limit: args.limit,
            },
        ),
        SnapshotCommand::IsAncestor(args) => service::cli_commit_is_ancestor(
            &root,
            CommitIsAncestorRequest {
                older_commit_id: args.older_snapshot_id,
                newer_commit_id: args.newer_snapshot_id,
            },
        ),
        SnapshotCommand::MergeBase(args) => service::cli_commit_merge_base(
            &root,
            CommitMergeBaseRequest {
                left_commit_id: args.left_snapshot_id,
                right_commit_id: args.right_snapshot_id,
                all: args.all,
            },
        ),
    };
    emit_cli_completion(completion)
}

fn branch_json_requested(command: &LineCommand) -> bool {
    match command {
        LineCommand::List(args) => args.json,
        LineCommand::Create(args) => args.json,
        LineCommand::Switch(args) => args.json,
        LineCommand::Show(args) => args.json,
        LineCommand::Archive(args) => args.json,
        LineCommand::Rename(args) => args.json,
        LineCommand::Delete(args) => args.json,
        LineCommand::Merge(args) => args.json,
        LineCommand::Cleanup(args) => args.json,
    }
}

fn run_branch_json(repo: &RepoRuntime, command: LineCommand) -> Result<ExitCode, String> {
    use crate::cli_result::{self as service, requests::*};
    let root = repo.workspace_root();
    let completion = match command {
        LineCommand::List(args) => service::cli_branch_list(
            &root,
            BranchListRequest {
                all: args.include_all,
                archived: args.archived,
                remote_name: args.remote,
            },
        ),
        LineCommand::Show(args) => service::cli_branch_show(
            &root,
            BranchShowRequest {
                name: args.name,
                remote_name: args.remote,
            },
        ),
        LineCommand::Create(args) => service::cli_branch_create(
            &root,
            BranchCreateRequest {
                name: args.name,
                from_commit_id: args.from_snapshot,
                switch: args.switch,
            },
        ),
        LineCommand::Switch(args) => service::cli_branch_switch(
            &root,
            BranchSwitchRequest {
                name: args.name,
                restore: args.restore,
                force: args.force,
            },
        ),
        LineCommand::Archive(args) => service::cli_branch_archive(
            &root,
            BranchArchiveRequest {
                name: args.name,
                remote_name: args.remote,
            },
        ),
        LineCommand::Rename(args) => service::cli_branch_rename(
            &root,
            BranchRenameRequest {
                old_name: args.old,
                new_name: args.new,
                remote_name: args.remote,
            },
        ),
        LineCommand::Delete(args) => service::cli_branch_delete(
            &root,
            BranchDeleteRequest {
                name: args.name,
                remote_name: args.remote,
                apply: args.yes,
            },
        ),
        LineCommand::Merge(args) => service::cli_branch_merge(
            &root,
            BranchMergeRequest {
                source: args.source,
                message: args.message,
                continue_merge: args.continue_merge,
                abort_merge: args.abort_merge,
            },
        ),
        LineCommand::Cleanup(args) => service::cli_branch_cleanup(
            &root,
            BranchCleanupRequest {
                idle_for: args.idle_for,
                kind: args.cleanup_kind,
                limit: args.limit,
                include_protected: args.include_protected,
                apply: args.yes,
                all: args.all,
            },
        ),
    };
    emit_cli_completion(completion)
}

fn other_vocabulary_json_command(command: &Commands) -> Option<crate::cli_result::CliCommandId> {
    use crate::cli_result::CliCommandId as Id;
    match command {
        Commands::Queue {
            command: QueueCommand::Summary(a),
        } if a.json => Some(Id::QueueSummary),
        Commands::Review {
            command: ReviewCommand::Code {
                command: ReviewCodeCommand::Template(_),
            },
        } => Some(Id::ReviewCodeTemplate),
        Commands::Workflow {
            command: WorkflowCommand::Guide(_),
        } => Some(Id::WorkflowGuide),
        Commands::External { command } => match command {
            ExternalCommand::Status(a) if a.json => Some(Id::ExternalStatus),
            ExternalCommand::Update(a) if a.json => Some(Id::ExternalUpdate),
            ExternalCommand::Unlink(a) if a.json => Some(Id::ExternalUnlink),
            _ => None,
        },
        Commands::Status(a) if a.json => Some(Id::Status),
        Commands::Diff(a) if a.json => Some(Id::Diff),
        Commands::Blame(a) if a.json => Some(Id::Blame),
        Commands::Pull(a) if a.json => Some(Id::Pull),
        Commands::Push(a) if a.json => Some(Id::Push),
        Commands::Tag { command } => match command {
            TagCommand::Create(a) if a.json => Some(Id::TagCreate),
            TagCommand::List(a) if a.json => Some(Id::TagList),
            TagCommand::Show(a) if a.json => Some(Id::TagShow),
            TagCommand::Delete(a) if a.json => Some(Id::TagDelete),
            _ => None,
        },
        Commands::Stash { command } => match command {
            StashCommand::Save(a) if a.json => Some(Id::StashSave),
            StashCommand::List(a) if a.json => Some(Id::StashList),
            StashCommand::Show(a) if a.json => Some(Id::StashShow),
            StashCommand::Apply(a) if a.json => Some(Id::StashApply),
            StashCommand::Pop(a) if a.json => Some(Id::StashPop),
            StashCommand::Drop(a) if a.json => Some(Id::StashDrop),
            _ => None,
        },
        _ => change_vocabulary_json_command(command),
    }
}

fn run_other_vocabulary_json(
    repo: &RepoRuntime,
    command: &Commands,
) -> Option<crate::cli_result::CliCompletion> {
    use crate::cli_result::{self as service, requests::*};
    other_vocabulary_json_command(command)?;
    let root = repo.workspace_root();
    Some(match command {
        Commands::Review {
            command: ReviewCommand::Code {
                command: ReviewCodeCommand::Template(args),
            },
        } => service::cli_review_code_template(&root, Some(args.style.as_str())),
        Commands::Workflow {
            command: WorkflowCommand::Guide(args),
        } => service::cli_workflow_guide(&root, args.topic.as_deref()),
        Commands::Queue {
            command: QueueCommand::Summary(a),
        } => service::cli_queue_summary(
            &root,
            RemoteOnlyRequest {
                remote_name: a.remote.clone(),
            },
        ),
        Commands::Change { .. } | Commands::Patchset { .. } => {
            run_change_vocabulary_json(repo, command)
        }
        Commands::External { command } => match command {
            ExternalCommand::Status(_) => service::cli_external_status(&root, EmptyRequest {}),
            ExternalCommand::Update(a) => service::cli_external_update(
                &root,
                PublicExternalUpdateRequest {
                    name: a.name.clone(),
                    commit_id: a.snapshot.clone(),
                    latest: a.latest,
                    locked: a.locked,
                    validate: a.validate,
                    no_recursive: a.no_recursive,
                },
            ),
            ExternalCommand::Unlink(a) => service::cli_external_unlink(
                &root,
                TagNameRequest {
                    name: a.name.clone(),
                },
            ),
            _ => unreachable!("only declared affected external operations are routed here"),
        },
        Commands::Status(_) => service::cli_status(&root, EmptyRequest {}),
        Commands::Diff(a) => service::cli_diff(
            &root,
            WorkspaceDiffRequest {
                paths: a.paths.clone(),
            },
        ),
        Commands::Blame(a) => service::cli_blame(
            &root,
            PublicBlameRequest {
                path: a.path.clone(),
                line: a.line,
                start_line: a.start_line,
                end_line: a.end_line,
                commit_id: a.snapshot_id.clone(),
                via_parent_commit_id: a.via_parent_snapshot_id.clone(),
                patchset_id: a.patchset_id.clone(),
                remote_name: a.remote_name.clone(),
                plan_id: a.plan_id.clone(),
                plan_ref: a.plan_ref.clone(),
            },
        ),
        Commands::Pull(a) => service::cli_pull(
            &root,
            PublicPullRequest {
                remote_name: a.remote.clone(),
                branch_name: a.line.clone(),
                merge: a.merge,
                restore: a.restore,
                force: a.force,
            },
        ),
        Commands::Push(a) => service::cli_push(
            &root,
            PublicPushRequest {
                remote_name: a.remote.clone(),
                branch_name: a.line.clone(),
            },
        ),
        Commands::Tag { command } => match command {
            TagCommand::Create(a) => service::cli_tag_create(
                &root,
                PublicTagCreateRequest {
                    name: a.name.clone(),
                    commit_id: a.snapshot.clone(),
                    message: a.message.clone(),
                },
            ),
            TagCommand::List(_) => service::cli_tag_list(&root, EmptyRequest {}),
            TagCommand::Show(a) => service::cli_tag_show(
                &root,
                TagNameRequest {
                    name: a.name.clone(),
                },
            ),
            TagCommand::Delete(a) => service::cli_tag_delete(
                &root,
                TagNameRequest {
                    name: a.name.clone(),
                },
            ),
        },
        Commands::Stash { command } => match command {
            StashCommand::Save(a) => service::cli_stash_save(
                &root,
                StashSaveRequest {
                    message: a.message.clone(),
                    keep_workspace: a.keep_workspace,
                },
            ),
            StashCommand::List(_) => service::cli_stash_list(&root, EmptyRequest {}),
            StashCommand::Show(a) => service::cli_stash_show(
                &root,
                StashReferenceRequest {
                    stash_id: a.stash_id.clone(),
                },
            ),
            StashCommand::Apply(a) => service::cli_stash_apply(
                &root,
                StashRestoreRequest {
                    stash_id: a.stash_id.clone(),
                    force: a.force,
                },
            ),
            StashCommand::Pop(a) => service::cli_stash_pop(
                &root,
                StashRestoreRequest {
                    stash_id: a.stash_id.clone(),
                    force: a.force,
                },
            ),
            StashCommand::Drop(a) => service::cli_stash_drop(
                &root,
                StashReferenceRequest {
                    stash_id: a.stash_id.clone(),
                },
            ),
        },
        _ => unreachable!("only declared affected JSON operations are routed here"),
    })
}

fn task_json_requested(command: &TaskCommand) -> bool {
    match command {
        TaskCommand::Start(args) => args.json,
        TaskCommand::Quick(args) => args.json,
        TaskCommand::List(args) => args.json,
        TaskCommand::Show(args) => args.json,
        TaskCommand::Audit(args) => args.json,
        TaskCommand::Finish(args) => args.json,
        TaskCommand::Abandon(args) => args.json,
    }
}

fn run_task_json(repo: &RepoRuntime, command: TaskCommand) -> Result<ExitCode, String> {
    use crate::cli_result::{self as service, requests::*};
    let root = repo.workspace_root();
    let completion = match command {
        TaskCommand::Start(args) => service::cli_task_start(
            &root,
            TaskStartRequest {
                title: args.title,
                source: args.source,
                intent: args.intent,
                local: args.local,
                remote_name: args.remote,
                edit_root: args.edit_root,
                human_progress: false,
                target_branch: args.target_branch,
            },
        ),
        TaskCommand::Quick(args) => service::cli_task_quick(
            &root,
            TaskQuickRequest {
                title: args.title,
                intent: args.intent,
                local: args.local,
                remote_name: args.remote,
                edit_root: args.edit_root,
                human_progress: false,
                target_branch: args.target_branch,
            },
        ),
        TaskCommand::List(args) => service::cli_task_list(
            &root,
            TaskListRequest {
                all: args.all,
                local: args.local,
                remote_name: args.remote,
            },
        ),
        TaskCommand::Show(args) => service::cli_task_show(
            &root,
            TaskReferenceRequest {
                task_id: args.task_id,
                local: args.local,
                remote_name: args.remote,
            },
        ),
        TaskCommand::Audit(args) => service::cli_task_audit(
            &root,
            TaskReferenceRequest {
                task_id: args.task_id,
                local: args.local,
                remote_name: args.remote,
            },
        ),
        TaskCommand::Finish(args) => service::cli_task_finish(
            &root,
            TaskFinishRequest {
                task_id: args.task_or_change_id,
                local: args.local,
                remote_name: args.remote,
                message: args.message,
                sync_plan_markdown: args.sync_plan_markdown,
            },
        ),
        TaskCommand::Abandon(args) => service::cli_task_abandon(
            &root,
            TaskReferenceRequest {
                task_id: args.task_id,
                local: args.local,
                remote_name: args.remote,
            },
        ),
    };
    emit_cli_completion(completion)
}

fn workflow_vocabulary_json_requested(command: &WorkflowCommand) -> bool {
    match command {
        WorkflowCommand::Ready(args) => args.json,
        WorkflowCommand::Finish(args) => args.json,
        _ => false,
    }
}

fn run_workflow_vocabulary_json(
    repo: &RepoRuntime,
    command: WorkflowCommand,
) -> Result<ExitCode, String> {
    use crate::cli_result::{self as service, requests::*};
    let root = repo.workspace_root();
    let completion = match command {
        WorkflowCommand::Ready(args) => service::cli_workflow_ready(
            &root,
            WorkflowReadyRequest {
                task_id: args.change_id,
                apply: args.apply,
                remote_name: args.remote,
                expected_identity_path: args.expected_identity,
                commit_message: args.snapshot_message,
                summary: args.summary,
                tests: args.tests,
                lint: args.lint,
                security: args.security,
                license: args.license,
                author_mode: args.author_mode.map(|mode| mode.as_str().to_string()),
                model: args.model,
                run_ci_once: args.run_ci_once,
            },
        ),
        WorkflowCommand::Finish(args) => service::cli_workflow_finish(
            &root,
            WorkflowFinishRequest {
                task_id: args.change_id,
                apply: args.apply,
                remote_name: args.remote,
                expected_identity_path: args.expected_identity,
                reviewer: args.reviewer,
                review_message: args.review_message,
            },
        ),
        _ => unreachable!("only affected JSON workflow operations are routed here"),
    };
    emit_cli_completion(completion)
}
