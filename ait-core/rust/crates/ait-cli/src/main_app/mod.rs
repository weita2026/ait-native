include!("imports.rs");
include!("cli_args.rs");
include!("dispatch.rs");
include!("external.rs");
include!("core_commands.rs");
include!("binary_db.rs");
include!("git.rs");
include!("repo_commands.rs");
include!("workflow.rs");
include!("workflow_services.rs");
include!("worktree.rs");
include!("task.rs");
include!("inventory_output.rs");
include!("change.rs");
include!("snapshot.rs");
include!("public_vocabulary.rs");
include!("public_worktree_vocabulary.rs");
include!("public_change_vocabulary.rs");
include!("stash.rs");
include!("tag.rs");
include!("patchset.rs");
include!("review.rs");
include!("attest_policy.rs");
include!("plan.rs");
include!("plan_services.rs");
include!("plan_output.rs");
include!("render_helpers.rs");

#[cfg(test)]
mod cli_binding_inventory;
pub(crate) mod cli_metadata;
pub(crate) fn cli_command_inventory() -> JsonValue {
    crate::cli_metadata_asset::packaged_inventory_ref()
        .expect("build-verified CLI metadata")
        .clone()
}
#[cfg(test)]
mod tests;

pub fn entry() -> std::process::ExitCode {
    std::process::ExitCode::from(entry_with_args(std::env::args_os().collect()))
}

pub fn entry_with_args(args: Vec<std::ffi::OsString>) -> u8 {
    exit_code_value(dispatch_with_args(args))
}
