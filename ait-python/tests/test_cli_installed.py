"""Exercise the installed console and actual PyO3 services, without a native CLI."""

from __future__ import annotations

import argparse
from contextlib import contextmanager
import gzip
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import inspect
import json
import os
from pathlib import Path
import re
import runpy
import shutil
import subprocess
import sys
import threading
import tomllib

import pytest

from ait_python import NativeRuntime, __version__, cli
from ait_python import _cli_control
from ait_python._cargo import source_metadata
from ait_python._version import resolve_cargo_version
from ait_python._cli_control import MetadataUnavailable, metadata
from ait_python._cli_results import read_result_data


def _expected_version() -> str:
    return source_metadata(Path(__file__).parents[1] / "pyproject.toml")["python_version"]


def run(root: Path, *arguments: str, status: int = 0,
        block_native: bool = False, git: str | None = None) -> subprocess.CompletedProcess[str]:
    console = Path(sys.executable).parent / ("ait.exe" if os.name == "nt" else "ait")
    environment = os.environ.copy()
    environment.pop("PYTHONPATH", None)
    environment.update(PATH=str(console.parent), PYTHONNOUSERSITE="1", PYTHONDONTWRITEBYTECODE="1")
    if git is not None:
        environment["PATH"] += os.pathsep + str(Path(git).parent)
    if block_native:
        environment["PYTHONPATH"] = str(root)
    result = subprocess.run(
        [str(console), *arguments], cwd=root, env=environment,
        capture_output=True, text=True, timeout=60,
    )
    assert result.returncode == status, (arguments, result.stdout, result.stderr)
    assert result.stdout.endswith("\n") and result.stdout.count("\n") == 1
    for line in result.stderr.splitlines():
        assert json.loads(line)["contract"] == "ait-cli-event/v1"
    return result


def payload(root: Path, *arguments: str) -> object:
    result = json.loads(run(root, *arguments).stdout)
    return read_result_data(result, contract="ait-cli-result/v2", command=".".join(arguments[:2])
                            if arguments[0] != "init" else "init")


def v2_payload(root: Path, operation: str, *arguments: str,
               status: int = 0, outcome: str = "ok") -> dict[str, object]:
    output = run(root, *arguments, status=status)
    result = json.loads(output.stdout)
    data = read_result_data(result, contract="ait-cli-result/v2", command=operation)
    assert result["outcome"] == outcome
    return data


def initialize(root: Path) -> None:
    root.mkdir()
    payload(root, "init")
    payload(root, "config", "set", "--user-name", "Python binding fixture",
            "--user-email", "binding@example.invalid", "--post-finish-hooks", "[]")


def start_bound_task(root: Path, edit: Path, intent: str,
                     target_branch: str | None = None) -> dict[str, object]:
    source = Path("docs/sprints") / f"{edit.name}.md"
    reference = f"binding/{edit.name}/implement"
    card = root / source
    card.parent.mkdir(parents=True, exist_ok=True)
    card.write_text(f"# {intent} [plan-ref: binding/{edit.name}]\n\n"
                    f"- [ ] {intent}. [ref: {reference}]\n", encoding="utf-8")
    arguments = ["task", "start", "--from", f"{source.as_posix()}#{reference}",
                 "--intent", intent, "--local", "--edit-root", str(edit)]
    if target_branch is not None:
        arguments += ["--target-branch", target_branch]
    started = v2_payload(root, "task.start", *arguments)
    assert started["plan_item_ref"] == reference
    assert Path(started["worktree"]["path"]).resolve() == edit.resolve()
    return started


@pytest.mark.parametrize("arguments,target", [
    (("help",), ()),
    (("help", "task", "finish"), ("task", "finish")),
    (("task", "help", "finish"), ("task", "finish")),
    (("help", "branch", "list"), ("branch", "list")),
    (("branch", "help", "list"), ("branch", "list")),
    (("help", "worktree", "open"), ("worktree", "path")),
    (("worktree", "help", "open"), ("worktree", "path")),
    (("review", "task", "help", "approve"), ("review", "task", "approve")),
])
def test_installed_help_commands_need_no_repository_or_domain_runtime(
    tmp_path: Path, arguments: tuple[str, ...], target: tuple[str, ...],
) -> None:
    # An unavailable native module makes accidental domain execution observable.
    (tmp_path / "ait_py.py").write_text("raise AssertionError('help loaded PyO3')\n")
    blocked = run(tmp_path, "status", status=1, block_native=True)
    failure = json.loads(blocked.stdout)
    assert failure["command"] == "status" and failure["data"]["operation_started"] is False
    assert failure["error"]["code"] == "cli.native_binding_unavailable"
    result = run(tmp_path, *arguments, block_native=True)
    assert result.stdout == run(tmp_path, *target, "--help", block_native=True).stdout
    assert result.stderr == ""
    assert sorted(path.name for path in tmp_path.iterdir()) == ["ait_py.py"]


@pytest.mark.parametrize("arguments", [
    ("help", "missing"), ("task", "help", "missing"),
    ("help", "task", "finish", "extra"), ("help", "--help"),
    ("help", "task", "help", "finish"), ("branch", "help", "missing"),
])
def test_installed_invalid_help_paths_keep_parser_errors(tmp_path: Path, arguments: tuple[str, ...]) -> None:
    (tmp_path / "ait_py.py").write_text("raise AssertionError('help loaded PyO3')\n")
    result = run(tmp_path, *arguments, status=2, block_native=True)
    failure = json.loads(result.stdout)
    assert failure["data"]["operation_started"] is False
    assert failure["error"]["details"]["kind"] == "unknown_command"
    assert result.stderr == ""
    assert sorted(path.name for path in tmp_path.iterdir()) == ["ait_py.py"]


@pytest.mark.parametrize("arguments,target,kind", [
    (("commit", "show"), ["commit", "show"], "missing_argument"),
    (("branch", "list", "--all", "--archived"), ["branch", "list"], "conflicting_arguments"),
    (("branch", "create", "review", "--from-commit", "one", "--from-commit", "two"),
     ["branch", "create"], "conflicting_arguments"),
    (("workflow", "ready", "LPT-1", "--commit-message", "msg"), ["workflow", "ready"], "missing_argument"),
    (("workflow", "guide", "--json"), ["workflow", "guide"], "removed_output_option"),
    (("diff", "--bogus", "--", "--json"), ["diff"], "unknown_option"),
])
def test_installed_usage_errors_do_not_require_native_loading(
    tmp_path: Path, arguments: tuple[str, ...], target: list[str], kind: str,
) -> None:
    (tmp_path / "ait_py.py").write_text("raise AssertionError('usage loaded PyO3')\n")
    result = run(tmp_path, *arguments, status=2, block_native=True)
    failure = json.loads(result.stdout)
    read_result_data(failure, contract="ait-cli-result/v2", command=None)
    assert failure["outcome"] == "error" and failure["data"]["operation_started"] is False
    assert failure["error"]["details"]["kind"] == kind
    assert failure["error"]["details"]["target_path"] == target
    assert result.stderr == ""


@pytest.mark.parametrize("arguments,expected", [
    (("workflow", "ready", "LPT-1", "--commit-message", "message"), "--commit-message requires --apply"),
    (("branch", "create", "alpha", "--from-commit", "one", "--from-commit", "two"),
     "argument --from-commit cannot be used multiple times"),
    (("blame", "file.py", "--via-parent", "CMT-000000000000"), "--via-parent requires --commit"),
    (("commit", "replay", "CMT-000000000000", "--onto"), "argument --onto: expected one argument"),
    (("change", "replay", "LPT-1/C-01", "--onto"), "argument --onto: expected one argument"),
    (("worktree", "rebase", "--onto"), "argument --onto: expected one argument"),
])
def test_installed_compatibility_diagnostics_use_canonical_options(
    tmp_path: Path, arguments: tuple[str, ...], expected: str,
) -> None:
    (tmp_path / "ait_py.py").write_text("raise AssertionError('syntax loaded PyO3')\n")
    failure = json.loads(run(tmp_path, *arguments, status=2, block_native=True).stdout)
    assert failure["error"]["message"] == expected
    assert failure["data"]["operation_started"] is False


