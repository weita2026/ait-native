use super::{execute, requests::*, CliCommandId as Command, CliCompletion};
use crate::{binding_services as services, primitives};
use ait_core::json_support::{json, JsonValue};

fn value(value: JsonValue) -> Result<(JsonValue, u8), String> {
    Ok((value, 0))
}

fn collection(payload: JsonValue, all: bool) -> Result<(JsonValue, u8), String> {
    let rows = payload
        .as_array()
        .ok_or("Native CLI inventory must be an array")?;
    let total = rows.len();
    let items = if all {
        rows.clone()
    } else {
        rows.iter().take(20).cloned().collect()
    };
    let shown = items.len();
    value(
        json!({"items":items,"shown":shown,"total":total,"completeness":if shown == total {"complete"} else {"bounded"}}),
    )
}

pub fn cli_commit_create(
    root: impl AsRef<std::path::Path>,
    request: CommitCreateRequest,
) -> CliCompletion {
    let _command_range = crate::perfetto_range!("ait.cli.snapshot_create.command");
    if request.message.is_some() && request.resume_commit_id.is_some() {
        return CliCompletion::invalid_request(
            Command::CommitCreate,
            "message conflicts with resume_commit_id",
        );
    }
    execute(root, Command::CommitCreate, |repo| {
        let _range = crate::perfetto_range!("ait.cli.snapshot_create.lock_and_author");
        value(services::capture_snapshot(
            repo,
            &services::SnapshotCaptureRequest {
                reference: request.task_ref,
                message: request.message,
                resume_snapshot_id: request.resume_commit_id,
            },
        )?)
    })
}
pub fn cli_commit_list(
    root: impl AsRef<std::path::Path>,
    request: CommitListRequest,
) -> CliCompletion {
    let _command_range = crate::perfetto_range!("ait.cli.snapshot_list.command");
    execute(root, Command::CommitList, |repo| {
        let _range = crate::perfetto_range!("ait.cli.snapshot_list.load");
        let (mut result, exit_code) = collection(primitives::snapshot_list(repo)?, request.all)?;
        if result["completeness"] == "bounded" {
            let remaining = result["total"].as_u64().unwrap() - result["shown"].as_u64().unwrap();
            result["omitted_scope"] = json!({"selection":"all","remaining":remaining});
            result["next_action"] =
                json!({"code":"list_remaining_commits","command":"ait commit list --all"});
        }
        Ok((result, exit_code))
    })
}
pub fn cli_commit_show(
    root: impl AsRef<std::path::Path>,
    request: CommitShowRequest,
) -> CliCompletion {
    execute(root, Command::CommitShow, |repo| {
        let inspection = services::inspect_snapshot(repo, &request.commit_id, true)?;
        let mut payload = inspection["payload"].clone();
        if let Some(delta) = inspection.get("delta") {
            payload["delta"] = delta.clone();
        }
        crate::cli_result_projection::commit_inventory(&mut payload, request.files)?;
        value(payload)
    })
}
pub fn cli_commit_diff(
    root: impl AsRef<std::path::Path>,
    request: CommitDiffRequest,
) -> CliCompletion {
    if request.max_bytes == 0 {
        return CliCompletion::invalid_request(Command::CommitDiff, "max_bytes must be positive");
    }
    execute(root, Command::CommitDiff, |repo| {
        value(services::diff_snapshot_selectors(
            repo,
            &request.old_commit_id,
            &request.new_commit_id,
            true,
            request.max_bytes,
        )?)
    })
}
pub fn cli_commit_restore_lines(
    root: impl AsRef<std::path::Path>,
    request: CommitRestoreLinesRequest,
) -> CliCompletion {
    execute(root, Command::CommitRestoreLines, |repo| {
        value(crate::snapshot_restore_surface::snapshot_restore_lines(
            repo,
            &crate::snapshot_restore_surface::SnapshotRestoreLinesRequest {
                snapshot_id: request.commit_id,
                path: request.path,
                line: request.line,
                start_line: request.start_line,
                end_line: request.end_line,
                apply: request.apply,
            },
        )?)
    })
}
pub fn cli_commit_revert(
    root: impl AsRef<std::path::Path>,
    request: CommitRevertRequest,
) -> CliCompletion {
    execute(root, Command::CommitRevert, |repo| {
        value(services::revert_snapshot_selector(
            repo,
            &request.commit_id,
            request.force,
            request.dry_run,
        )?)
    })
}
pub fn cli_commit_replay(
    root: impl AsRef<std::path::Path>,
    request: CommitReplayRequest,
) -> CliCompletion {
    execute(root, Command::CommitReplay, |repo| {
        value(services::replay_snapshot_selector(
            repo,
            &request.commit_id,
            request.onto_branch.as_deref(),
            request.force,
            request.dry_run,
        )?)
    })
}
pub fn cli_commit_ancestry(
    root: impl AsRef<std::path::Path>,
    request: CommitAncestryRequest,
) -> CliCompletion {
    if request.max_depth == 0 || request.limit == 0 {
        return CliCompletion::invalid_request(
            Command::CommitAncestry,
            "max_depth and limit must be positive",
        );
    }
    execute(root, Command::CommitAncestry, |repo| {
        value(services::query_snapshot_ancestry(
            repo,
            &services::SnapshotAncestryRequest {
                selector: request.commit_id,
                descendants: request.descendants,
                first_parent: request.first_parent,
                max_depth: request.max_depth,
                limit: request.limit,
            },
        )?)
    })
}
pub fn cli_commit_is_ancestor(
    root: impl AsRef<std::path::Path>,
    request: CommitIsAncestorRequest,
) -> CliCompletion {
    execute(root, Command::CommitIsAncestor, |repo| {
        let result = services::query_snapshot_is_ancestor(
            repo,
            &request.older_commit_id,
            &request.newer_commit_id,
        )?;
        Ok((result.payload, result.exit_code))
    })
}
pub fn cli_commit_merge_base(
    root: impl AsRef<std::path::Path>,
    request: CommitMergeBaseRequest,
) -> CliCompletion {
    execute(root, Command::CommitMergeBase, |repo| {
        let result = services::query_snapshot_merge_base(
            repo,
            &request.left_commit_id,
            &request.right_commit_id,
            request.all,
        )?;
        Ok((result.payload, result.exit_code))
    })
}
pub fn cli_branch_list(
    root: impl AsRef<std::path::Path>,
    request: BranchListRequest,
) -> CliCompletion {
    if request.all && request.archived {
        return CliCompletion::invalid_request(Command::BranchList, "all conflicts with archived");
    }
    execute(root, Command::BranchList, |repo| {
        let inventory = services::line_inventory(
            repo,
            request.all,
            request.archived,
            request.remote_name.as_deref(),
        )?;
        let (mut data, code) = collection(
            inventory["payload"].clone(),
            request.all || request.archived,
        )?;
        data["current_line"] = inventory["current_line"].clone();
        Ok((data, code))
    })
}
pub fn cli_branch_show(
    root: impl AsRef<std::path::Path>,
    request: BranchShowRequest,
) -> CliCompletion {
    execute(root, Command::BranchShow, |repo| {
        value(services::show_line(
            repo,
            request.name.as_deref(),
            request.remote_name.as_deref(),
        )?)
    })
}
pub fn cli_branch_create(
    root: impl AsRef<std::path::Path>,
    request: BranchCreateRequest,
) -> CliCompletion {
    execute(root, Command::BranchCreate, |repo| {
        value(primitives::line_create(
            repo,
            &request.name,
            request.from_commit_id.as_deref(),
            request.switch,
        )?)
    })
}
pub fn cli_branch_switch(
    root: impl AsRef<std::path::Path>,
    request: BranchSwitchRequest,
) -> CliCompletion {
    execute(root, Command::BranchSwitch, |repo| {
        value(primitives::line_switch(
            repo,
            &request.name,
            request.restore,
            request.force,
        )?)
    })
}
pub fn cli_branch_archive(
    root: impl AsRef<std::path::Path>,
    request: BranchArchiveRequest,
) -> CliCompletion {
    execute(root, Command::BranchArchive, |repo| {
        value(primitives::line_archive(
            repo,
            &request.name,
            request.remote_name.as_deref(),
        )?)
    })
}
pub fn cli_branch_rename(
    root: impl AsRef<std::path::Path>,
    request: BranchRenameRequest,
) -> CliCompletion {
    execute(root, Command::BranchRename, |repo| {
        value(primitives::line_rename(
            repo,
            &request.old_name,
            &request.new_name,
            request.remote_name.as_deref(),
        )?)
    })
}
pub fn cli_branch_delete(
    root: impl AsRef<std::path::Path>,
    request: BranchDeleteRequest,
) -> CliCompletion {
    if !request.apply {
        return CliCompletion::invalid_request(
            Command::BranchDelete,
            "branch delete requires explicit apply=true (--yes)",
        );
    }
    execute(root, Command::BranchDelete, |repo| {
        value(primitives::line_delete(
            repo,
            &request.name,
            request.remote_name.as_deref(),
            true,
        )?)
    })
}
pub fn cli_branch_merge(
    root: impl AsRef<std::path::Path>,
    request: BranchMergeRequest,
) -> CliCompletion {
    if (request.continue_merge && (request.source.is_some() || request.abort_merge))
        || (request.abort_merge && (request.source.is_some() || request.message.is_some()))
    {
        return CliCompletion::invalid_request(
            Command::BranchMerge,
            "Conflicting branch merge source/continue/abort request",
        );
    }
    execute(root, Command::BranchMerge, |repo| {
        value(primitives::line_merge(
            repo,
            request.source.as_deref(),
            request.message.as_deref(),
            request.continue_merge,
            request.abort_merge,
        )?)
    })
}
pub fn cli_branch_cleanup(
    root: impl AsRef<std::path::Path>,
    request: BranchCleanupRequest,
) -> CliCompletion {
    execute(root, Command::BranchCleanup, |repo| {
        value(primitives::line_cleanup(
            repo,
            Some(&request.idle_for),
            request.kind.as_deref(),
            request.limit,
            request.include_protected,
            request.apply,
        )?)
    })
}
