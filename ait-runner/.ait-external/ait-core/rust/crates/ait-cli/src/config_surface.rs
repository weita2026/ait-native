use crate::agent_harness::converge_agent_workflow_harness;
use crate::json_support::{
    encode_value, encode_value_pretty_with_newline_error_string, parse_object_or_empty, parse_value,
};
use crate::plan_preferences::{normalize_language, normalize_style, PlanPreferences};
use crate::post_finish_hooks::{
    parse_post_finish_hooks, post_finish_hooks_from_config, post_finish_hooks_json, PostFinishHook,
    HOOKS_CONFIG_KEY, POST_FINISH_HOOKS_CONFIG_FIELD,
};
use crate::runtime::RepoRuntime;
use crate::task_worktree_layout::config_task_worktree_summary;
use ait_core::json_support::{json, JsonMap, JsonValue};
use ait_core::repo_state_json::{read_root_config_bytes, RootConfigLease};
use ait_core::server_operational::ServerRepositoryAuthorityConfig;
use std::env;
use std::fs;
use std::io::{Read, Seek, Write};
use std::path::Path;

const DEFAULT_PLAN_TASK_BINDING_MODE: &str = "required";
const DEFAULT_ID_NAMESPACE_PREFIX: &str = "";
const WORKFLOW_ID_FAMILIES: &[&str] = &[
    "T", "C", "P", "R", "S", "PS", "K", "PL", "PR", "SK", "HP", "AM", "AN", "AMU", "STH",
];
const RESERVED_WORKFLOW_TOKENS: &[&str] = &["AT", "LAND", "W"];
#[derive(Clone, Debug, Default)]
pub struct ConfigSetRequest {
    pub industry: Option<i64>,
    pub plan_language: Option<String>,
    pub plan_style: Option<String>,
    pub default_author_mode: Option<String>,
    pub default_model: Option<String>,
    pub task_review: Option<String>,
    pub task_worktree_alias_root: Option<String>,
    pub task_worktree_main_seed_ram_max_bytes: Option<i64>,
    pub agent_teams: Option<String>,
    pub agent_team_size: Option<i64>,
    pub id_namespace_prefix: Option<String>,
    pub sprint: Option<String>,
    pub user_name: Option<String>,
    pub user_email: Option<String>,
    pub post_finish_hooks: Option<String>,
}

impl ConfigSetRequest {
    pub fn updated_keys(&self) -> Vec<&'static str> {
        let mut keys = Vec::new();
        if self.industry.is_some() {
            keys.push("industry");
        }
        if self.agent_teams.is_some() {
            keys.push("agent-teams");
        }
        if self.plan_language.is_some() {
            keys.push("plan-language");
        }
        if self.plan_style.is_some() {
            keys.push("plan-style");
        }
        if self.agent_team_size.is_some() {
            keys.push("agent-team-size");
        }
        if self.sprint.is_some() {
            keys.push("sprint");
        }
        if self.default_author_mode.is_some() {
            keys.push("default-author-mode");
        }
        if self.default_model.is_some() {
            keys.push("default-model");
        }
        if self.task_review.is_some() {
            keys.push("task-review");
        }
        if self.task_worktree_alias_root.is_some() {
            keys.push("task-worktree-alias-root");
        }
        if self.task_worktree_main_seed_ram_max_bytes.is_some() {
            keys.push("task-worktree-main-seed-ram-max-bytes");
        }
        if self.id_namespace_prefix.is_some() {
            keys.push("id-namespace-prefix");
        }
        if self.user_name.is_some() {
            keys.push("user-name");
        }
        if self.user_email.is_some() {
            keys.push("user-email");
        }
        if self.post_finish_hooks.is_some() {
            keys.push("post-finish-hooks");
        }
        keys
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConfigUnsetKey {
    Industry,
    AgentTeamSize,
    PlanLanguage,
    PlanStyle,
    DefaultAuthorMode,
    DefaultModel,
    TaskReview,
    TaskWorktreeAliasRoot,
    TaskWorktreeMainSeedRamMaxBytes,
    IdNamespacePrefix,
    UserName,
    UserEmail,
    PostFinishHooks,
}

impl ConfigUnsetKey {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Industry => "industry",
            Self::AgentTeamSize => "agent-team-size",
            Self::PlanLanguage => "plan-language",
            Self::PlanStyle => "plan-style",
            Self::DefaultAuthorMode => "default-author-mode",
            Self::DefaultModel => "default-model",
            Self::TaskReview => "task-review",
            Self::TaskWorktreeAliasRoot => "task-worktree-alias-root",
            Self::TaskWorktreeMainSeedRamMaxBytes => "task-worktree-main-seed-ram-max-bytes",
            Self::IdNamespacePrefix => "id-namespace-prefix",
            Self::UserName => "user-name",
            Self::UserEmail => "user-email",
            Self::PostFinishHooks => "post-finish-hooks",
        }
    }
}