@pytest.mark.parametrize("option", ["--all-branches-and-tags", "--all-lines-and-tags"])
def test_installed_git_export_rejects_removed_selectors_before_loading_native(
    tmp_path: Path, option: str,
) -> None:
    (tmp_path / "ait_py.py").write_text("raise AssertionError('binding unavailable')\n")
    result = run(tmp_path, "git", "export", "destination", option, status=2, block_native=True)
    failure = json.loads(result.stdout)
    assert failure["command"] is None
    assert failure["error"]["code"] == "USAGE_ERROR"
    assert failure["error"]["details"]["kind"] == "unknown_option"
    assert failure["error"]["details"]["argument"] == option
    assert failure["data"]["operation_started"] is False
    assert not (tmp_path / "destination").exists()


def test_installed_task_quick_is_absent_from_help_and_rejected_before_native(
    tmp_path: Path,
) -> None:
    (tmp_path / "ait_py.py").write_text("raise AssertionError('retired command loaded PyO3')\n")
    help_result = json.loads(run(tmp_path, "task", "--help", block_native=True).stdout)
    assert "quick" not in {child["name"] for child in help_result["data"]["children"]}
    for arguments in (("task", "quick", "--intent", "Retired command"),
                      ("task", "quick", "--help"), ("help", "task", "quick")):
        failure = json.loads(run(tmp_path, *arguments, status=2, block_native=True).stdout)
        assert failure["error"]["details"]["kind"] == "unknown_command"
        assert failure["data"]["operation_started"] is False
    assert sorted(path.name for path in tmp_path.iterdir()) == ["ait_py.py"]


@pytest.mark.parametrize("name", ["snapshot", "line"])
def test_installed_retired_vcs_names_are_unknown_before_native(tmp_path: Path, name: str) -> None:
    (tmp_path / "ait_py.py").write_text("raise AssertionError('retired command loaded PyO3')\n")
    for arguments in ((name,), (name, "list"), (name, "--help"), ("help", name)):
        result = json.loads(run(tmp_path, *arguments, status=2, block_native=True).stdout)
        assert result["error"]["details"]["kind"] == "unknown_command"
        assert result["data"]["operation_started"] is False
    assert sorted(path.name for path in tmp_path.iterdir()) == ["ait_py.py"]


def test_installed_retired_vcs_options_reject_without_repository_writes(tmp_path: Path, vcs_option_case) -> None:
    root = tmp_path / "repo"
    initialize(root)
    (root / "ait_py.py").write_text("raise AssertionError('retired option loaded PyO3')\n")
    def repository_state():
        return {path.relative_to(root): (path.lstat().st_mode, path.lstat().st_mtime_ns,
                                        path.read_bytes() if path.is_file() else None)
                for path in (root, *root.rglob("*"))}

    before = repository_state()
    base, retired, current, _field, value = vcs_option_case
    for tail in ((retired, value), (retired + "=" + value,), (retired, value, "--help")):
        failure = json.loads(run(root, *base, *tail, status=2, block_native=True).stdout)
        assert failure["error"]["details"]["kind"] == "unknown_option"
        assert failure["data"]["operation_started"] is False
        assert repository_state() == before
    help_result = json.loads(run(root, *base, current, value, "--help", block_native=True).stdout)
    assert help_result["command"] == "help" and help_result["outcome"] == "ok"
    for argument in help_result["data"]["arguments"]:
        assert argument.get("long") != retired[2:]
        assert retired[2:] not in argument.get("aliases", [])
    assert repository_state() == before


@pytest.mark.parametrize("arguments,status", [
    (("--bogus", "task"), 2),
    (("--bogus", "commit"), 2),
    (("--bogus", "team", "session"), 2),
    (("task",), 0),
    (("commit",), 0),
    (("team", "session"), 0),
    (("--bogus", "task", "--help"), 2),
    (("--bogus", "branch", "--help"), 2),
    (("--bogus", "help", "task", "--help"), 2),
    (("--bogus", "task", "help"), 2),
    (("--bogus", "branch", "help"), 2),
    (("--bogus", "help", "task"), 2),
    (("git", "export", "destination", "--all-lines-and-tags", "--help"), 2),
    (("git", "export", "--all-branches-and-tags", "--help"), 2),
    (("branch", "list", "--unknown", "--help"), 2),
    (("commit", "show", "selected", "--unknown", "--help"), 2),
    (("status", "", "--help"), 2),
    (("git", "export", "--help", "--all-lines-and-tags"), 0),
    (("git", "export", "--help", "--all-branches-and-tags"), 0),
    (("branch", "list", "--help", "--unknown"), 0),
    (("commit", "--help", "--unknown"), 0),
])

def test_installed_pre_entry_validation_preserves_help_argument_order(
    tmp_path: Path, arguments: tuple[str, ...], status: int,
) -> None:
    (tmp_path / "ait_py.py").write_text("raise AssertionError('pre-entry validation loaded PyO3')\n")
    result = json.loads(run(tmp_path, *arguments, status=status, block_native=True).stdout)
    if status == 0:
        assert result["command"] == "help" and result["outcome"] == "ok"
    else:
        assert result["command"] is None and result["outcome"] == "error"
        assert result["error"]["code"] == "USAGE_ERROR"
        assert result["error"]["details"]["kind"] == "unknown_option"
        assert result["data"]["operation_started"] is False
    assert not (tmp_path / "destination").exists()


@pytest.mark.parametrize("arguments", [
    ("status", ""),
    ("status", " "),
    ("git", "export", "destination", ""),
])
def test_installed_empty_unexpected_arguments_return_one_usage_error(
    tmp_path: Path, arguments: tuple[str, ...],
) -> None:
    (tmp_path / "ait_py.py").write_text("raise AssertionError('invalid syntax loaded PyO3')\n")
    result = json.loads(run(tmp_path, *arguments, status=2, block_native=True).stdout)
    assert result["command"] is None and result["outcome"] == "error"
    assert result["error"]["code"] == "USAGE_ERROR"
    assert result["data"]["operation_started"] is False
    assert not (tmp_path / "destination").exists()


