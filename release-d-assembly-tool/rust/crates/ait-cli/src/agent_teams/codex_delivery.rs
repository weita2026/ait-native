//! Read-only delivery actions for bound Codex contacts.
use super::{claude_desktop::uuid_shaped, ContactsCaller};
use ait_core::json_support::{json, JsonValue};

const MESSAGE: &str = "<message>";

pub(super) fn project_contacts(members: &mut [JsonValue], caller: &ContactsCaller) {
    for member in members {
        let Some(thread) = member["session_id"]
            .as_str()
            .filter(|id| member["provider"] == "codex" && uuid_shaped(id))
        else {
            continue;
        };
        let delivery = match caller {
            ContactsCaller::Codex(own) if own.eq_ignore_ascii_case(thread) => continue,
            ContactsCaller::Codex(_) => json!({
                "route": "codex_app_send_message",
                "tool": "mcp__codex_app__send_message_to_thread",
                "arguments": {"threadId": thread, "prompt": MESSAGE},
                "placeholder": MESSAGE,
            }),
            ContactsCaller::Claude(_)
            | ContactsCaller::OpenCode(_)
            | ContactsCaller::Gemini { .. } => {
                json!({
                    "route": "codex_cli_queue",
                    "argv": ["codex", "queue", "--thread", thread, "--message", MESSAGE],
                    "placeholder": MESSAGE,
                })
            }
            ContactsCaller::Other => continue,
        };
        member["delivery"] = delivery;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_teams::contacts_caller;

    const OWN: &str = "123e4567-e89b-42d3-a456-426614174000";
    const RECIPIENT: &str = "ABCD1234-3C27-434B-829F-DB40C45E3BB2";
    const DESKTOP: &str = "local_aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";

    fn member(provider: &str, session_id: &str) -> JsonValue {
        json!({"provider": provider, "session_id": session_id, "name": "Shared title",
            "host_status": "notLoaded", "availability": "unknown", "role_state": "active"})
    }

    #[test]
    fn claude_gets_queue_argv_with_the_exact_uuid_and_one_literal_message_slot() {
        let original = member("codex", RECIPIENT);
        let mut members = [original.clone()];
        let caller = contacts_caller(|key| match key {
            "CODEX_THREAD_ID" => Some(String::new()),
            "CLAUDE_CODE_HOST_SESSION_ID" => Some(DESKTOP.into()),
            _ => None,
        });
        project_contacts(&mut members, &caller);
        let mut delivery = members[0]
            .as_object_mut()
            .unwrap()
            .remove("delivery")
            .unwrap();
        assert_eq!(members[0], original);
        assert_eq!(
            delivery,
            json!({"route": "codex_cli_queue",
                "argv": ["codex", "queue", "--thread", RECIPIENT, "--message", "<message>"],
                "placeholder": "<message>"})
        );
        let literal = "--text; \"quoted\" 'words' \n$(printf literal) `literal` <message>";
        delivery["argv"][5] = json!(literal);
        assert_eq!(
            delivery["argv"],
            json!([
                "codex",
                "queue",
                "--thread",
                RECIPIENT,
                "--message",
                literal
            ])
        );
    }

    #[test]
    fn codex_precedes_claude_and_addresses_only_the_other_bound_thread() {
        let mut members = [
            member("codex", &OWN.to_ascii_uppercase()),
            member("codex", RECIPIENT),
            member("claude", DESKTOP),
        ];
        members[2]["delivery"] = json!({"route": "desktop_send_message"});
        let original = members.clone();
        let caller = contacts_caller(|key| match key {
            "CODEX_THREAD_ID" => Some(OWN.into()),
            "CLAUDE_CODE_HOST_SESSION_ID" => Some(DESKTOP.into()),
            _ => None,
        });
        project_contacts(&mut members, &caller);
        let action = members[1]
            .as_object_mut()
            .unwrap()
            .remove("delivery")
            .unwrap();
        assert_eq!(members, original);
        assert_eq!(
            action,
            json!({
                "route": "codex_app_send_message",
                "tool": "mcp__codex_app__send_message_to_thread",
                "arguments": {"threadId": RECIPIENT, "prompt": "<message>"},
                "placeholder": "<message>",
            })
        );
    }

    #[test]
    fn unbound_malformed_and_unknown_contacts_get_no_delivery() {
        let original = [
            member("codex", ""),
            member("codex", "Shared title"),
            member("codex", DESKTOP),
            member("codex", &format!(" {RECIPIENT}")),
            member("codex", &RECIPIENT.replace('-', "")),
            json!({"provider": "codex", "session_id": null}),
            member("unknown", RECIPIENT),
        ];
        let mut members = original.clone();
        project_contacts(&mut members, &ContactsCaller::Codex(OWN.into()));
        assert_eq!(members, original);
    }

    #[test]
    fn claude_unbound_malformed_and_unknown_contacts_get_no_delivery() {
        let original = [
            member("codex", ""),
            member("codex", "Shared title"),
            member("codex", DESKTOP),
            member("codex", &format!(" {RECIPIENT}")),
            member("codex", &RECIPIENT.replace('-', "")),
            json!({"provider": "codex", "session_id": null}),
            member("unknown", RECIPIENT),
        ];
        let mut members = original.clone();
        project_contacts(&mut members, &ContactsCaller::Claude(DESKTOP.into()));
        assert_eq!(members, original);
        let original = [member("codex", RECIPIENT)];
        let mut members = original.clone();
        let caller =
            contacts_caller(|key| (key == "CLAUDE_CODE_HOST_SESSION_ID").then(|| OWN.into()));
        project_contacts(&mut members, &caller);
        assert_eq!(members, original);
    }
}