pub fn config_show(repo: &RepoRuntime) -> Result<JsonValue, String> {
    let plan_preferences = PlanPreferences::for_repo(repo)?;
    let repository_index = ServerRepositoryAuthorityConfig::from_config_object(&repo.config)?
        .map(|config| config.repository_index.get());
    let workflow_default_scope = workflow_default_scope_summary(repo);
    let worktree_name = repo
        .is_worktree()
        .then(|| config_text(repo, "worktree_name"))
        .flatten();
    let root_config = read_json_object(
        &repo
            .authoritative_repo_root()
            .join(".ait")
            .join("config.json"),
    );
    let active_root_worktree_name = root_config
        .get("worktree_name")
        .and_then(config_scalar_text);
    let mut payload = json!({
        "repo_root": repo.authoritative_repo_root().to_string_lossy().to_string(),
        "workspace_root": repo.workspace_root().to_string_lossy().to_string(),
        "is_worktree": repo.is_worktree(),
        "worktree_name": worktree_name,
        "active_root_worktree_name": active_root_worktree_name,
        "repo_name": repo.repo_name(),
        "plan_language": plan_preferences.language_summary(),
        "plan_style": plan_preferences.style_summary(),
        "repository_index": repository_index,
        "default_line": repo.default_line_name(),
        "current_line": repo.current_line_name()?,
        "default_remote": config_text(repo, "default_remote"),
        "policy_profile": config_text(repo, "policy_profile"),
        "default_author_mode": config_text(repo, "default_author_mode"),
        "default_model": config_text(repo, "default_model"),
        "detected_actor": detected_actor(),
        "user_name": config_text(repo, "user_name"),
        "user_email": config_text(repo, "user_email"),
        "effective_actor": effective_actor(repo),
        "effective_reviewer": effective_reviewer(repo),
        "effective_author_mode": repo.effective_author_mode(None),
        "effective_model": effective_model(repo),
        "task_review": task_review_summary(repo),
        "id_namespace_prefix": id_namespace_prefix_summary(repo),
        "agent_teams": crate::agent_teams::enabled(repo),
        "industry": crate::industry_profile::summary(repo)?,
        "workflow_default_scope": workflow_default_scope,
        "agent_runtime": agent_runtime_summary(repo),
        "task_worktree": config_task_worktree_summary(repo),
        "sprint": sprint_summary(repo),
        "plan_task_binding": plan_task_binding_summary(repo),
        "web_inbox_defaults": web_inbox_defaults_summary(repo),
        "hooks": hooks_summary(repo),
    });
    if crate::agent_teams::enabled(repo) {
        payload["agent_team"] = crate::agent_teams::directory(repo)
            .unwrap_or_else(|e| json!({"status":"pending","detail":e,"planned_seat_count":4}));
    }
    Ok(payload)
}

fn root_config_object(repo: &RepoRuntime) -> JsonMap<String, JsonValue> {
    read_json_object(
        &repo
            .authoritative_repo_root()
            .join(".ait")
            .join("config.json"),
    )
}

fn hooks_summary(repo: &RepoRuntime) -> JsonValue {
    let mut summary = match post_finish_hooks_from_config(&root_config_object(repo)) {
        Ok(hooks) => json!({
            "post_finish": post_finish_hooks_json(&hooks),
            "post_finish_count": hooks.len(),
            "source": if hooks.is_empty() { "unset" } else { "repo_config" },
        }),
        Err(error) => json!({
            "post_finish": [],
            "post_finish_count": 0,
            "source": "invalid",
            "error": error,
        }),
    };
    let pre_finish = match crate::post_finish_hooks::pre_finish_hooks_for_roots(
        &repo.workspace_root(),
        &repo.authoritative_repo_root(),
    ) {
        Ok(Some((path, hooks))) => json!({
            "pre_finish": post_finish_hooks_json(&hooks),
            "pre_finish_count": hooks.len(),
            "pre_finish_source": path.to_string_lossy().to_string(),
        }),
        Ok(None) => json!({
            "pre_finish": [],
            "pre_finish_count": 0,
            "pre_finish_source": "unset",
        }),
        Err(error) => json!({
            "pre_finish": [],
            "pre_finish_count": 0,
            "pre_finish_source": "invalid",
            "pre_finish_error": error,
        }),
    };
    if let (Some(target), Some(extra)) = (summary.as_object_mut(), pre_finish.as_object()) {
        for (key, value) in extra {
            target.insert(key.clone(), value.clone());
        }
    }
    summary
}

/// Hooks declared in the canonical repository config; a worktree runtime
/// resolves to the same root file.
pub fn post_finish_hooks_for_repo(repo: &RepoRuntime) -> Result<Vec<PostFinishHook>, String> {
    post_finish_hooks_from_config(&root_config_object(repo))
}

fn parse_post_finish_hooks_text(text: &str) -> Result<Vec<PostFinishHook>, String> {
    let value = parse_value(text, "--post-finish-hooks")?;
    parse_post_finish_hooks(&value)
}

pub fn config_set(repo: &RepoRuntime, request: &ConfigSetRequest) -> Result<JsonValue, String> {
    config_set_inner(repo, request).map(|(payload, _)| payload)
}

fn config_set_inner(
    repo: &RepoRuntime,
    request: &ConfigSetRequest,
) -> Result<(JsonValue, bool), String> {
    validate_config_set_request(request)?;
    let mut enable_transition = false;
    update_root_config(repo, |config| {
        let was_enabled = config.get("agent_teams").and_then(JsonValue::as_bool) == Some(true);
        // Validate every requested setting before deploying assets or enabling sessions.
        let mut next = config.clone();
        apply_config_set_updates(&mut next, request)?;
        PlanPreferences::from_config(&next)?;
        if let Some(id) = request.industry {
            crate::industry_profile::prepare(repo, id)?;
        }
        enable_transition =
            !was_enabled && next.get("agent_teams").and_then(JsonValue::as_bool) == Some(true);
        *config = next;
        Ok(())
    })?;
    Ok((complete_config_mutation(repo)?, enable_transition))
}

