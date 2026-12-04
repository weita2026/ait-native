from __future__ import annotations

import json
from pathlib import Path

import pytest

from ait_python import cli
from ait_python.runtime import NativeRuntime


@pytest.mark.parametrize("canonical,legacy", [
    (["commit", "LPT-1", "-m", "snapshot line message"],
     ["snapshot", "create", "LPT-1", "-m", "snapshot line message"]),
    (["commit", "list", "--all"], ["snapshot", "list", "--all"]),
    (["commit", "show", "snapshot-line-tag", "--files"],
     ["snapshot", "show", "snapshot-line-tag", "--files"]),
    (["commit", "diff", "SNP-000000000000", "snapshot-line-tag"],
     ["snapshot", "diff", "SNP-000000000000", "snapshot-line-tag"]),
    (["commit", "ancestry", "snapshot-line-tag", "--descendants", "--limit", "2"],
     ["snapshot", "ancestry", "snapshot-line-tag", "--descendants", "--limit", "2"]),
    (["commit", "is-ancestor", "SNP-000000000000", "snapshot-line-tag"],
     ["snapshot", "is-ancestor", "SNP-000000000000", "snapshot-line-tag"]),
    (["commit", "merge-base", "left", "right", "--all"],
     ["snapshot", "merge-base", "left", "right", "--all"]),
    (["commit", "restore-lines", "SNP-000000000000", "snapshot_line.py", "--line", "3"],
     ["snapshot", "restore-lines", "SNP-000000000000", "snapshot_line.py", "--line", "3"]),
    (["commit", "revert", "snapshot-line-tag", "--dry-run"],
     ["snapshot", "revert", "snapshot-line-tag", "--dry-run"]),
    (["commit", "replay", "snapshot-line-tag", "--force"],
     ["snapshot", "replay", "snapshot-line-tag", "--force"]),
    (["branch", "list", "--all"], ["line", "list", "--all"]),
    (["branch", "show", "snapshot-line-name"], ["line", "show", "snapshot-line-name"]),
    (["branch", "create", "snapshot-line-name", "--from-commit", "SNP-000000000000"],
     ["line", "create", "snapshot-line-name", "--from-snapshot", "SNP-000000000000"]),
    (["branch", "switch", "snapshot-line-name"], ["line", "switch", "snapshot-line-name"]),
    (["branch", "switch", "snapshot-line-name", "--restore"],
     ["line", "switch", "snapshot-line-name", "--restore"]),
    (["branch", "merge", "snapshot-line-name", "--message", "snapshot line message"],
     ["line", "merge", "snapshot-line-name", "--message", "snapshot line message"]),
    (["branch", "rename", "snapshot-line-name", "other"],
     ["line", "rename", "snapshot-line-name", "other"]),
    (["branch", "delete", "snapshot-line-name", "--yes"],
     ["line", "delete", "snapshot-line-name", "--yes"]),
    (["branch", "archive", "snapshot-line-name"], ["line", "archive", "snapshot-line-name"]),
    (["branch", "cleanup", "--all"], ["line", "cleanup", "--all"]),
    (["blame", "snapshot_line.py", "--commit", "SNP-000000000000", "--line", "3"],
     ["blame", "snapshot_line.py", "--snapshot", "SNP-000000000000", "--line", "3"]),
    (["tag", "create", "snapshot-line-tag", "--message", "snapshot line", "--commit", "SNP-000000000000"],
     ["tag", "create", "snapshot-line-tag", "--message", "snapshot line", "--snapshot", "SNP-000000000000"]),
    (["push", "--branch", "snapshot-line-name"], ["push", "--line", "snapshot-line-name"]),
    (["pull", "--branch", "snapshot-line-name"], ["pull", "--line", "snapshot-line-name"]),
    (["worktree", "status", "--commit", "SNP-000000000000", "--branch", "snapshot-line-name"],
     ["worktree", "status", "--snapshot", "SNP-000000000000", "--line", "snapshot-line-name"]),
    (["worktree", "restore", "--commit", "SNP-000000000000", "--branch", "snapshot-line-name"],
     ["worktree", "restore", "--snapshot", "SNP-000000000000", "--line", "snapshot-line-name"]),
    (["worktree", "sync", "--branch", "snapshot-line-name"],
     ["worktree", "sync", "--line", "snapshot-line-name"]),
    (["change", "create", "LPT-1", "--title", "snapshot line", "--base-branch", "snapshot-line-name",
      "--fork-commit", "SNP-000000000000"],
     ["change", "create", "LPT-1", "--title", "snapshot line", "--base-line", "snapshot-line-name",
      "--fork-snapshot", "SNP-000000000000"]),
    (["workflow", "ready", "LPT-1", "--apply", "--commit-message", "snapshot line"],
     ["workflow", "ready", "LPT-1", "--apply", "--snapshot-message", "snapshot line"]),
])
def test_vocabulary_inputs_share_one_typed_native_operation(
    monkeypatch: pytest.MonkeyPatch, canonical: list[str], legacy: list[str],
) -> None:
    parser = cli.build_parser()
    calls: list[tuple[str, tuple[object, ...], dict[str, object]]] = []
    result = {"snapshot_id": "SNP-000000000000", "user_data": {"line": "snapshot line"}}

    def invoke(_self: NativeRuntime, function: str, *args: object, **kwargs: object) -> object:
        calls.append((function, args, kwargs))
        return result

    monkeypatch.setattr(NativeRuntime, "call", invoke)
    for argv in (canonical, legacy):
        parsed = parser.parse_args(argv)
        binding = parsed.completion_binding or parsed.binding
        assert binding.invoke(parsed, NativeRuntime(), "native-repo") is result
    assert len(calls) == 2
    assert calls[0] == calls[1]


