//! Correlate an old empty creation fence with the bound caller's native rollout.
use super::project::AMBIGUOUS_ROOTS;
use ait_core::json_support::{json, JsonValue};
use chrono::{DateTime, TimeDelta, Utc};
use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::time::SystemTime;

const MAX_ROLLOUT_BYTES: u64 = 128 * 1024 * 1024;
const MAX_CALL_DURATION: TimeDelta = TimeDelta::seconds(30);

pub(super) fn confirms(
    path: &Path,
    caller: &str,
    root: &Path,
    agent: u32,
    role: u32,
    first_write: SystemTime,
    last_write: SystemTime,
) -> bool {
    let Ok(file) = std::fs::File::open(path) else {
        return false;
    };
    if !file
        .metadata()
        .is_ok_and(|m| m.is_file() && m.len() < MAX_ROLLOUT_BYTES)
    {
        return false;
    }
    let lines = BufReader::new(file.take(MAX_ROLLOUT_BYTES)).lines();
    let command = format!("ait team session ensure --agent {agent} --role {role}");
    correlate(
        lines,
        caller,
        root,
        &command,
        agent,
        first_write.into(),
        last_write.into(),
    )
    .unwrap_or(false)
}

fn correlate(
    mut lines: impl Iterator<Item = std::io::Result<String>>,
    caller: &str,
    root: &Path,
    command: &str,
    agent: u32,
    first_write: DateTime<Utc>,
    last_write: DateTime<Utc>,
) -> Option<bool> {
    let header = parse(&lines.next()?.ok()?)?;
    if header["type"] != "session_meta" || header["payload"]["id"] != caller {
        return None;
    }
    let root = json!(root);
    let earliest = last_write.checked_sub_signed(MAX_CALL_DURATION)?;
    let latest = first_write.checked_add_signed(MAX_CALL_DURATION)?;
    let mut turn = None;
    let mut matching_call = None;
    let mut confirmed = false;
    for line in lines {
        let line = line.ok()?;
        if !line.contains("\"turn_context\"") && !line.contains("\"custom_tool_call") {
            continue;
        }
        let entry = parse(&line)?;
        let payload = &entry["payload"];
        if entry["type"] == "turn_context" {
            turn = payload["turn_id"]
                .as_str()
                .filter(|_| payload["cwd"] == root)
                .map(str::to_owned);
            continue;
        }
        if entry["type"] != "response_item" {
            continue;
        }
        let Some(call_id) = payload["call_id"].as_str() else {
            continue;
        };
        let timestamp = DateTime::parse_from_rfc3339(entry["timestamp"].as_str()?)
            .ok()?
            .with_timezone(&Utc);
        if timestamp < earliest || timestamp > latest {
            continue;
        }
        match payload["type"].as_str() {
            Some("custom_tool_call")
                if timestamp <= first_write
                    && payload["status"] == "completed"
                    && turn.as_deref().is_some_and(|turn| {
                        payload["internal_chat_message_metadata_passthrough"]["turn_id"] == turn
                    })
                    && payload["name"] == "exec"
                    && payload["input"]
                        .as_str()
                        .is_some_and(|s| exact_exec(s, command)) =>
            {
                if matching_call
                    .replace((call_id.to_owned(), timestamp))
                    .is_some()
                {
                    return None;
                }
            }
            Some("custom_tool_call_output") => {
                let Some((expected, started)) = matching_call.as_ref() else {
                    continue;
                };
                if call_id == expected {
                    if confirmed
                        || timestamp < last_write
                        || timestamp - started > MAX_CALL_DURATION
                        || !rejected_before_start(payload, agent)
                    {
                        return None;
                    }
                    confirmed = true;
                }
            }
            _ => {}
        }
    }
    Some(confirmed)
}

fn parse(text: &str) -> Option<JsonValue> {
    crate::json_support::parse_value(text, "Invalid Codex rollout evidence").ok()
}

