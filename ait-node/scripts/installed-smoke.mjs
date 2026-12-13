import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdir, mkdtemp, readFile, readdir, realpath, rm, stat } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { isDeepStrictEqual } from "node:util";
import { ADDON_FILES, assertPackageFiles, assertInstalledCliMetadata, ENVELOPE_FILES } from "./package-inventory.mjs";
import { resolveNativeManifest } from "./native-build.mjs";

import { verifyPublicVocabulary } from "./vocabulary-fixture.mjs";

const installRoot = path.resolve(process.argv[2] ?? "");
if (process.argv[2] === undefined) {
  throw new Error("installed smoke requires an npm --prefix root");
}
const packageRoot = path.join(installRoot, "node_modules", "@wa120", "ait-native");
await assertPackageFiles(packageRoot, ENVELOPE_FILES);
await assertInstalledCliMetadata(packageRoot, fileURLToPath(new URL("..", import.meta.url)));
const installedPackageJson = JSON.parse(
  await readFile(path.join(packageRoot, "package.json"), "utf8"),
);
const entrypoint = pathToFileURL(
  path.join(
    packageRoot,
    "src",
    "index.js",
  ),
);
const { NativeRuntime, readCliCapture } = await import(entrypoint.href);
const { cliVersionCompletion, resolveCliMetadata } = await import(
  pathToFileURL(path.join(packageRoot, "src", "cli-metadata.js")).href
);

const runtime = new NativeRuntime();
const info = runtime.bindingInfo();
assert.equal(info.contract, "ait.language.binding.v1");
assert.equal(info.runtime_authority, "rust");
assert.equal(info.node_binding, "napi");
assert.equal(info.process_transport_allowed, false);
assert.equal(info.version, installedPackageJson.version);
assert.match(runtime.resolveAddonPath(), /ait_napi\.node$/);
await assertPackageFiles(path.dirname(path.dirname(runtime.resolveAddonPath())), ADDON_FILES);
const expectedInventory = runtime.decodeJson(await readFile(new URL("../lib/cli-control-metadata.json", import.meta.url), "utf8"));
assert.equal(
  isDeepStrictEqual(
    runtime.cliCommandInventory(),
    resolveCliMetadata(expectedInventory, runtime.version()),
  ),
  true,
  "installed addon CLI inventory does not match the selected Core metadata",
);

assert.deepEqual(info.supported_surfaces, ["ait-core"]);