def test_installed_git_export_defaults_to_all_headed_branches_and_tags(tmp_path: Path) -> None:
    git = shutil.which("git")
    assert git is not None, "Git is required for the real export fixture"
    root = tmp_path / "repo"
    initialize(root)

    def finish_branch(name: str, branch: str | None = None) -> str:
        edit = tmp_path / name
        started = start_bound_task(root, edit, name, branch)
        (edit / (name + ".txt")).write_text(name + "\n")
        closed = v2_payload(edit, "task.finish", "task", "finish", started["task_id"], "--local",
                            "--message", name)
        return closed["result_commit_id"]

    base = finish_branch("base")
    v2_payload(root, "branch.create", "branch", "create", "alpha", "--from-commit", base)
    alpha = finish_branch("alpha", "alpha")
    v2_payload(root, "tag.create", "tag", "create", "off-main", "--commit", alpha, "--message", "Alpha history")
    v2_payload(root, "branch.switch", "branch", "switch", "main")
    branches = v2_payload(root, "branch.list", "branch", "list", "--all")["items"]
    headed = {"refs/heads/" + item["branch_name"] for item in branches if item["head_commit_id"] is not None}
    target = tmp_path / "export.git"
    subprocess.run([git, "init", "--bare", "--initial-branch=main", str(target)], check=True, capture_output=True)
    exported = json.loads(run(root, "git", "export", str(target), git=git).stdout)
    assert exported["command"] == "git.export" and exported["outcome"] == "ok"

    def read_git(*arguments: str) -> str:
        return subprocess.run([git, "--git-dir", str(target), *arguments], check=True,
                              text=True, capture_output=True).stdout

    refs = set(read_git("for-each-ref", "--format=%(refname)").splitlines())
    assert refs == headed | {"refs/tags/off-main"}
    assert read_git("symbolic-ref", "HEAD").strip() == "refs/heads/main"
    assert read_git("show", "refs/heads/main:base.txt") == "base\n"
    assert read_git("show", "refs/heads/alpha:alpha.txt") == "alpha\n"
    assert read_git("rev-parse", "refs/tags/off-main^{commit}") == read_git("rev-parse", "refs/heads/alpha")
    read_git("merge-base", "--is-ancestor", "refs/heads/main", "refs/heads/alpha")
    repeated = json.loads(run(root, "git", "export", str(target), git=git).stdout)
    assert repeated["outcome"] == "ok"
    assert repeated["data"]["status"] == "no_op" and repeated["data"]["mutated"] is False
    assert v2_payload(root, "branch.list", "branch", "list", "--all")["items"] == branches


def test_installed_retired_flag_precedes_repository_initialization(tmp_path: Path) -> None:
    result = json.loads(run(tmp_path, "init", "--json", status=2).stdout)
    assert result["error"]["code"] == "cli.removed_output_option"
    assert result["error"]["details"]["corrected_invocation"] == ["ait", "init"]
    assert not (tmp_path / ".ait").exists()


def test_installed_version_and_help_read_packaged_metadata_without_loading_native(tmp_path: Path) -> None:
    (tmp_path / "ait_py.py").write_text("raise AssertionError('loaded PyO3')\n")
    expected_version = _expected_version()
    metadata_path = Path(_cli_control.__file__).with_name("_cli_metadata.json.gz")
    with gzip.open(metadata_path, "rt", encoding="utf-8") as stream:
        raw_text = stream.read()
    assert expected_version not in raw_text
    raw_json = json.loads(raw_text)
    assert raw_json["controls"]["version"]["result"]["data"]["version"] == "$CARGO_PKG_VERSION"

    controls = metadata()["controls"]
    assert controls["version"]["result"]["data"]["version"] == resolve_cargo_version()
    assert __version__ == expected_version
    assert json.loads(run(tmp_path, "-V", block_native=True).stdout) == controls["version"]["result"]
    assert json.loads(run(tmp_path, "--version", block_native=True).stdout)["data"]["version"] == resolve_cargo_version()
    root = json.loads(run(tmp_path, block_native=True).stdout)
    assert root == controls["help"][""]["result"]
    assert json.loads(run(tmp_path, "commit", "--help", block_native=True).stdout) == (
        controls["help"]["commit"]["result"])
    for name in ("snapshot", "line"):
        assert name not in {child["name"] for child in root["data"]["children"]}
    aliases = v2_payload(tmp_path, "help", "worktree", "--help")
    assert "open" in next(item for item in aliases["children"] if item["name"] == "path")["aliases"]


def test_packaged_metadata_rejects_mismatched_literal_version(
    monkeypatch: pytest.MonkeyPatch, tmp_path: Path,
) -> None:
    metadata_path = Path(_cli_control.__file__).with_name("_cli_metadata.json.gz")
    with gzip.open(metadata_path, "rt", encoding="utf-8") as stream:
        payload = json.loads(stream.read())
    payload["controls"]["version"]["result"]["data"]["version"] = resolve_cargo_version() + "-injected-drift"
    stale_metadata = tmp_path / "_cli_metadata.json.gz"
    with gzip.open(stale_metadata, "wt", encoding="utf-8") as stream:
        json.dump(payload, stream)

    _cli_control.metadata.cache_clear()
    monkeypatch.setattr(_cli_control, "__file__", str(tmp_path / "_cli_control.py"))
    try:
        with pytest.raises(MetadataUnavailable, match="does not match package version"):
            _cli_control.metadata()
    finally:
        _cli_control.metadata.cache_clear()


@pytest.mark.parametrize("path,option,value_name", [
    (("blame",), "commit", "COMMIT_ID"),
    (("blame",), "via-parent", "VIA_PARENT_COMMIT_ID"),
    (("workflow", "ready"), "commit-message", "COMMIT_MESSAGE"),
    (("pull",), "branch", "BRANCH"),
    (("push",), "branch", "BRANCH"),
    (("release", "adapter", "check"), "branch", "BRANCH_NAME"),
    (("release", "adapter", "build"), "branch", "BRANCH_NAME"),
    (("release", "candidate", "create"), "branch", "BRANCH_NAME"),
])
def test_installed_help_uses_the_native_commit_and_branch_value_names(
    tmp_path: Path, path: tuple[str, ...], option: str, value_name: str,
) -> None:
    result = json.loads(run(tmp_path, *path, "--help").stdout)
    native = NativeRuntime().call("cli_help", list(path))
    assert native["exit_code"] == 0 and result == native["result"]
    argument = next(item for item in result["data"]["arguments"] if item.get("long") == option)
    assert argument["value_names"] == [value_name]


def test_installed_ready_help_and_sdk_metadata_keep_one_shot_explicit(tmp_path: Path) -> None:
    result = json.loads(run(tmp_path, "workflow", "ready", "--help").stdout)
    native = NativeRuntime().call("cli_help", ["workflow", "ready"])
    assert native["exit_code"] == 0 and result == native["result"]
    assert any(argument.get("long") == "run-ci-once" for argument in result["data"]["arguments"])
    request = metadata()["native_requests"]["python"]["cli_workflow_ready"]
    option = request["request_schema"]["properties"]["request"]["properties"]["run_ci_once"]
    assert option["default"] is False


def test_installed_refuses_the_native_only_operation_without_running_child(tmp_path: Path) -> None:
    result = json.loads(run(tmp_path, "current-source-cache", "run-cli", "--",
                            "echo", "--json", status=2).stdout)
    assert result["command"] == "current-source-cache.run-cli"
    assert result["error"]["code"] == "cli.unavailable_frontend_operation"
    assert result["data"]["operation_started"] is False


def test_installed_runtime_root_doctor_uses_current_commit_fields(tmp_path: Path) -> None:
    root = tmp_path / "repo"
    initialize(root)
    native = NativeRuntime().call("cli_doctor_runtime_root", str(root))
    result = json.loads(run(root, "doctor", "runtime-root", status=native["exit_code"]).stdout)
    assert result == native["result"]
    data = read_result_data(result, contract="ait-cli-result/v2", command="doctor.runtime-root")
    assert type(data["commit_ignored"]) is bool
    assert type(data["protected_from_commits"]) is bool
    assert data["protected_from_commits"] == (data["outside_repo"] or data["commit_ignored"])
    assert "snapshot_ignored" not in data and "protected_from_snapshots" not in data
    schema = metadata()["result_schemas"]["$defs"]["Doctor"]["properties"]
    assert schema["commit_ignored"]["type"] == schema["protected_from_commits"]["type"] == "boolean"
    assert "snapshot_ignored" not in schema and "protected_from_snapshots" not in schema


def test_installed_release_smoke_accepts_matching_core_and_metadata() -> None:
    adapter = runpy.run_path(str(Path(__file__).parents[1] / "release/release_adapter.py"))
    exec(adapter["installed_smoke_code"](_expected_version()), {})