// Accept only a single direct invocation with tool-default shell and workspace.
// The optional store call only saves the returned object; it cannot alter it.
fn exact_exec(input: &str, command: &str) -> bool {
    let Some((options, tail)) = input
        .trim()
        .strip_prefix("const r=await tools.exec_command({cmd:")
        .and_then(|input| input.split_once("});"))
    else {
        return false;
    };
    let Some(options) = parse(&format!("{{\"cmd\":{options}}}")) else {
        return false;
    };
    let Some(fields) = options.as_object() else {
        return false;
    };
    if options["cmd"] != command
        || !fields.iter().all(|(key, value)| {
            key == "cmd"
                || (matches!(key.as_str(), "max_output_tokens" | "yield_time_ms")
                    && value.as_u64().is_some())
        })
    {
        return false;
    }
    tail == "text(r);"
        || tail
            .strip_prefix("store(\"")
            .and_then(|tail| tail.strip_suffix("\",r);text(r);"))
            .is_some_and(|key| {
                !key.is_empty() && key.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
            })
}

fn rejected_before_start(payload: &JsonValue, agent: u32) -> bool {
    let Some(parts) = payload["output"].as_array() else {
        return false;
    };
    let [header, result] = parts.as_slice() else {
        return false;
    };
    if header["type"] != "input_text"
        || result["type"] != "input_text"
        || !header["text"]
            .as_str()
            .is_some_and(|s| s.starts_with("Script completed\n"))
    {
        return false;
    }
    let Some(command) = result["text"].as_str().and_then(parse) else {
        return false;
    };
    let Some(output) = command["output"].as_str().and_then(parse) else {
        return false;
    };
    command["exit_code"] == 1
        && output["command"] == "team.session.ensure"
        && output["contract"] == "ait-cli-result/v2"
        && output["outcome"] == "blocked"
        && output["data"]
            == json!({"agent_index":agent,"detail":AMBIGUOUS_ROOTS,"status":"pending","work_started":false})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_the_exact_single_ensure_invocation() {
        let command = "ait team session ensure --agent 3 --role 8";
        let prefix = format!("const r=await tools.exec_command({{cmd:\"{command}\"");
        for (suffix, expected) in [
            ("});text(r);", true),
            ("});store(\"receipt_1\",r);text(r);", true),
            (",\"workdir\":\"/different\"});text(r);", false),
            ("});r.exit_code=1;text(r);", false),
            ("});store(\"receipt\",r);text(r);text(r);", false),
            ("});store(\"receipt\",other);text(r);", false),
        ] {
            assert_eq!(exact_exec(&format!("{prefix}{suffix}"), command), expected);
        }
        assert!(!exact_exec(
            &format!("{prefix});text(r);"),
            "ait team session ensure --agent 3 --role 9",
        ));
    }

    #[test]
    fn rejection_must_bracket_the_current_receipt_files() {
        let root = Path::new("/workspace");
        let agent = 3;
        let command = "ait team session ensure --agent 3 --role 8";
        let start = "2026-12-07T12:49:03.100Z";
        let finish = "2026-12-07T12:49:03.500Z";
        let rows = [
            json!({"type":"session_meta","payload":{"id":"bound"}}),
            json!({"type":"turn_context","payload":{"turn_id":"turn","cwd":root}}),
            json!({"timestamp":start,"type":"response_item","payload":{
                "type":"custom_tool_call","status":"completed","name":"exec","call_id":"call",
                "input":format!("const r=await tools.exec_command({{cmd:{command:?}}});text(r);"),
                "internal_chat_message_metadata_passthrough":{"turn_id":"turn"}
            }}),
            json!({"timestamp":finish,"type":"response_item","payload":{
                "type":"custom_tool_call_output","call_id":"call","output":[
                    {"type":"input_text","text":"Script completed\nOutput:\n"},
                    {"type":"input_text","text":json!({"exit_code":1,"output":json!({
                        "command":"team.session.ensure","contract":"ait-cli-result/v2","outcome":"blocked",
                        "data":{"agent_index":agent,"detail":AMBIGUOUS_ROOTS,"status":"pending",
                            "work_started":false}
                    }).to_string()}).to_string()}
                ]
            }}),
        ];
        for (first, last, expected) in [
            ("2026-12-07T12:49:03.200Z", "2026-12-07T12:49:03.400Z", true),
            (
                "2026-12-07T12:49:03.200Z",
                "2026-12-07T12:49:03.530Z",
                false,
            ),
            (
                "2026-12-07T12:49:03.050Z",
                "2026-12-07T12:49:03.400Z",
                false,
            ),
        ] {
            assert_eq!(
                correlate(
                    rows.iter().map(|row| Ok(row.to_string())),
                    "bound",
                    root,
                    command,
                    agent,
                    first.parse().unwrap(),
                    last.parse().unwrap(),
                )
                .unwrap_or(false),
                expected,
            );
        }
    }
}