/// The native configure operation, including initial enabled-Team preparation.
pub fn config_set_with_team_bootstrap(
    repo: &RepoRuntime,
    request: &ConfigSetRequest,
) -> Result<JsonValue, String> {
    config_set_with_deployers(
        repo,
        request,
        crate::agent_teams::bootstrap,
        crate::agent_teams::deploy_industry_sessions,
    )
}

pub(crate) fn config_set_with_deployers(
    repo: &RepoRuntime,
    request: &ConfigSetRequest,
    mut bootstrap: impl FnMut(&RepoRuntime) -> JsonValue,
    mut deploy: impl FnMut(&RepoRuntime, &JsonValue) -> JsonValue,
) -> Result<JsonValue, String> {
    let (mut payload, enable_transition) = config_set_inner(repo, request)?;
    if enable_transition
        || (request.industry.is_none() && request.agent_teams.as_deref() == Some("enabled"))
    {
        let root_repo = RepoRuntime::discover_from_path(&repo.authoritative_repo_root())?;
        payload["team_bootstrap"] = bootstrap(&root_repo);
    }
    if request.industry.is_some() {
        let root_repo = RepoRuntime::discover_from_path(&repo.authoritative_repo_root())?;
        payload["industry_deployment"] = deploy(&root_repo, &payload["industry"]["starter_roles"]);
    }
    Ok(payload)
}

pub fn config_set_from_payload_with_team_bootstrap(
    repo: &RepoRuntime,
    payload: &JsonValue,
) -> Result<JsonValue, String> {
    config_set_with_team_bootstrap(repo, &parse_config_set_request(payload)?)
}

/// Report the existing post-save failure after the caller has rendered the payload.
pub fn team_setup_error(payload: &JsonValue) -> Option<String> {
    if payload
        .get("industry_deployment")
        .is_some_and(|value| value["status"] == "pending")
    {
        return Some("Configuration saved, but industry seats are pending; see industry_deployment for recovery details.".into());
    }
    let deployment = payload.get("team_bootstrap")?;
    (!matches!(deployment["status"].as_str(), Some("ready" | "activation_required" | "preserved")))
        .then(|| "Configuration saved, but team sessions are not ready; see team_bootstrap for recovery details.".to_string())
}

pub fn config_unset(repo: &RepoRuntime, key: ConfigUnsetKey) -> Result<JsonValue, String> {
    update_root_config(repo, |config| apply_config_unset(config, key))?;
    complete_config_mutation(repo)
}

fn complete_config_mutation(repo: &RepoRuntime) -> Result<JsonValue, String> {
    let refreshed = RepoRuntime::discover_from_path(&repo.root)?;
    let agent_harness = converge_agent_workflow_harness(&refreshed)?;
    let mut payload = config_show(&refreshed)?;
    payload
        .as_object_mut()
        .ok_or_else(|| "Config show payload must be an object.".to_string())?
        .insert("agent_harness".to_string(), agent_harness);
    Ok(payload)
}

pub fn config_set_from_payload(
    repo: &RepoRuntime,
    payload: &JsonValue,
) -> Result<JsonValue, String> {
    let request = parse_config_set_request(payload)?;
    config_set(repo, &request)
}

fn parse_config_set_request(payload: &JsonValue) -> Result<ConfigSetRequest, String> {
    let object = payload
        .as_object()
        .ok_or_else(|| "config set payload must decode to an object.".to_string())?;
    reject_unknown_config_set_fields(
        object,
        &[
            "industry",
            "plan_language",
            "plan_style",
            "default_author_mode",
            "default_model",
            "task_review",
            "task_worktree_alias_root",
            "task_worktree_main_seed_ram_max_bytes",
            "agent_teams",
            "id_namespace_prefix",
            "sprint",
            "user_name",
            "user_email",
            "post_finish_hooks",
        ],
    )?;
    Ok(ConfigSetRequest {
        industry: option_i64_field(object, "industry")?,
        plan_language: option_string_field(object, "plan_language")?,
        plan_style: option_string_field(object, "plan_style")?,
        default_author_mode: option_string_field(object, "default_author_mode")?,
        default_model: option_string_field(object, "default_model")?,
        task_review: option_string_field(object, "task_review")?,
        task_worktree_alias_root: option_string_field(object, "task_worktree_alias_root")?,
        task_worktree_main_seed_ram_max_bytes: option_i64_field(
            object,
            "task_worktree_main_seed_ram_max_bytes",
        )?,
        agent_teams: option_string_field(object, "agent_teams")?,
        agent_team_size: None,
        id_namespace_prefix: option_string_field(object, "id_namespace_prefix")?,
        sprint: option_string_field(object, "sprint")?,
        user_name: option_string_field(object, "user_name")?,
        user_email: option_string_field(object, "user_email")?,
        post_finish_hooks: match object.get("post_finish_hooks") {
            None | Some(JsonValue::Null) => None,
            Some(JsonValue::String(text)) => Some(text.clone()),
            Some(value) => Some(encode_value(value, "post_finish_hooks")?),
        },
    })
}

