//! The process result and native completion boundary shared by AIT frontends.
//!
//! A completion carries process control separately from the single stdout value.
//! Native payloads are retained before any presentation or worktree cleanup.
use super::{CliCommandId, CliCompletion, CONTRACT_V2};
use crate::cli_registry::ExitPolicy;
use ait_core::json_support::{json, JsonMap, JsonValue};
use std::cell::RefCell;
use std::io::Write;

pub const RESULT_CONTRACT: &str = CONTRACT_V2;
pub const EVENT_CONTRACT: &str = "ait-cli-event/v1";
pub const USAGE_FAILURE_KINDS: &[&str] = &[
    "unknown_command",
    "unknown_option",
    "missing_argument",
    "invalid_value",
    "conflicting_arguments",
    "removed_output_option",
    "unavailable_frontend_operation",
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CliOutcome {
    Ok,
    Blocked,
    Partial,
    Error,
}

impl CliOutcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Blocked => "blocked",
            Self::Partial => "partial",
            Self::Error => "error",
        }
    }
}

impl CliCompletion {
    pub fn new(command: Option<&str>, outcome: CliOutcome, data: JsonValue, exit_code: u8) -> Self {
        if command.is_some_and(|command| CliCommandId::from_canonical(command).is_none()) {
            let mut completion = Self::failure(
                None,
                "cli.unregistered_command",
                "The requested operation has no registered CLI result policy.".into(),
                exit_code,
            );
            completion.result["data"]["native_result"] = data;
            completion.result["error"]["details"] = json!({"requested_command": command});
            return completion;
        }
        if !data.is_object() {
            let mut completion = Self::failure(
                command,
                "RESULT_PROJECTION_FAILED",
                "CLI result data must be an object; the native value is retained.".into(),
                exit_code,
            );
            completion.result["data"]["native_result"] = data;
            return completion;
        }
        Self {
            result: json!({"contract": CONTRACT_V2, "command": command, "outcome": outcome.as_str(), "data": data}),
            exit_code,
        }
    }

    pub fn failure(command: Option<&str>, code: &str, message: String, exit_code: u8) -> Self {
        Self {
            result: json!({"contract": CONTRACT_V2, "command": command, "outcome": "error",
                "data": {}, "error": {"code": code, "message": redact_text(&message)}}),
            exit_code,
        }
    }

    pub fn write_stdout(&self) -> Result<(), String> {
        let text = crate::json_support::encode_value(&self.result, "Failed to encode CLI result")?;
        let stdout = std::io::stdout();
        let mut writer = stdout.lock();
        writer
            .write_all(text.as_bytes())
            .and_then(|()| writer.write_all(b"\n"))
            .map_err(|error| format!("Failed to write CLI result: {error}"))
    }
}

/// A usage failure is syntax/control data; constructing it never enters a domain.
#[derive(Clone, Debug)]
pub struct CliUsageFailure {
    pub kind: String,
    pub target_path: Vec<String>,
    pub message: String,
    pub argument: Option<String>,
    pub value: Option<String>,
    pub constraints: Option<JsonValue>,
    pub corrected_invocation: Option<Vec<String>>,
}

impl CliUsageFailure {
    pub fn from_json(value: &JsonValue) -> Result<Self, String> {
        let object = value
            .as_object()
            .ok_or("Usage failure must be an object.")?;
        let text = |name: &str| -> Result<String, String> {
            object
                .get(name)
                .and_then(JsonValue::as_str)
                .map(str::to_string)
                .ok_or_else(|| format!("Usage failure {name} must be a string."))
        };
        let strings = |name: &str| -> Result<Option<Vec<String>>, String> {
            let Some(value) = object.get(name) else {
                return Ok(None);
            };
            let values = value
                .as_array()
                .ok_or_else(|| format!("Usage failure {name} must be an array."))?;
            values
                .iter()
                .map(|value| {
                    value
                        .as_str()
                        .map(str::to_string)
                        .ok_or_else(|| format!("Usage failure {name} must contain strings."))
                })
                .collect::<Result<Vec<_>, _>>()
                .map(Some)
        };
        let kind = text("kind")?;
        Ok(Self {
            kind,
            target_path: strings("target_path")?.ok_or("Usage failure target_path is required.")?,
            message: text("message")?,
            argument: object
                .get("argument")
                .map(|_| text("argument"))
                .transpose()?,
            value: object.get("value").map(|_| text("value")).transpose()?,
            constraints: object.get("constraints").cloned(),
            corrected_invocation: strings("corrected_invocation")?,
        })
    }
}

pub fn cli_usage_error(failure: CliUsageFailure) -> CliCompletion {
    if !USAGE_FAILURE_KINDS.contains(&failure.kind.as_str()) {
        let mut completion = CliCompletion::failure(
            None,
            "USAGE_ERROR",
            "Unknown native usage failure kind.".into(),
            2,
        );
        completion.result["data"]["operation_started"] = json!(false);
        return completion;
    }
    if failure.kind == "unavailable_frontend_operation"
        && !crate::cli_registry::descriptor(&failure.target_path.join("."))
            .is_some_and(|entry| entry.policy == ExitPolicy::ForwardChild)
    {
        let mut completion = CliCompletion::failure(
            None,
            "USAGE_ERROR",
            "The requested frontend refusal has no registered unavailable operation.".into(),
            2,
        );
        completion.result["data"]["operation_started"] = json!(false);
        return completion;
    }
    let (command, code) = match failure.kind.as_str() {
        "removed_output_option" => (None, "cli.removed_output_option"),
        "unavailable_frontend_operation" => (
            Some(failure.target_path.join(".")),
            "cli.unavailable_frontend_operation",
        ),
        _ => (None, "cli.invalid_usage"),
    };
    let mut completion = CliCompletion::failure(command.as_deref(), code, failure.message, 2);
    completion.result["data"]["operation_started"] = json!(false);
    let mut details = json!({"kind": failure.kind, "target_path": failure.target_path});
    for (name, value) in [
        (
            "argument",
            failure.argument.map(|value| json!(redact_text(&value))),
        ),
        (
            "value",
            failure.value.map(|value| json!(redact_text(&value))),
        ),
        ("constraints", failure.constraints.map(redact_diagnostic)),
        (
            "corrected_invocation",
            failure
                .corrected_invocation
                .map(|value| json!(redact_invocation(&value))),
        ),
    ] {
        if let Some(value) = value {
            details[name] = value;
        }
    }
    completion.result["error"]["details"] = details;
    completion
}

