//! The bounded commit/branch revision of the shared CLI result contract.
//! Versioned protocol evidence keeps its native definitions. Canonical Task
//! Finish SDK results use the same owned projection as the CLI.
use crate::runtime::RepoRuntime;
use ait_core::json_support::{json, JsonValue};

mod changes;
mod diagnostics;
mod lifecycle;
mod operations;
mod process_pin;
mod projection;
mod reader;
pub mod requests;
mod unified;
mod workspace;
mod worktrees;
pub use changes::*;
pub use lifecycle::*;
pub use operations::*;
pub use process_pin::read_process_identity;
pub use projection::{command_descriptors, project_owned_data};
pub(crate) use projection::{legacy_title_command, public_field_name};
pub use reader::{read_public_result, CliResultVersion};
pub use unified::*;
pub use workspace::*;
pub use worktrees::*;

pub const CONTRACT_V2: &str = "ait-cli-result/v2";

pub(crate) fn public_text_data(
    command: CliCommandId,
    native: &JsonValue,
) -> Result<JsonValue, String> {
    projection::native_text_view(command, &project_owned_data(command, native)?)
}

pub fn cli_command_inventory() -> JsonValue {
    crate::main_app::cli_command_inventory()
}

macro_rules! commands {
    ($($variant:ident => $name:literal),* ; $($additional:ident => $other:literal),* $(,)?) => {
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        pub enum CliCommandId { $($variant,)* $($additional),* }
        impl CliCommandId {
            pub const ALL: &'static [Self] = &[$(Self::$variant,)* $(Self::$additional),*];
            pub(crate) const NATIVE_CONTRACT_COMMANDS: &'static [Self] = &[$(Self::$variant,)*];
            pub fn as_str(self) -> &'static str { match self { $(Self::$variant => $name,)* $(Self::$additional => $other),* } }
            pub fn from_canonical(value: &str) -> Option<Self> { match value { $($name => Some(Self::$variant),)* $($other => Some(Self::$additional),)* _ => None } }
            pub fn query_error_exit(self) -> u8 {
                if matches!(self, Self::CommitAncestry | Self::CommitIsAncestor | Self::CommitMergeBase) { 2 } else { 1 }
            }
        }
    }
}
commands! {
    CommitCreate => "commit.create", CommitList => "commit.list", CommitShow => "commit.show",
    CommitDiff => "commit.diff", CommitRestoreLines => "commit.restore-lines",
    CommitRevert => "commit.revert", CommitReplay => "commit.replay",
    CommitAncestry => "commit.ancestry", CommitIsAncestor => "commit.is-ancestor",
    CommitMergeBase => "commit.merge-base", BranchList => "branch.list",
    BranchShow => "branch.show", BranchCreate => "branch.create", BranchSwitch => "branch.switch",
    BranchArchive => "branch.archive", BranchRename => "branch.rename", BranchDelete => "branch.delete",
    BranchMerge => "branch.merge", BranchCleanup => "branch.cleanup",
    TaskStart => "task.start", TaskList => "task.list",
    TaskShow => "task.show", TaskAudit => "task.audit", TaskFinish => "task.finish",
    TaskAbandon => "task.abandon", WorkflowReady => "workflow.ready", WorkflowFinish => "workflow.finish",
    Status => "status", Diff => "diff", Blame => "blame", Pull => "pull", Push => "push",
    TagCreate => "tag.create", TagList => "tag.list", TagShow => "tag.show", TagDelete => "tag.delete",
    StashSave => "stash.save", StashList => "stash.list", StashShow => "stash.show",
    StashApply => "stash.apply", StashPop => "stash.pop", StashDrop => "stash.drop",
    WorktreeStatus => "worktree.status", WorktreeRestore => "worktree.restore",
    WorktreeShow => "worktree.show", WorktreePath => "worktree.path", WorktreeDoctor => "worktree.doctor",
    WorktreeCleanupCandidates => "worktree.cleanup-candidates", WorktreeCleanup => "worktree.cleanup",
    WorktreePruneStale => "worktree.prune-stale", WorktreeList => "worktree.list",
    WorktreeSync => "worktree.sync", WorktreeRecreate => "worktree.recreate",
    WorktreeRecoverTask => "worktree.recover-task", WorktreeRestoreOwnedHead => "worktree.restore-owned-head",
    WorktreeRebase => "worktree.rebase", WorktreeRemove => "worktree.remove",
    ExternalStatus => "external.status", ExternalUpdate => "external.update", ExternalUnlink => "external.unlink",
    ChangeCreate => "change.create", ChangeList => "change.list", ChangeShow => "change.show",
    ChangeRevert => "change.revert", ChangeReplay => "change.replay", ChangeClose => "change.close", ChangePublish => "change.publish",
    PatchsetPublish => "patchset.publish", PatchsetList => "patchset.list", PatchsetShow => "patchset.show",
    PatchsetSelect => "patchset.select", PatchsetCiStatus => "patchset.ci-status", PatchsetRerunCi => "patchset.rerun-ci",
    QueueSummary => "queue.summary";
    AttestPut => "attest.put",
    AttestShow => "attest.show",
    AuthBindings => "auth.bindings",
    AuthGrant => "auth.grant",
    AuthWhoami => "auth.whoami",
    BinaryDbAgentPool50 => "binary-db.agent-pool50",
    BinaryDbUpgradeU64Seconds => "binary-db.upgrade-u64-seconds",
    ConfigSet => "config.set",
    ConfigShow => "config.show",
    ConfigUnset => "config.unset",
    CurrentSourceCacheActivate => "current-source-cache.activate",
    CurrentSourceCacheBinaryFresh => "current-source-cache.binary-fresh",
    CurrentSourceCacheContract => "current-source-cache.contract",
    CurrentSourceCacheCoreFingerprint => "current-source-cache.core-fingerprint",
    CurrentSourceCacheCoreMtime => "current-source-cache.core-mtime",
    CurrentSourceCacheExtensionFresh => "current-source-cache.extension-fresh",
    CurrentSourceCacheMarkBuilding => "current-source-cache.mark-building",
    CurrentSourceCachePrune => "current-source-cache.prune",
    CurrentSourceCacheReleaseLease => "current-source-cache.release-lease",
    CurrentSourceCacheRunCli => "current-source-cache.run-cli",
    CurrentSourceCacheSeedCanonical => "current-source-cache.seed-canonical",
    CurrentSourceCacheServerFingerprint => "current-source-cache.server-fingerprint",
    CurrentSourceCacheServerMtime => "current-source-cache.server-mtime",
    DoctorMemoryRoot => "doctor.memory-root",
    DoctorPlanAuthority => "doctor.plan-authority",
    DoctorRuntimeRoot => "doctor.runtime-root",
    ExternalDoctor => "external.doctor",
    ExternalLink => "external.link",
    GcPrune => "gc.prune",
    GcStats => "gc.stats",
    GcValidate => "gc.validate",
    GitExport => "git.export",
    GitImport => "git.import",
    GitMigrate => "git.migrate",
    GitMirror => "git.mirror",
    GitRecover => "git.recover",
    GitRestore => "git.restore",
    Init => "init",
    PlanCandidates => "plan.candidates",
    PlanInspect => "plan.inspect",
    PlanItems => "plan.items",
    PlanList => "plan.list",
    PlanRevisions => "plan.revisions",
    PlanShow => "plan.show",
    PlanSync => "plan.sync",
    PolicyEval => "policy.eval",
    PolicyShow => "policy.show",
    PolicyWaive => "policy.waive",
    ReleaseAdapterBuild => "release.adapter.build",
    ReleaseAdapterCheck => "release.adapter.check",
    ReleaseBuild => "release.build",
    ReleaseCandidateCreate => "release.candidate.create",
    ReleaseCheck => "release.check",
    ReleaseFormula => "release.formula",
    ReleaseNativeBundle => "release.native-bundle",
    ReleaseNativeSource => "release.native-source",
    ReleasePackage => "release.package",
    ReleasePromote => "release.promote",
    ReleasePublish => "release.publish",
    ReleaseShow => "release.show",
    RemoteAdd => "remote.add",
    RemoteList => "remote.list",
    RemoteRecoverHead => "remote.recover-head",
    RepoCiCapabilities => "repo.ci-capabilities",
    RepoJobs => "repo.jobs",
    RepoRestore => "repo.restore",
    RepoRetire => "repo.retire",
    RepoShow => "repo.show",
    ReviewCodeSubmit => "review.code.submit",
    ReviewCodeTemplate => "review.code.template",
    ReviewShow => "review.show",
    ReviewTaskApprove => "review.task.approve",
    ReviewTaskComment => "review.task.comment",
    ReviewTaskDefer => "review.task.defer",
    ReviewTaskRequestChanges => "review.task.request-changes",
    ReviewTeamApprove => "review.team.approve",
    ReviewTeamComment => "review.team.comment",
    ReviewTeamDefer => "review.team.defer",
    ReviewTeamRequest => "review.team.request",
    ReviewTeamRequestChanges => "review.team.request-changes",
    TeamContacts => "team.contacts",
    TeamSessionAcknowledge => "team.session.acknowledge",
    TeamSessionEnsure => "team.session.ensure",
    WorkflowGuide => "workflow.guide",
    WorkflowReconcile => "workflow.reconcile",
    Help => "help",
    Version => "version",
}

