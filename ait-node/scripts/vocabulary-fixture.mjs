import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { readFile, readdir, stat, writeFile } from "node:fs/promises";
import path from "node:path";
import { sameSourceCommit } from "../src/contract.js";

// Exercise real installed/source frontends against one selected native producer.
export async function verifyPublicVocabulary({ root, runtime, cli, readCliCapture }) {
  function publicCli(cwd, operation, ...args) {
    const processResult = cli(cwd, ...args);
    assert.ifError(processResult.error);
    assert.equal(processResult.signal, null);
    assert.equal(processResult.stdout.trimEnd().split("\n").length, 1);
    return { status: processResult.status,
      result: readCliCapture(runtime.decodeJson(processResult.stdout), { v2Command: operation }) };
  }
  const originalBranch = runtime.lineInventory(root).current_line;
  const editRoot = path.join(path.dirname(root), "public vocabulary worktree");
  const started = publicCli(root, "task.start", "task", "start", "--title", "Public vocabulary fixture",
    "--intent", "Check real CLI identity and effects", "--local", "--edit-root", editRoot);
  assert.equal(started.status, 0, runtime.encodeJson(started.result));
  const taskId = started.result.data.task_id;
  assert.equal(typeof taskId, "string");
  assert.equal(runtime.taskWorkflowTaskShow(root, taskId, { local: true }).status, "active");
  const filename = "literal-snapshot-line.txt";
  const messages = ["First literal snapshot line SNP-ABCDEF012345", "Second literal snapshot line"];
  const commits = [];
  const storedSnapshots = [];
  let finishAccepted = false;
  let finishAttempted = false;
  let mergeTaskId;
  try {
    const canonicalCleanup = publicCli(root, "branch.cleanup", "branch", "cleanup", "--limit", "0");
    assert.equal(canonicalCleanup.status, 1);
    assert.equal(canonicalCleanup.result.outcome, "error");
    assert.notEqual(canonicalCleanup.result.error.code, "INVALID_REQUEST");
    const preview = publicCli(root, "worktree.cleanup", "worktree", "cleanup", "--dry-run", "--limit", "0");
    assert.equal(preview.status, 0);
    assert.equal(preview.result.outcome, "ok");
    assert.equal(preview.result.data.planned_count, 0);
    assert.ok((await stat(editRoot)).isDirectory());

    for (let index = 0; index < 30; index += 1) {
      await writeFile(path.join(editRoot, `inventory-${index}.txt`), `Immutable inventory ${index}\n`);
    }
    for (const [index, message] of messages.entries()) {
      const before = runtime.taskWorkflowSnapshotList(editRoot).length;
      await writeFile(path.join(editRoot, filename), index === 0 ? "first line\n" : "second snapshot\n");
      const captured = publicCli(editRoot, "commit.create", "commit", taskId, "-m", message);
      assert.equal(captured.status, 0);
      assert.equal(captured.result.data.task_id, taskId);
      const history = runtime.taskWorkflowSnapshotList(editRoot);
      assert.equal(history.length, before + 1);
      const record = history.find((entry) => entry.message === messages[index]);
      assert.ok(record);
      const commitId = captured.result.data.commit_id;
      assert.match(commitId, /^CMT-[0-9A-Fa-f]{12}$/);
      assert.match(record.snapshot_id, /^SNP-[0-9A-Fa-f]{12}$/);
      assert.ok(sameSourceCommit(commitId, record.snapshot_id));
      commits.push(commitId);
      storedSnapshots.push(record.snapshot_id);
    }
    const canonicalHistory = publicCli(editRoot, "commit.list", "commit", "list", "--all");
    assert.equal(canonicalHistory.status, 0);
    assert.deepEqual(canonicalHistory.result, runtime.cliCommitList(editRoot, { all: true }).result);
    const diff = publicCli(editRoot, "commit.diff", "commit", "diff", ...commits);
    assert.equal(diff.status, 0);
    assert.deepEqual(diff.result, runtime.cliCommitDiff(editRoot, { old_commit_id: commits[0], new_commit_id: commits[1] }).result);
    assert.deepEqual(publicCli(editRoot, "commit.diff", "commit", "diff", storedSnapshots[0], commits[1]), diff);
    assert.equal(diff.result.data.old_commit_id, commits[0]);
    assert.equal(diff.result.data.new_commit_id, commits[1]);
    const changed = diff.result.data.files.find((file) => file.path === filename);
    assert.match(changed.text.diff, /-first line\n\+second snapshot/);
    const child = publicCli(editRoot, "commit.show", "commit", "show", commits[1]);
    assert.equal(child.status, 0);
    assert.equal(child.result.data.commit_id, commits[1]);
    assert.ok(child.result.data.parent_commit_ids.includes(commits[0]));
    assert.deepEqual(child.result, runtime.cliCommitShow(editRoot, { commit_id: commits[1], files: false }).result);
    assert.equal(Object.hasOwn(child.result.data, "files"), false);
    assert.equal(child.result.data.tree_inventory.completeness, "bounded");
    const complete = publicCli(editRoot, "commit.show", "commit", "show", commits[1], "--files");
    assert.equal(complete.status, 0);
    assert.deepEqual(complete.result, runtime.cliCommitShow(editRoot, { commit_id: commits[1], files: true }).result);
    assert.ok(complete.result.data.files.length >= 31);
    assert.equal(complete.result.data.tree_inventory.completeness, "complete");
    assert.deepEqual(publicCli(editRoot, "commit.show", "commit", "show", storedSnapshots[1], "--files"), complete);
    assert.deepEqual(publicCli(editRoot, "commit.show", "commit", "show", storedSnapshots[1]), child);
    const tag = runtime.tagCreate(editRoot, "literal-snapshot-line-tag", "Keep Tag selector semantics");
    assert.equal(tag.snapshot_id, storedSnapshots[1]);
    const tagged = publicCli(editRoot, "commit.show", "commit", "show", "literal-snapshot-line-tag");
    assert.equal(tagged.status, child.status);
    assert.equal(tagged.result.data.commit_id, child.result.data.commit_id);
    const malformed = publicCli(editRoot, "commit.show", "commit", "show", "CMT-0123456789AZ");
    assert.equal(malformed.result.outcome, "error");
    assert.notEqual(malformed.status, 0);
    const falseRelation = publicCli(editRoot, "commit.is-ancestor", "commit", "is-ancestor", commits[1], commits[0]);
    assert.equal(falseRelation.status, 1);
    assert.equal(falseRelation.result.outcome, "ok");
    assert.equal(falseRelation.result.data.is_ancestor, false);
    for (const [operation, args, status] of [
      ["commit.diff", ["commit", "diff", "missing-commit-fixture", commits[1]], 1],
      ["commit.is-ancestor", ["commit", "is-ancestor", "missing-commit-fixture", commits[1]], 2],
    ]) {
      const missing = publicCli(editRoot, operation, ...args);
      assert.equal(missing.status, status);
      assert.equal(missing.result.outcome, "error");
      assert.ok(missing.result.error.message.length > 0);
    }

    const rejectedRoot = path.join(path.dirname(root), "retired VCS worktree");
    const beforeRetired = () => ({
      tasks: runtime.taskWorkflowTaskList(root, { local: true, all: true }),
      worktrees: runtime.taskWorkflowWorktreeList(root, { refreshStatus: false }),
      branches: runtime.lineInventory(root, { includeAll: true }),
      commits: runtime.taskWorkflowSnapshotList(root),
      tags: runtime.tagList(root),
    });
    const originalState = beforeRetired();
    const originalFiles = await readdir(editRoot);
    const originalContent = await readFile(path.join(editRoot, filename));
    const retiredOptions = [
      [["pull"], "line", originalBranch],
      [["push"], "line", originalBranch],
      [["blame", filename], "snapshot", commits[1]],
      [["branch", "create", "retired-option-branch"], "from-snapshot", commits[1]],
      [["workflow", "ready", taskId, "--apply"], "snapshot-message", "Must not apply"],
      [["task", "start", "--title", "Refused", "--intent", "No mutation", "--local", "--edit-root", rejectedRoot], "target-line", originalBranch],
      [["change", "create", taskId, "--title", "Refused", "--local"], "base-line", originalBranch],
      [["change", "create", taskId, "--title", "Refused", "--local"], "fork-snapshot", commits[1]],
      [["worktree", "status"], "snapshot", commits[1]],
      [["worktree", "status"], "line", originalBranch],
      [["worktree", "restore"], "snapshot", commits[1]],
      [["worktree", "restore"], "line", originalBranch],
      [["worktree", "sync"], "line", originalBranch],
      [["tag", "create", "retired-option-tag", "--message", "Refused"], "snapshot", commits[1]],
      [["release", "adapter", "check", "--version", runtime.version()], "line", originalBranch],
      [["release", "adapter", "build", "--version", runtime.version()], "line", originalBranch],
      [["release", "candidate", "create", "--version", runtime.version()], "line", originalBranch],
    ];
    for (const [args, retired, value] of retiredOptions) {
      for (const option of [[`--${retired}`, value], [`--${retired}=${value}`]]) {
        const rejected = publicCli(editRoot, null, ...args, ...option);
        assert.equal(rejected.status, 2, runtime.encodeJson(rejected.result));
        assert.equal(rejected.result.data.operation_started, false);
        assert.equal(rejected.result.error.details.kind, "unknown_option");
        assert.equal(rejected.result.error.details.argument, `--${retired}`);
        assert.deepEqual(beforeRetired(), originalState);
        assert.deepEqual(await readdir(editRoot), originalFiles);
        assert.deepEqual(await readFile(path.join(editRoot, filename)), originalContent);
        await assert.rejects(stat(rejectedRoot), { code: "ENOENT" });
      }
    }
    const blamed = publicCli(editRoot, "blame", "blame", filename, "--commit", commits[1], "--line", "1");
    assert.equal(blamed.status, 0, runtime.encodeJson(blamed.result));
    assert.deepEqual(blamed.result, runtime.cliBlame(editRoot, { path: filename, commit_id: commits[1], line: 1 }).result);

    for (const [index, input] of [
      ["snapshot-line-earlier", commits[0], "branch", "--from-commit"],
      ["snapshot-line-later", storedSnapshots[1], "branch", "--from-commit"],
    ].entries()) {
      const [name, id, namespace, flag] = input;
      assert.equal(publicCli(root, "branch.create", namespace, "create", name, flag, id).status, 0);
      assert.equal(runtime.lineShow(root, name).head_snapshot_id, storedSnapshots[index]);
    }
    const mergeRoot = path.join(path.dirname(root), "public vocabulary merge worktree");
    const mergeTask = publicCli(root, "task.start", "task", "start", "--title", "Public merge fixture",
      "--intent", "Verify branch merge in an authoring worktree", "--local", "--edit-root", mergeRoot);
    assert.equal(mergeTask.status, 0, runtime.encodeJson(mergeTask.result));
    mergeTaskId = mergeTask.result.data.task_id;
    const merged = publicCli(mergeRoot, "branch.merge", "branch", "merge", "snapshot-line-later",
      "--message", "literal snapshot line merge");
    assert.equal(merged.status, 0, runtime.encodeJson(merged.result));
    assert.equal(await readFile(path.join(mergeRoot, filename), "utf8"), "second snapshot\n");
    const abandoned = publicCli(root, "task.abandon", "task", "abandon", mergeTaskId, "--local");
    assert.equal(abandoned.status, 1, runtime.encodeJson(abandoned.result));
    assert.equal(abandoned.result.outcome, "partial");
    assert.equal(abandoned.result.data.status, "abandoned");
    assert.equal(abandoned.result.data.bound_worktree_cleanup.status, "failed");
    assert.equal(abandoned.result.data.next_action.code, "resume_task_abandon_cleanup");
    assert.equal(runtime.taskWorkflowTaskShow(root, mergeTaskId, { local: true }).status, "abandoned");
    mergeTaskId = undefined;
    assert.ok((await stat(mergeRoot)).isDirectory());

    const audit = publicCli(root, "task.audit", "task", "audit", taskId, "--local");
    const nativeAudit = runtime.cliTaskAudit(root, { task_id: taskId, local: true });
    assert.equal(audit.status, nativeAudit.exitCode);
    assert.equal(audit.result.data.task.task_id, taskId);
    const branchHead = runtime.lineShow(root, originalBranch).head_snapshot_id;
    await writeFile(path.join(editRoot, filename), "final literal snapshot line\n");
    const refused = publicCli(editRoot, "task.finish", "task", "finish", taskId, "--local");
    assert.notEqual(refused.status, 0);
    assert.match(runtime.encodeJson(refused.result), /--message/);
    assert.equal(runtime.lineShow(root, originalBranch).head_snapshot_id, branchHead);
    assert.equal(runtime.taskWorkflowTaskShow(root, taskId, { local: true }).status, "active");
    finishAttempted = true;
    const finished = publicCli(editRoot, "task.finish", "task", "finish", taskId, "--local",
      "--message", "Finish literal snapshot line");
    const receipt = finished.result.data.local_finish;
    assert.equal(receipt?.status, "succeeded", runtime.encodeJson(finished.result));
    assert.equal(receipt.task_id, taskId);
    assert.equal(receipt.target_branch, originalBranch);
    assert.match(receipt.result_commit_id, /^CMT-[0-9A-Fa-f]{12}$/);
    assert.equal(receipt.result_commit_id, finished.result.data.result_commit_id);
    assert.ok(sameSourceCommit(receipt.pre_finish_target_commit_id, branchHead));
    finishAccepted = true;
    assert.ok(sameSourceCommit(runtime.lineShow(root, originalBranch).head_snapshot_id, receipt.result_commit_id));
    assert.ok(["ok", "partial"].includes(finished.result.outcome));
    const historyAfterFinish = runtime.taskWorkflowSnapshotList(root);
    const retried = publicCli(root, "task.finish", "task", "finish", taskId, "--local");
    assert.equal(retried.status, 0, runtime.encodeJson(retried.result));
    assert.deepEqual(retried.result.data.local_finish, finished.result.data.local_finish);
    assert.deepEqual(runtime.taskWorkflowSnapshotList(root), historyAfterFinish);
    const completed = publicCli(root, "task.show", "task", "show", taskId, "--local");
    assert.equal(completed.status, 0);
    assert.equal(completed.result.data.task_id, taskId);
    assert.deepEqual(completed.result.data.local_finish, receipt);
    assert.equal(runtime.taskWorkflowTaskShow(root, taskId, { local: true }).status, "completed");

    await writeFile(path.join(root, filename), "unrestored snapshot line\n");
    assert.equal(publicCli(root, "branch.switch", "branch", "switch", "snapshot-line-earlier").status, 0);
    assert.equal(await readFile(path.join(root, filename), "utf8"), "unrestored snapshot line\n");
    assert.equal(publicCli(root, "branch.switch", "branch", "switch", "snapshot-line-earlier", "--restore", "--force").status, 0);
    assert.equal(await readFile(path.join(root, filename), "utf8"), "first line\n");
    const missing = publicCli(root, "commit.show", "commit", "show", "missing-snapshot-line-tag");
    assert.equal(missing.status, 1);
    assert.equal(missing.result.outcome, "error");
    assert.ok(missing.result.error.message.length > 0);
    const recovered = publicCli(root, "commit.show", "commit", "show", storedSnapshots[1]);
    assert.equal(recovered.status, 0);
    assert.deepEqual(recovered.result, runtime.cliCommitShow(root, { commit_id: commits[1] }).result);

    // The selected branch contains only the first commit. The other headed
    // branches and Tag require history outside that branch.
    const sourceState = () => ({
      inventory: runtime.lineInventory(root, { includeAll: true }),
      tags: runtime.tagList(root),
      commits: runtime.taskWorkflowSnapshotList(root),
    });
    const beforeExport = sourceState();
    assert.equal(beforeExport.inventory.current_line, "snapshot-line-earlier");
    const expectedRefs = [
      ...beforeExport.inventory.payload.filter((branch) => branch.head_snapshot_id)
        .map((branch) => `refs/heads/${branch.line_name}`),
      ...beforeExport.tags.map((tag) => `refs/tags/${tag.name}`),
    ].sort();
    for (const flag of ["--all-branches-and-tags", "--all-lines-and-tags"]) {
      for (const token of [flag, flag + "=false"]) {
        const target = path.join(path.dirname(root), `refused-export-${token.slice(2)}`);
        const refused = publicCli(root, null, "git", "export", target, token);
        assert.equal(refused.status, 2);
        assert.equal(refused.result.data.operation_started, false);
        await assert.rejects(stat(target), { code: "ENOENT" });
        assert.deepEqual(sourceState(), beforeExport);
      }
    }
    const exportHelp = publicCli(root, "help", "git", "export", "--help");
    assert.equal(exportHelp.status, 0);
    assert.deepEqual(exportHelp.result, runtime.cliHelp(["git", "export"]).result);
    assert.ok(exportHelp.result.data.arguments.every((argument) =>
      [argument.long, ...(argument.aliases ?? [])].every((name) =>
        !["all-branches-and-tags", "all-lines-and-tags"].includes(name))));

    function git(target, ...args) {
      const result = spawnSync("git", ["-C", target, ...args], { encoding: "utf8", windowsHide: true });
      assert.ifError(result.error);
      assert.equal(result.signal, null);
      assert.equal(result.status, 0, result.stderr);
      return result.stdout;
    }
    function verifyExport(target) {
      assert.deepEqual(git(target, "for-each-ref", "--format=%(refname)", "refs/heads", "refs/tags")
        .trim().split("\n").sort(), expectedRefs);
      assert.equal(git(target, "symbolic-ref", "HEAD").trim(), "refs/heads/snapshot-line-earlier");
      assert.equal(git(target, "show", `refs/heads/snapshot-line-earlier:${filename}`), "first line\n");
      assert.equal(git(target, "show", `refs/heads/snapshot-line-later:${filename}`), "second snapshot\n");
      assert.equal(git(target, "show", `refs/heads/${originalBranch}:${filename}`), "final literal snapshot line\n");
      assert.equal(git(target, "rev-parse", "refs/tags/literal-snapshot-line-tag^{commit}").trim(),
        git(target, "rev-parse", "refs/heads/snapshot-line-later").trim());
      assert.notEqual(git(target, "rev-parse", "HEAD").trim(),
        git(target, "rev-parse", "refs/tags/literal-snapshot-line-tag^{commit}").trim());
      assert.deepEqual(git(target, "log", "--reverse", "--format=%s", "refs/heads/snapshot-line-later")
        .trim().split("\n").slice(-2), messages);
      git(target, "merge-base", "--is-ancestor", "refs/heads/snapshot-line-earlier", "refs/heads/snapshot-line-later");
      git(target, "fsck", "--strict", "--full");
      return git(target, "for-each-ref", "--format=%(refname) %(objectname)");
    }
    const target = path.join(path.dirname(root), "complete Git export");
    const exported = publicCli(root, "git.export", "git", "export", target);
    assert.equal(exported.status, 0, runtime.encodeJson(exported.result));
    const refs = verifyExport(target);
    const nativeRepeat = runtime.cliGitExport(root, target, {});
    assert.equal(nativeRepeat.exitCode, 0, runtime.encodeJson(nativeRepeat.result));
    const repeated = publicCli(root, "git.export", "git", "export", target);
    assert.equal(repeated.status, nativeRepeat.exitCode);
    assert.deepEqual(repeated.result, nativeRepeat.result);
    assert.equal(repeated.result.data.status, "no_op");
    assert.equal(repeated.result.data.mutated, false);
    assert.equal(verifyExport(target), refs);

    const legacyTarget = path.join(path.dirname(root), "false ABI Git export");
    const legacyFalse = runtime.cliGitExport(root, legacyTarget, { allLinesAndTags: false });
    assert.equal(legacyFalse.exitCode, 0, runtime.encodeJson(legacyFalse.result));
    verifyExport(legacyTarget);
    assert.deepEqual(sourceState(), beforeExport);
    assert.equal(await readFile(path.join(root, filename), "utf8"), "first line\n");

    const targetBranch = "node-finish-target";
    const unchangedBranchHead = runtime.lineShow(root, "snapshot-line-earlier").head_snapshot_id;
    const unchangedMainHead = runtime.lineShow(root, "main").head_snapshot_id;
    assert.equal(publicCli(root, "branch.create", "branch", "create", targetBranch, "--from-commit", commits[0]).status, 0);
    const targetEditRoot = path.join(path.dirname(root), "non-main finish worktree");
    const targetStart = publicCli(root, "task.start", "task", "start", "--title", "Non-main Finish fixture",
      "--intent", "Verify exact target receipt", "--target-branch", targetBranch, "--local", "--edit-root", targetEditRoot);
    assert.equal(targetStart.status, 0, runtime.encodeJson(targetStart.result));
    const targetTask = targetStart.result.data.task_id;
    assert.equal(targetStart.result.data.binding.target_branch, targetBranch);
    await writeFile(path.join(targetEditRoot, "non-main.txt"), "Independent target result\n");
    const targetCommit = publicCli(targetEditRoot, "commit.create", "commit", targetTask, "-m", "Non-main result");
    assert.equal(targetCommit.status, 0, runtime.encodeJson(targetCommit.result));
    const targetFinish = publicCli(targetEditRoot, "task.finish", "task", "finish", targetTask, "--local");
    const targetReceipt = targetFinish.result.data.local_finish;
    assert.equal(targetReceipt?.status, "succeeded", runtime.encodeJson(targetFinish.result));
    assert.equal(targetReceipt.task_id, targetTask);
    assert.equal(targetReceipt.target_branch, targetBranch);
    assert.equal(targetReceipt.result_commit_id, targetCommit.result.data.commit_id);
    assert.ok(sameSourceCommit(runtime.lineShow(root, targetBranch).head_snapshot_id, targetReceipt.result_commit_id));
    const targetHistory = runtime.taskWorkflowSnapshotList(root);
    const targetRetry = publicCli(root, "task.finish", "task", "finish", targetTask, "--local");
    assert.equal(targetRetry.status, 0, runtime.encodeJson(targetRetry.result));
    assert.deepEqual(targetRetry.result.data.local_finish, targetReceipt);
    assert.deepEqual(runtime.taskWorkflowSnapshotList(root), targetHistory);
    const targetShow = publicCli(root, "task.show", "task", "show", targetTask, "--local");
    assert.equal(targetShow.status, 0, runtime.encodeJson(targetShow.result));
    assert.deepEqual(targetShow.result.data.local_finish, targetReceipt);
    assert.equal(runtime.lineShow(root, "snapshot-line-earlier").head_snapshot_id, unchangedBranchHead);
    assert.equal(runtime.lineShow(root, "main").head_snapshot_id, unchangedMainHead);
  } finally {
    if (mergeTaskId) {
      try { runtime.taskAbandon(root, mergeTaskId, { local: true }); } catch { /* The fixture owns the explicit worktree. */ }
    }
    if (!finishAccepted && !finishAttempted) {
      try { runtime.taskAbandon(root, taskId, { local: true }); } catch { /* The fixture owns the explicit worktree. */ }
    }
  }
}