pub fn cli_help(command_path: &[String]) -> CliCompletion {
    crate::main_app::cli_metadata::help(command_path)
}

pub fn cli_version() -> CliCompletion {
    CliCompletion::new(
        Some("version"),
        CliOutcome::Ok,
        json!({"program": "ait", "version": env!("CARGO_PKG_VERSION")}),
        0,
    )
}

/// Read the current process wire contract. Historical readers stay bound to
/// their recorded contract instead of treating a version string as a schema.
pub fn read_result(stdout: &[u8]) -> Result<JsonValue, String> {
    if !stdout.ends_with(b"\n") || stdout.iter().filter(|byte| **byte == b'\n').count() != 1 {
        return Err("CLI stdout must contain one compact result and a final newline.".into());
    }
    let value = ait_core::json_support::JsonCodec::parse_slice_with_error_prefix(
        stdout,
        "Invalid CLI result",
    )?;
    let root = value.as_object().ok_or("CLI result must be an object.")?;
    if value["contract"] != RESULT_CONTRACT || !value["data"].is_object() {
        return Err("CLI result contract or data shape is invalid.".into());
    }
    if !root.contains_key("command")
        || !(value["command"].is_null()
            || value["command"]
                .as_str()
                .is_some_and(|command| CliCommandId::from_canonical(command).is_some()))
    {
        return Err("CLI result has no registered command identity.".into());
    }
    if !value["outcome"]
        .as_str()
        .is_some_and(|outcome| ["ok", "blocked", "partial", "error"].contains(&outcome))
    {
        return Err("CLI result outcome is invalid.".into());
    }
    if root.keys().any(|key| {
        ![
            "contract",
            "command",
            "outcome",
            "data",
            "error",
            "next_action",
        ]
        .contains(&key.as_str())
    }) {
        return Err("CLI result contains an unknown envelope field.".into());
    }
    if let Some(error) = root.get("error") {
        if !error.is_object()
            || !error["code"].is_string()
            || !error["message"].is_string()
            || error
                .get("details")
                .is_some_and(|details| !details.is_object())
        {
            return Err("CLI result error is invalid.".into());
        }
    }
    if let Some(action) = root.get("next_action") {
        if !action.is_object()
            || !action["code"].is_string()
            || ["command", "message"]
                .iter()
                .any(|key| action.get(*key).is_some_and(|value| !value.is_string()))
        {
            return Err("CLI result next action is invalid.".into());
        }
    }
    Ok(value)
}

pub fn read_diagnostics(stderr: &[u8]) -> Result<Vec<JsonValue>, String> {
    let text = std::str::from_utf8(stderr).map_err(|error| error.to_string())?;
    text.lines()
        .filter(|line| !line.is_empty())
        .map(|line| {
            let value = ait_core::json_support::JsonCodec::parse_value_with_error_prefix(
                line,
                "Invalid CLI diagnostic",
            )?;
            if value["contract"] != EVENT_CONTRACT
                || !value["phase"].is_string()
                || !value["message"].is_string()
                || !value["level"]
                    .as_str()
                    .is_some_and(|level| ["info", "warning", "error"].contains(&level))
                || !(value["command"].is_null() || value["command"].is_string())
                || value.get("command").is_none()
                || value
                    .get("details")
                    .is_some_and(|details| !details.is_object())
            {
                return Err("CLI diagnostic fields are invalid.".into());
            }
            Ok(value)
        })
        .collect()
}

#[derive(Default)]
pub(crate) struct Invocation {
    pub command: Option<String>,
    pub payload: Option<JsonValue>,
    pub completion: Option<CliCompletion>,
    pub native_exit_code: Option<u8>,
    pub requested_apply: Option<bool>,
    pub context: JsonMap<String, JsonValue>,
}

thread_local! {
    static INVOCATIONS: RefCell<Vec<Invocation>> = const { RefCell::new(Vec::new()) };
}

struct InvocationGuard;
impl Drop for InvocationGuard {
    fn drop(&mut self) {
        INVOCATIONS.with(|stack| {
            stack.borrow_mut().pop();
        });
    }
}

pub(crate) fn with_invocation<T>(operation: impl FnOnce() -> T) -> (T, Invocation) {
    INVOCATIONS.with(|stack| stack.borrow_mut().push(Invocation::default()));
    let guard = InvocationGuard;
    let value = ait_core::diagnostics::with_sink(
        std::sync::Arc::new(|event| {
            diagnostic(
                event.level,
                &event.phase,
                &event.message,
                event.details.clone(),
            )
        }),
        operation,
    );
    let invocation = INVOCATIONS.with(|stack| stack.borrow_mut().pop().unwrap());
    std::mem::forget(guard);
    (value, invocation)
}

pub(crate) fn set_command(command: &str) {
    let active = INVOCATIONS.with(|stack| {
        if let Some(invocation) = stack.borrow_mut().last_mut() {
            invocation.command = Some(command.to_string());
            true
        } else {
            false
        }
    });
    if !active {
        return;
    }
    let command = command.to_string();
    ait_core::diagnostics::replace_current_sink(std::sync::Arc::new(move |event| {
        diagnostic_for(
            Some(&command),
            event.level,
            &event.phase,
            &event.message,
            event.details.clone(),
        )
    }));
}

pub(crate) fn retain_completion(completion: CliCompletion) {
    INVOCATIONS.with(|stack| {
        if let Some(invocation) = stack.borrow_mut().last_mut() {
            invocation.completion = Some(completion);
        }
    });
}

pub(crate) fn finish_invocation(
    invocation: Invocation,
    operation: Result<u8, String>,
) -> CliCompletion {
    if let Some(completion) = invocation.completion {
        return completion;
    }
    let (exit_code, error) = match operation {
        Ok(exit_code) => (exit_code, None),
        Err(error) => (
            invocation
                .native_exit_code
                .unwrap_or_else(|| invocation.command.as_deref().map_or(1, native_error_exit)),
            Some(error),
        ),
    };
    complete_native_with_intent(
        invocation.command.as_deref(),
        invocation.payload,
        exit_code,
        error,
        invocation.requested_apply,
        invocation.context,
    )
}

pub struct NativeCliResult {
    pub data: JsonValue,
    pub exit_code: u8,
}

impl From<JsonValue> for NativeCliResult {
    fn from(data: JsonValue) -> Self {
        Self { data, exit_code: 0 }
    }
}

impl From<crate::binding_services::WorkflowOperationResult> for NativeCliResult {
    fn from(result: crate::binding_services::WorkflowOperationResult) -> Self {
        Self {
            data: result.payload,
            exit_code: result.exit_code,
        }
    }
}

