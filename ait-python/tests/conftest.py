"""Shared argument cases for source parsing and the installed console."""

import pytest


@pytest.fixture(params=[
    (("pull",), "--line", "--branch", "branch_name", "feature"),
    (("push",), "--line", "--branch", "branch_name", "feature"),
    (("blame", "file.py", "--line", "1"), "--snapshot", "--commit", "commit_id", "SNP-111111111111"),
    (("release", "adapter", "check", "--version", "1.2.3"), "--line", "--branch", "branch_name", "feature"),
    (("release", "adapter", "build", "--version", "1.2.3"), "--line", "--branch", "branch_name", "feature"),
    (("release", "candidate", "create", "--version", "1.2.3"), "--line", "--branch", "branch_name", "feature"),
    (("workflow", "ready", "LPT-1", "--apply"), "--snapshot-message", "--commit-message", "commit_message", "message"),
    (("branch", "create", "feature"), "--from-snapshot", "--from-commit", "from_commit_id", "SNP-111111111111"),
    (("task", "start", "--from", "docs/card.md#fixture", "--intent", "Fixture", "--local"), "--target-line", "--target-branch", "target_branch", "feature"),
    (("worktree", "status"), "--snapshot", "--commit", "commit_id", "SNP-111111111111"),
    (("worktree", "status"), "--line", "--branch", "branch_name", "feature"),
    (("worktree", "restore"), "--snapshot", "--commit", "commit_id", "SNP-111111111111"),
    (("worktree", "restore"), "--line", "--branch", "branch_name", "feature"),
    (("worktree", "sync"), "--line", "--branch", "branch_name", "feature"),
    (("change", "create", "LPT-1", "--title", "Revision", "--local"), "--base-line", "--base-branch", "base_branch", "feature"),
    (("change", "create", "LPT-1", "--title", "Revision", "--local"), "--fork-snapshot", "--fork-commit", "fork_commit_id", "SNP-111111111111"),
    (("tag", "create", "fixture", "--message", "Fixture"), "--snapshot", "--commit", "commit_id", "SNP-111111111111"),
], ids=lambda case: "-".join((*case[0][:3], case[1])))
def vcs_option_case(request):
    return request.param