pub fn configuration_updated_keys(payload: &JsonValue) -> Result<Vec<&'static str>, String> {
    Ok(parse_config_set_request(payload)?.updated_keys())
}

pub fn config_unset_from_key(repo: &RepoRuntime, key: &str) -> Result<JsonValue, String> {
    config_unset(repo, config_unset_key(key)?)
}

pub fn config_unset_key(key: &str) -> Result<ConfigUnsetKey, String> {
    match key {
        "industry" => Ok(ConfigUnsetKey::Industry),
        "plan-language" => Ok(ConfigUnsetKey::PlanLanguage),
        "plan-style" => Ok(ConfigUnsetKey::PlanStyle),
        "default-author-mode" => Ok(ConfigUnsetKey::DefaultAuthorMode),
        "default-model" => Ok(ConfigUnsetKey::DefaultModel),
        "task-review" => Ok(ConfigUnsetKey::TaskReview),
        "task-worktree-alias-root" => Ok(ConfigUnsetKey::TaskWorktreeAliasRoot),
        "task-worktree-main-seed-ram-max-bytes" => {
            Ok(ConfigUnsetKey::TaskWorktreeMainSeedRamMaxBytes)
        }
        "id-namespace-prefix" => Ok(ConfigUnsetKey::IdNamespacePrefix),
        "user-name" => Ok(ConfigUnsetKey::UserName),
        "user-email" => Ok(ConfigUnsetKey::UserEmail),
        "post-finish-hooks" => Ok(ConfigUnsetKey::PostFinishHooks),
        _ => Err(format!("Unknown config unset key: {key}")),
    }
}

fn validate_config_set_request(request: &ConfigSetRequest) -> Result<(), String> {
    if let Some(id) = request.industry {
        crate::industry_profile::profile(id)?;
        if request.agent_teams.as_deref() == Some("disabled") {
            return Err(
                "An explicit industry selection enables Agent Teams; omit --agent-teams disabled"
                    .into(),
            );
        }
    }
    if request.agent_team_size.is_some() {
        return Err("Team size settings are retired; use --agent-teams enabled|disabled".into());
    }
    if request
        .agent_teams
        .as_deref()
        .is_some_and(|v| !matches!(v, "enabled" | "disabled"))
    {
        return Err("--agent-teams must be enabled or disabled".into());
    }
    if !request_has_updates(request) {
        return Err("No config updates specified".to_string());
    }
    if let Some(value) = request.plan_language.as_deref() {
        normalize_language(value)?;
    }
    if let Some(value) = request.plan_style.as_deref() {
        normalize_style(value)?;
    }
    if let Some(value) = request.default_author_mode.as_deref() {
        normalize_author_mode_value(value)?;
    }
    for (value, option_name) in [
        (request.default_model.as_deref(), "--default-model"),
        (
            request.task_worktree_alias_root.as_deref(),
            "--task-worktree-alias-root",
        ),
        (request.user_name.as_deref(), "--user-name"),
        (request.user_email.as_deref(), "--user-email"),
    ] {
        if let Some(value) = value {
            require_nonempty_config_text(value, option_name)?;
        }
    }
    if let Some(value) = request.task_review.as_deref() {
        normalize_task_review_mode(value)?;
    }
    if request
        .task_worktree_main_seed_ram_max_bytes
        .is_some_and(|value| value < 0)
    {
        return Err(
            "`--task-worktree-main-seed-ram-max-bytes` must be a non-negative integer.".to_string(),
        );
    }
    if let Some(value) = request.id_namespace_prefix.as_deref() {
        require_nonempty_config_text(value, "--id-namespace-prefix")?;
        normalize_id_namespace_prefix_value(value)?;
    }
    if let Some(value) = request.sprint.as_deref() {
        normalize_public_toggle_value(value, "--sprint")?;
    }
    if let Some(value) = request.post_finish_hooks.as_deref() {
        parse_post_finish_hooks_text(value)?;
    }
    Ok(())
}

fn request_has_updates(request: &ConfigSetRequest) -> bool {
    request.industry.is_some()
        || request.agent_teams.is_some()
        || request.plan_language.is_some()
        || request.plan_style.is_some()
        || request.default_author_mode.is_some()
        || request.default_model.is_some()
        || request.task_review.is_some()
        || request.task_worktree_alias_root.is_some()
        || request.task_worktree_main_seed_ram_max_bytes.is_some()
        || request.agent_team_size.is_some()
        || request.id_namespace_prefix.is_some()
        || request.sprint.is_some()
        || request.user_name.is_some()
        || request.user_email.is_some()
        || request.post_finish_hooks.is_some()
}

fn require_nonempty_config_text(value: &str, option_name: &str) -> Result<(), String> {
    if value.trim().is_empty() {
        return Err(format!(
            "`{option_name}` requires a non-empty value; use `ait config unset <KEY>` to remove an override."
        ));
    }
    Ok(())
}

fn reject_unknown_config_set_fields(
    object: &JsonMap<String, JsonValue>,
    allowed: &[&str],
) -> Result<(), String> {
    let mut unsupported = object
        .keys()
        .filter(|key| !allowed.contains(&key.as_str()))
        .cloned()
        .collect::<Vec<_>>();
    unsupported.sort();
    if unsupported.is_empty() {
        return Ok(());
    }
    Err(format!(
        "config set payload contains retired or unknown field(s): {}.",
        unsupported.join(", ")
    ))
}

