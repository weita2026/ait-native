//! Retained language-binding metadata, repository and usage SDK functions.
use crate::JsonInput;
use ait_core::{benchmark_usage, json_support::JsonValue};
use napi::{Error, Result};
use napi_derive::napi;

#[napi]
pub fn extract_codex_usage_jsonl(
    usage_jsonl_path: String,
    usage_scope: String,
) -> Result<JsonValue> {
    benchmark_usage::extract_codex_usage_jsonl(
        std::path::Path::new(&usage_jsonl_path),
        &usage_scope,
    )
    .map_err(Error::from_reason)
}
#[napi(object)]
#[derive(Default)]
pub struct UsageBundleOptions {
    pub usage_roles: Option<Vec<String>>,
    pub usage_scope: Option<String>,
}
#[napi]
pub fn extract_codex_usage_bundle_jsonl(
    usage_jsonl_paths: Vec<String>,
    options: Option<UsageBundleOptions>,
) -> Result<JsonValue> {
    let options = options.unwrap_or_default();
    benchmark_usage::extract_codex_usage_bundle_jsonl(
        &usage_jsonl_paths,
        options.usage_roles.as_deref(),
        options.usage_scope.as_deref().unwrap_or("total"),
    )
    .map_err(Error::from_reason)
}
#[napi]
pub fn project_repo_retire_runtime_blockers(payload: JsonInput) -> Result<JsonValue> {
    ait_core::server_repo_retire::project_repo_retire_runtime_blockers(&payload)
        .map_err(Error::from_reason)
}
#[napi]
pub fn language_binding_info() -> JsonValue {
    ait_cli::language_binding_info::language_binding_info_json()
}