def test_installed_industry_defaults_match_core_and_preserve_local_overrides(tmp_path: Path) -> None:
    root = tmp_path / "repo"
    root.mkdir()
    initialized = payload(root, "init")
    assert initialized["action"] == "initialized"
    project = Path(__file__).resolve().parents[1] / "pyproject.toml"
    manifest = (project.parent / tomllib.loads(project.read_text())["tool"]["maturin"]["manifest-path"]).resolve()
    templates = manifest.parents[3] / "rust/crates/ait-cli/resources/team_templates"
    role_inputs = list((templates / "roles").glob("*.md.in"))
    assert len(role_inputs) == 82 and {int(path.name.split("_", 1)[0]) for path in role_inputs} == set(range(82))
    profiles = list((templates / "industries").glob("*.md.in"))
    assert len([path for path in profiles if path.name != "README.md.in"]) == 9
    for group in ("roles", "industries", "company_roles"):
        for source in (templates / group).glob("*.md.in"):
            installed = root / "docs" / group / source.name.removesuffix(".in")
            assert installed.read_bytes() == source.read_bytes(), source.name
    role = next((root / "docs/roles").glob("60_*.md"))
    industry = root / "docs/industries/7_media.md"
    custom_role = role.read_text(encoding="utf-8") + "\nSDK local role priority.\n"
    custom_industry = industry.read_text(encoding="utf-8") + "\nSDK local industry selection.\n"
    role.write_text(custom_role, encoding="utf-8")
    industry.write_text(custom_industry, encoding="utf-8")
    payload(root, "init")
    assert role.read_text(encoding="utf-8") == custom_role
    assert industry.read_text(encoding="utf-8") == custom_industry


def test_installed_industry_selector_preserves_the_native_contract_without_sessions(tmp_path: Path) -> None:
    root = tmp_path / "repo"
    initialize(root)
    help_result = json.loads(run(root, "config", "set", "--help").stdout)
    assert any(argument.get("long") == "industry" for argument in help_result["data"]["arguments"])

    # The pure configuration binding selects a profile without session deployment.
    # Returning to profile 0 through the CLI has no starter seats to prepare.
    selected = NativeRuntime().call("task_workflow_config_set", str(root), payload={"industry": 3})
    assert selected["industry"]["id"] == 3
    assert selected["industry"]["profile_path"] == "docs/industries/3_software.md"
    assert selected["industry"]["status"] == "synced"
    assert "team_bootstrap" not in selected and "industry_deployment" not in selected
    assert payload(root, "config", "show")["industry"]["id"] == 3

    reset = payload(root, "config", "set", "--industry", "0")
    assert reset["industry"]["id"] == 0
    assert reset["industry"]["mode"] == "existing_ait_workflow"
    assert reset["agent_teams"] is True and "team_bootstrap" not in reset
    assert reset["industry_deployment"] == {"status": "ready", "seats": [], "work_started": False}
    assert payload(root, "config", "show")["industry"]["id"] == 0

    protected = [root / name for name in (".ait/config.json", "AGENTS.md", "CLAUDE.md")]
    before = [path.read_bytes() for path in protected]
    for selector in ("-1", "9"):
        failure = json.loads(run(root, "config", "set", "--industry", selector, status=1).stdout)
        assert failure["command"] == "config.set" and failure["outcome"] == "error"
        assert f"Unknown industry ID {selector}" in failure["error"]["message"]
        assert [path.read_bytes() for path in protected] == before
    failure = json.loads(run(root, "config", "set", "--industry", "software", status=2).stdout)
    assert failure["data"]["operation_started"] is False
    assert [path.read_bytes() for path in protected] == before


@pytest.mark.parametrize("mismatch", ["version", "metadata"])
def test_installed_release_smoke_rejects_mismatched_core_or_metadata(
    monkeypatch: pytest.MonkeyPatch, mismatch: str,
) -> None:
    adapter = runpy.run_path(str(Path(__file__).parents[1] / "release/release_adapter.py"))
    if mismatch == "version":
        info = NativeRuntime().binding_info()
        info = info | {"version": str(int(info["version"].split(".")[0]) + 1) + ".0.0"}
        monkeypatch.setattr(NativeRuntime, "binding_info", lambda _self: info)
        message = "Installed Core version does not match the release"
    else:
        inventory = metadata() | {"source_sha256": "0" * 64}
        monkeypatch.setattr(_cli_control, "metadata", lambda: inventory)
        message = "Packaged CLI metadata does not match installed Core inventory"
    with pytest.raises(AssertionError, match=message):
        exec(adapter["installed_smoke_code"](_expected_version()), {})


@pytest.mark.parametrize("optimization, reason", [
    ("0", "Packaged CLI metadata does not match installed Core inventory"),
    ("1", "Python wheel smoke requires assertions"),
])
def test_installed_release_smoke_rejects_metadata_mismatch_in_fresh_process(
    optimization: str, reason: str,
) -> None:
    adapter = runpy.run_path(str(Path(__file__).parents[1] / "release/release_adapter.py"))
    code = (
        "from ait_python import _cli_control\n"
        "inventory = _cli_control.metadata() | {'source_sha256': '0' * 64}\n"
        "_cli_control.metadata = lambda: inventory\n"
        + adapter["installed_smoke_code"](_expected_version())
    )
    environment = os.environ.copy()
    environment.pop("PYTHONPATH", None)
    environment["PYTHONOPTIMIZE"] = optimization
    result = subprocess.run([sys.executable, "-c", code], env=environment,
                            capture_output=True, text=True, timeout=60)
    assert result.returncode != 0 and reason in result.stderr


def test_packaged_executable_descriptors_match_python_command_registry() -> None:
    parser = cli.build_parser()
    for descriptor in metadata()["result_descriptors"]:
        if not descriptor.get("request") or not descriptor.get("pyo3_export"):
            continue
        for spelling in (descriptor["canonical_input"], *descriptor["compatibility_inputs"]):
            current = parser
            for part in spelling.split():
                if part.startswith("<"):
                    break
                assert part in current._help_commands, (descriptor["operation"], spelling)
                current = current._help_commands[part]
            if current._capture_parser is not None and descriptor["operation"] == "commit.create":
                current = current._capture_parser
            assert current._defaults.get("operation") == descriptor["operation"], spelling


def test_every_parser_route_resolves_in_the_selected_extension() -> None:
    runtime = NativeRuntime()
    inventory = runtime.call("cli_command_inventory")
    assert inventory == metadata()
    descriptors = {row["operation"]: row for row in inventory["result_descriptors"]}
    native = {row["canonical_command"]: row["facade"]["python"] for row in inventory["commands"]
              if row.get("facade", {}).get("python")}
    observed: set[str] = set()
    seen: set[argparse.ArgumentParser] = set()

    def visit(parser: argparse.ArgumentParser) -> None:
        if parser in seen:
            return
        seen.add(parser)
        for removed in ("--json", "--full"):
            assert removed not in parser._option_string_actions
        operation = parser.get_default("operation")
        completion = parser.get_default("completion_binding")
        binding = parser.get_default("binding")
        if binding is not None:
            signature = inspect.signature(runtime.resolve_callable(native[operation]))
            observed.add(operation)
            if completion is not None:
                descriptor = descriptors[operation]
                assert completion.export == descriptor["pyo3_export"] == native[operation]
                assert {field for _, field in completion.fields} == {
                    field["name"] for field in descriptor["request"]["fields"]}
                native_request = inventory["native_requests"]["python"][completion.export]["request_schema"]
                assert {field for _, field in completion.fields} == set(
                    native_request["properties"]["request"]["properties"])
                signature.bind("/not-invoked", {})
            else:
                assert native[operation] == "cli_" + operation.replace(".", "_").replace("-", "_")
                options = {name: None for _, name in binding.native_options(native[operation])}
                if binding.payload:
                    options["payload"] = {}
                signature.bind(*([None] * (int(binding.repository) + len(binding.positional))), **options)
        for action in parser._actions:
            if isinstance(action, argparse._SubParsersAction):
                for child in action.choices.values():
                    visit(child)
        capture = getattr(parser, "_capture_parser", None)
        if capture is not None:
            visit(capture)

    visit(cli.build_parser())
    assert observed == native.keys()


