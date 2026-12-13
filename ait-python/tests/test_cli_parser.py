"""Check frontend retirement before a Core candidate or native import is needed."""
from __future__ import annotations

import importlib
import argparse
import json
from pathlib import Path
import sys
from types import ModuleType

import pytest

ROOT = Path(__file__).parents[1]


@pytest.fixture
def frontend(monkeypatch):
    name = "_ait_parser_fixture"
    package = ModuleType(name)
    package.__path__ = [str(ROOT / "src/ait_python")]
    version = ModuleType(name + "._version")
    version.resolve_cargo_version = lambda: "2.3.4"
    monkeypatch.setitem(sys.modules, name, package)
    monkeypatch.setitem(sys.modules, name + "._version", version)
    module = importlib.import_module(name + ".cli")

    def unavailable(self):
        raise AssertionError("retired entry loaded the native binding")

    monkeypatch.setattr(module.NativeRuntime, "load_module", unavailable)
    try:
        yield module
    finally:
        for key in list(sys.modules):
            if key == name or key.startswith(name + "."):
                sys.modules.pop(key, None)


@pytest.mark.parametrize("arguments", [
    (name, *tail) for name in ("snapshot", "line")
    for tail in ((), ("list",), ("--help",), ("show", "tag", "--help"))
] + [("help", name) for name in ("snapshot", "line")])
def test_retired_vcs_entries_reject_before_native(frontend, capsys, arguments):
    assert frontend.main(arguments) == 2
    output = capsys.readouterr()
    result = json.loads(output.out)
    assert output.err == ""
    assert result["error"]["details"]["kind"] == "unknown_command"
    assert result["data"]["operation_started"] is False


def test_canonical_commands_and_numeric_line_selection_remain(frontend):
    parser = frontend.build_parser()
    assert {"commit", "branch"} <= parser._help_commands.keys()
    parsed = parser.parse_args(["commit", "restore-lines", "CMT-111111111111", "file.txt", "--line", "7"])
    assert parsed.line == 7
    parsed = parser.parse_args(["branch", "create", "review", "--from-commit", "SNP-111111111111"])
    assert parsed.name == "review"
    assert parsed.from_commit_id == "SNP-111111111111"
    parsed = parser.parse_args(["worktree", "rebase", "review", "--onto", "main"])
    assert parsed.onto_branch == "main"


def test_retired_vcs_options_reject_without_native_or_writes(
    frontend, monkeypatch, capsys, tmp_path, vcs_option_case,
):
    base, retired, current, field, value = vcs_option_case
    parsed = frontend.build_parser().parse_args([*base, current, value])
    assert getattr(parsed, field) == value
    monkeypatch.chdir(tmp_path)
    marker = tmp_path / "preserve.txt"
    marker.write_bytes(b"unchanged\n")
    monkeypatch.setattr(frontend, "NativeRuntime", lambda: pytest.fail("retired option entered native execution"))
    for tail in ((retired, value), (retired + "=" + value,), (retired, value, "--help")):
        assert frontend.main([*base, *tail]) == 2
        output = capsys.readouterr()
        result = json.loads(output.out)
        assert output.err == ""
        assert result["data"]["operation_started"] is False
        assert result["error"]["details"]["kind"] == "unknown_option"
        assert list(tmp_path.iterdir()) == [marker] and marker.read_bytes() == b"unchanged\n"


@pytest.mark.parametrize("parameters,native_parameter", [
    (["branch_name"], "branch_name"),
    (["line_name"], "line_name"),
    (["branch_name", "line_name"], "branch_name"),
])
def test_canonical_private_field_uses_the_declared_sdk_parameter(frontend, monkeypatch, parameters, native_parameter):
    monkeypatch.setattr(frontend, "metadata", lambda: {"native_requests": {"python": {
        "cli_release_candidate_create": {"parameters": ["repo_root", "version", *parameters]},
    }}})
    calls = []

    class Runtime:
        def call(self, *args, **kwargs):
            calls.append((args, kwargs))
            return "completion"

    binding = frontend.BindingCommand(("version",), (("branch_name", "branch_name"),))
    args = argparse.Namespace(version="2.3.4", branch_name="review")
    assert binding.invoke("cli_release_candidate_create", args, Runtime(), "/repo") == "completion"
    assert calls == [(("cli_release_candidate_create", "/repo", "2.3.4"), {native_parameter: "review"})]