#[derive(Clone, Debug)]
pub struct CliCompletion {
    pub result: JsonValue,
    pub exit_code: u8,
}

impl CliCompletion {
    pub fn usage_error(message: String, exit_code: u8) -> Self {
        Self {
            result: json!({"contract":CONTRACT_V2,"command":JsonValue::Null,"outcome":"error",
            "data":{},"error":{"code":"USAGE_ERROR","message":message}}),
            exit_code,
        }
    }
    pub fn to_value(&self) -> JsonValue {
        json!({"result":self.result,"exit_code":self.exit_code})
    }

    pub fn invalid_request(command: CliCommandId, message: impl ToString) -> Self {
        Self::error(command, "INVALID_REQUEST", message.to_string(), 2)
    }

    pub fn error(command: CliCommandId, code: &str, message: String, exit_code: u8) -> Self {
        Self::failure(Some(command.as_str()), code, message, exit_code)
    }
}

fn execute(
    root: impl AsRef<std::path::Path>,
    command: CliCommandId,
    operation: impl FnOnce(&RepoRuntime) -> Result<(JsonValue, u8), String>,
) -> CliCompletion {
    complete_operation(command.as_str(), || {
        let repo = match RepoRuntime::discover_from_path(root.as_ref()) {
            Ok(repo) => repo,
            Err(error) => {
                retain_completion(CliCompletion::error(
                    command,
                    "REPOSITORY_UNAVAILABLE",
                    error.to_string(),
                    command.query_error_exit(),
                ));
                return Err(error.to_string());
            }
        };
        let (data, exit_code) = operation(&repo)?;
        Ok(NativeCliResult { data, exit_code })
    })
}

