from __future__ import annotations

from io import StringIO
import json
from unittest.mock import Mock

import pytest

from ait_python import cli
from ait_python._cli_results import read_result_data
from ait_python.errors import NativeProtocolError
from ait_python.runtime import NativeRuntime


@pytest.mark.parametrize("data,command", [
    ([{"snapshot_id": 0}, {"snapshot_id": "SNP-111111111111"}], "snapshot.list"),
    ({"snapshot_id": 0, "message": "snapshot line", "parent_snapshot_ids": [3, 1]}, "snapshot.create"),
])
def test_known_pre_envelope_artifacts_keep_their_original_shape(data: object, command: str) -> None:
    assert read_result_data(data, contract=None, command=command) is data


@pytest.mark.parametrize("contract,command,identity,parent,target", [
    ("ait-cli-result/v1", "snapshot.show", "snapshot_id", "parent_snapshot_ids", "target_line"),
    ("ait-cli-result/v2", "commit.show", "commit_id", "parent_commit_ids", "target_branch"),
])
@pytest.mark.parametrize("outcome", ["ok", "blocked", "partial", "error"])
def test_versioned_readers_keep_explicit_vocabulary_and_native_values(
    contract: str, command: str, identity: str, parent: str, target: str, outcome: str,
) -> None:
    prefix = "SNP-" if contract == "ait-cli-result/v1" else "CMT-"
    parents = [prefix + "222222222222", prefix + "111111111111"]
    data = {
        identity: 0, parent: parents, target: None,
        "message": "snapshot line SNP-222222222222", "path": "snapshot_line.py", "line": 7,
        "native_receipt": {"snapshot_id": 0, "line_id": 9007199254740993},
        "user_data": {"snapshot_id": "literal", "line": "literal"},
    }
    result = {"contract": contract, "command": command, "outcome": outcome, "data": data}
    assert read_result_data(result, contract=contract, command=command) is data
    assert data[identity] == 0
    assert data[parent] == parents
    assert data["message"] == "snapshot line SNP-222222222222"
    assert data["native_receipt"] == {"snapshot_id": 0, "line_id": 9007199254740993}
    assert data["user_data"] == {"snapshot_id": "literal", "line": "literal"}


@pytest.mark.parametrize("contract,command,value", [
    ("ait-cli-result/v3", "commit.show", {"contract": "ait-cli-result/v3"}),
    ("ait-cli-result/v1", "snapshot.show",
     {"contract": "ait-cli-result/v2", "command": "commit.show", "outcome": "ok", "data": {}}),
    ("ait-cli-result/v2", "commit.show",
     {"contract": "ait-cli-result/v2", "command": "branch.show", "outcome": "ok", "data": {}}),
    ("ait-cli-result/v2", "commit.show",
     {"contract": "ait-cli-result/v2", "command": "commit.show", "outcome": "ok", "data": []}),
    (None, "snapshot.show",
     {"contract": "ait-cli-result/v3", "command": "commit.show", "outcome": "ok", "data": {}}),
    (None, None, [{"snapshot_id": 0}]),
])
def test_incompatible_results_reject_before_data_is_interpreted(
    contract: str | None, command: str | None, value: object,
) -> None:
    with pytest.raises(NativeProtocolError):
        read_result_data(value, contract=contract, command=command)


@pytest.mark.parametrize("outcome,exit_code", [("ok", 1), ("blocked", 2), ("partial", 1), ("error", 2)])
def test_completion_presentation_preserves_result_and_separate_domain_exit(
    monkeypatch: pytest.MonkeyPatch, outcome: str, exit_code: int,
) -> None:
    result = {
        "contract": "ait-cli-result/v2", "command": "commit.is-ancestor", "outcome": outcome,
        "data": {"is_ancestor": False, "commit_id": 0, "unknown": None,
                 "path": "snapshot_分支.py", "message": "snapshot line\nnext line"},
        "error": {"code": "native.operation_failed", "message": "native message"},
        "next_action": {"code": "native-recovery", "command": "ait commit show CMT-111111111111"},
    }
    calls: list[str] = []
    encoded = json.dumps(result, ensure_ascii=False, separators=(",", ":"))

    def invoke(_self: NativeRuntime, function: str, *args: object, **kwargs: object) -> str:
        calls.append(function)
        assert args == (result,)
        assert function == "encode_json" and kwargs == {"pretty": False}
        return encoded

    monkeypatch.setattr(NativeRuntime, "call", invoke)
    writer = Mock(wraps=StringIO())
    assert cli._render_completion({"result": result, "exit_code": exit_code}, "commit.is-ancestor",
                                  writer, NativeRuntime()) == exit_code
    writer.write.assert_called_once_with(encoded + "\n")
    assert len(calls) == 1