/// Frontends call named operations; only Rust uses this closure adapter.
pub fn complete_operation(
    command: &str,
    operation: impl FnOnce() -> Result<NativeCliResult, String>,
) -> CliCompletion {
    if crate::cli_registry::descriptor(command).is_none() {
        return CliCompletion::failure(
            None,
            "cli.unregistered_command",
            "No registered native completion facade exists for this operation.".into(),
            2,
        );
    }
    let (operation, invocation) = with_invocation(|| {
        set_command(command);
        crate::closeout_context::with_cli_closeout(operation)
    });
    if let Some(completion) = invocation.completion {
        return completion;
    }
    match operation {
        Ok(native) => complete_native_with_intent(
            Some(command),
            Some(native.data),
            native.exit_code,
            None,
            invocation.requested_apply,
            invocation.context,
        ),
        Err(error) => complete_native_with_intent(
            Some(command),
            invocation.payload,
            invocation
                .native_exit_code
                .unwrap_or_else(|| native_error_exit(command)),
            Some(error),
            invocation.requested_apply,
            invocation.context,
        ),
    }
}

/// Retain control before constructing a language object or dropping authority.
pub fn retain_native_operation(payload: &JsonValue, exit_code: u8) -> bool {
    INVOCATIONS.with(|stack| {
        let mut stack = stack.borrow_mut();
        let Some(invocation) = stack.last_mut() else {
            return false;
        };
        invocation.payload = Some(payload.clone());
        invocation.native_exit_code = Some(exit_code);
        true
    })
}

pub fn retain_binding_payload(payload: &JsonValue) -> bool {
    INVOCATIONS.with(|stack| {
        let mut stack = stack.borrow_mut();
        let Some(invocation) = stack.last_mut() else {
            return false;
        };
        if invocation.native_exit_code.is_none() {
            invocation.payload = Some(payload.clone());
        }
        true
    })
}

pub fn complete_recorded_operation(
    command: &str,
    operation: impl FnOnce() -> Result<(), String>,
) -> CliCompletion {
    if crate::cli_registry::descriptor(command).is_none() {
        return CliCompletion::failure(
            None,
            "cli.unregistered_command",
            "No registered native completion facade exists for this operation.".into(),
            2,
        );
    }
    let (operation, invocation) = with_invocation(|| {
        set_command(command);
        crate::closeout_context::with_cli_closeout(operation)
    });
    let error = operation.err();
    let exit_code = invocation.native_exit_code.unwrap_or_else(|| {
        if error.is_some() {
            native_error_exit(command)
        } else {
            0
        }
    });
    complete_native_with_intent(
        Some(command),
        invocation.payload,
        exit_code,
        error,
        invocation.requested_apply,
        invocation.context,
    )
}

pub(crate) fn record_requested_apply(apply: bool) {
    INVOCATIONS.with(|stack| {
        if let Some(invocation) = stack.borrow_mut().last_mut() {
            invocation.requested_apply = Some(apply);
        }
    });
}

/// Called by the existing Plan request producer while its resolved authority
/// is still in scope. Nested Plan work does not replace an outer Task's context.
pub(crate) fn retain_plan_query_context(payload: &JsonValue) {
    INVOCATIONS.with(|stack| {
        let mut stack = stack.borrow_mut();
        let Some(invocation) = stack.last_mut() else {
            return;
        };
        if !matches!(
            invocation.command.as_deref(),
            Some("plan.list" | "plan.revisions")
        ) {
            return;
        }
        for key in ["scope", "repository_index", "repo_name", "remote"] {
            if let Some(value) = payload.get(key) {
                invocation.context.insert(key.to_string(), value.clone());
            }
        }
    });
}

fn native_error_exit(command: &str) -> u8 {
    crate::cli_registry::descriptor(command)
        .map_or(crate::render::DOMAIN_ERROR_EXIT_CODE, |entry| {
            entry.policy.error_exit()
        })
}

/// Adapt a known native operation's complete value, never an arbitrary wrapper.
pub fn complete_native(
    command: Option<&str>,
    payload: Option<JsonValue>,
    exit_code: u8,
    error: Option<String>,
) -> CliCompletion {
    complete_native_with_intent(command, payload, exit_code, error, None, JsonMap::new())
}