pub fn cli_format_result(result: &JsonValue) -> Result<String, String> {
    cli_format_result_with_options(result, &requests::CliTextOptions::default())
}

pub fn cli_format_result_with_options(
    result: &JsonValue,
    options: &requests::CliTextOptions,
) -> Result<String, String> {
    use crate::binding_output as output;
    use CliCommandId::*;
    if result["contract"].as_str() != Some(CONTRACT_V2) {
        return Err("Unsupported CLI result contract for current text presentation".into());
    }
    if result.get("command").is_some_and(JsonValue::is_null)
        && result["outcome"] == "error"
        && matches!(
            result["error"]["code"].as_str(),
            Some("USAGE_ERROR" | "cli.invalid_usage")
        )
        && result["data"].is_object()
    {
        return result["error"]["message"]
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| "Usage failure requires its parser message".into());
    }
    let command = result["command"]
        .as_str()
        .and_then(CliCommandId::from_canonical)
        .ok_or("Unknown public CLI result operation")?;
    let data = read_public_result(CliResultVersion::V2, command, result)?;
    if let Some(message) = result["error"]["message"].as_str() {
        return Ok(format!("Error: {message}"));
    }
    let native = projection::native_text_view(command, data)?;
    let requested = native["requested_reference"]
        .as_str()
        .or_else(|| native["task_id"].as_str())
        .or_else(|| native["task"]["task_id"].as_str())
        .unwrap_or_default();
    let text = match command {
        CommitCreate => output::format_commit_capture(&native),
        CommitList => output::format_commit_list(&native["items"], options.all),
        CommitShow => output::format_commit_show(
            &json!({"payload":native,"delta":native.get("delta").cloned().unwrap_or(JsonValue::Null)}),
            options.files,
        ),
        CommitDiff => output::format_commit_diff(&native),
        CommitRestoreLines => output::format_commit_restore_lines(&native),
        CommitRevert => output::format_commit_revert(&native),
        CommitReplay => output::format_commit_replay(&native),
        CommitAncestry => output::format_commit_ancestry(&native, options.all),
        CommitIsAncestor => output::format_commit_is_ancestor(&native),
        CommitMergeBase => output::format_commit_merge_base(&native),
        BranchList => output::format_branch_list(
            &json!({"payload":native["items"],"current_line":native["current_line"]}),
            options.all,
            options.remote_name.as_deref(),
        ),
        BranchShow => output::format_branch_show(&native),
        BranchCreate => output::format_branch_create(&native),
        BranchSwitch => output::format_branch_switch(&native),
        BranchArchive => output::format_branch_archive(&native),
        BranchRename => output::format_branch_rename(&native),
        BranchDelete => output::format_branch_delete(&native),
        BranchMerge => output::format_branch_merge(&native),
        BranchCleanup => output::format_branch_cleanup(
            &native,
            options.all,
            options.include_protected,
            &options.idle_for,
            options.kind.as_deref(),
            options.limit,
        ),
        TaskStart => output::format_task_start(&native),
        TaskList => output::format_task_list(
            &native["items"],
            options.all,
            &crate::binding_services::PlanScope {
                local: options.local,
                remote_name: options.remote_name.clone(),
            },
        ),
        TaskShow => output::format_task_show(&native),
        TaskAudit => output::format_task_audit(&native, requested),
        TaskFinish => output::format_task_finish(&native, requested),
        TaskAbandon => output::format_task_abandon(&native, requested),
        WorkflowReady => output::format_workflow_ready(&native, requested),
        WorkflowFinish => output::format_workflow_finish(&native, requested),
        Status => output::format_status(&native),
        Diff => {
            if options.name_only {
                crate::main_app::workspace_diff_name_only_stdout(&native)
            } else if options.stat {
                crate::main_app::workspace_diff_stat_stdout(&native)
            } else {
                crate::main_app::workspace_diff_text_stdout(&native)
            }
        }
        Blame => Ok(output::format_blame(&native)),
        Pull => output::format_pull(&native),
        Push => output::format_push(&native),
        TagCreate => output::format_tag_create(&native),
        TagList => output::format_tag_list(&native["items"]),
        TagShow => output::format_tag_show(&native),
        TagDelete => output::format_tag_delete(&native),
        StashSave => output::format_stash_save(&native),
        StashList => output::format_stash_list(&native["items"]),
        StashShow => output::format_stash_show(&native),
        StashApply => output::format_stash_apply(&native),
        StashPop => output::format_stash_pop(&native),
        StashDrop => output::format_stash_drop(&native),
        WorktreeStatus => output::format_worktree_status(&native, options.verbose),
        WorktreeRestore => output::format_worktree_restore(&native),
        WorktreeShow => output::format_worktree_show(&native),
        WorktreePath => output::format_worktree_path(&native, options.shell_output),
        WorktreeDoctor => output::format_worktree_doctor(&native),
        WorktreeCleanupCandidates => output::format_worktree_cleanup_candidates(&native),
        WorktreeCleanup => output::format_worktree_cleanup(&native),
        WorktreePruneStale => output::format_worktree_prune_stale(&native),
        WorktreeList => output::format_worktree_list(&native["items"]),
        WorktreeSync => output::format_worktree_sync(&native),
        WorktreeRecreate => output::format_worktree_recreate(&native),
        WorktreeRecoverTask => output::format_worktree_recover_task(&native),
        WorktreeRestoreOwnedHead => output::format_worktree_restore_owned_head(&native),
        WorktreeRebase => output::format_worktree_rebase(&native),
        WorktreeRemove => output::format_worktree_remove(
            &native,
            options.all_stale,
            options.dry_run,
            options.multiple,
        ),
        ExternalStatus => crate::external_surface::render_external_text("status", &native),
        ExternalUpdate => crate::external_surface::render_external_text("update", &native),
        ExternalUnlink => crate::external_surface::render_external_text("unlink", &native),
        ChangeCreate => output::format_change_create(&native),
        ChangeList => output::format_change_list(
            &native["items"],
            options.all,
            &crate::binding_services::PlanScope {
                local: options.local,
                remote_name: options.remote_name.clone(),
            },
        ),
        ChangeShow => output::format_change_show(&native),
        ChangeRevert => output::format_change_revert(&native),
        ChangeReplay => output::format_change_replay(&native),
        ChangeClose => output::format_change_close(&native),
        ChangePublish => output::format_change_publish(&native),
        PatchsetPublish => output::format_patchset_publish(&native),
        PatchsetList => output::format_patchset_list(&native["items"]),
        PatchsetShow => output::format_patchset_show(&native),
        PatchsetSelect => output::format_patchset_select(&native),
        PatchsetCiStatus => output::format_patchset_ci_status(&native),
        PatchsetRerunCi => output::format_patchset_rerun_ci(&native),
        PolicyShow => output::format_policy_show(&native),
        QueueSummary => output::format_queue_summary(&native),
        _ => return Err("This operation has no compatibility text formatter".into()),
    }?;
    Ok(inventory_text_counts(command, data, options, text))
}

