//! Read the original native ID. A missing row never proves non-delivery.
use super::*;
use std::io::{BufRead, BufReader, Read};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum InputState {
    Queued,
    Promoted,
    Cancelled,
    Unknown,
}

impl OpenCodeHost {
    pub(crate) fn reconcile_input(
        &self,
        session: &str,
        id: &str,
    ) -> Result<InputState, SessionError> {
        if !id.starts_with("msg_") || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
            return Err(SessionError::InvalidTarget);
        }
        if self.pending(session, id)? {
            return Ok(InputState::Queued);
        }
        let path = format!("{}/message/{id}", session_path(session)?);
        let (status, value) = Service::json_response(self.service.response("GET", &path, None)?)?;
        if status == reqwest::StatusCode::NOT_FOUND && value["_tag"] == "MessageNotFoundError" {
            return self.input_lifecycle(session, id);
        }
        let message = Service::require_success(status, value)?;
        if message["data"]["id"] != id
            || !matches!(message["data"]["type"].as_str(), Some("user" | "synthetic"))
        {
            return Err(SessionError::IdentityMismatch);
        }
        Ok(InputState::Promoted)
    }
    fn input_lifecycle(&self, session: &str, id: &str) -> Result<InputState, SessionError> {
        // Omitting after includes sequence zero in the original aggregate.
        let path = format!("/api/experimental/session/{session}/log?follow=false");
        let response = self.service.response("GET", &path, None)?;
        if !response.status().is_success() {
            let (status, value) = Service::json_response(response)?;
            return Service::require_success(status, value).map(|_| InputState::Unknown);
        }
        if !response
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.starts_with("text/event-stream"))
        {
            return Err(unknown(
                "Native OpenCode lifecycle response is not an SSE log",
            ));
        }
        read_lifecycle(BufReader::new(response), session, id)
    }
}

fn read_lifecycle(
    mut reader: impl BufRead,
    session: &str,
    id: &str,
) -> Result<InputState, SessionError> {
    const FRAME_LIMIT: u64 = 8 * 1024 * 1024;
    const TOTAL_LIMIT: usize = 64 * 1024 * 1024;
    let mut data = String::new();
    let mut total = 0usize;
    let mut last_seq = None;
    let mut state = InputState::Unknown;
    loop {
        let mut line = String::new();
        let size = Read::by_ref(&mut reader)
            .take(FRAME_LIMIT + 1)
            .read_line(&mut line)
            .map_err(|_| {
                unknown("Native lifecycle log was interrupted; delivery remains unknown")
            })?;
        total = total.saturating_add(size);
        if size as u64 > FRAME_LIMIT || total > TOTAL_LIMIT {
            return Err(unknown(
                "Native lifecycle log exceeds its bounded read; delivery remains unknown",
            ));
        }
        if size == 0 || line.trim_end_matches(['\r', '\n']).is_empty() {
            if !data.is_empty() {
                let event =
                    crate::json_support::parse_value(&data, "Invalid native lifecycle event")
                        .map_err(unknown)?;
                data.clear();
                if event["type"] == "log.synced" {
                    if event["aggregateID"] != session
                        || last_seq
                            .is_some_and(|last| event["seq"].as_u64().is_none_or(|seq| seq < last))
                    {
                        return Err(SessionError::IdentityMismatch);
                    }
                    return Ok(state);
                }
                let seq = event["durable"]["seq"]
                    .as_u64()
                    .ok_or_else(|| unknown("Native lifecycle event has no sequence"))?;
                if event["durable"]["aggregateID"] != session
                    || event["data"]["sessionID"] != session
                    || event["durable"]["version"].as_u64().is_none_or(|v| v == 0)
                    || last_seq.is_some_and(|last| seq <= last)
                {
                    return Err(SessionError::IdentityMismatch);
                }
                last_seq = Some(seq);
                if event["data"]["inboxID"] == id {
                    if matches!(
                        event["type"].as_str(),
                        Some(
                            "session.inbox.delivered"
                                | "session.inbox.cancelled"
                                | "session.inbox.enqueued"
                        )
                    ) && event["durable"]["version"] != 1
                    {
                        return Err(unknown(
                            "Unsupported native inbox lifecycle version; delivery remains unknown",
                        ));
                    }
                    state = match event["type"].as_str() {
                        Some("session.inbox.delivered") => InputState::Promoted,
                        Some("session.inbox.cancelled") => InputState::Cancelled,
                        // A recorded admission with no current inbox/message row
                        // still does not establish the current outcome.
                        Some("session.inbox.enqueued") => InputState::Unknown,
                        _ => state,
                    };
                }
            }
            if size == 0 {
                return Err(unknown("Native lifecycle log ended without its captured watermark; delivery remains unknown"));
            }
        } else if let Some(value) = line.strip_prefix("data:") {
            if !data.is_empty() {
                data.push('\n');
            }
            data.push_str(
                value
                    .strip_prefix(' ')
                    .unwrap_or(value)
                    .trim_end_matches(['\r', '\n']),
            );
            if data.len() as u64 > FRAME_LIMIT {
                return Err(unknown("Native lifecycle event exceeds its bounded read"));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lifecycle_requires_original_session_id_and_a_complete_native_watermark() {
        let event = json!({"id":"evt_cancel","type":"session.inbox.cancelled","durable":{"aggregateID":"ses_a","seq":1,"version":1},"data":{"sessionID":"ses_a","inboxID":"msg_a"}});
        let synced = json!({"type":"log.synced","aggregateID":"ses_a","seq":1});
        let stream = format!("data: {event}\n\ndata: {synced}\n\n");
        assert_eq!(
            read_lifecycle(stream.as_bytes(), "ses_a", "msg_a").unwrap(),
            InputState::Cancelled
        );
        assert_eq!(
            read_lifecycle(stream.as_bytes(), "ses_a", "msg_other").unwrap(),
            InputState::Unknown
        );
        assert!(read_lifecycle(stream.as_bytes(), "ses_foreign", "msg_a").is_err());
        assert!(read_lifecycle(format!("data: {event}\n\n").as_bytes(), "ses_a", "msg_a").is_err());
        // A native watermark without retained payloads proves no outcome.
        assert_eq!(
            read_lifecycle(
                b"data: {\"type\":\"log.synced\",\"aggregateID\":\"ses_a\",\"seq\":2}\n\n"
                    .as_slice(),
                "ses_a",
                "msg_a"
            )
            .unwrap(),
            InputState::Unknown
        );
        let mut first = event.clone();
        first["durable"]["seq"] = json!(0);
        let zero = json!({"type":"log.synced","aggregateID":"ses_a","seq":0});
        assert_eq!(
            read_lifecycle(
                format!("data: {first}\n\ndata: {zero}\n\n").as_bytes(),
                "ses_a",
                "msg_a"
            )
            .unwrap(),
            InputState::Cancelled
        );
        // Other official session events use version2 in the same log.
        let unrelated = json!({"type":"session.tool.success","durable":{"aggregateID":"ses_a","seq":0,"version":2},"data":{"sessionID":"ses_a"}});
        assert_eq!(
            read_lifecycle(
                format!("data: {unrelated}\n\ndata: {event}\n\ndata: {synced}\n\n").as_bytes(),
                "ses_a",
                "msg_a"
            )
            .unwrap(),
            InputState::Cancelled
        );
        let mut unsupported = event.clone();
        unsupported["durable"]["version"] = json!(2);
        assert!(read_lifecycle(
            format!("data: {unsupported}\n\ndata: {synced}\n\n").as_bytes(),
            "ses_a",
            "msg_a"
        )
        .is_err());
    }
}