@pytest.mark.parametrize("dirty", [True, False])
def test_installed_bound_task_capture_finish_and_native_presentations(tmp_path: Path, dirty: bool) -> None:
    root = tmp_path / "repo"
    initialize(root)
    card = root / "docs/sprints/fixture.md"
    card.parent.mkdir(parents=True, exist_ok=True)
    original = ("# Fixture [plan-ref: binding/fixture]\n\n"
                "- [ ] Finish fixture. [ref: binding/finish]\n"
                "- [ ] Preserve sibling. [ref: binding/sibling]\n")
    card.write_text(original)
    edit = tmp_path / "edit"
    started = v2_payload(root, "task.start", "task", "start", "--from", "docs/sprints/fixture.md#binding/finish",
                         "--intent", "Exercise installed Python services", "--edit-root", str(edit), "--local")
    task = started["task_id"]
    assert Path(started["worktree"]["path"]).resolve() == edit.resolve()
    assert (edit / ".aitignore").is_file()
    (edit / "result.txt").write_text("native service applied\n")
    captured = v2_payload(edit, "commit.create", "commit", task, "--message", "Capture Python fixture")
    commit = captured["commit_id"]
    summary = v2_payload(edit, "commit.show", "commit", "show", commit)
    assert "files" not in summary and summary["commit_id"] == commit
    shown = v2_payload(edit, "commit.show", "commit", "show", commit, "--files")
    assert shown["commit_id"] == commit
    assert shown["files"]
    for selector in ("--commit",):
        selected = v2_payload(edit, "worktree.status", "worktree", "status", selector, commit)
        assert selected["baseline_commit_id"] == commit
        assert selected["baseline_branch_name"] is None
        assert "baseline_snapshot_id" not in selected and "native_result" not in selected
    current = v2_payload(edit, "worktree.status", "worktree", "status")
    branch = current["current_branch"]
    assert current["baseline_branch_name"] == branch
    selected = v2_payload(edit, "worktree.status", "worktree", "status", "--branch", branch)
    assert selected["baseline_branch_name"] == branch
    clean = v2_payload(edit, "diff", "diff")
    assert clean == NativeRuntime().call("cli_diff", str(edit), {})["result"]["data"]
    if dirty:
        (edit / "result.txt").write_text("native service applied twice\n")
    runtime = NativeRuntime()
    completion = runtime.call("cli_task_show", str(edit), {"task_id": task, "local": True})
    assert json.loads(run(edit, "task", "show", task, "--local").stdout) == completion["result"]
    missing = run(edit, "commit", "show", "SNP-000000000000", status=1)
    failure = json.loads(missing.stdout)
    assert failure["command"] == "commit.show"
    assert failure["error"]["message"] == "Unknown commit or tag: SNP-000000000000"
    run(edit, "task", "show", task, "--local", "--remote", "origin", status=2)
    arguments = ["task", "finish", task, "--local"]
    if dirty:
        arguments += ["--message", "Finish dirty Python fixture"]
    finished = v2_payload(edit, "task.finish", *arguments)
    assert finished["closeout_status"] == "complete"
    assert finished["plan_checklist_closeout"]["status"] == "synced"
    assert card.read_text() == original.replace("- [ ] Finish", "- [x] Finish", 1)
    assert (root / "result.txt").read_text() == "native service applied" + (" twice" if dirty else "") + "\n"
    # Recovery reads the native receipt rather than reapplying the candidate.
    repeated = v2_payload(root, "task.finish", "task", "finish", task, "--local")
    assert repeated["execution_status"] == "already_finished"
    assert repeated["result_commit_id"] == finished["result_commit_id"]


def test_installed_commit_branch_and_historical_ids_preserve_identity_and_workspace(tmp_path: Path) -> None:
    root = tmp_path / "repo"
    initialize(root)
    card = root / "docs/sprints/vocabulary.md"
    card.parent.mkdir(parents=True, exist_ok=True)
    card.write_text("# Vocabulary [plan-ref: binding/vocabulary]\n\n"
                    "- [ ] Record source. [ref: binding/source]\n"
                    "- [ ] Merge source. [ref: binding/target]\n"
                    "- [ ] Resolve conflict. [ref: binding/conflict]\n", encoding="utf-8")

    def start(name: str) -> tuple[str, Path]:
        edit = tmp_path / name
        data = v2_payload(root, "task.start", "task", "start", "--local", "--edit-root", str(edit),
                          "--intent", name, "--from", f"docs/sprints/vocabulary.md#binding/{name}")
        return data["task_id"], edit

    source_task, source = start("source")
    _, target = start("target")
    conflict_task, conflict_tree = start("conflict")
    branch_name = "SNP-111111111111"
    filename = f"snapshot_line_{branch_name}.txt"
    old = f"snapshot line {branch_name}"
    new = "snapshot line SNP-222222222222"
    (source / filename).write_text(old + "\n", encoding="utf-8")
    first = v2_payload(source, "commit.create", "commit", source_task, "-m", old)["commit_id"]
    (source / filename).write_text(new + "\n", encoding="utf-8")
    second = v2_payload(source, "commit.create", "commit", source_task, "-m", new)["commit_id"]
    assert first.startswith("CMT-") and second.startswith("CMT-") and first != second
    history = v2_payload(source, "commit.list", "commit", "list", "--all")["items"]
    assert [row["commit_id"] for row in history].count(first) == 1
    assert [row["commit_id"] for row in history].count(second) == 1
    shown = v2_payload(source, "commit.show", "commit", "show", second)
    assert v2_payload(source, "commit.show", "commit", "show", "SNP-" + second[4:]) == shown
    assert first in shown["parent_commit_ids"] and shown["message"] == new
    diff = v2_payload(source, "commit.diff", "commit", "diff", "SNP-" + first[4:], second)
    assert diff["old_commit_id"] == first and diff["new_commit_id"] == second
    file_diff = next(row["text"] for row in diff["files"] if row["path"] == filename)
    assert f"-{old}\n+{new}\n" in file_diff["diff"]

    limited = v2_payload(source, "commit.diff", "commit", "diff", first, second,
                         "--max-bytes", "7")
    native = NativeRuntime().call("cli_commit_diff", str(source), {
        "old_commit_id": first, "new_commit_id": second, "max_bytes": 7,
    })
    assert native["exit_code"] == 0
    assert limited == read_result_data(native["result"], contract="ait-cli-result/v2", command="commit.diff")
    limited_file = next(row["text"] for row in limited["files"] if row["path"] == filename)
    assert limited_file == {"status": "oversized"}

    assert v2_payload(source, "commit.is-ancestor", "commit", "is-ancestor", second, first,
                      status=1)["is_ancestor"] is False
    assert v2_payload(source, "commit.show", "commit", "show", "CMT-000000000000",
                      status=1, outcome="error") == {}

    branch = v2_payload(root, "branch.create", "branch", "create", branch_name, "--from-commit", first)
    assert branch["head_commit_id"] == first and branch["branch_name"] == branch_name
    listed = v2_payload(root, "branch.list", "branch", "list")
    assert branch_name in {row["branch_name"] for row in listed["items"]}
    native_listed = NativeRuntime().call("cli_branch_list", str(root), {})
    assert native_listed["exit_code"] == 0
    assert listed == read_result_data(native_listed["result"], contract="ait-cli-result/v2", command="branch.list")
    v2_payload(root, "branch.create", "branch", "create", "source-line", "--from-commit", "SNP-" + second[4:])
    assert v2_payload(root, "branch.show", "branch", "show", branch_name) == v2_payload(
        root, "branch.show", "branch", "show", branch_name)
    merged = v2_payload(target, "branch.merge", "branch", "merge", "source-line")
    assert merged["status"] == "fast_forward" and merged["source_commit_id"] == second
    assert (target / filename).read_text(encoding="utf-8") == new + "\n"
    (conflict_tree / filename).write_text("different snapshot line\n", encoding="utf-8")
    v2_payload(conflict_tree, "commit.create", "commit", conflict_task, "-m", "Conflicting file")
    conflict = v2_payload(conflict_tree, "branch.merge", "branch", "merge", "source-line", outcome="blocked")
    assert conflict["conflict_paths"] == [filename]
    v2_payload(conflict_tree, "branch.merge", "branch", "merge", "--abort")
    v2_payload(source, "task.finish", "task", "finish", source_task, "--local")
    v2_payload(root, "branch.switch", "branch", "switch", branch_name)
    assert (root / filename).read_text(encoding="utf-8") == new + "\n"
    v2_payload(root, "branch.switch", "branch", "switch", branch_name, "--restore", "--force")
    assert (root / filename).read_text(encoding="utf-8") == old + "\n"