fn complete_native_with_intent(
    command: Option<&str>,
    payload: Option<JsonValue>,
    mut exit_code: u8,
    mut error: Option<String>,
    requested_apply: Option<bool>,
    context: JsonMap<String, JsonValue>,
) -> CliCompletion {
    let mut data = match payload {
        Some(JsonValue::Object(data)) => JsonValue::Object(data),
        Some(JsonValue::Array(items)) => {
            json!({"collection":{"shown":items.len(),"total":items.len(),"completeness":"complete"},"items":items})
        }
        Some(value) => {
            let mut completion = CliCompletion::failure(
                command,
                "RESULT_PROJECTION_FAILED",
                "The registered native producer returned an unexpected scalar result.".into(),
                exit_code,
            );
            completion.result["data"]["native_result"] = value;
            return completion;
        }
        None if error.is_some() => json!({}),
        None => {
            return CliCompletion::failure(
                command,
                "RESULT_PROJECTION_FAILED",
                "The operation completed without supplying its registered native result.".into(),
                exit_code,
            )
        }
    };
    for (key, value) in context {
        match data.get(&key) {
            Some(existing) if existing != &value => {
                let mut completion = CliCompletion::failure(
                    command,
                    "RESULT_PROJECTION_FAILED",
                    format!("Native result and retained request context disagree on {key}."),
                    exit_code,
                );
                completion.result["data"] = json!({"native_result":data,"retained_context":{key:value},"native_exit_code":exit_code});
                return completion;
            }
            Some(_) => {}
            None => {
                data[key] = value;
            }
        }
    }
    redact_result_metadata(&mut data);
    let data = if error.is_some() || !crate::cli_result_projection::adapts(command) {
        data
    } else {
        match crate::cli_result_projection::project(command, data.clone()) {
            Ok(projected) => projected,
            Err(message) => {
                let mut completion =
                    CliCompletion::failure(command, "RESULT_PROJECTION_FAILED", message, exit_code);
                completion.result["data"]["native_result"] = data;
                return completion;
            }
        }
    };
    if error.is_none() {
        match command {
            Some("plan.sync") => {
                error = crate::main_app::plan_sync_terminal_error(&data);
                if error.is_some() {
                    exit_code = 1;
                }
            }
            Some("config.set") => {
                error = crate::config_surface::team_setup_error(&data);
                if error.is_some() {
                    exit_code = 1;
                }
            }
            Some("task.finish") => {
                exit_code = crate::post_finish_hooks::task_finish_exit_code(&data);
            }
            Some("gc.validate") => match crate::binding_maintenance::gc_validate_exit_code(&data) {
                Ok(native_exit) => exit_code = native_exit,
                Err(native_error) => {
                    exit_code = 1;
                    error = Some(native_error);
                }
            },
            Some("worktree.sync") if data["ok"] == false => exit_code = 2,
            Some("task.abandon")
                if data["status"] == "abandoned"
                    && data["bound_worktree_cleanup"]["status"] == "failed" =>
            {
                error = data["bound_worktree_cleanup"]["error"]
                    .as_str()
                    .map(str::to_string);
                exit_code = 1;
            }
            _ => {}
        }
    }
    let outcome = classify(command, &data, error.is_some(), requested_apply, exit_code);
    if let Some(command) = command {
        if error.is_none() || data.as_object().is_some_and(|data| !data.is_empty()) {
            if let Err(message) = crate::cli_schemas::validate(command, &data) {
                let mut completion = CliCompletion::failure(
                    Some(command),
                    "RESULT_PROJECTION_FAILED",
                    message,
                    exit_code,
                );
                completion.result["data"] = json!({"native_result":data,"native_exit_code":exit_code,"native_outcome":outcome.as_str()});
                if let Some(error) = error {
                    completion.result["data"]["native_error"] = json!(redact_text(&error));
                }
                return completion;
            }
        }
    }
    let data = if let Some(operation) = command
        .and_then(CliCommandId::from_canonical)
        .filter(|_| !data.as_object().is_some_and(|object| object.is_empty()))
    {
        match super::project_owned_data(operation, &data) {
            Ok(public) => public,
            Err(message) => {
                let mut completion =
                    CliCompletion::failure(command, "RESULT_PROJECTION_FAILED", message, exit_code);
                completion.result["outcome"] = json!("partial");
                completion.result["data"]["native_result"] = data;
                return completion;
            }
        }
    } else {
        data
    };
    let mut completion = CliCompletion::new(command, outcome, data, exit_code);
    let result = &mut completion.result;
    let action = &result["data"]["next_action"];
    if let Some(code) = action["code"].as_str().filter(|code| *code != "done") {
        let mut next = json!({"code": code});
        if let Some(command) = action["command"].as_str() {
            next["command"] = json!(command);
        }
        if let Some(message) = action["message"]
            .as_str()
            .or_else(|| action["summary"].as_str())
        {
            next["message"] = json!(message);
        }
        result["next_action"] = next;
    }
    if let Some(message) = error {
        let native_error = result["data"]
            .get("error")
            .filter(|error| error.is_object());
        let code = native_error
            .and_then(|error| error["code"].as_str())
            .unwrap_or("NATIVE_OPERATION_FAILED");
        let mut error = json!({"code": code, "message": redact_text(&message)});
        if let Some(native_error) = native_error {
            error["details"] = redact_diagnostic(native_error.clone());
        }
        result["error"] = error;
    }
    completion
}

fn classify(
    command: Option<&str>,
    data: &JsonValue,
    has_error: bool,
    requested_apply: Option<bool>,
    exit_code: u8,
) -> CliOutcome {
    match command {
        Some("plan.sync")
            if data["status"] == "partial_success"
                || (data["status"] == "failed"
                    && ["results", "adoptions"].iter().any(|field| {
                        data[*field].as_array().is_some_and(|rows| !rows.is_empty())
                    })) =>
        {
            CliOutcome::Partial
        }
        Some("config.set") if has_error && data.get("team_bootstrap").is_some() => {
            CliOutcome::Partial
        }
        Some("task.finish" | "workflow.finish")
            if data["closeout_status"] == "partial"
                || data["apply_status"] == "partial"
                || (data["apply_status"] == "done"
                    && (data["bound_worktree_cleanup"]["status"] == "failed"
                        || data["repo_root_restore"]["status"] == "failed"
                        || matches!(
                            data[crate::post_finish_hooks::POST_FINISH_HOOKS_PAYLOAD_KEY]["status"]
                                .as_str(),
                            Some("failed" | "partial")
                        ))) =>
        {
            CliOutcome::Partial
        }
        Some("task.abandon")
            if data["status"] == "abandoned"
                && data["bound_worktree_cleanup"]["status"] == "failed" =>
        {
            CliOutcome::Partial
        }
        Some("workflow.ready") if data["apply_status"] == "partial" => CliOutcome::Partial,
        _ if has_error => CliOutcome::Error,
        Some("branch.merge")
            if matches!(data["status"].as_str(), Some("conflicted" | "conflicts")) =>
        {
            CliOutcome::Blocked
        }
        Some("commit.is-ancestor" | "commit.merge-base") => CliOutcome::Ok,
        Some("gc.validate") if data["needs_attention"] == true => CliOutcome::Error,
        Some("team.session.ensure" | "team.session.acknowledge" | "team.contacts") => {
            match data["status"].as_str() {
                Some("pending" | "activation_required") => CliOutcome::Blocked,
                Some("ok") if command == Some("team.contacts") => CliOutcome::Ok,
                Some("ready") if command != Some("team.contacts") => CliOutcome::Ok,
                _ => CliOutcome::Error,
            }
        }
        Some("workflow.ready" | "workflow.finish") if requested_apply == Some(false) => {
            CliOutcome::Ok
        }
        Some("workflow.ready" | "workflow.finish" | "task.finish" | "task.abandon") => {
            match super::lifecycle::outcome(data, exit_code) {
                "partial" => CliOutcome::Partial,
                "blocked" => CliOutcome::Blocked,
                _ => CliOutcome::Ok,
            }
        }
        Some("worktree.sync") if data["ok"] == false => {
            if data["synced_count"].as_u64().is_some_and(|count| count > 0) {
                CliOutcome::Partial
            } else if data["dry_run"] == true {
                CliOutcome::Blocked
            } else {
                CliOutcome::Error
            }
        }
        Some("external.doctor") if data["release_ready"] == false => CliOutcome::Blocked,
        _ => match command
            .and_then(crate::cli_registry::descriptor)
            .map(|entry| entry.policy)
        {
            Some(
                ExitPolicy::NativeResult
                | ExitPolicy::SnapshotQuery
                | ExitPolicy::PlanSync
                | ExitPolicy::ConfigSet
                | ExitPolicy::TaskFinish
                | ExitPolicy::TaskAbandon
                | ExitPolicy::Workflow
                | ExitPolicy::GcValidate
                | ExitPolicy::WorktreeSync
                | ExitPolicy::ExternalDoctor
                | ExitPolicy::Team,
            ) => CliOutcome::Ok,
            Some(ExitPolicy::ForwardChild) | None => CliOutcome::Error,
        },
    }
}