fn apply_config_set_updates(
    config: &mut JsonMap<String, JsonValue>,
    request: &ConfigSetRequest,
) -> Result<(), String> {
    if let Some(id) = request.industry {
        config.insert("industry".into(), json!(id));
        config.insert("agent_teams".into(), json!(true));
    }
    if let Some(value) = request.agent_teams.as_deref() {
        config.insert("agent_teams".into(), json!(value == "enabled"));
        config.remove("agent_team_size");
        for key in [
            "workflow_default_scope",
            "task_default_scope",
            "change_default_scope",
        ] {
            config.insert(key.into(), json!("local"));
        }
    }
    if let Some(size) = request.agent_team_size {
        config.insert("agent_team_size".into(), json!(size));
    }
    if let Some(value) = request.plan_language.as_deref() {
        config.insert(
            "plan_language".to_string(),
            json!(normalize_language(value)?),
        );
    }
    if let Some(value) = request.plan_style.as_deref() {
        config.insert("plan_style".to_string(), json!(normalize_style(value)?));
    }
    if let Some(value) = request.default_author_mode.as_ref() {
        config.insert(
            "default_author_mode".to_string(),
            JsonValue::String(normalize_author_mode_value(value)?),
        );
    }

    if let Some(value) = request.default_model.as_ref() {
        config.insert(
            "default_model".to_string(),
            JsonValue::String(value.trim().to_string()),
        );
    }

    if let Some(value) = request.post_finish_hooks.as_deref() {
        let hooks = parse_post_finish_hooks_text(value)?;
        let mut hooks_config = config
            .get(HOOKS_CONFIG_KEY)
            .and_then(JsonValue::as_object)
            .cloned()
            .unwrap_or_default();
        hooks_config.insert(
            POST_FINISH_HOOKS_CONFIG_FIELD.to_string(),
            post_finish_hooks_json(&hooks),
        );
        config.insert(
            HOOKS_CONFIG_KEY.to_string(),
            JsonValue::Object(hooks_config),
        );
    }

    if let Some(value) = request.task_review.as_ref() {
        config.insert(
            "task_review".to_string(),
            JsonValue::Bool(normalize_task_review_mode(value)?),
        );
    }

    if request.task_worktree_alias_root.is_some()
        || request.task_worktree_main_seed_ram_max_bytes.is_some()
    {
        let mut task_worktree_config = task_worktree_config_for_mutation(config)?;
        if let Some(value) = request.task_worktree_alias_root.as_ref() {
            task_worktree_config.insert(
                "alias_root".to_string(),
                JsonValue::String(value.trim().to_string()),
            );
        }
        if let Some(value) = request.task_worktree_main_seed_ram_max_bytes {
            task_worktree_config.insert(
                "main_seed_ram_max_bytes".to_string(),
                JsonValue::Number(value.into()),
            );
        }
        config.insert(
            "task_worktree".to_string(),
            JsonValue::Object(task_worktree_config),
        );
    }

    if let Some(value) = request.sprint.as_ref() {
        let sprint = normalize_public_toggle_value(value, "--sprint")?;
        config.insert("sprint".to_string(), JsonValue::String(sprint.clone()));
        config.insert(
            "plan_task_binding".to_string(),
            json!({"mode": plan_task_binding_mode_for_sprint(&sprint)}),
        );
    }

    if let Some(value) = request.id_namespace_prefix.as_ref() {
        config.insert(
            "id_namespace_prefix".to_string(),
            JsonValue::String(normalize_id_namespace_prefix_value(value)?),
        );
    }

    if let Some(value) = request.user_name.as_ref() {
        config.insert(
            "user_name".to_string(),
            JsonValue::String(value.trim().to_string()),
        );
    }

    if let Some(value) = request.user_email.as_ref() {
        config.insert(
            "user_email".to_string(),
            JsonValue::String(value.trim().to_string()),
        );
    }
    Ok(())
}

fn apply_config_unset(
    config: &mut JsonMap<String, JsonValue>,
    key: ConfigUnsetKey,
) -> Result<(), String> {
    match key {
        ConfigUnsetKey::Industry => {
            config.remove("industry");
        }
        ConfigUnsetKey::AgentTeamSize => {
            config.remove("agent_team_size");
        }
        ConfigUnsetKey::PlanLanguage => {
            config.remove("plan_language");
        }
        ConfigUnsetKey::PlanStyle => {
            config.remove("plan_style");
        }
        ConfigUnsetKey::DefaultAuthorMode => {
            config.remove("default_author_mode");
        }
        ConfigUnsetKey::DefaultModel => {
            config.remove("default_model");
        }
        ConfigUnsetKey::TaskReview => {
            config.remove("task_review");
        }
        ConfigUnsetKey::PostFinishHooks => {
            let Some(hooks) = config
                .get(HOOKS_CONFIG_KEY)
                .and_then(JsonValue::as_object)
                .cloned()
            else {
                return Ok(());
            };
            let mut hooks = hooks;
            hooks.remove(POST_FINISH_HOOKS_CONFIG_FIELD);
            if hooks.is_empty() {
                config.remove(HOOKS_CONFIG_KEY);
            } else {
                config.insert(HOOKS_CONFIG_KEY.to_string(), JsonValue::Object(hooks));
            }
        }
        ConfigUnsetKey::TaskWorktreeAliasRoot | ConfigUnsetKey::TaskWorktreeMainSeedRamMaxBytes => {
            let Some(value) = config.get("task_worktree") else {
                return Ok(());
            };
            let mut task_worktree = value.as_object().cloned().ok_or_else(|| {
                "Cannot unset a task-worktree override because config.task_worktree is not an object."
                    .to_string()
            })?;
            let field = match key {
                ConfigUnsetKey::TaskWorktreeAliasRoot => "alias_root",
                ConfigUnsetKey::TaskWorktreeMainSeedRamMaxBytes => "main_seed_ram_max_bytes",
                _ => unreachable!(),
            };
            task_worktree.remove(field);
            if task_worktree.is_empty() {
                config.remove("task_worktree");
            } else {
                config.insert(
                    "task_worktree".to_string(),
                    JsonValue::Object(task_worktree),
                );
            }
        }
        ConfigUnsetKey::IdNamespacePrefix => {
            config.remove("id_namespace_prefix");
        }
        ConfigUnsetKey::UserName => {
            config.remove("user_name");
        }
        ConfigUnsetKey::UserEmail => {
            config.remove("user_email");
        }
    }
    Ok(())
}