def test_installed_cleanup_zero_limit_keeps_native_domain_exits(tmp_path: Path) -> None:
    root = tmp_path / "repo"
    initialize(root)
    result = run(root, "branch", "cleanup", "--limit", "0", status=1)
    assert result.stderr == ""
    error = json.loads(result.stdout)
    read_result_data(error, contract="ait-cli-result/v2", command="branch.cleanup")
    assert error["outcome"] == "error" and "greater than zero" in error["error"]["message"]
    cleanup = v2_payload(root, "worktree.cleanup", "worktree", "cleanup", "--dry-run", "--limit", "0")
    assert cleanup["removed_count"] == 0 and cleanup["removed_rows"] == []


def test_installed_tasks_preserve_the_admitted_branch_through_finish_and_retry(tmp_path: Path) -> None:
    root = tmp_path / "repo"
    initialize(root)
    seed = tmp_path / "seed"
    started = start_bound_task(root, seed, "Seed branch fixture")
    (seed / "base.txt").write_text("base\n")
    finished = v2_payload(seed, "task.finish", "task", "finish", started["task_id"], "--local",
                          "--message", "Accepted base")
    base = finished["result_commit_id"]
    alpha = v2_payload(root, "branch.create", "branch", "create", "alpha", "--from-commit", base)
    v2_payload(root, "branch.switch", "branch", "switch", "alpha")

    default = tmp_path / "default"
    main_task = start_bound_task(root, default, "Default main")
    assert main_task["binding"]["target_branch"] == "main"
    main_finished = v2_payload(default, "task.finish", "task", "finish", main_task["task_id"], "--local")
    assert main_finished["target_branch"] == "main"

    card = root / "docs/sprints/branch.md"
    card.parent.mkdir(parents=True, exist_ok=True)
    card.write_text("# Branch [plan-ref: binding/branch]\n\n- [ ] Advance alpha. [ref: binding/alpha]\n")
    edit = tmp_path / "alpha"
    branch_task = v2_payload(root, "task.start", "task", "start", "--from", "docs/sprints/branch.md#binding/alpha",
                             "--intent", "Advance alpha", "--local", "--target-branch", "alpha",
                             "--edit-root", str(edit))
    binding = branch_task["binding"]
    assert binding["target_branch"] == "alpha" and binding["target_branch_id"] == alpha["branch_id"]
    assert binding["base_commit_id"] == base
    (edit / "alpha.txt").write_text("independent branch\n")
    closed = v2_payload(edit, "task.finish", "task", "finish", branch_task["task_id"], "--local",
                        "--message", "Alpha source")
    assert closed["target_branch"] == "alpha"
    assert closed["binding"]["target_branch_id"] == alpha["branch_id"]
    assert closed["local_finish"]["target_branch"] == "alpha"
    assert closed["local_finish"]["target_branch_id"] == alpha["branch_id"]
    assert "target_line" not in closed["local_finish"] and "target_line_id" not in closed["local_finish"]
    assert closed["local_finish"]["result_commit_id"] == closed["result_commit_id"]
    assert "landed_snapshot_id" not in closed["local_finish"]
    assert v2_payload(root, "branch.show", "branch", "show", "main")["head_commit_id"] == base
    assert v2_payload(root, "branch.show", "branch", "show", "alpha")["head_commit_id"] == closed["result_commit_id"]

    replay = v2_payload(root, "task.finish", "task", "finish", branch_task["task_id"], "--local")
    assert replay["execution_status"] == "already_finished"
    assert replay["result_commit_id"] == closed["result_commit_id"]
    assert replay["binding"] == closed["binding"]


def test_installed_remote_branch_admission_rejects_before_plan_or_worktree_writes(
    tmp_path: Path,
) -> None:
    root = tmp_path / "repo"
    initialize(root)
    original = {str(path.relative_to(root)): path.read_bytes() for path in root.rglob("*") if path.is_file()}
    edit = tmp_path / "remote-branch"
    arguments = ["task", "start", "--from", "docs/missing.md#ref",
                 "--intent", "Refuse direct remote branch", "--remote", "origin",
                 "--target-branch", "alpha", "--edit-root", str(edit)]
    failed = json.loads(run(root, *arguments, status=1).stdout)
    assert failed["outcome"] == "error"
    assert "non-main" in failed["error"]["message"]
    assert not edit.exists()
    current = {str(path.relative_to(root)): path.read_bytes() for path in root.rglob("*") if path.is_file()}
    assert current == original


@pytest.mark.parametrize("raw_first", [False, True])
def test_installed_abandon_preserves_raw_errors_and_typed_cleanup_retry(tmp_path: Path, raw_first: bool) -> None:
    root = tmp_path / "repo"
    initialize(root)
    card = root / "docs/sprints/abandon.md"
    card.parent.mkdir(parents=True, exist_ok=True)
    card.write_text("# Abandon [plan-ref: binding/abandon]\n\n- [ ] Abandon. [ref: binding/abandon]\n", encoding="utf-8")
    edit = tmp_path / "SNP-111111111111" / "edit"
    edit.parent.mkdir()
    started = v2_payload(root, "task.start", "task", "start", "--from", "docs/sprints/abandon.md#binding/abandon",
                         "--intent", "Preserve raw abandon behavior", "--edit-root", str(edit), "--local")
    task = started["task_id"]
    assert Path(started["worktree"]["path"]).resolve() == edit.resolve()
    runtime = NativeRuntime()

    def raw_abandon() -> None:
        with pytest.raises(ValueError, match="owned worktree cleanup is incomplete"):
            runtime.call("task_abandon_operation", str(root), task, local=True)

    arguments = ("task", "abandon", task, "--local")
    if raw_first:
        raw_abandon()
    first = v2_payload(root, "task.abandon", *arguments, status=1, outcome="partial")
    assert first["status"] == "abandoned" and first["already_abandoned"] is raw_first
    assert first["bound_worktree_cleanup"]["status"] == "failed"
    assert first["next_action"]["code"] == "resume_task_abandon_cleanup"
    assert first["next_action"]["command"] == f"ait task abandon {task} --local"
    if not raw_first:
        raw_abandon()
    retry = v2_payload(root, "task.abandon", *arguments, status=1, outcome="partial")
    assert retry["closed_at"] == first["closed_at"] and retry["already_abandoned"] is True
    assert edit.is_dir()
    v2_payload(root, "worktree.remove", "worktree", "remove", started["worktree"]["name"], "--delete-path", "--yes")
    recovered = v2_payload(root, "task.abandon", *arguments)
    raw = runtime.call("task_abandon_operation", str(root), task, local=True)
    assert recovered["already_abandoned"] is True and recovered["closed_at"] == first["closed_at"]
    assert raw["exit_code"] == 0 and raw["payload"]["status"] == "abandoned"
    assert "contract" not in raw and not edit.exists()