def test_native_codec_failure_preserves_the_completion_without_retrying(
    monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str],
) -> None:
    result = {"contract": "ait-cli-result/v2", "command": "task.finish", "outcome": "partial",
              "data": {"execution_status": "applied", "result_commit_id": "CMT-111111111111"}}
    completion = {"result": result, "exit_code": 3}
    runtime = NativeRuntime()
    codec = Mock(side_effect=NativeProtocolError("native codec failure"))
    monkeypatch.setattr(NativeRuntime, "call", codec)
    stream = StringIO()
    stdout = Mock(wraps=stream)

    assert cli._render_completion(completion, "task.finish", stdout, runtime) == 3

    codec.assert_called_once_with("encode_json", result, pretty=False)
    stdout.write.assert_called_once()
    assert json.loads(stream.getvalue()) == result
    event = json.loads(capsys.readouterr().err)
    assert event["contract"] == "ait-cli-event/v1"
    assert event["command"] == "task.finish" and event["phase"] == "output"


def test_broken_completion_stream_preserves_exit_without_retrying(
    monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str],
) -> None:
    result = {"contract": "ait-cli-result/v2", "command": "task.finish", "outcome": "partial", "data": {}}
    encoded = json.dumps(result, separators=(",", ":"))
    monkeypatch.setattr(NativeRuntime, "call", Mock(return_value=encoded))
    stdout = Mock()
    stdout.write.side_effect = BrokenPipeError()
    assert cli._render_completion({"result": result, "exit_code": 3}, "task.finish", stdout, NativeRuntime()) == 3
    stdout.write.assert_called_once_with(encoded + "\n")
    assert json.loads(capsys.readouterr().err)["phase"] == "output"


def test_old_completion_cannot_be_presented_as_v2() -> None:
    result = {"contract": "ait-cli-result/v1", "command": "snapshot.list", "outcome": "ok", "data": {}}
    stream = StringIO()
    with pytest.raises(NativeProtocolError):
        cli._render_completion({"result": result, "exit_code": 0}, "commit.list", stream, NativeRuntime())
    assert stream.getvalue() == ""


@pytest.mark.parametrize("command,outcome,error_code,exit_code", [
    ("commit.diff", "error", "native.operation_failed", 1),
    ("commit.show", "error", "native.operation_failed", 1),
    ("branch.show", "error", "native.operation_failed", 1),
    ("commit.ancestry", "error", "native.operation_failed", 2),
    ("commit.is-ancestor", "error", "native.operation_failed", 2),
    ("commit.merge-base", "error", "native.operation_failed", 2),
    ("commit.is-ancestor", "ok", None, 1),
    ("commit.merge-base", "ok", None, 1),
    ("commit.diff", "error", "cli.invalid_usage", 2),
    ("branch.cleanup", "error", "native.operation_failed", 1),
    ("worktree.cleanup", "ok", None, 0),
])
def test_native_exit_policy_is_preserved_without_frontend_classification(
    monkeypatch: pytest.MonkeyPatch, command: str, outcome: str,
    error_code: str | None, exit_code: int,
) -> None:
    result = {"contract": "ait-cli-result/v2", "command": command, "outcome": outcome, "data": {}}
    if error_code is not None:
        result["error"] = {"code": error_code, "message": "native failure"}

    def encode(_self: NativeRuntime, function: str, *args: object, **kwargs: object) -> str:
        assert function == "encode_json" and args == (result,) and kwargs == {"pretty": False}
        return json.dumps(result, separators=(",", ":"))

    monkeypatch.setattr(NativeRuntime, "call", encode)
    stream = StringIO()
    assert cli._render_completion({"result": result, "exit_code": exit_code}, command, stream, NativeRuntime()) == exit_code
    assert json.loads(stream.getvalue()) == result


@pytest.mark.parametrize("identity_fields", [
    {"package_hash": "a" * 64, "worker_job_index": 0},
    {"patchset_id": "RPT-1/P-01"},
])
def test_lifecycle_readers_keep_public_pins_and_native_evidence_at_their_declared_paths(
    identity_fields: dict[str, object],
) -> None:
    base = "SNP-111111111111"
    revision = "SNP-222222222222"
    native_pin = {"repository_index": 0, **identity_fields, "base_snapshot_id": base,
                  "revision_snapshot_id": revision}
    public_pin = {"repository_index": 0, **identity_fields, "base_commit_id": "CMT-111111111111",
                  "revision_commit_id": "CMT-222222222222"}
    package_route = "package_hash" in identity_fields
    target_bound_pin = {**public_pin, "target_branch": "review" if package_route else "main",
                        "target_branch_id": "branch-1"}
    evidence = ({"completion": {"expected_identity": native_pin},
                 "package_execution": {"expected_identity": native_pin}}
                if package_route else {"native_expected_identity": native_pin})
    for version, pin in (("v1", native_pin), ("v2", public_pin), ("v2", target_bound_pin)):
        contract = f"ait-cli-result/{version}"
        result = {"contract": contract, "command": "workflow.ready", "outcome": "partial",
                  "data": {"expected_identity": pin, **evidence}}
        data = read_result_data(result, contract=contract, command="workflow.ready")
        assert data["expected_identity"] is pin
        for key, native_evidence in evidence.items():
            assert data[key] is native_evidence