fn task_worktree_config_for_mutation(
    config: &JsonMap<String, JsonValue>,
) -> Result<JsonMap<String, JsonValue>, String> {
    match config.get("task_worktree") {
        None => Ok(JsonMap::new()),
        Some(JsonValue::Object(value)) => Ok(value.clone()),
        Some(_) => Err(
            "Cannot update a task-worktree override because config.task_worktree is not an object."
                .to_string(),
        ),
    }
}

fn config_text(repo: &RepoRuntime, key: &str) -> Option<String> {
    repo.config.get(key).and_then(json_text)
}

fn json_text(value: &JsonValue) -> Option<String> {
    match value {
        JsonValue::String(text) => normalize_text(Some(text)),
        JsonValue::Number(number) => normalize_text(Some(&number.to_string())),
        JsonValue::Bool(flag) => normalize_text(Some(if *flag { "true" } else { "false" })),
        _ => None,
    }
}

fn normalize_text(value: Option<&str>) -> Option<String> {
    value.and_then(|raw| {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    })
}

fn normalize_author_mode_value(value: &str) -> Result<String, String> {
    match value {
        "human_only" | "human_with_ai_assist" | "ai_with_human_review"
        | "ai_only_experimental" => Ok(value.to_string()),
        _ => Err(
            "`--default-author-mode` must be exactly one of: human_only, human_with_ai_assist, ai_with_human_review, ai_only_experimental."
                .to_string(),
        ),
    }
}

fn normalize_toggle_mode(value: &str, option_name: &str) -> Result<String, String> {
    match normalize_text(Some(value))
        .unwrap_or_default()
        .to_lowercase()
        .as_str()
    {
        "on" | "true" | "yes" => Ok("on".to_string()),
        "off" | "false" | "no" => Ok("off".to_string()),
        _ => Err(format!("{option_name} must be `on` or `off`.")),
    }
}

fn normalize_public_toggle_value(value: &str, option_name: &str) -> Result<String, String> {
    match value {
        "on" | "off" => Ok(value.to_string()),
        _ => Err(format!("`{option_name}` must be exactly `on` or `off`.")),
    }
}

fn normalize_task_review_mode(value: &str) -> Result<bool, String> {
    match value {
        "required" => Ok(true),
        "automatic" => Ok(false),
        _ => Err("`--task-review` must be exactly `required` or `automatic`.".to_string()),
    }
}

fn normalize_stored_plan_task_binding_mode(value: &str) -> Result<String, String> {
    match normalize_text(Some(value))
        .unwrap_or_default()
        .to_lowercase()
        .as_str()
    {
        "off" | "advisory" | "strict" | "required" => Ok(value.trim().to_lowercase()),
        _ => Err(
            "Stored plan_task_binding.mode must be off, advisory, strict, or required.".to_string(),
        ),
    }
}

fn plan_task_binding_mode_for_sprint(sprint: &str) -> &'static str {
    if sprint == "on" {
        "required"
    } else {
        "off"
    }
}

fn normalize_id_namespace_prefix_value(value: &str) -> Result<String, String> {
    let text = value.trim().to_uppercase();
    if !text.is_empty() && !text.chars().all(|ch| ch.is_ascii_alphanumeric()) {
        return Err("id namespace prefix must contain only ASCII letters or digits".to_string());
    }
    for family in WORKFLOW_ID_FAMILIES {
        let token = if text.is_empty() {
            (*family).to_string()
        } else {
            format!("{text}{family}")
        };
        if RESERVED_WORKFLOW_TOKENS.contains(&token.as_str()) {
            return Err(format!(
                "id namespace prefix {text:?} collides with reserved workflow token {token:?}"
            ));
        }
    }
    Ok(text)
}

fn detected_actor() -> Option<String> {
    env::var(ait_core::environment_contract::names::AIT_NATIVE_ACTOR)
        .ok()
        .and_then(|value| normalize_text(Some(&value)))
}

fn effective_actor(repo: &RepoRuntime) -> Option<String> {
    detected_actor()
        .or_else(|| config_text(repo, "user_email"))
        .or_else(|| config_text(repo, "user_name"))
}

