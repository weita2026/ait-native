//! Native completion adaptation, without a command or argv executor.
use ait_cli::cli_result::{CliCompletion, NativeCliResult};
use ait_core::json_support::json;
use ait_core::json_support::JsonValue;
use napi_derive::napi;

#[napi]
pub fn cli_help(command_path: Vec<String>) -> JsonValue {
    encode(ait_cli::cli_result::cli_help(&command_path))
}

#[napi]
pub fn cli_version() -> JsonValue {
    encode(ait_cli::cli_result::cli_version())
}

#[napi(object)]
pub struct CliUsageFailureInput {
    pub kind: String,
    pub target_path: Vec<String>,
    pub message: String,
    pub argument: Option<String>,
    pub value: Option<String>,
    pub constraints: Option<crate::JsonInput>,
    pub corrected_invocation: Option<Vec<String>>,
}

#[napi]
pub fn cli_usage_error(failure: CliUsageFailureInput) -> JsonValue {
    encode(ait_cli::cli_result::cli_usage_error(
        ait_cli::cli_result::CliUsageFailure {
            kind: failure.kind,
            target_path: failure.target_path,
            message: failure.message,
            argument: failure.argument,
            value: failure.value,
            constraints: failure.constraints.map(|value| value.0),
            corrected_invocation: failure.corrected_invocation,
        },
    ))
}

pub(crate) trait IntoNativeCliResult {
    fn into_native_result(self) -> NativeCliResult;
}

impl IntoNativeCliResult for JsonValue {
    fn into_native_result(self) -> NativeCliResult {
        self.into()
    }
}

impl IntoNativeCliResult for crate::workflows::WorkflowOperationResult {
    fn into_native_result(self) -> NativeCliResult {
        NativeCliResult {
            data: self.payload,
            exit_code: u8::try_from(self.exit_code).expect("native exit fits in u8"),
        }
    }
}

pub(crate) fn complete<T: IntoNativeCliResult>(
    command: &str,
    operation: impl FnOnce() -> napi::Result<T>,
) -> JsonValue {
    encode(ait_cli::cli_result::complete_operation(command, || {
        operation()
            .map(IntoNativeCliResult::into_native_result)
            .map_err(|error| error.reason)
    }))
}

fn encode(completion: CliCompletion) -> JsonValue {
    json!({"result": completion.result, "exitCode": completion.exit_code})
}