def test_installed_external_update_help_calls_the_selector_a_commit(tmp_path: Path) -> None:
    output = run(tmp_path, "external", "update", "--help")
    args = json.loads(output.stdout)["data"]["arguments"]
    selector = next(arg for arg in args if arg.get("long") == "to")
    assert selector["value_names"] == ["COMMIT"]


@pytest.mark.parametrize("prefix", ["CMT-", "SNP-"])
def test_installed_external_update_resolves_both_prefixes_and_writes_native_pin(tmp_path: Path, prefix: str) -> None:
    root = tmp_path / "repo"
    initialize(root)
    card = root / "docs/sprints/external.md"
    card.parent.mkdir(parents=True, exist_ok=True)
    card.write_text("# External [plan-ref: binding/external]\n\n- [ ] Record. [ref: binding/external]\n", encoding="utf-8")
    edit = tmp_path / "edit"
    started = v2_payload(root, "task.start", "task", "start", "--from", "docs/sprints/external.md#binding/external",
                         "--intent", "Record external inputs", "--edit-root", str(edit), "--local")
    task = started["task_id"]
    filename = "literal snapshot line.txt"
    path = edit / filename
    path.write_text("old snapshot line\n", encoding="utf-8")
    old = v2_payload(edit, "commit.create", "commit", task, "-m", "Old input")["commit_id"]
    path.write_text("new snapshot line\n", encoding="utf-8")
    new = v2_payload(edit, "commit.create", "commit", task, "-m", "New input")["commit_id"]
    v2_payload(edit, "task.finish", "task", "finish", task, "--local")

    (root / "ait-external.toml").write_text(
        '[[external]]\nname = "released-source"\nrepo_name = "repo"\nrepository_index = 0\n'
        'remote = "origin"\nline = "main"\n' + f'snapshot = "SNP-{old[4:]}"\n'
        'materialize_to = ".ait-external/released-source"\nlicense = "Apache-2.0"\n',
        encoding="utf-8",
    )
    v2_payload(root, "external.update", "external", "update", "--no-recursive")
    materialized = root / ".ait-external" / "released-source" / filename
    assert materialized.read_text(encoding="utf-8") == "old snapshot line\n"
    updated = v2_payload(root, "external.update", "external", "update", "released-source",
                         "--to", prefix + new[4:], "--no-recursive")
    change = updated["changed_pins"][0]
    assert change["previous_commit_id"] == old and change["new_commit_id"] == new
    assert materialized.read_text(encoding="utf-8") == "new snapshot line\n"
    lock = tomllib.loads((root / "ait-external.lock").read_text(encoding="utf-8"))
    node = lock["node"][0]
    assert node["commit"] == "CMT-" + new[4:]
    assert node["branch"] == "main"
    assert "snapshot" not in node and "line" not in node


@pytest.mark.parametrize("topic,expected", [
    ("inventory", "ait commit list --all"),
    ("finish", "sync the target branch, complete the Task"),
])
def test_installed_workflow_guides_use_public_vocabulary(tmp_path: Path, topic: str, expected: str) -> None:
    root = tmp_path / "repo"
    initialize(root)
    data = v2_payload(root, "workflow.guide", "workflow", "guide", topic)
    assert expected in json.dumps(data)
    for command, operation in ((("workflow", "guide", topic), "workflow.guide"),
                               (("review", "code", "template"), "review.code.template")):
        failure = json.loads(run(tmp_path, *command, status=1).stdout)
        assert failure["command"] == operation and failure["error"]["code"] == "REPOSITORY_UNAVAILABLE"


def test_installed_partial_finish_keeps_receipt_and_recovers_without_another_commit(tmp_path: Path) -> None:
    root = tmp_path / "repo"
    initialize(root)
    payload(root, "config", "set", "--post-finish-hooks", json.dumps([
        {"run": [sys.executable, "-c", "raise SystemExit(9)"], "on_failure": "fail"},
    ]))
    card = root / "docs/sprints/partial.md"
    card.parent.mkdir(parents=True, exist_ok=True)
    card.write_text("# Partial [plan-ref: binding/partial]\n\n- [ ] Finish. [ref: binding/finish]\n", encoding="utf-8")
    edit = tmp_path / "edit"
    started = v2_payload(root, "task.start", "task", "start", "--from", "docs/sprints/partial.md#binding/finish",
                         "--intent", "Preserve accepted apply", "--edit-root", str(edit), "--local")
    task = started["task_id"]
    (edit / "proof.txt").write_text("applied once\n", encoding="utf-8")
    finished = v2_payload(edit, "task.finish", "task", "finish", task, "--local", "--message", "Accepted source",
                          status=3, outcome="partial")
    assert finished["execution_status"] == "applied"
    assert finished["post_finish_hooks"]["status"] == "failed"
    commit_id = finished["result_commit_id"]
    assert finished["post_finish_hooks"]["current_head_commit_id"] == commit_id
    assert "current_head_snapshot_id" not in finished["post_finish_hooks"]
    history = v2_payload(root, "commit.list", "commit", "list", "--all")["items"]
    repeated = v2_payload(root, "task.finish", "task", "finish", task, "--local")
    assert repeated["result_commit_id"] == commit_id and repeated["execution_status"] == "already_finished"
    assert v2_payload(root, "commit.list", "commit", "list", "--all")["items"] == history
    assert (root / "proof.txt").read_text(encoding="utf-8") == "applied once\n"