const temporary = await realpath(await mkdtemp(path.join(os.tmpdir(), "ait-node-installed-api-")));
try {
  const root = path.join(temporary, "repository with spaces");
  await mkdir(root);
  runtime.taskWorkflowInit(root, { name: "node-installed-smoke" });
  runtime.taskWorkflowConfigSet(root, { agent_teams: "disabled", sprint: "off" });
  const changed = runtime.configureRepository(root, { plan_language: "ja-JP" });
  assert.equal(runtime.configurationError(changed), null);
  const configuration = runtime.taskWorkflowConfigShow(root);
  assert.match(runtime.encodeJson(configuration), /ja-JP/);
  const inventory = runtime.lineInventory(root);
  assert.equal(typeof inventory.current_line, "string");
  assert.ok(runtime.formatLineList(inventory).length > 0);
  assert.deepEqual(runtime.taskWorkflowTaskList(root, { local: true, all: true }), []);
  assert.throws(() => runtime.taskWorkflowTaskShow(root, "LNT-9999", { local: true }), Error);
  assert.throws(() => runtime.lineShow(root, undefined, "missing-remote"), Error);

  const entry = path.join(installRoot, "node_modules", "@wa120", "ait-native", "bin", "ait.mjs");
  function cliWithEnvironment(environment, ...args) {
    const result = spawnSync(process.execPath, [entry, ...args], {
      cwd: root, env: environment, encoding: "utf8", windowsHide: true,
    });
    assert.ifError(result.error);
    assert.equal(result.signal, null);
    for (const line of result.stderr.trim().split("\n").filter(Boolean)) {
      const event = JSON.parse(line);
      assert.equal(event.contract, "ait-cli-event/v1");
      assert.ok(["info", "warning", "error"].includes(event.level));
    }
    assert.equal(result.stdout.trimEnd().split("\n").length, 1);
    assert.ok(result.stdout.endsWith("\n"));
    result.document = runtime.decodeJson(result.stdout);
    assert.equal(result.document.contract, "ait-cli-result/v2");
    return result;
  }
  function cli(...args) {
    return cliWithEnvironment(process.env, ...args);
  }
  const configBeforeDoctor = await readFile(path.join(root, ".ait", "config.json"));
  for (const [runtimeRoot, state, ignored, protectedFromCommits] of [
    [undefined, "pass", false, false],
    [path.join(root, "runtime-data"), "warn", true, true],
    [path.join(temporary, "external-runtime"), "pass", false, true],
    [root, "fail", false, false],
  ]) {
    const environment = { ...process.env };
    delete environment.AIT_RUNTIME_DATA;
    delete environment.AIT_NATIVE_SERVER_DATA;
    if (runtimeRoot !== undefined) environment.AIT_RUNTIME_DATA = runtimeRoot;
    const doctor = cliWithEnvironment(environment, "doctor", "runtime-root");
    const data = doctor.document.data;
    assert.equal(data.state, state, doctor.stdout);
    assert.equal(data.commit_ignored, ignored);
    assert.equal(data.protected_from_commits, protectedFromCommits);
    assert.equal(Object.hasOwn(data, "snapshot_ignored"), false);
    assert.equal(Object.hasOwn(data, "protected_from_snapshots"), false);
    assert.deepEqual(await readFile(path.join(root, ".ait", "config.json")), configBeforeDoctor);
  }
  const rejectedRoot = path.join(temporary, "retired-quick-worktree");
  const beforeQuick = {
    tasks: runtime.taskWorkflowTaskList(root, { local: true, all: true }),
    branches: runtime.lineInventory(root, { includeAll: true }),
    files: (await readdir(root)).sort(),
  };
  const quick = cli("task", "quick", "--intent", "Retired admission", "--edit-root", rejectedRoot, "--local");
  assert.equal(quick.status, 2, quick.stdout);
  assert.equal(quick.document.data.operation_started, false);
  assert.deepEqual({
    tasks: runtime.taskWorkflowTaskList(root, { local: true, all: true }),
    branches: runtime.lineInventory(root, { includeAll: true }),
    files: (await readdir(root)).sort(),
  }, beforeQuick);
  await assert.rejects(stat(rejectedRoot), { code: "ENOENT" });
  const taskHelp = cli("task", "--help");
  assert.equal(taskHelp.status, 0, taskHelp.stdout);
  assert.equal(taskHelp.document.data.children.some((child) => child.name === "quick"), false);

  const initialized = cli("init", "--repair-existing");
  assert.equal(initialized.status, 0, initialized.stdout);
  const { manifestPath } = await resolveNativeManifest();
  const coreRoot = path.resolve(path.dirname(manifestPath), "..", "..", "..");
  for (const relative of ["industries/1_manufacturing.md", "roles/56_Production Planner.md", "company_roles/README.md"]) {
    const template = path.join(coreRoot, "rust", "crates", "ait-cli", "resources", "team_templates", `${relative}.in`);
    assert.deepEqual(await readFile(path.join(root, "docs", relative)), await readFile(template));
  }
  const help = cli("task", "start", "--help");
  assert.equal(help.status, 0, help.stderr);
  assert.equal(help.stderr, "");
  assert.deepEqual(help.document, runtime.cliHelp(["task", "start"]).result);
  assert.ok(help.document.data.arguments.some((argument) => argument.long === "from"));
  assert.ok(help.document.data.arguments.some((argument) => argument.long === "intent"));
  const version = cli("--version");
  assert.equal(version.status, 0, version.stderr);
  assert.equal(version.stderr, "");
  assert.deepEqual(version.document, cliVersionCompletion().result);
  assert.deepEqual(version.document, runtime.cliVersion().result);
  assert.equal(version.document.data.version, runtime.version());
  const group = cli("review", "team");
  assert.equal(group.status, 0);
  assert.deepEqual(group.document, runtime.cliHelp(["review", "team"]).result);
  const shown = cli("config", "show");
  assert.equal(shown.status, 0, shown.stderr);
  assert.deepEqual(shown.document, runtime.cliConfigShow(root).result);
  const configured = cli("config", "set", "--plan-language", "en-GB");
  assert.equal(configured.status, 0, configured.stderr);
  assert.equal(configured.document.outcome, "ok");
  assert.match(runtime.encodeJson(runtime.taskWorkflowConfigShow(root)), /en-GB/);
  const status = cli("status");
  assert.equal(status.status, 0, status.stderr);
  assert.deepEqual(status.document, runtime.cliStatus(root, {}).result);
  const branches = cli("branch", "list");
  assert.equal(branches.status, 0, branches.stderr);
  assert.deepEqual(branches.document, runtime.cliBranchList(root, {}).result);
  const missing = cli("task", "show", "LNT-9999", "--local");
  const nativeMissing = runtime.cliTaskShow(root, { task_id: "LNT-9999", local: true });
  assert.equal(missing.status, nativeMissing.exitCode);
  assert.deepEqual(missing.document, nativeMissing.result);
  const remote = cli("branch", "show", "--remote", "missing-remote");
  const nativeRemote = runtime.cliBranchShow(root, { remote_name: "missing-remote" });
  assert.equal(remote.status, nativeRemote.exitCode);
  assert.deepEqual(remote.document, nativeRemote.result);
  for (const args of [["branch", "switch", "main", "--force"], ["status", "--json"], ["commit", "diff", "A", "B", "--include-text"]]) {
    const syntax = cli(...args);
    assert.equal(syntax.status, 2);
    assert.equal(syntax.document.outcome, "error");
    assert.equal(syntax.document.data.operation_started, false);
  }
  const rawEdit = path.join(temporary, "raw abandonment worktree");
  const rawTask = runtime.cliTaskStart(root, {
    title: "Raw abandonment fixture", intent: "Check installed raw SDK cleanup errors",
    edit_root: rawEdit, local: true,
  });
  assert.equal(rawTask.exitCode, 0, runtime.encodeJson(rawTask.result));
  const rawTaskId = rawTask.result.data.task_id;
  assert.throws(() => runtime.taskAbandon(root, rawTaskId, { local: true }), {
    code: "GenericFailure",
    message: /is abandoned, but owned worktree cleanup is incomplete/,
  });
  assert.equal(runtime.taskWorkflowTaskShow(root, rawTaskId, { local: true }).status, "abandoned");
  assert.ok((await stat(rawEdit)).isDirectory());

  await verifyPublicVocabulary({ root, runtime, readCliCapture, cli(cwd, ...args) {
    return spawnSync(process.execPath, [entry, ...args], { cwd, encoding: "utf8", windowsHide: true });
  } });
} finally {
  await rm(temporary, { recursive: true, force: true });
}
process.stdout.write(
  `${JSON.stringify({
    contract: info.contract,
    version: info.version,
    supported_surfaces: info.supported_surfaces,
    direct_api: true,
    javascript_cli: true,
  })}\n`,
);