@pytest.mark.parametrize("operation,arguments", [
    ("show", ["snapshot-line-tag"]),
    ("diff", ["old", "new"]),
    ("restore-lines", ["SNP-000000000000", "snapshot_line.py", "--line", "1"]),
])
def test_legacy_history_help_points_to_canonical_syntax(
    capsys: pytest.CaptureFixture[str], operation: str, arguments: list[str],
) -> None:
    for namespace in ("commit", "snapshot"):
        assert cli.main([namespace, operation, *arguments, "--help"]) == 0
        output = capsys.readouterr()
        assert output.err == ""
        result = json.loads(output.out)
        assert result["command"] == "help"
        assert result["data"]["target_path"] == ["commit", operation]


@pytest.mark.parametrize("argv,field,value", [
    (["commit", "-m", "snapshot line", "LPT-1"], "message", "snapshot line"),
    (["commit", "--", "--snapshot"], "reference", "--snapshot"),
    (["commit", "show", "--", "--line"], "selector", "--line"),
    (["blame", "snapshot_line.py", "--line", "7"], "line", 7),
    (["diff", ""], "paths", [""]),
    (["commit", "show", " "], "selector", " "),
])
def test_vocabulary_parser_preserves_literals_and_file_line_numbers(
    argv: list[str], field: str, value: object,
) -> None:
    assert getattr(cli.build_parser().parse_args(argv), field) == value


@pytest.mark.parametrize("argv", [
    ["branch", "create", "selected", "--from-commit", "first", "--from-snapshot", "second"],
    ["blame", "file.py", "--commit", "first", "--snapshot", "second"],
    ["push", "--branch", "first", "--line", "second"],
    ["task", "start", "--from", "docs/card.md#ref", "--intent", "Target", "--target-branch", "alpha", "--target-line", "beta"],
])
def test_compatibility_option_aliases_remain_singletons(argv: list[str]) -> None:
    with pytest.raises(cli._UsageFailure, match="cannot be used multiple times"):
        cli.build_parser().parse_args(argv)


