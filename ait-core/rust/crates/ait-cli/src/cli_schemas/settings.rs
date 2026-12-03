//! Settings and Agent Teams read models, from config_surface, agent_harness,
//! task_worktree_layout and agent_teams. Session readiness never implies work.
use super::{closed, fields, object, reference};
use ait_core::json_support::{json, JsonValue};

pub(super) fn augment(defs: &mut JsonValue) {
    defs["Preference"] = closed("value source", "value:s source:s automatic_reviewer:s?");
    defs["NullableTextPreference"] = closed("value source", "value:s? source:s");
    defs["NullableIntegerPreference"] = closed("value source", "value:i? source:s");
    defs["MemoryRoot"] = closed("kind root", "kind:s root:s volume_name:s sector_count:i");
    defs["MemoryRootPreference"] = closed("value source", "value:MemoryRoot? source:s");
    defs["TaskWorktreeSettings"] = closed("ephemeral_root alias_root memory_root main_seed_ram_max_bytes", "ephemeral_root:NullableTextPreference alias_root:Preference memory_root:MemoryRootPreference main_seed_ram_max_bytes:NullableIntegerPreference");
    defs["WorkflowScopeSettings"] = closed(
        "workflow task change",
        "workflow:Preference task:Preference change:Preference",
    );
    defs["AgentRuntimeSettings"] = closed(
        "mode agent_teams repo_root repo_name remote_name server_url",
        "mode:s agent_teams:b repo_root:s repo_name:s remote_name:s? server_url:s?",
    );
    defs["SprintSettings"] = closed(
        "value enabled source plan_task_binding_mode",
        "value:s enabled:b source:s plan_task_binding_mode:s",
    );
    defs["PlanBindingSettings"] = closed("mode source", "mode:s source:s");
    defs["WebInboxSettings"] = closed(
        "repo author_class author_mode tests",
        "repo:s? author_class:s? author_mode:s? tests:s?",
    );
    defs["HookSettingsEntry"] = closed(
        "run on_failure run_if_head_unchanged",
        "run:[s] on_failure:s run_if_head_unchanged:b",
    );
    defs["HookSettings"] = closed("post_finish post_finish_count source pre_finish pre_finish_count pre_finish_source", "post_finish:[HookSettingsEntry] post_finish_count:i source:s error:s pre_finish:[HookSettingsEntry] pre_finish_count:i pre_finish_source:s pre_finish_error:s");
    defs["HarnessArtifact"] = closed(
        "artifact_path path status changed",
        "artifact_path:s path:s status:s changed:b",
    );
    defs["HarnessRefresh"] = closed("status changed artifact_path artifact_paths path artifacts claude_pointer", "status:s changed:b artifact_path:s artifact_paths:[s] path:s artifacts:[HarnessArtifact] claude_pointer:s");
    defs["HarnessPlanSync"] = closed("artifact_path result", "artifact_path:s result:PlanSync");
    defs["AgentHarness"] = closed("status scope remote artifact_path artifact_paths refresh plan_sync plan_syncs", "status:s scope:s remote:s? artifact_path:s artifact_paths:[s] refresh:HarnessRefresh plan_sync:PlanSync plan_syncs:[HarnessPlanSync]");
    defs["TeamSidecarSendBody"] = closed("conversation_id message", "conversation_id:s message:s");
    defs["TeamContactDeliveryArguments"] = json!({
        "anyOf": [
            closed("threadId prompt", "threadId:s prompt:s"),
            closed("Recipient Message", "Recipient:s Message:s")
        ]
    });
    let delivery_variants = [
        (
            "codex_app_send_message",
            json!({
                "required": ["tool", "arguments", "placeholder"],
                "properties": {
                    "tool": {"const": "mcp__codex_app__send_message_to_thread"},
                    "arguments": closed("threadId prompt", "threadId:s prompt:s"),
                }
            }),
        ),
        (
            "antigravity_send_message",
            json!({
                "required": ["tool", "arguments", "placeholder"],
                "properties": {
                    "tool": {"const": "send_message"},
                    "arguments": closed("Recipient Message", "Recipient:s Message:s"),
                }
            }),
        ),
        (
            "antigravity_agentapi_send",
            json!({
                "required": ["argv", "placeholder", "instructions"],
                "properties": {
                    "argv": {"type": "array", "items": {"type": "string"}},
                    "placeholder": {"type": "string"},
                    "instructions": {"type": "string"},
                }
            }),
        ),
        (
            "antigravity_sidecar_send",
            json!({
                "required": ["socket_path", "method", "url", "body", "argv", "placeholder", "instructions"],
                "properties": {
                    "method": {"const": "POST"},
                    "body": reference("TeamSidecarSendBody"),
                    "instructions": {"type": "string"},
                }
            }),
        ),
        (
            "unavailable",
            json!({
                "required": ["detail"],
                "properties": {
                    "detail": {"type": "string"}
                }
            }),
        ),
    ];
    let mut contact_delivery = object(
        "route",
        "route:s tool:s to:s argv:[s] placeholder:s instructions:s run_from:s reason:s detail:s socket_path:s method:s url:s body:TeamSidecarSendBody arguments:TeamContactDeliveryArguments",
    );
    contact_delivery["allOf"] = JsonValue::Array(
        delivery_variants
            .into_iter()
            .map(|(route, then_schema)| {
                json!({
                    "if": {"required": ["route"], "properties": {"route": {"const": route}}},
                    "then": then_schema
                })
            })
            .collect(),
    );
    defs["TeamContactDelivery"] = contact_delivery;
    defs["TeamMember"] = object("agent_index name role_index role_title role_artifact_path role_revision_index session_id loaded_role_revision_index role_reload_status role_state availability host_status", "agent_index:i name:s role_index:i? role_title:s? role_artifact_path:s? role_revision_index:i? session_id:s loaded_role_revision_index:i? role_reload_status:s role_state:s availability:s host_status:s provider:s? session_title:s native_session_id:s delivery:TeamContactDelivery");
    defs["RoleSynchronizationEntry"] = closed("role_index artifact_path default_state installed_default_sha256", "role_index:i artifact_path:s default_state:s installed_default_sha256:s saved_role_revision_index:i");
    defs["RoleSynchronizationConflict"] = closed(
        "role_index artifact_path reason installed_default_sha256",
        "role_index:i artifact_path:s reason:s installed_default_sha256:s",
    );
    defs["RoleSynchronization"] = closed(
        "status roles conflicts",
        "status:s roles:[RoleSynchronizationEntry] conflicts:[RoleSynchronizationConflict]",
    );
    defs["ContactSynchronization"] = closed(
        "status entry_count added_count",
        "status:s entry_count:i added_count:i",
    );
    defs["TeamSynchronization"] = closed(
        "status contacts roles",
        "status:s contacts:ContactSynchronization roles:RoleSynchronization",
    );
    defs["TeamAppActionArguments"] = closed("threadId title", "threadId:s title:s");
    let tool_arguments = [
        (
            "mcp__codex_app__set_thread_title",
            reference("TeamAppActionArguments"),
        ),
        (
            "mcp__ccd_session_mgmt__set_session_title",
            closed("session_id title", "session_id:s title:s"),
        ),
        (
            "mcp__ccd_session__start_session",
            closed(
                "initiation title name context use_worktree prompt background",
                "initiation:s title:s name:s context:s use_worktree:b prompt:s background:s",
            ),
        ),
        ("SendMessage", closed("to message", "to:s message:s")),
        (
            "send_message",
            closed("Recipient Message", "Recipient:s Message:s"),
        ),
    ];
    let mut app_action = closed("tool arguments", "tool:s arguments:JsonObject");
    app_action["properties"]["tool"] = json!({"type":"string",
        "enum":tool_arguments.iter().map(|(tool, _)| *tool).collect::<Vec<_>>()});
    app_action["allOf"] = JsonValue::Array(
        tool_arguments
            .into_iter()
            .map(|(tool, arguments)| {
                json!({"if":{"required":["tool"],"properties":{"tool":{"const":tool}}},
                    "then":{"properties":{"arguments":arguments}}})
            })
            .collect(),
    );
    defs["TeamAppAction"] = app_action;
    defs["TeamSidecar"] = closed(
        "id socket_path status",
        "id:s socket_path:s status:s detail:s",
    );
    // The same native session result is used by init/config bootstrap, ensure
    // and acknowledgment, including preserved bindings and pending activation.
    defs["Team"] = object("status", concat!(
        "status:s detail:s action:s condition:s agent_index:i name:s title:s session_id:s? ",
        "target_session_id:s? previous_session_id:s? replacement_reason:s? project_id:s ",
        "role_index:i role_revision_index:i role_artifact_path:s role_reload_status:s ",
        "host_status:s host_activation:s session_readiness:s work_started:b binding_updated:b ",
        "caller_adopted:b delivery_method:s activation_token:s instructions:s? role_instructions:s? ",
        "acknowledgment_command:s app_actions:[TeamAppAction] synchronization:TeamSynchronization ",
        "sidecar:TeamSidecar team_enabled:b authority:s owner_agent_index:i planned_seat_count:i ",
        "actual_member_count:i bound_session_count:i registered:b members:[TeamMember] mutated:b ",
        "next_unused_agent_index:i?"
    ));
    fields(defs, "Configuration", concat!(
        "workflow_default_scope:WorkflowScopeSettings agent_runtime:AgentRuntimeSettings ",
        "task_worktree:TaskWorktreeSettings sprint:SprintSettings plan_task_binding:PlanBindingSettings ",
        "web_inbox_defaults:WebInboxSettings hooks:HookSettings agent_team:Team team_bootstrap:Team ",
        "agent_harness:AgentHarness"
    ));
    fields(
        defs,
        "Initialization",
        "task_worktree:TaskWorktreeSettings? agent_harness:AgentHarness",
    );
    fields(
        defs,
        "PlanSync",
        "agent_harness:AgentHarness agent_team:Team team_bootstrap:Team",
    );
}
