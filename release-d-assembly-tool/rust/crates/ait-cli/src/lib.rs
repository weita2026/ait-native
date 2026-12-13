#![recursion_limit = "256"]

extern crate self as ait_cli;

mod ci_guidance;
mod closeout_context;
mod main_app;

pub use main_app::{entry, entry_with_args};

#[cfg(test)]
#[path = "../../../test_text.rs"]
pub(crate) mod test_text;

#[cfg(test)]
#[path = "../../../test_support.rs"]
mod workspace_test_support;

#[cfg(test)]
#[path = "../tests/support/native_http.rs"]
mod test_http;

#[macro_export]
macro_rules! perfetto_range {
    ($name:literal) => {
        ait_core::perfetto_range!($name)
    };
}

#[cfg(test)]
mod actionable_messages;
pub mod agent_harness;
pub mod agent_teams;
pub mod aitk_surface;
pub mod auth_surface;
pub mod binding_binary_db;
pub mod binding_changes;
pub mod binding_external;
pub mod binding_git;
pub mod binding_maintenance;
pub mod binding_output;
pub mod binding_release;
pub mod binding_review;
pub mod binding_services;
pub mod binding_source_cache;
pub mod binding_team;
pub mod binding_worktrees;
pub mod blame_surface;
mod child_output;
pub mod cli_metadata_asset;
pub mod cli_registry;
pub mod cli_result;
mod cli_result_projection;
pub mod cli_schemas;
pub mod commit_identity;
pub mod commit_restore_surface;
pub mod config_surface;
pub mod doctor_surface;
pub(crate) mod external_readiness_gate;
pub mod external_surface;
pub(crate) mod filesystem_permissions;
mod import_workspace_bootstrap;
pub(crate) mod industry_profile;
pub(crate) mod industry_templates;
pub mod init_surface;
pub(crate) mod json_support;
pub mod language_binding_info;
pub mod patchset_ci_smoke;
pub(crate) mod plan_preferences;
pub mod post_finish_hooks;
pub mod primitives;
pub mod release_surface;
pub mod remote_head_recovery;
pub(crate) mod remote_repository;
pub mod remote_surface;
pub mod render;
pub mod repo_surface;
pub mod repository_retirement;
pub(crate) mod reviewer_identity;
pub(crate) mod role_templates;
pub mod runner_hint;
pub mod runtime;
pub use commit_restore_surface as snapshot_restore_surface;
pub mod tag_surface;
pub mod task_finish_contract;
pub(crate) mod task_worktree_layout;
pub mod team_remote;
pub(crate) mod team_template_resources;
pub mod workspace_lock;
mod workspace_path;

#[cfg(test)]
mod storage_boundary_tests;

/// Released Rust module path for Task closeout policy.
pub mod task_land_contract {
    pub use crate::task_finish_contract::*;
}
