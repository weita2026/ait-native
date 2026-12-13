from __future__ import annotations


from ait_python import NativeRuntime


def test_installed_extension_retains_core_and_shared_helpers() -> None:
    runtime = NativeRuntime()

    info = runtime.binding_info()
    assert info["contract"] == "ait.language.binding.v1"
    assert info["supported_surfaces"] == ["ait-core"]
    assert info["process_transport_allowed"] is False
    assert runtime.call("transport_envelope_ir_version")
    assert isinstance(runtime.call("transport_envelope_schema"), dict)
    assert runtime.call("runtime_binding_state_ir_version")
    assert isinstance(runtime.call("runtime_binding_state_default_payload"), dict)
    assert runtime.call("worker_manifest_ir_version")
    assert isinstance(runtime.call("worker_manifest_default_config"), dict)
    assert runtime.call("plan_filesystem_normalize_markdown_artifact_path", "docs/plan.md") == "docs/plan.md"
    for name in (
        "task_workflow_task_finish",
        "task_workflow_task_list",
        "plan_application_build_list",
        "team_contacts_operation",
        "team_session_ensure_operation",
        "team_session_acknowledge_operation",
        "cli_team_contacts",
        "cli_team_session_ensure",
        "cli_team_session_acknowledge",
    ):
        assert callable(runtime.resolve_callable(name))
    # Published SDK spelling remains an intentional compatibility alias.
    assert callable(runtime.resolve_callable("task_workflow_task_land"))