fn effective_reviewer(repo: &RepoRuntime) -> Option<String> {
    let user_name = config_text(repo, "user_name");
    let user_email = config_text(repo, "user_email");
    match (user_name, user_email) {
        (Some(name), Some(email)) => Some(format!("{name} <{email}>")),
        (None, Some(email)) => Some(email),
        (Some(name), None) => Some(name),
        (None, None) => detected_actor(),
    }
}

fn effective_model(repo: &RepoRuntime) -> Option<String> {
    config_text(repo, "default_model")
}

fn task_review_summary(repo: &RepoRuntime) -> JsonValue {
    let (value, source) = match configured_task_review(repo) {
        Some(true) => ("required", "repo_config"),
        Some(false) => ("automatic", "repo_config"),
        None => ("automatic", "built_in"),
    };
    json!({
        "value": value,
        "source": source,
        "automatic_reviewer": if value == "automatic" {
            config_text(repo, "user_name")
        } else {
            None
        },
    })
}

fn configured_task_review(repo: &RepoRuntime) -> Option<bool> {
    repo.config.get("task_review").and_then(JsonValue::as_bool)
}

fn configured_id_namespace_prefix(repo: &RepoRuntime) -> Option<String> {
    if !repo.config.contains_key("id_namespace_prefix") {
        return None;
    }
    match repo.config.get("id_namespace_prefix") {
        Some(JsonValue::String(text)) => normalize_id_namespace_prefix_value(text)
            .ok()
            .or_else(|| Some(DEFAULT_ID_NAMESPACE_PREFIX.to_string())),
        Some(value) => json_text(value)
            .map(|value| normalize_id_namespace_prefix_value(&value))
            .transpose()
            .ok()
            .flatten()
            .or_else(|| Some(DEFAULT_ID_NAMESPACE_PREFIX.to_string())),
        None => None,
    }
}

fn id_namespace_prefix_summary(repo: &RepoRuntime) -> JsonValue {
    match configured_id_namespace_prefix(repo) {
        Some(value) => json!({"value": value, "source": "repo_config"}),
        None => json!({"value": DEFAULT_ID_NAMESPACE_PREFIX, "source": "default"}),
    }
}

fn sprint_mode_override(repo: &RepoRuntime) -> Option<(String, &'static str)> {
    config_text(repo, "sprint")
        .and_then(|v| normalize_toggle_mode(&v, "sprint").ok())
        .map(|v| (v, "repo_config"))
}
fn workflow_default_scope_summary(_repo: &RepoRuntime) -> JsonValue {
    json!({"workflow":{"value":"local","source":"core_route"},"task":{"value":"local","source":"core_route"},"change":{"value":"local","source":"core_route"}})
}

fn plan_task_binding_summary(repo: &RepoRuntime) -> JsonValue {
    if let Some((sprint, source)) = sprint_mode_override(repo) {
        return json!({
            "mode": plan_task_binding_mode_for_sprint(&sprint),
            "source": source,
        });
    }
    match configured_plan_task_binding_mode(repo) {
        Some(mode) => json!({"mode": mode, "source": "repo_config"}),
        None => json!({"mode": DEFAULT_PLAN_TASK_BINDING_MODE, "source": "staged_default"}),
    }
}

fn configured_plan_task_binding_mode(repo: &RepoRuntime) -> Option<String> {
    match repo.config.get("plan_task_binding") {
        Some(JsonValue::Object(map)) => map
            .get("mode")
            .and_then(json_text)
            .and_then(|value| normalize_stored_plan_task_binding_mode(&value).ok()),
        _ => None,
    }
}

fn sprint_summary(repo: &RepoRuntime) -> JsonValue {
    if let Some((sprint, source)) = sprint_mode_override(repo) {
        let binding_mode = plan_task_binding_mode_for_sprint(&sprint);
        let enabled = sprint == "on";
        return json!({
            "value": sprint,
            "enabled": enabled,
            "source": source,
            "plan_task_binding_mode": binding_mode,
        });
    }
    let binding = configured_plan_task_binding_mode(repo);
    let binding_mode = binding
        .as_deref()
        .unwrap_or(DEFAULT_PLAN_TASK_BINDING_MODE)
        .to_string();
    let enabled = binding_mode == "required";
    json!({
        "value": if enabled { "on" } else { "off" },
        "enabled": enabled,
        "source": if binding.is_some() { "plan_task_binding" } else { "staged_default" },
        "plan_task_binding_mode": binding_mode,
    })
}

fn web_inbox_defaults_summary(repo: &RepoRuntime) -> JsonValue {
    let Some(JsonValue::Object(map)) = repo.config.get("web_inbox_defaults") else {
        return json!({
            "repo": JsonValue::Null,
            "author_class": JsonValue::Null,
            "author_mode": JsonValue::Null,
            "tests": JsonValue::Null,
        });
    };
    json!({
        "repo": map.get("repo").and_then(json_text),
        "author_class": map.get("author_class").and_then(json_text),
        "author_mode": map.get("author_mode").and_then(json_text),
        "tests": map.get("tests").and_then(json_text),
    })
}

fn agent_runtime_summary(repo: &RepoRuntime) -> JsonValue {
    json!({"mode":"local","agent_teams":crate::agent_teams::enabled(repo),"repo_root":repo.root,"repo_name":repo.repo_name(),"remote_name":null,"server_url":null})
}

