#![allow(dead_code)]
use ait_core::json_support::{JsonCodec, JsonValue};
use serde_json::Value;
use std::process::Output;

pub fn result(output: &Output) -> Value {
    result_bytes(&output.stdout, &output.stderr)
}

pub fn result_bytes(stdout: &[u8], stderr: &[u8]) -> Value {
    let text = std::str::from_utf8(stdout).expect("stdout must be UTF-8 JSON");
    assert!(text.ends_with('\n'), "missing final newline: {text:?}");
    assert_eq!(
        text.matches('\n').count(),
        1,
        "stdout must contain one compact document: {text}"
    );
    let value: Value = serde_json::from_str(text).expect("one JSON result");
    assert_eq!(value["contract"], "ait-cli-result/v2");
    assert!(value["command"].is_string() || value["command"].is_null());
    assert!(["ok", "blocked", "partial", "error"]
        .contains(&value["outcome"].as_str().expect("typed outcome")));
    assert!(value["data"].is_object());
    for key in value.as_object().unwrap().keys() {
        assert!(
            [
                "contract",
                "command",
                "outcome",
                "data",
                "error",
                "next_action"
            ]
            .contains(&key.as_str()),
            "unexpected envelope field {key}"
        );
    }
    if let Some(error) = value.get("error") {
        assert!(error["code"].is_string());
        assert!(error["message"].is_string());
        assert!(error.get("details").is_none_or(Value::is_object));
        assert_ne!(
            error["code"], "RESULT_PROJECTION_FAILED",
            "Native result adaptation failed: {error}"
        );
    }
    for line in std::str::from_utf8(stderr)
        .expect("UTF-8 events")
        .lines()
        .filter(|line| !line.is_empty())
    {
        let event: Value =
            serde_json::from_str(line).expect("stderr must contain structured events");
        assert_eq!(event["contract"], "ait-cli-event/v1");
        assert!(["info", "warning", "error"].contains(&event["level"].as_str().unwrap()));
        assert!(event["phase"].is_string());
        assert!(event["message"].is_string());
    }
    value
}

pub fn output_data(output: &Output) -> Value {
    result(output)["data"].clone()
}
pub fn data(value: Value) -> Value {
    if value["contract"] == "ait-cli-result/v2" {
        return value["data"]
            .as_object()
            .expect("current data object")
            .clone()
            .into();
    }
    assert!(!value["contract"]
        .as_str()
        .is_some_and(|contract| contract.starts_with("ait-cli-result/")));
    value
}

pub fn public_local_finish(native: &Value) -> Value {
    let mut public = native.clone();
    let Some(object) = public.as_object_mut() else {
        return public;
    };
    for (old, new) in [
        ("land_ordinal", "finish_ordinal"),
        ("landed_snapshot_id", "result_commit_id"),
        ("pre_land_target_snapshot_id", "pre_finish_target_commit_id"),
        ("target_line", "target_branch"),
        ("target_line_id", "target_branch_id"),
    ] {
        if let Some(mut value) = object.remove(old) {
            if new.ends_with("commit_id") {
                if let Some(id) = value.as_str() {
                    value = Value::String(public_id(id));
                }
            }
            assert!(object.insert(new.into(), value).is_none());
        }
    }
    public
}

pub fn messages(output: &Output) -> String {
    let result = result(output);
    let mut messages = Vec::new();
    if let Some(message) = result["error"]["message"].as_str() {
        messages.push(message.to_string());
    }
    for line in std::str::from_utf8(&output.stderr)
        .unwrap()
        .lines()
        .filter(|line| !line.is_empty())
    {
        let event: Value = serde_json::from_str(line).unwrap();
        messages.push(event["message"].as_str().unwrap().to_string());
    }
    messages.join("\n")
}

pub fn error_message<P: predicates::Predicate<str>>(
    expected: P,
) -> impl predicates::Predicate<[u8]> {
    predicates::function::function(move |stdout: &[u8]| {
        let result = result_bytes(stdout, b"");
        expected.eval(
            result["error"]["message"]
                .as_str()
                .expect("structured error message"),
        )
    })
}

pub fn data_field(
    pointer: &'static str,
    expected: impl Into<Value>,
) -> impl predicates::Predicate<[u8]> {
    let expected = expected.into();
    predicates::function::function(move |stdout: &[u8]| {
        result_bytes(stdout, b"")["data"].pointer(pointer) == Some(&expected)
    })
}

pub fn help_argument(long: &'static str, present: bool) -> impl predicates::Predicate<[u8]> {
    predicates::function::function(move |stdout: &[u8]| {
        let result = result_bytes(stdout, b"");
        assert_eq!(result["command"], "help");
        result["data"]["arguments"]
            .as_array()
            .unwrap()
            .iter()
            .any(|argument| argument["long"] == long)
            == present
    })
}

pub fn blame_hunk_at(blame: &Value, line: usize) -> &Value {
    blame["hunks"]
        .as_array()
        .expect("grouped blame hunks")
        .iter()
        .find(|hunk| {
            hunk["start_line"].as_u64().unwrap() <= line as u64
                && hunk["end_line"].as_u64().unwrap() >= line as u64
        })
        .expect("a native attribution hunk covers the selected line")
}

pub fn error_text(output: &Output) -> String {
    messages(output)
}
pub fn reply_error(reply: &JsonValue) -> String {
    streams_error(
        reply["stdout"].as_str().unwrap_or_default().as_bytes(),
        reply["stderr"].as_str().unwrap_or_default().as_bytes(),
    )
}

fn streams_error(stdout: &[u8], stderr: &[u8]) -> String {
    if let Ok(result) = JsonCodec::parse_slice_with_error_prefix(stdout, "CLI error") {
        if result["contract"] == "ait-cli-result/v2" {
            ait_cli::cli_result::read_diagnostics(stderr).unwrap();
            return result["error"]["message"]
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| result["data"].to_string());
        }
    }
    String::from_utf8_lossy(stderr).into_owned()
}

pub fn public_id(native: &str) -> String {
    ait_core::commit_identity::public_commit_id(native).into_owned()
}

pub fn native_id(public: &str) -> String {
    ait_core::commit_identity::native_commit_id(public).unwrap()
}

pub fn native_pin(public: &JsonValue) -> JsonValue {
    match ait_cli::cli_result::read_process_identity(public.to_string().as_bytes()).unwrap() {
        ait_core::workflow_expected_identity::WorkflowProcessExpectedIdentityInput::Package(pin) => {
            pin.to_value()
        }
        ait_core::workflow_expected_identity::WorkflowProcessExpectedIdentityInput::Patchset(pin) => {
            serde_json::to_value(pin).unwrap()
        }
        ait_core::workflow_expected_identity::WorkflowProcessExpectedIdentityInput::PackageBound(pin) => {
            pin.native_identity().to_value()
        }
        ait_core::workflow_expected_identity::WorkflowProcessExpectedIdentityInput::PatchsetBound(pin) => {
            serde_json::to_value(pin.native_identity()).unwrap()
        }
    }
}