pub(crate) fn sensitive_option(name: &str) -> bool {
    let name = name.trim_start_matches('-').to_ascii_lowercase();
    ["token", "password", "secret", "authorization", "api-key"]
        .iter()
        .any(|part| name.contains(part))
}

pub(crate) fn redact_invocation(tokens: &[String]) -> Vec<String> {
    let mut secret_value = false;
    let mut options = true;
    tokens
        .iter()
        .map(|token| {
            if secret_value {
                secret_value = false;
                return "[REDACTED]".into();
            }
            if token == "--" {
                options = false;
            }
            let name = token.split('=').next().unwrap_or(token);
            if options && name.starts_with('-') && sensitive_option(name) {
                if token.contains('=') {
                    return format!("{name}=[REDACTED]");
                }
                secret_value = true;
            }
            redact_text(token)
        })
        .collect()
}

// Use the same option spellings for complete messages and streamed child logs.
pub(crate) const SECRET_TEXT_OPTIONS: &[&str] = &[
    "--token",
    "--access-token",
    "--refresh-token",
    "--password",
    "--secret",
    "--authorization",
    "--api-key",
];

/// Redact URL userinfo before placing an actionable native message on a wire.
pub fn redact_text(message: &str) -> String {
    let mut result = message.to_string();
    let mut offset = 0;
    while let Some(index) = result[offset..].find("://") {
        let start = offset + index + 3;
        let end = result[start..]
            .find(|c: char| c.is_whitespace() || matches!(c, '/' | '?' | '#' | '"' | '\''))
            .map(|length| start + length)
            .unwrap_or(result.len());
        if let Some(at) = result[start..end].rfind('@') {
            let end = start + at;
            result.replace_range(start..end, "[REDACTED]");
            offset = start + "[REDACTED]".len() + 1;
        } else {
            offset = end;
        }
    }
    for &option in SECRET_TEXT_OPTIONS {
        let mut offset = 0;
        while let Some(index) = result[offset..].to_ascii_lowercase().find(option) {
            let begin = offset + index;
            let option_end = begin + option.len();
            let boundary = begin == 0
                || result[..begin].chars().next_back().is_some_and(|value| {
                    value.is_whitespace() || matches!(value, '\'' | '"' | '`' | '(')
                });
            let after = result[option_end..].chars().next();
            if !boundary || !after.is_some_and(|value| value == '=' || value.is_whitespace()) {
                offset = option_end;
                continue;
            }
            let mut start = option_end;
            if after == Some('=') {
                start += 1;
            }
            while result[start..]
                .chars()
                .next()
                .is_some_and(char::is_whitespace)
            {
                start += result[start..].chars().next().unwrap().len_utf8();
            }
            if start == result.len() {
                break;
            }
            let quote = result[start..]
                .chars()
                .next()
                .filter(|value| matches!(value, '\'' | '"'));
            if quote.is_some() {
                start += 1;
            }
            let end = result[start..]
                .find(|value: char| {
                    quote.map_or(
                        value.is_whitespace() || matches!(value, '\'' | '"' | '`'),
                        |quote| value == quote,
                    )
                })
                .map_or(result.len(), |length| start + length);
            result.replace_range(start..end, "[REDACTED]");
            offset = start + "[REDACTED]".len();
        }
    }
    result
}

/// Diagnostic metadata contains paths, errors and command excerpts, never file
/// contents. Redact each leaf and known credential key before writing events.
fn redact_diagnostic(value: JsonValue) -> JsonValue {
    match value {
        JsonValue::String(value) => json!(redact_text(&value)),
        JsonValue::Array(values) => {
            JsonValue::Array(values.into_iter().map(redact_diagnostic).collect())
        }
        JsonValue::Object(values) => JsonValue::Object(
            values
                .into_iter()
                .map(|(key, value)| {
                    let value = if sensitive_option(&key) && value.is_string() {
                        json!("[REDACTED]")
                    } else {
                        redact_diagnostic(value)
                    };
                    (key, value)
                })
                .collect(),
        ),
        value => value,
    }
}

// Content/diff/template strings are domain data. Only declared metadata fields
// and diagnostic/error groups are redacted here.
fn redact_result_metadata(value: &mut JsonValue) {
    match value {
        JsonValue::Object(fields) => {
            for (key, value) in fields {
                if matches!(
                    key.as_str(),
                    "url"
                        | "base_url"
                        | "remote_url"
                        | "endpoint"
                        | "cd_command"
                        | "shell_command"
                        | "stdout_tail"
                        | "stderr_tail"
                        | "excerpt"
                ) {
                    if let Some(text) = value.as_str() {
                        *value = json!(redact_text(text));
                    }
                } else if value.is_string()
                    && matches!(
                        key.as_str(),
                        "password" | "access_token" | "refresh_token" | "authorization" | "api_key"
                    )
                {
                    *value = json!("[REDACTED]");
                } else if matches!(
                    key.as_str(),
                    "next_action" | "recommended_action" | "error" | "errors"
                ) {
                    *value = redact_diagnostic(value.clone());
                } else {
                    redact_result_metadata(value);
                }
            }
        }
        JsonValue::Array(values) => {
            for value in values {
                redact_result_metadata(value);
            }
        }
        _ => {}
    }
}

/// Retain the complete producer value, including partial results before errors.
pub(crate) fn retain_payload(value: &JsonValue) -> bool {
    INVOCATIONS.with(|stack| {
        let mut stack = stack.borrow_mut();
        let Some(invocation) = stack.last_mut() else {
            return false;
        };
        invocation.payload = Some(value.clone());
        true
    })
}

pub fn diagnostic(
    level: &str,
    phase: &str,
    message: &str,
    details: Option<JsonValue>,
) -> Result<(), String> {
    let command = INVOCATIONS.with(|stack| {
        stack
            .borrow()
            .last()
            .and_then(|invocation| invocation.command.clone())
    });
    diagnostic_for(command.as_deref(), level, phase, message, details)
}