fn inventory_text_counts(
    command: CliCommandId,
    data: &JsonValue,
    options: &requests::CliTextOptions,
    mut text: String,
) -> String {
    use CliCommandId::*;
    if options.all || !matches!(command, CommitList | BranchList | TaskList | ChangeList) {
        return text;
    }
    let shown = data["shown"].as_u64().unwrap_or(0);
    let total = data["total"].as_u64().unwrap_or(shown);
    let inventory = data["inventory_total"].as_u64().unwrap_or(total);
    if shown == inventory && total == inventory {
        return text;
    }
    if matches!(command, TaskList | ChangeList) && total < inventory {
        if shown < total {
            text.push_str(&format!(
                "\nshown: {shown}/{total} open ({inventory} total)"
            ));
        } else {
            text.push_str(&format!("\nshown: {shown} open ({inventory} total)"));
        }
    } else {
        text.push_str(&format!("\nshown: {shown}/{total}"));
    }
    let more = crate::main_app::scoped_all_command(
        &format!("ait {}", command.as_str().replace('.', " ")),
        options.local,
        options.remote_name.as_deref(),
    );
    text.push_str(&format!("\nmore: {more}"));
    text
}

#[cfg(test)]
mod formatting_tests {
    use super::*;
    #[test]
    fn handled_usage_text_round_trips_from_the_native_producer() {
        let completion = cli_usage_error(CliUsageFailure {
            kind: "unknown_command".into(),
            target_path: Vec::new(),
            message: "error: unrecognized subcommand\nUsage: ait <COMMAND>".into(),
            argument: None,
            value: None,
            constraints: None,
            corrected_invocation: None,
        });
        assert_eq!(completion.exit_code, 2);
        assert!(completion.result["command"].is_null());
        assert_eq!(completion.result["error"]["code"], "cli.invalid_usage");
        assert_eq!(
            cli_format_result(&completion.result).unwrap(),
            completion.result["error"]["message"].as_str().unwrap()
        );
    }