fn option_string_field(
    object: &JsonMap<String, JsonValue>,
    key: &str,
) -> Result<Option<String>, String> {
    match object.get(key) {
        None => Ok(None),
        Some(JsonValue::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(format!(
            "config set payload field `{key}` must be a string."
        )),
    }
}

fn config_scalar_text(value: &JsonValue) -> Option<String> {
    match value {
        JsonValue::String(text) => normalize_text(Some(text)),
        JsonValue::Number(number) => Some(number.to_string()),
        JsonValue::Bool(flag) => Some(flag.to_string()),
        _ => None,
    }
}

fn option_i64_field(object: &JsonMap<String, JsonValue>, key: &str) -> Result<Option<i64>, String> {
    match object.get(key) {
        None => Ok(None),
        Some(JsonValue::Number(value)) => value
            .as_i64()
            .map(Some)
            .ok_or_else(|| format!("config set payload field `{key}` must be an integer.")),
        Some(_) => Err(format!(
            "config set payload field `{key}` must be an integer."
        )),
    }
}

fn read_json_object(path: &Path) -> JsonMap<String, JsonValue> {
    let Ok(content) = read_root_config_bytes(path).and_then(|bytes| {
        String::from_utf8(bytes)
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))
    }) else {
        return JsonMap::new();
    };
    parse_object_or_empty(&content)
}

fn write_json_pretty(file: &mut fs::File, payload: &JsonValue) -> Result<(), String> {
    let encoded = encode_value_pretty_with_newline_error_string(payload)?;
    file.rewind().map_err(|err| err.to_string())?;
    file.write_all(encoded.as_bytes())
        .map_err(|err| err.to_string())?;
    file.set_len(encoded.len() as u64)
        .map_err(|err| err.to_string())?;
    file.flush().map_err(|err| err.to_string())
}

/// Coordinate config writes with team provisioning without touching Agent storage.
/// Provisioning uses an exclusive lease; read-only cleanup can hold a shared lease.
/// Mutations also require exclusive access and preserve this inode.
pub(crate) fn lock_root_config(
    repo: &RepoRuntime,
    exclusive: bool,
) -> Result<RootConfigLease, String> {
    RootConfigLease::try_acquire(
        &repo.authoritative_repo_root().join(".ait/config.json"),
        exclusive,
        false,
    )
}

/// An explicit exclusive writer capability for an operation that must keep
/// provisioning excluded before publishing its final configuration update.
/// Ordinary nested mutation still acquires its own lease and returns Busy.
pub(crate) struct RootConfigMutation(RootConfigLease);

pub(crate) fn begin_root_config_mutation(repo: &RepoRuntime) -> Result<RootConfigMutation, String> {
    RootConfigLease::try_acquire(
        &repo.authoritative_repo_root().join(".ait/config.json"),
        true,
        true,
    )
    .map(RootConfigMutation)
}

pub(crate) fn begin_local_finish_cleanup_mutation(
    repo: &RepoRuntime,
) -> Result<RootConfigMutation, String> {
    RootConfigLease::acquire_mutation_waiting_for_readers(
        &repo.authoritative_repo_root().join(".ait/config.json"),
        std::time::Duration::from_secs(5),
    )
    .map(RootConfigMutation)
}

impl RootConfigMutation {
    pub(crate) fn update(
        &mut self,
        updater: impl FnOnce(&mut JsonMap<String, JsonValue>) -> Result<(), String>,
    ) -> Result<(), String> {
        update_root_config_on_lease(&self.0, true, updater)
    }
}

fn update_root_config(
    repo: &RepoRuntime,
    updater: impl FnOnce(&mut JsonMap<String, JsonValue>) -> Result<(), String>,
) -> Result<(), String> {
    update_root_config_with_parser(repo, false, updater)
}

pub(crate) fn update_root_config_strict(
    repo: &RepoRuntime,
    updater: impl FnOnce(&mut JsonMap<String, JsonValue>) -> Result<(), String>,
) -> Result<(), String> {
    let lease = RootConfigLease::acquire_mutation(
        &repo.authoritative_repo_root().join(".ait/config.json"),
    )?;
    update_root_config_on_lease(&lease, true, updater)
}

fn update_root_config_with_parser(
    repo: &RepoRuntime,
    strict: bool,
    updater: impl FnOnce(&mut JsonMap<String, JsonValue>) -> Result<(), String>,
) -> Result<(), String> {
    let mutation = begin_root_config_mutation(repo)?;
    update_root_config_on_lease(&mutation.0, strict, updater)
}

fn update_root_config_on_lease(
    lease: &RootConfigLease,
    strict: bool,
    updater: impl FnOnce(&mut JsonMap<String, JsonValue>) -> Result<(), String>,
) -> Result<(), String> {
    // Windows byte-range locks apply to other handles in this process too.
    // Keep both the read and rewrite on the exclusive lock's owning handle.
    let content = lease.with_file(|file| {
        file.rewind().map_err(|err| err.to_string())?;
        let mut content = String::new();
        file.read_to_string(&mut content)
            .map_err(|err| err.to_string())?;
        Ok::<_, String>(content)
    })?;
    let mut config = if strict {
        parse_value(&content, "repository config")?
            .as_object()
            .cloned()
            .ok_or("Repository config must be a JSON object")?
    } else {
        parse_object_or_empty(&content)
    };
    updater(&mut config)?;
    PlanPreferences::from_config(&config)?;
    lease.with_file(|file| write_json_pretty(file, &JsonValue::Object(config)))
}

#[cfg(test)]
mod tests;