pub(crate) fn diagnostic_for(
    command: Option<&str>,
    level: &str,
    phase: &str,
    message: &str,
    details: Option<JsonValue>,
) -> Result<(), String> {
    let value = diagnostic_value(command, level, phase, message, details);
    let text = crate::json_support::encode_value(&value, "Failed to encode CLI diagnostic")?;
    writeln!(std::io::stderr().lock(), "{text}").map_err(|error| error.to_string())
}

fn diagnostic_value(
    command: Option<&str>,
    level: &str,
    phase: &str,
    message: &str,
    details: Option<JsonValue>,
) -> JsonValue {
    let mut value = json!({"contract": EVENT_CONTRACT, "command": command, "level": level, "phase": phase, "message": redact_text(message)});
    if let Some(details) = details {
        value["details"] = redact_diagnostic(if details.is_object() {
            details
        } else {
            json!({"native_details":details})
        });
    }
    value
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn completion_keeps_process_control_outside_the_envelope() {
        let completion = CliCompletion::new(
            Some("commit.is-ancestor"),
            CliOutcome::Ok,
            json!({"is_ancestor": false, "older_snapshot_id": "SNP-A", "newer_snapshot_id": "SNP-B"}),
            1,
        );
        let value = completion.to_value();
        assert_eq!(value["exit_code"], 1);
        assert_eq!(value["result"]["outcome"], "ok");
        assert_eq!(value["result"]["data"]["is_ancestor"], false);
        assert!(value.get("exitCode").is_none());
        assert!(value["result"].get("exit_code").is_none());
    }

    #[test]
    fn nested_invocations_do_not_replace_outer_native_facts() {
        let (_, outer) = with_invocation(|| {
            set_command("task.finish");
            retain_payload(
                &json!({"contract": "native/v1", "ok": true, "payload": {"accepted": true}}),
            );
            let (_, inner) = with_invocation(|| {
                set_command("status");
                retain_payload(&json!({"head": "SNP-B"}));
            });
            assert_eq!(inner.command.as_deref(), Some("status"));
        });
        assert_eq!(outer.command.as_deref(), Some("task.finish"));
        assert_eq!(outer.payload.unwrap()["payload"]["accepted"], true);
    }

    #[test]
    fn completion_adapters_preserve_abandonment_before_cleanup_error() {
        let payload = json!({"task_id":"LCT-1","status":"abandoned","already_abandoned":false,"bound_worktree_cleanup":{"status":"failed","task_id":"LCT-1","error":"Explicit edit root remains caller-owned."}});
        let error = payload["bound_worktree_cleanup"]["error"]
            .as_str()
            .unwrap()
            .to_string();
        for completion in [
            complete_operation("task.abandon", || {
                assert!(retain_native_operation(&payload, 1));
                Err(error.clone())
            }),
            complete_recorded_operation("task.abandon", || {
                assert!(retain_native_operation(&payload, 1));
                Err(error.clone())
            }),
        ] {
            assert_eq!(completion.result["outcome"], "partial");
            assert_eq!(completion.exit_code, 1);
            assert_eq!(json!(completion.result["data"]), payload);
            assert_eq!(completion.result["error"]["message"], error);
        }
        assert!(!retain_native_operation(&payload, 1));
        let next = complete_operation("status", || {
            Ok(json!({"repo_name":"fixture","current_line":"main","workspace_dirty":false}).into())
        });
        assert_eq!(next.result["data"]["current_branch"], "main");
        assert!(next.result["data"].get("bound_worktree_cleanup").is_none());
    }

    #[test]
    fn post_apply_failures_keep_the_original_native_exit_and_acceptance() {
        for (native, outcome, exit) in [
            (
                json!({"apply_status":"done","closeout_status":"partial","land_id":"L-01"}),
                "partial",
                2,
            ),
            (
                json!({"apply_status":"done","land_id":"L-01","post_finish_hooks":{"status":"partial"}}),
                "partial",
                0,
            ),
            (
                json!({"apply_status":"done","land_id":"L-01","post_finish_hooks":{"status":"failed"}}),
                "partial",
                3,
            ),
            (
                json!({"apply_status":"done","land_id":"L-01","source_history":null,"source_history_error":"Original compliant seal unavailable."}),
                "ok",
                0,
            ),
        ] {
            let completion = complete_native(Some("task.finish"), Some(native.clone()), 0, None);
            assert_eq!(completion.result["outcome"], outcome);
            assert_eq!(completion.exit_code, exit);
            assert_eq!(json!(completion.result["data"]), native);
        }
    }

    #[test]
    fn invalid_constructor_data_is_retained_instead_of_silently_erased() {
        let completion = CliCompletion::new(Some("status"), CliOutcome::Ok, json!(false), 0);
        assert_eq!(completion.result["data"]["native_result"], false);
        assert_eq!(
            completion.result["error"]["code"],
            "RESULT_PROJECTION_FAILED"
        );
        assert_eq!(completion.exit_code, 0);
    }

    #[test]
    fn wire_metadata_redacts_credentials_without_rewriting_diff_content() {
        assert_eq!(redact_text("Read https://user:secret@example.test/api with --token 'private value' and --password=secret"),"Read https://[REDACTED]@example.test/api with --token '[REDACTED]' and --password=[REDACTED]");
        let content = "+let url = \"https://fixture:value@example.test\";";
        let mut data = json!({"url":"https://user:secret@example.test/api","files":[{"text":{"diff":content}}],"authorization":{"required":true,"granted":false},"mutation":{"credentials_loaded":false},"next_action":{"code":"read","command":"ait remote add origin https://user:secret@example.test"}});
        redact_result_metadata(&mut data);
        assert_eq!(data["url"], "https://[REDACTED]@example.test/api");
        assert_eq!(data["files"][0]["text"]["diff"], content);
        assert_eq!(
            data["authorization"],
            json!({"required":true,"granted":false})
        );
        assert_eq!(data["mutation"]["credentials_loaded"], false);
        let details = redact_diagnostic(
            json!({"authorization":{"required":true,"granted":false},"access_token":"private","token_count":0}),
        );
        assert_eq!(details["authorization"]["granted"], false);
        assert_eq!(details["token_count"], 0);
        assert_eq!(details["access_token"], "[REDACTED]");
        assert_eq!(
            data["next_action"]["command"],
            "ait remote add origin https://[REDACTED]@example.test"
        );
    }

    #[test]
    fn shared_completion_conformance_vectors_match_native_adaptation() {
        let inputs = [
            (
                "relation_false",
                "commit.is-ancestor",
                json!({"contract":"ait-snapshot-is-ancestor/v1","older_snapshot_id":"SNP-A","newer_snapshot_id":"SNP-B","is_ancestor":false,"distance":null}),
                1,
                None,
                "ok",
                1,
            ),
            (
                "relation_lookup_error",
                "commit.is-ancestor",
                json!({}),
                2,
                Some("Unknown Snapshot: SNP-MISSING"),
                "error",
                2,
            ),
            (
                "workflow_blocked",
                "workflow.ready",
                json!({"apply_status":"stopped","next_action":{"code":"wait_for_ci","summary":"CI is running."},"source_history":null,"source_history_error":"Original compliant binary packet seal is unavailable."}),
                0,
                None,
                "blocked",
                0,
            ),
            (
                "accepted_mapping_partial",
                "workflow.finish",
                json!({"apply_status":"partial","completion":{"outcome":"incomplete","expected_identity":{"repository_index":0,"package_hash":"sha256:seal","worker_job_index":0,"base_snapshot_id":"SNP-B","revision_snapshot_id":"SNP-R"},"patchset_id":"RCT-1/P-01","submission_id":"SUB-1","entries":[]},"source_history":null,"source_history_error":"Original compliant binary packet seal is unavailable."}),
                1,
                None,
                "partial",
                1,
            ),
            (
                "accepted_membership_unknown",
                "workflow.finish",
                json!({"apply_status":"done","completion":{"outcome":"confirmed","expected_identity":{"repository_index":0,"package_hash":"sha256:seal","worker_job_index":0,"base_snapshot_id":"SNP-B","revision_snapshot_id":"SNP-R"},"patchset_id":"RCT-1/P-01","submission_id":"SUB-1","entries":[]},"source_history":null,"source_history_error":"Original compliant binary packet seal is unavailable."}),
                0,
                None,
                "ok",
                0,
            ),
            (
                "accepted_receipt_without_packet_proof",
                "workflow.finish",
                // Representative values follow package_flow/tests/retry.rs::
                // native_acceptance_without_packet_never_uses_summary_or_reconstructs_a_job.
                // The source producer is still unaccepted; this vector tests
                // serialization and never asserts an actual packet/Job proof.
                json!({
                    "contract":"ait-agent-action/v1","task_id":"LCT-1","mode":"workflow_package",
                    "apply_status":"partial","closeout_status":"partial",
                    "next_action":{"code":"restore_publication_mappings","summary":"The mapped Remote Task has a proven native successful finish. Original packet identity, complete source mapping and cleanup are not established. Preserve that acceptance; do not prepare, rerun CI, apply again or infer missing Local mappings."},
                    "apply_stopped_reason":"The mapped Remote Task has a proven native successful finish. Original packet identity, complete source mapping and cleanup are not established. Preserve that acceptance; do not prepare, rerun CI, apply again or infer missing Local mappings.",
                    "package_identity_verified":false,"package_identity_error":"The original package hash and Job cannot be reconstructed from description text or a native result tuple.",
                    "expected_identity":null,"remote_task_id":"RT-0001","patchset_id":"RT-0001/P-01","submission_id":"RT-0001/L-01",
                    "native_expected_identity":{"repository_index":0,"patchset_id":"RT-0001/P-01","base_snapshot_id":"SNP-B","revision_snapshot_id":"SNP-R"},
                    "native_receipt":{"repository_index":0,"target_line_index":0,"task_id":"RT-0001","change_id":null,"change_ref":null,
                        "submission_id":"RT-0001/L-01","patchset_id":"RT-0001/P-01","status":"succeeded","target_line":"A","mode":"direct",
                        "base_snapshot_id":"SNP-B","revision_snapshot_id":"SNP-R","landed_snapshot_id":"SNP-R","pre_land_target_snapshot_id":"SNP-B",
                        "created_at":"2026-10-20T00:00:00Z","updated_at":"2026-10-20T00:00:00Z"},
                    "source_history":null,"source_history_error":"Original sealed source membership is unavailable from lawful retained evidence. Preserve proven acceptance and mappings; do not infer membership from summary JSON, endpoints or later heads."
                }),
                1,
                None,
                "partial",
                1,
            ),
            (
                "status_remote_worktree_target_unknown",
                "status",
                json!({"repo_name":"fixture","current_line":"feature/rt-0001","workspace_dirty":false,
                    "worktree_binding":{"worktree_name":"rt-0001","task_id":"RT-0001","change_id":null,"change_ref":null,"binding_source":"worktree","remote_name":"origin","repository_index":0},
                    "binding":{"target_line":"A","target_line_id":null,"base_snapshot_id":"SNP-B","fork_snapshot_id":"SNP-B","source_line":"feature/rt-0001","source_snapshot_id":"SNP-R","binding_source":"worktree"},
                    "target_binding_error":"Original remote target identity is unavailable from local worktree metadata; use the original Server seal or successful receipt. A Local Line ID cannot replace it."}),
                0,
                None,
                "ok",
                0,
            ),
            (
                "status_worktree_registration_unknown",
                "status",
                json!({"repo_name":"fixture","current_line":"feature/rt-0001","workspace_dirty":false,"worktree_binding":null,"worktree_binding_error":"Current worktree has no registered binding metadata"}),
                0,
                None,
                "ok",
                0,
            ),
            (
                "task_abandon_cleanup_failed",
                "task.abandon",
                json!({"task_id":"LCT-1","status":"abandoned","already_abandoned":false,"bound_worktree_cleanup":{"status":"failed","task_id":"LCT-1","error":"Explicit edit root remains caller-owned."},"next_action":{"code":"resume_task_abandon_cleanup","command":"ait task abandon LCT-1 --local","summary":"The Task is abandoned. Preserve its result and retry only owned-worktree cleanup after resolving the blocker."}}),
                1,
                None,
                "partial",
                1,
            ),
            (
                "task_abandon_cleanup_retry_failed",
                "task.abandon",
                json!({"task_id":"LCT-1","status":"abandoned","already_abandoned":true,"bound_worktree_cleanup":{"status":"failed","task_id":"LCT-1","error":"Explicit edit root remains caller-owned."},"next_action":{"code":"resume_task_abandon_cleanup","command":"ait task abandon LCT-1 --local","summary":"The Task is abandoned. Preserve its result and retry only owned-worktree cleanup after resolving the blocker."}}),
                1,
                None,
                "partial",
                1,
            ),
            (
                "finish_closeout_partial",
                "task.finish",
                json!({"apply_status":"done","closeout_status":"partial","land_id":"L-01","bound_worktree_cleanup":{"status":"failed","error":"Worktree is busy."}}),
                2,
                None,
                "partial",
                2,
            ),
            (
                "finish_hook_warning",
                "task.finish",
                json!({"apply_status":"done","land_id":"L-01","post_finish_hooks":{"status":"partial"}}),
                0,
                None,
                "partial",
                0,
            ),
            (
                "finish_hook_error",
                "task.finish",
                json!({"apply_status":"done","land_id":"L-01","post_finish_hooks":{"status":"failed"}}),
                0,
                None,
                "partial",
                3,
            ),
            (
                "plan_partial",
                "plan.sync",
                json!({"status":"partial_success","results":[{"plan_id":"LPR-1","plan_revision_id":"plan-revision:1","action":"updated"}],"error":{"code":"plan.artifact_unavailable","message":"Artifact is unavailable."}}),
                0,
                None,
                "partial",
                1,
            ),
            (
                "worktree_all_failed",
                "worktree.sync",
                json!({"target":"all","dry_run":false,"ok":false,"requested_count":1,"synced_count":0,"skipped_count":0,"error_count":1,"synced_rows":[],"skipped_rows":[],"error_rows":[{"name":"worker","error":"Worktree is detached."}]}),
                0,
                None,
                "error",
                2,
            ),
            (
                "worktree_some_synced",
                "worktree.sync",
                json!({"target":"all","dry_run":false,"ok":false,"requested_count":2,"synced_count":1,"skipped_count":0,"error_count":1,"synced_rows":[{"name":"worker-a"}],"skipped_rows":[],"error_rows":[{"name":"worker-b","error":"Worktree is detached."}]}),
                0,
                None,
                "partial",
                2,
            ),
        ];
        let mut vectors = Vec::new();
        for (id, command, payload, exit_code, error, outcome, expected_exit) in inputs {
            let completion = complete_native(
                Some(command),
                Some(payload.clone()),
                exit_code,
                error.map(str::to_string),
            );
            assert_eq!(completion.result["outcome"], outcome, "{id}");
            assert_eq!(completion.exit_code, expected_exit, "{id}");
            vectors.push(json!({"id":id,"kind":"native_completion","command":command,"native":{"data":payload,"exit_code":exit_code,"error":error},"completion":completion.to_value()}));
        }
        let failure=CliUsageFailure {
            kind:"removed_output_option".into(),target_path:vec!["task".into(),"start".into()],
            message:"AIT emits one compact JSON result. Remove the retired output option and invoke the command explicitly.".into(),
            argument:Some("--json".into()),value:None,constraints:None,
            corrected_invocation:Some(vec!["ait".into(),"task".into(),"start".into(),"--intent".into(),"Update the parser".into(),"--local".into()]),
        };
        let usage = json!({"kind":failure.kind,"target_path":failure.target_path,"message":failure.message,"argument":failure.argument,"corrected_invocation":failure.corrected_invocation});
        vectors.push(json!({"id":"removed_option_before_entry","kind":"usage","input":usage,"completion":cli_usage_error(failure).to_value()}));
        for (id, kind, target_path) in [
            (
                "unavailable_frontend_operation",
                "unavailable_frontend_operation",
                vec!["current-source-cache", "run-cli"],
            ),
            (
                "malformed_frontend_refusal",
                "unavailable_frontend_operation",
                vec!["unknown-operation"],
            ),
            ("unknown_usage_failure_kind", "not_a_usage_kind", vec![]),
        ] {
            let input = json!({"kind":kind,"target_path":target_path,"message":"Use the supported native operation.","corrected_invocation":["ait","status","--token","private-token"]});
            let failure = CliUsageFailure::from_json(&input);
            let completion = match failure {
                Ok(failure) => cli_usage_error(failure),
                Err(error) => CliCompletion::failure(None, "USAGE_ERROR", error, 2),
            };
            assert!(!completion.to_value().to_string().contains("private-token"));
            vectors.push(
                json!({"id":id,"kind":"usage","input":input,"completion":completion.to_value()}),
            );
        }
        let bootstrap_input = json!({"command":"status","message":"Unable to load native binding from https://user:secret@example.test/native.","exit_code":1});
        let mut bootstrap = CliCompletion::failure(
            Some("status"),
            "cli.native_binding_unavailable",
            bootstrap_input["message"].as_str().unwrap().into(),
            1,
        );
        bootstrap.result["data"]["operation_started"] = json!(false);
        vectors.push(json!({"id":"native_binding_unavailable_before_entry","kind":"bootstrap","input":bootstrap_input,"completion":bootstrap.to_value()}));
        let diagnostic_input = json!({"command":"workflow.ready","level":"warning","phase":"runner","message":"Read https://user:secret@example.test/log","details":{"stream":"stderr","excerpt":"Run --token private-token","bytes":24}});
        let event = diagnostic_value(
            Some("workflow.ready"),
            "warning",
            "runner",
            diagnostic_input["message"].as_str().unwrap(),
            Some(diagnostic_input["details"].clone()),
        );
        assert!(!event.to_string().contains("private-token"));
        let wire = crate::json_support::encode_value_pretty_with_newline(&event, "event").unwrap();
        assert!(
            read_diagnostics(wire.as_bytes()).is_err(),
            "Pretty JSON must not pass an NDJSON reader."
        );
        vectors.push(json!({"id":"redacted_runner_diagnostic","kind":"diagnostic","input":diagnostic_input,"event":event}));
        vectors
            .push(json!({"id":"version","kind":"version","completion":cli_version().to_value()}));
        for (id, path) in [
            ("root_help", vec![]),
            ("alias_commit_help", vec!["commit".to_string()]),
        ] {
            vectors.push(
                json!({"id":id,"kind":"help","input":path,"completion":cli_help(&path).to_value()}),
            );
        }
        let actual = json!({"schema":"ait.cli-result-conformance/v1","result_contract":RESULT_CONTRACT,"event_contract":EVENT_CONTRACT,"vectors":vectors});
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/cli_result_conformance.json");
        if std::env::var_os("AIT_UPDATE_CLI_CONFORMANCE").as_deref()
            == Some(std::ffi::OsStr::new("1"))
        {
            std::fs::write(
                path,
                crate::json_support::encode_value_pretty_with_newline(&actual, "CLI conformance")
                    .unwrap(),
            )
            .unwrap();
        } else {
            let expected = ait_core::json_support::JsonCodec::parse_slice_with_error_prefix(
                &std::fs::read(path).unwrap(),
                "CLI conformance",
            )
            .unwrap();
            assert_eq!(
                actual, expected,
                "Review and regenerate the shared frontend vectors."
            );
        }
    }
}