    #[test]
    fn unrelated_null_command_results_are_not_formatted_as_usage() {
        let unrelated = CliCompletion::failure(None, "NATIVE_OPERATION_FAILED", "failed".into(), 2);
        assert!(cli_format_result(&unrelated.result).is_err());

        let valid = CliCompletion::usage_error("parser message".into(), 2).result;
        let mut unknown_command = valid.clone();
        unknown_command["command"] = json!("unknown.command");
        assert!(cli_format_result(&unknown_command).is_err());
        let mut wrong_outcome = valid.clone();
        wrong_outcome["outcome"] = json!("ok");
        assert!(cli_format_result(&wrong_outcome).is_err());
        let mut wrong_data = valid.clone();
        wrong_data["data"] = json!([]);
        assert!(cli_format_result(&wrong_data).is_err());
        let mut missing_message = valid;
        missing_message["error"]["message"] = JsonValue::Null;
        assert!(cli_format_result(&missing_message).is_err());
    }

    #[test]
    fn unresolved_usage_text_is_formatted_without_an_operation_or_execution() {
        let completion = CliCompletion::usage_error(
            "error: missing Task\nUsage: ait commit <TASK_ID>".into(),
            2,
        );
        assert_eq!(
            cli_format_result(&completion.result).unwrap(),
            completion.result["error"]["message"].as_str().unwrap()
        );
        let mut unknown = completion.result;
        unknown["contract"] = json!("ait-cli-result/v99");
        assert!(cli_format_result(&unknown).is_err());
    }
}
