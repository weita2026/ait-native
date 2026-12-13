import assert from "node:assert/strict";
import { mkdtemp, readFile, readdir, rm, writeFile } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

import { NativeResolutionError, NativeRuntime, requiredAddonExports, cliMigrationExports } from "../src/index.js";
import { requiredAddonConstants, requiredAddonStringConstants } from "../src/runtime.js";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

test("published functions have no CLI parser or process transport backdoor", async () => {
  const files = await readdir(path.join(ROOT, "src"), { recursive: true });
  for (const name of files.filter((name) => name.endsWith(".js"))) {
    const source = await readFile(path.join(ROOT, "src", name), "utf8");
    assert.doesNotMatch(source, /node:child_process|entry_with_args|entryWithArgs/);
    assert.doesNotMatch(source, /\b(?:spawn|spawnSync|execFile|execSync)\s*\(/);
    if (name !== "terminal.js") {
      assert.doesNotMatch(source, /process\.argv|parseArgs|\.runCli\s*\(/);
    }
  }
  const types = await readFile(path.join(ROOT, "src", "index.d.ts"), "utf8");
  assert.doesNotMatch(types, /\brunCli\s*\(/);
  assert.doesNotMatch(types, /\btaskWorkflowRepoCommand\s*\(/);
  assert.equal("runCli" in NativeRuntime.prototype, false);
  for (const name of ["taskQuick", "cliTaskQuick", "formatTaskQuick"]) {
    assert.equal(name in NativeRuntime.prototype, false);
  }
  assert.doesNotMatch(types, /\b(?:TaskQuickRequest|CliTaskQuickRequest|taskQuick|cliTaskQuick|formatTaskQuick)\b/);
  assert.equal(requiredAddonExports().includes("runCli"), false);
  assert.equal(requiredAddonExports().includes("taskWorkflowRepoCommand"), false);
  const sdk = await import("../src/index.js");
  for (const name of ["AgentClient", "AgentCapabilities", "AGENT_CAPABILITIES_CONTRACT", "SUPPORTED_TRANSPORTS", "SUPPORTED_WORKER_OPERATIONS"]) {
    assert.equal(Object.hasOwn(sdk, name), false);
  }
  const retired = /^(?:agentCapabilities|agentManagement|agentWorker|workerManifest|runtimeBindingState|transportEnvelope)/;
  assert.deepEqual(requiredAddonExports().filter((name) => retired.test(name)), []);
  assert.deepEqual(Object.getOwnPropertyNames(NativeRuntime.prototype).filter((name) => retired.test(name)), []);
  assert.doesNotMatch(types, /\b(?:AgentClient|AgentCapabilities|AgentTransport|AgentWorkerOperation|AgentContext|AgentManagementContext|AgentLogsContext|AgentWorkerContext|TransportBindingMetadataInput|TransportEventInput|TransportReplyInput)\b/);
  assert.doesNotMatch(types, /\b(?:agentCapabilities|agentManagement|agentWorker\w*|workerManifest\w*|runtimeBindingState\w*|transportEnvelope\w*)\s*\(/);
});

test("the reused loader rejects an addon exposing the removed CLI relay", async (context) => {
  const root = await mkdtemp(path.join(os.tmpdir(), "ait-node-api-boundary-"));
  context.after(() => rm(root, { recursive: true, force: true }));
  const addonPath = path.join(root, "legacy.cjs");
  const names = requiredAddonExports();
  await writeFile(addonPath, [
    `module.exports = Object.fromEntries(${JSON.stringify(names)}.map(name => [name, () => { throw new Error('export must not be probed'); }]));`,
    "module.exports.runCli = () => { throw new Error('CLI relay must never execute'); };",
  ].join("\n"));
  assert.throws(() => new NativeRuntime({ addonPath }).loadAddon(), (error) => {
    assert.ok(error instanceof NativeResolutionError);
    assert.match(error.message, /removed CLI relay/);
    return true;
  });
});

test("npm entry remains JavaScript and invokes the terminal frontend", async () => {
  const packageJson = JSON.parse(await readFile(path.join(ROOT, "package.json"), "utf8"));
  assert.deepEqual(packageJson.bin, { ait: "bin/ait.mjs" });
  const command = await readFile(path.join(ROOT, packageJson.bin.ait), "utf8");
  assert.match(command, /^#!\/usr\/bin\/env node/);
  assert.match(command, /runTerminal\(process\.argv\.slice\(2\)/);
  assert.doesNotMatch(command, /\.runCli\s*\(|node:child_process|\.exe\b/);
});

test("renaming a relay to an unmapped native export cannot bypass the loader", async (context) => {
  const root = await mkdtemp(path.join(os.tmpdir(), "ait-node-unmapped-api-"));
  context.after(() => rm(root, { recursive: true, force: true }));
  const addonPath = path.join(root, "unmapped.cjs");
  await writeFile(addonPath, [
    `module.exports = Object.fromEntries(${JSON.stringify(requiredAddonExports())}.map(name => [name, () => null]));`,
    "module.exports.executeCommand = () => { throw new Error('must never execute'); };",
  ].join("\n"));
  assert.throws(() => new NativeRuntime({ addonPath }).loadAddon(), /unmapped function: executeCommand/);
});

test("generic lookup cannot resolve inherited JavaScript methods as native exports", () => {
  const runtime = new NativeRuntime({ addonPath: "/unavailable/native.node" });
  for (const name of ["constructor", "toString", "hasOwnProperty", "runCli"]) {
    assert.throws(() => runtime.resolveCallable(name), (error) => {
      assert.ok(error instanceof NativeResolutionError);
      assert.match(error.message, /does not declare/);
      return true;
    });
  }
});

test("public vocabulary methods forward exact named semantic calls without modifying requests", () => {
  assert.equal(cliMigrationExports().length, 76);
  const runtime = new NativeRuntime();
  const calls = [];
  const native = { result: { contract: "ait-cli-result/v2", command: "commit.create", outcome: "ok", data: {} }, exitCode: 0 };
  runtime.call = (name, ...parameters) => { calls.push([name, ...parameters]); return native; };
  const request = { task_ref: "LNT-1/C-01", message: "literal snapshot line", resume_commit_id: "SNP-PRIOR" };
  assert.equal(runtime.cliCommitCreate("/repo", request), native);
  assert.equal(calls[0][0], "cliCommitCreate");
  assert.equal(calls[0][2], request);
  for (const name of cliMigrationExports()) assert.equal(typeof NativeRuntime.prototype[name], "function");
});

test("a missing vocabulary export fails closed instead of calling an older domain operation", async (context) => {
  const root = await mkdtemp(path.join(os.tmpdir(), "ait-node-vocabulary-"));
  context.after(() => rm(root, { recursive: true, force: true }));
  const addonPath = path.join(root, "prior.cjs");
  await writeFile(addonPath, [
    `module.exports = Object.fromEntries(${JSON.stringify(requiredAddonExports())}.map(name => [name, () => { throw new Error('legacy operation must not run'); }]));`,
    `Object.assign(module.exports, ${JSON.stringify(requiredAddonConstants())});`,
    `Object.assign(module.exports, Object.fromEntries(${JSON.stringify(requiredAddonStringConstants())}.map(name => [name, "fixture"])));`,
  ].join("\n"));
  assert.throws(() => new NativeRuntime({ addonPath }).cliCommitCreate("/repo", { task_ref: "LNT-1" }), (error) => {
    assert.ok(error instanceof NativeResolutionError);
    assert.match(error.message, /does not export cliCommitCreate/);
    return true;
  });
});


test("loader validates native timeout constants without probing retained constructors", async (context) => {
  const root = await mkdtemp(path.join(os.tmpdir(), "ait-node-constant-boundary-"));
  context.after(() => rm(root, { recursive: true, force: true }));
  const addonPath = path.join(root, "constants.cjs");
  await writeFile(addonPath, [
    `module.exports = Object.fromEntries(${JSON.stringify(requiredAddonExports())}.map(name => [name, () => { throw new Error('must not probe functions or constructors'); }]));`,
    `Object.assign(module.exports, ${JSON.stringify(requiredAddonConstants())});`,
    "module.exports.DEFAULT_REQUEST_TIMEOUT_SECONDS = 0;",
  ].join("\n"));
  assert.throws(() => new NativeRuntime({ addonPath }).loadAddon(), /incompatible constant DEFAULT_REQUEST_TIMEOUT_SECONDS/);
});


test("loader checks retained native string constants without constructor or policy probes", async (context) => {
  const root = await mkdtemp(path.join(os.tmpdir(), "ait-node-sdk-values-"));
  context.after(() => rm(root, { recursive: true, force: true }));
  const addonPath = path.join(root, "values.cjs");
  await writeFile(addonPath, [
    `module.exports = Object.fromEntries(${JSON.stringify(requiredAddonExports())}.map(name => [name, () => { throw new Error('must not probe functions or constructors'); }]));`,
    `Object.assign(module.exports, ${JSON.stringify(requiredAddonConstants())});`,
    `Object.assign(module.exports, Object.fromEntries(${JSON.stringify(requiredAddonStringConstants())}.map(name => [name, "fixture"])));`,
    "module.exports.CONTRACT_VERSION = 1;",
  ].join("\n"));
  assert.throws(() => new NativeRuntime({ addonPath }).loadAddon(), /CONTRACT_VERSION as a string constant/);
});

test("named CLI calls distinguish missing exports from failures after native entry", async (context) => {
  const root = await mkdtemp(path.join(os.tmpdir(), "ait-node-cli-entry-"));
  context.after(() => rm(root, { recursive: true, force: true }));
  const declarations = [
    `module.exports = Object.fromEntries(${JSON.stringify(requiredAddonExports())}.map(name => [name, () => null]));`,
    `Object.assign(module.exports, ${JSON.stringify(requiredAddonConstants())});`,
    `Object.assign(module.exports, Object.fromEntries(${JSON.stringify(requiredAddonStringConstants())}.map(name => [name, "fixture"])));`,
  ];
  const missing = path.join(root, "missing.cjs");
  const entered = path.join(root, "entered.cjs");
  await writeFile(missing, declarations.join("\n"));
  await writeFile(entered, [...declarations, "module.exports.cliStatus = () => { throw new Error('native infrastructure failed'); };"].join("\n"));
  for (const [addonPath, started] of [[missing, false], [entered, null]]) {
    assert.throws(() => new NativeRuntime({ addonPath }).cliStatus("/repo", {}), (error) => {
      assert.equal(error.cliOperationStarted, started);
      return true;
    });
  }
});

test("Finish SDK names retain published aliases and distinct native Task boundaries", async (context) => {
  const root = await mkdtemp(path.join(os.tmpdir(), "ait-node-finish-sdk-"));
  context.after(() => rm(root, { recursive: true, force: true }));
  const addonPath = path.join(root, "finish.cjs");
  await writeFile(addonPath, [
    `module.exports = Object.fromEntries(${JSON.stringify(requiredAddonExports())}.map(name => [name, (...args) => ({ name, args })]));`,
    `Object.assign(module.exports, ${JSON.stringify(requiredAddonConstants())});`,
    `Object.assign(module.exports, Object.fromEntries(${JSON.stringify(requiredAddonStringConstants())}.map(name => [name, "fixture"])));`,
  ].join("\n"));
  const aliases = {
    workflowLandedFacts: "workflowFinishedFacts",
    workflowLandFullFacts: "workflowTaskFinishFullFacts",
    workflowLandPhaseFacts: "workflowTaskFinishPhaseFacts",
    projectWorkflowLandPhaseReadModel: "projectWorkflowFinishPhaseReadModel",
    workflowLandPayloadDirect: "workflowTaskFinishPayloadDirect",
    workflowLandApplyDirect: "workflowTaskFinishApplyDirect",
    projectWorkflowLandedReadModel: "projectWorkflowFinishedReadModel",
    projectWorkflowLandFullReadModel: "projectWorkflowFinishFullReadModel",
  };
  const runtime = new NativeRuntime({ addonPath });
  const addon = runtime.loadAddon();
  const state = { message: "literal snapshot line land", result_commit_id: "CMT-0123456789AB" };
  for (const [legacy, canonical] of Object.entries(aliases)) {
    assert.equal(addon[legacy], addon[canonical]);
    assert.equal(Object.keys(addon).includes(legacy), false);
    assert.equal(runtime.resolveCallable(legacy), addon[canonical]);
    for (const result of [runtime[canonical](state), runtime[legacy](state), runtime.call(legacy, state)]) {
      assert.equal(result.name, canonical);
      assert.equal(result.args[0], state);
    }
  }
  assert.equal(runtime.taskWorkflowTaskFinish("/repo", "LNT-1").name, "taskWorkflowTaskFinish");
  assert.equal(runtime.taskWorkflowTaskLand("/repo", "LNT-1").name, "taskWorkflowTaskLand");
  assert.equal(new NativeRuntime({ addonPath }).loadAddon(), addon);
});

test("Commit SDK names retain published Snapshot aliases without changing native arguments", async (context) => {
  const root = await mkdtemp(path.join(os.tmpdir(), "ait-node-commit-sdk-"));
  context.after(() => rm(root, { recursive: true, force: true }));
  const addonPath = path.join(root, "commit.cjs");
  await writeFile(addonPath, [
    `module.exports = Object.fromEntries(${JSON.stringify(requiredAddonExports())}.map(name => [name, (...args) => ({ name, args })]));`,
    `Object.assign(module.exports, ${JSON.stringify(requiredAddonConstants())});`,
    `Object.assign(module.exports, Object.fromEntries(${JSON.stringify(requiredAddonStringConstants())}.map(name => [name, "fixture"])));`,
  ].join("\n"));
  const runtime = new NativeRuntime({ addonPath });
  const addon = runtime.loadAddon();
  const args = [{ literal: "snapshot line", snapshot_id: "SNP-0123456789AB" }, { source: "unchanged" }, { includeText: true }];
  for (const [legacy, canonical] of [
    ["snapshotIsAncestor", "commitIsAncestor"],
    ["diffSnapshotManifests", "diffCommitManifests"],
    ["snapshotDiffFromManifests", "commitDiffFromManifests"],
  ]) {
    assert.equal(addon[legacy], addon[canonical]);
    assert.equal(Object.keys(addon).includes(legacy), false);
    assert.equal(runtime.resolveCallable(legacy), addon[canonical]);
    for (const result of [runtime[canonical](...args), runtime[legacy](...args), runtime.call(legacy, ...args)]) {
      assert.equal(result.name, canonical);
      assert.equal(result.args.length, args.length);
      result.args.forEach((value, index) => assert.equal(value, args[index]));
    }
  }
});