@pytest.mark.parametrize("argv,operation,export,expected_request", [
    (["commit", "LPT-1", "-m", "snapshot line"], "commit.create", "cli_commit_create",
     {"task_ref": "LPT-1", "message": "snapshot line"}),
    (["snapshot", "create", "LPT-1", "--resume", "SNP-000000000000"], "commit.create", "cli_commit_create",
     {"task_ref": "LPT-1", "resume_commit_id": "SNP-000000000000"}),
    (["commit", "list"], "commit.list", "cli_commit_list", {"all": False}),
    (["commit", "show", "snapshot-line-tag", "--files"], "commit.show", "cli_commit_show",
     {"commit_id": "snapshot-line-tag", "files": True}),
    (["commit", "diff", "old", "new", "--max-bytes", "7"], "commit.diff", "cli_commit_diff",
     {"old_commit_id": "old", "new_commit_id": "new", "max_bytes": 7}),
    (["commit", "diff", "SNP-111111111111", "CMT-222222222222"], "commit.diff", "cli_commit_diff",
     {"old_commit_id": "SNP-111111111111", "new_commit_id": "CMT-222222222222"}),
    (["commit", "restore-lines", "SNP-000000000000", "snapshot_line.py", "--line", "3", "--yes"],
     "commit.restore-lines", "cli_commit_restore_lines",
     {"commit_id": "SNP-000000000000", "path": "snapshot_line.py", "line": 3, "apply": True}),
    (["commit", "revert", "snapshot-line-tag"], "commit.revert", "cli_commit_revert",
     {"commit_id": "snapshot-line-tag", "force": False, "dry_run": False}),
    (["commit", "replay", "snapshot-line-tag", "--onto", "snapshot-line-branch"], "commit.replay", "cli_commit_replay",
     {"commit_id": "snapshot-line-tag", "force": False, "dry_run": False, "onto_branch": "snapshot-line-branch"}),
    (["commit", "ancestry", "snapshot-line-tag"], "commit.ancestry", "cli_commit_ancestry",
     {"commit_id": "snapshot-line-tag", "descendants": False, "first_parent": False, "max_depth": 10000, "limit": 10000}),
    (["commit", "is-ancestor", "old", "new"], "commit.is-ancestor", "cli_commit_is_ancestor",
     {"older_commit_id": "old", "newer_commit_id": "new"}),
    (["commit", "merge-base", "old", "new"], "commit.merge-base", "cli_commit_merge_base",
     {"left_commit_id": "old", "right_commit_id": "new", "all": False}),
    (["branch", "list"], "branch.list", "cli_branch_list", {"all": False, "archived": False}),
    (["line", "show"], "branch.show", "cli_branch_show", {}),
    (["branch", "create", "snapshot-line-branch", "--from-commit", "SNP-000000000000"],
     "branch.create", "cli_branch_create",
     {"name": "snapshot-line-branch", "from_commit_id": "SNP-000000000000", "switch": False}),
    (["branch", "create", "SNP-111111111111", "--from-commit", "CMT-222222222222"],
     "branch.create", "cli_branch_create",
     {"name": "SNP-111111111111", "from_commit_id": "CMT-222222222222", "switch": False}),
    (["branch", "switch", "snapshot-line-branch", "--restore"], "branch.switch", "cli_branch_switch",
     {"name": "snapshot-line-branch", "restore": True, "force": False}),
    (["branch", "archive", "snapshot-line-branch"], "branch.archive", "cli_branch_archive", {"name": "snapshot-line-branch"}),
    (["branch", "rename", "snapshot-line-branch", "other"], "branch.rename", "cli_branch_rename",
     {"old_name": "snapshot-line-branch", "new_name": "other"}),
    (["branch", "delete", "snapshot-line-branch", "--yes", "--remote", "named"],
     "branch.delete", "cli_branch_delete", {"name": "snapshot-line-branch", "remote_name": "named", "apply": True}),
    (["branch", "merge", "snapshot-line-branch", "--message", "snapshot line"],
     "branch.merge", "cli_branch_merge",
     {"source": "snapshot-line-branch", "message": "snapshot line", "continue_merge": False, "abort_merge": False}),
    (["line", "merge", "--continue"], "branch.merge", "cli_branch_merge",
     {"continue_merge": True, "abort_merge": False}),
    (["branch", "cleanup", "--kind", "review", "--limit", "3", "--all", "--yes"],
     "branch.cleanup", "cli_branch_cleanup",
     {"idle_for": "7d", "kind": "review", "limit": 3, "include_protected": False, "apply": True, "all": True}),
    (["line", "cleanup", "--limit", "0"], "branch.cleanup", "cli_branch_cleanup",
     {"idle_for": "7d", "limit": 0, "include_protected": False, "apply": False, "all": False}),
    (["task", "start", "--from", "docs/snapshot_line.md#ref", "--intent", "snapshot line", "--local",
      "--edit-root", r"C:\snapshot\line"], "task.start", "cli_task_start",
     {"intent": "snapshot line", "source": "docs/snapshot_line.md#ref", "local": True,
      "edit_root": r"C:\snapshot\line", "human_progress": False}),
    (["task", "start", "--title", "snapshot line", "--intent", "record changes", "--remote", "origin"],
     "task.start", "cli_task_start",
     {"title": "snapshot line", "intent": "record changes", "local": False, "remote_name": "origin",
      "human_progress": False}),
    (["task", "start", "--from", "docs/card.md#ref", "--intent", "Independent branch", "--local", "--target-branch", "alpha"],
     "task.start", "cli_task_start",
     {"source": "docs/card.md#ref", "intent": "Independent branch", "local": True, "target_branch": "alpha", "human_progress": False}),
    (["task", "start", "--from", "docs/card.md#ref", "--intent", "Independent branch",
      "--local", "--target-line", "alpha"],
     "task.start", "cli_task_start",
     {"source": "docs/card.md#ref", "intent": "Independent branch", "local": True,
      "target_branch": "alpha", "human_progress": False}),
    (["task", "list", "--local"], "task.list", "cli_task_list", {"all": False, "local": True}),
    (["task", "show", "LPT-1", "--local"], "task.show", "cli_task_show", {"task_id": "LPT-1", "local": True}),
    (["task", "audit", "RPT-1", "--remote", "origin"], "task.audit", "cli_task_audit",
     {"task_id": "RPT-1", "local": False, "remote_name": "origin"}),
    (["task", "finish", "LPT-1", "--local", "--message", "snapshot line", "--sync-plan-markdown"],
     "task.finish", "cli_task_finish",
     {"task_id": "LPT-1", "local": True, "message": "snapshot line", "sync_plan_markdown": True}),
    (["task", "abandon", "LPT-1", "--local"], "task.abandon", "cli_task_abandon",
     {"task_id": "LPT-1", "local": True}),
    (["workflow", "ready", "LPT-1", "--apply", "--snapshot-message", "snapshot line", "--summary", "  original  ",
      "--tests", "passed", "--lint", "passed", "--security", "passed", "--license", "passed",
      "--author-mode", "ai_only_experimental", "--model", "example", "--run-ci-once"],
     "workflow.ready", "cli_workflow_ready",
     {"task_id": "LPT-1", "apply": True, "commit_message": "snapshot line", "summary": "  original  ",
      "tests": "passed", "lint": "passed", "security": "passed", "license": "passed",
      "author_mode": "ai_only_experimental", "model": "example", "run_ci_once": True}),
    (["workflow", "ready", "LPT-1", "--apply", "--commit-message", "snapshot line", "--expected-identity",
      "snapshot_line_pin.json"], "workflow.ready", "cli_workflow_ready",
     {"task_id": "LPT-1", "apply": True, "commit_message": "snapshot line",
      "expected_identity_path": "snapshot_line_pin.json", "run_ci_once": False}),
    (["workflow", "ready", "LPT-1", "--apply", "--summary", ""], "workflow.ready", "cli_workflow_ready",
     {"task_id": "LPT-1", "apply": True, "summary": "", "run_ci_once": False}),
    (["workflow", "finish", "RPT-1", "--apply", "--remote", "origin", "--reviewer", "independent",
      "--review-message", "snapshot line", "--expected-identity", "snapshot_line_pin.json"],
     "workflow.finish", "cli_workflow_finish",
     {"task_id": "RPT-1", "apply": True, "remote_name": "origin", "reviewer": "independent",
      "review_message": "snapshot line", "expected_identity_path": "snapshot_line_pin.json"}),
    (["status"], "status", "cli_status", {}),
    (["diff", "--", "--json", "--full", "--include-text"], "diff", "cli_diff",
     {"paths": ["--json", "--full", "--include-text"]}),
    (["blame", "snapshot_line.py", "--commit", "CMT-111111111111", "--via-parent", "SNP-222222222222",
      "--start", "1", "--end", "3"], "blame", "cli_blame",
     {"path": "snapshot_line.py", "commit_id": "CMT-111111111111", "via_parent_commit_id": "SNP-222222222222",
      "start_line": 1, "end_line": 3}),
    (["pull", "--branch", "SNP-111111111111", "--merge", "--restore"], "pull", "cli_pull",
     {"branch_name": "SNP-111111111111", "merge": True, "restore": True, "force": False}),
    (["queue", "summary", "--remote", "named"], "queue.summary", "cli_queue_summary", {"remote_name": "named"}),
    (["tag", "create", "Tag snapshot line", "--commit", "CMT-111111111111", "--message", " literal "],
     "tag.create", "cli_tag_create",
     {"name": "Tag snapshot line", "commit_id": "CMT-111111111111", "message": " literal "}),
    (["stash", "apply", "stash-id", "--force"], "stash.apply", "cli_stash_apply",
     {"stash_id": "stash-id", "force": True}),
    (["worktree", "status", "--snapshot", "SNP-111111111111", "--line", "snapshot-line", "--verbose"],
     "worktree.status", "cli_worktree_status", {"commit_id": "SNP-111111111111", "branch_name": "snapshot-line"}),
    (["worktree", "remove", "snapshot", "--dry-run", "--", "--line"], "worktree.remove", "cli_worktree_remove",
     {"names": ["snapshot", "--line"], "all_stale": False, "delete_path": False, "force": False, "dry_run": True,
      "apply": False}),
    (["worktree", "cleanup", "--dry-run", "--limit", "0"], "worktree.cleanup", "cli_worktree_cleanup",
     {"older_than": "7d", "limit": 0, "allow_manual_only": False, "dry_run": True, "apply": False}),
    (["worktree", "open", "snapshot-line-worktree", "--shell"], "worktree.path", "cli_worktree_path",
     {"name": "snapshot-line-worktree"}),
    (["worktree", "rebase", "snapshot-line-worktree", "--onto", "SNP-111111111111", "--dry-run"],
     "worktree.rebase", "cli_worktree_rebase",
     {"name": "snapshot-line-worktree", "onto_branch": "SNP-111111111111", "continue_rebase": False,
      "abort_rebase": False, "dry_run": True}),
    (["external", "update", "ait-core", "--to", "CMT-111111111111", "--validate", "--no-recursive"],
     "external.update", "cli_external_update",
     {"name": "ait-core", "commit_id": "CMT-111111111111", "latest": False, "locked": False, "validate": True,
      "no_recursive": True}),
    (["external", "update", "--locked"], "external.update", "cli_external_update",
     {"latest": False, "locked": True, "validate": False, "no_recursive": False}),
    (["change", "create", "LPT-1", "--title", "SNP-111111111111", "--base-branch", "snapshot-line",
      "--fork-commit", "CMT-222222222222", "--local"], "change.create", "cli_change_create",
     {"task_id": "LPT-1", "title": "SNP-111111111111", "base_branch": "snapshot-line",
      "fork_commit_id": "CMT-222222222222", "local": True}),
    (["change", "replay", "LPT-1/C-01", "--onto", "CMT-111111111111", "--force", "--local", "--dry-run"],
     "change.replay", "cli_change_replay",
     {"reference": "LPT-1/C-01", "onto_branch": "CMT-111111111111", "force": True, "local": True, "dry_run": True}),
    (["patchset", "publish", " LPT-1 ", "--summary", " literal snapshot ", "--remote", "named"],
     "patchset.publish", "cli_patchset_publish",
     {"reference": "LPT-1", "summary": " literal snapshot ", "remote_name": "named"}),
    (["patchset", "ci-status", " RPT-1/P-01 ", "--remote", "named"], "patchset.ci-status", "cli_patchset_ci_status",
     {"patchset_id": "RPT-1/P-01", "remote_name": "named"}),
])
def test_cli_invokes_the_named_native_completion_once(
    monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str], tmp_path: Path,
    argv: list[str], operation: str, export: str, expected_request: dict[str, object],
) -> None:
    result = {"contract": "ait-cli-result/v2", "command": operation, "outcome": "ok",
              "data": {"literal": "snapshot line", "number": 2**64 - 1}}
    calls: list[str] = []

    def invoke(_self: NativeRuntime, function: str, *args: object, **kwargs: object) -> object:
        if function in {"parse_snapshot_authoring_reference", "validate_public_patchset_argument"}:
            return args[0]
        if function == "encode_json":
            assert args == (result,) and kwargs == {"pretty": False}
            return json.dumps(result, separators=(",", ":"))
        assert function == export and args == (str(tmp_path), expected_request) and not kwargs
        calls.append(function)
        return {"result": result, "exit_code": 0}

    def resolve(_self: NativeRuntime, name: str) -> object:
        assert name in {export, "encode_json"}
        return object()

    monkeypatch.chdir(tmp_path)
    monkeypatch.setattr(NativeRuntime, "call", invoke)
    monkeypatch.setattr(NativeRuntime, "resolve_callable", resolve)
    assert cli.main(argv) == 0
    assert calls == [export]
    captured = capsys.readouterr()
    assert json.loads(captured.out) == result and captured.err == ""


@pytest.mark.parametrize("terminal", [True, False])
def test_task_start_request_is_independent_of_tty(
    monkeypatch: pytest.MonkeyPatch, terminal: bool,
) -> None:
    argv = ["task", "start", "--title", "test", "--intent", "record changes", "--local"]
    args = cli.build_parser().parse_args(argv)

    def invoke(_self: NativeRuntime, function: str, repo_root: str, request: dict[str, object]) -> None:
        assert function == "cli_task_start" and repo_root == "native-repo"
        assert request["human_progress"] is False

    monkeypatch.setattr(cli.sys.stdout, "isatty", lambda: terminal)
    monkeypatch.setattr(NativeRuntime, "call", invoke)
    args.completion_binding.invoke(args, NativeRuntime(), "native-repo")