@contextmanager
def remote_fixture():
    observed: list[tuple[str, str, object]] = []
    state = {"fail": False, "revision": 41}
    prefix = "/v1/native/repository-authorities/7"

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *_args):
            pass

        def handle_request(self):
            data = self.rfile.read(int(self.headers.get("Content-Length", 0)))
            try:
                body = json.loads(data) if data else None
            except (UnicodeError, ValueError):
                body = data
            observed.append((self.command, self.path, body))
            status = 200
            if self.command == "GET" and self.path == "/v1/handshake":
                response = {"ready": True, "authority_backend": "binary_v0",
                            "contract_version": "ait.agent_server_protocol.v2",
                            # Synthetic peer version; no relation to component Cargo authority.
                            "repository_identity": "repository_index", "package_version": "0.0.0-fixture",
                            "ci_capabilities": {"repository_pack_storage": {
                                "contract": "ait.repository.pack_storage.v1", "supported": True},
                                "remote_sync_capabilities": {"zstd_pack_bulk": True,
                                    "zstd_pack_bulk_download": True, "snapshot_dag_v2": True}}}
            elif self.command == "GET" and self.path == prefix:
                response = {"repository": {"repository_index": 7, "repository_name": "binding-fixture",
                            "namespace": "", "policy_flags": 0, "tombstoned": False}}
                if "task" in state:
                    response["repository"]["snapshot_capture_binding_contract"] = "ait.snapshot_capture_binding.v2"
            elif self.command == "GET" and self.path == prefix + "/tasks/RPT-1" and "task" in state:
                response = state["task"]
            elif self.command == "POST" and self.path == "/v1/native/repository-authorities":
                assert body["user_name"] == "Python binding fixture"
                response = {"repository": {"repository_index": 7}, "actor_key_index": 0}
            elif self.command == "GET" and self.path.split("?")[0] == prefix + "/sprints":
                response = []
            elif self.command == "GET" and "/sprints/" in self.path:
                status, response = 400, {"detail": "record index out of bounds for file 'plan.bin'"}
            elif "/remote-sync/zstd-bulk/" in self.path:
                if self.command == "GET":
                    status, response = 404, {"detail": "repository pack is absent"}
                elif self.command == "PUT":
                    response = {"repo_name": "binding-fixture", "pack_id": self.path.rsplit("/", 1)[1],
                                "stored": True, "pack_bytes": len(data), "raw_binary_upload": True}
                else:
                    response = {"repo_name": "binding-fixture", "remote_line": None, "line_update": None}
                    for field, key in (("snapshots", "snapshot_id"), ("object_packs", "pack_id"), ("tree_packs", "pack_id")):
                        response["committed_" + ("snapshot_ids" if field == "snapshots" else field[:-1] + "_ids")] = [row[key] for row in body[field]]
                    response["upserted_snapshots"] = len(body["snapshots"])
            elif self.command == "POST" and (self.path == prefix + "/sprints" or self.path.endswith("/revisions")):
                if state["fail"]:
                    status, response = 503, {"detail": "injected Python Plan publication failure"}
                else:
                    state["revision"] += 1
                    response = {**body, "repo_name": "binding-fixture", "plan_id": "PR-42",
                                "plan_revision_id": f"plan-revision:{state['revision']}",
                                "head_revision_id": f"plan-revision:{state['revision']}"}
            else:
                status, response = 404, {"detail": f"unexpected {self.command} {self.path}"}
            encoded = json.dumps(response).encode()
            self.send_response(status)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(encoded)))
            self.end_headers()
            self.wfile.write(encoded)

        do_GET = do_POST = do_PUT = handle_request

    server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    try:
        yield f"http://127.0.0.1:{server.server_port}", observed, state
    finally:
        server.shutdown()
        server.server_close()
        thread.join()


def test_installed_remote_recovery_preserves_missing_base_authority_error(tmp_path: Path) -> None:
    root = tmp_path / "repo"
    initialize(root)
    with remote_fixture() as (url, observed, state):
        # A current disposable legacy-shape reply, with no Finish capability.
        state["task"] = {"task_id": "RPT-1", "repo_name": "binding-fixture", "status": "active",
                         "current_patchset_id": None, "successful_land": None}
        configuration = root / ".ait/config.json"
        config = json.loads(configuration.read_text())
        config.update(repo_name="binding-fixture", repository_index=7, id_namespace_prefix="", default_remote="origin",
                      remotes={"origin": {"remote_id": 1, "url": url, "repo_name": "binding-fixture",
                                          "created_at": "2026-12-03T00:00:00Z"}})
        configuration.write_text(json.dumps(config))
        registrations = sorted((root / ".ait/worktrees").glob("*.json"))
        aliases = sorted((root / ".ait-worktree-links").glob("*"))
        results = []
        for dry_run in (True, False):
            request = {"task_id": "RPT-1", "remote_name": "origin", "dry_run": dry_run}
            native = NativeRuntime().call("cli_worktree_recover_task", str(root), request)
            arguments = ["worktree", "recover-task", "RPT-1", "--remote", "origin"]
            if dry_run:
                arguments.append("--dry-run")
            result = json.loads(run(root, *arguments, status=1).stdout)
            assert native["exit_code"] == 1 and result == native["result"]
            assert result["command"] == "worktree.recover-task" and result["outcome"] == "error"
            assert "verified original base Commit" in result["error"]["message"]
            results.append(result)
        assert results[0] == results[1]
        assert sorted((root / ".ait/worktrees").glob("*.json")) == registrations
        assert sorted((root / ".ait-worktree-links").glob("*")) == aliases
        assert sum(path.endswith("/tasks/RPT-1") for _, path, _ in observed) == 4
        assert all(method == "GET" for method, _, _ in observed)


def test_installed_recreate_retains_registered_task_and_owned_commit(tmp_path: Path) -> None:
    root = tmp_path / "repo"
    initialize(root)
    card = root / "docs/sprints/recreate.md"
    card.parent.mkdir(parents=True, exist_ok=True)
    card.write_text("# Recreate [plan-ref: binding/recreate]\n\n"
                    "- [ ] Restore checkout. [ref: binding/restore]\n", encoding="utf-8")
    edit = tmp_path / "edit"
    started = v2_payload(root, "task.start", "task", "start", "--local", "--edit-root", str(edit),
                         "--intent", "Restore the registered owned commit",
                         "--from", "docs/sprints/recreate.md#binding/restore")
    task, name = started["task_id"], started["worktree"]["name"]
    (edit / "owned.txt").write_text("exact owned source\n", encoding="utf-8")
    commit = v2_payload(edit, "commit.create", "commit", task, "-m", "Capture owned source")["commit_id"]
    edit.rename(tmp_path / "lost-checkout")
    preview = json.loads(run(root, "worktree", "recreate", name, "--dry-run").stdout)
    native = NativeRuntime().call("cli_worktree_recreate", str(root), {"name": name, "dry_run": True})
    assert native["exit_code"] == 0 and preview == native["result"]
    assert not edit.exists()
    assert preview["data"]["recreate"]["candidate"]["commit_id"] == commit
    restored = v2_payload(root, "worktree.recreate", "worktree", "recreate", name)
    assert restored["bound_task_id"] == task and restored["head_commit_id"] == commit
    assert restored["workspace_status_after"] == "clean"
    assert (edit / "owned.txt").read_text(encoding="utf-8") == "exact owned source\n"
    shown = payload(root, "worktree", "show", name)
    assert shown["bound_task_id"] == task
    assert shown["fork_commit_id"] == started["worktree"]["fork_commit_id"]


def test_installed_remote_plan_publication_error_and_recovery(tmp_path: Path) -> None:
    root = tmp_path / "repo"
    initialize(root)
    card = root / "docs/sprints/remote.md"
    card.parent.mkdir(parents=True, exist_ok=True)
    card.write_text("# Remote [plan-ref: binding/remote]\n\n- [ ] Publish. [ref: binding/publish]\n")
    with remote_fixture() as (url, observed, state):
        configuration = root / ".ait/config.json"
        config = json.loads(configuration.read_text())
        config.update(repo_name="binding-fixture", repository_index=7, default_remote="origin",
                      remotes={"origin": {"remote_id": 1, "url": url, "repo_name": "binding-fixture",
                                          "created_at": "2026-10-26T00:00:00Z"}})
        configuration.write_text(json.dumps(config))
        payload(root, "plan", "sync", str(card.relative_to(root)), "--local")
        state["fail"] = True
        failed = run(root, "plan", "sync", str(card.relative_to(root)), "--remote", "origin", status=1)
        assert "injected Python Plan publication failure" in failed.stderr + failed.stdout
        assert "[ ] Publish" in card.read_text()
        state["fail"] = False
        published = payload(root, "plan", "sync", str(card.relative_to(root)), "--remote", "origin")
        assert published["status"] == "ok"
        prefix = "/v1/native/repository-authorities/7"
        assert any(method == "POST" and path == prefix + "/sprints" and body["actor_key_index"] == 0
                   for method, path, body in observed)
        assert any(method == "PUT" and "/object-packs/" in path for method, path, _ in observed)
        assert any(method == "POST" and path.endswith("/zstd-bulk/commit") for method, path, _ in observed)
