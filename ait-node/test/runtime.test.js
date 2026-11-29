import assert from "node:assert/strict";
import { copyFile, mkdir, mkdtemp, readFile, realpath, rm, writeFile } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { fileURLToPath, pathToFileURL } from "node:url";
import { verifyVocabularyInventory } from "./vocabulary-inventory.mjs";

import {
  NativeProtocolError,
  NativeResolutionError,
  NativeRuntime,
  requiredAddonExports,
  cliMigrationExports,
  cliAddonExports,
} from "../src/index.js";
import {
  detectRuntimeLibc,
  selectPlatformPayload,
} from "../src/runtime.js";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

test("every affected Node CLI path and alias matches the addon vocabulary inventory", () => {
  verifyVocabularyInventory(new NativeRuntime().cliCommandInventory());
});

test("the packaged addon reader resolves matching source IDs across stored and public spellings", async (context) => {
  const root = await realpath(await mkdtemp(path.join(os.tmpdir(), "ait-node-addon-source-")));
  context.after(() => rm(root, { recursive: true, force: true }));
  await mkdir(path.join(root, "src"));
  await mkdir(path.join(root, "lib"));
  await writeFile(path.join(root, "package.json"), '{"type":"module"}');
  for (const name of ["runtime.js", "contract.js", "errors.js"]) {
    await copyFile(path.join(ROOT, "src", name), path.join(root, "src", name));
  }
  const contract = JSON.parse(await readFile(path.join(ROOT, "lib", "npm-payload-contract.json"), "utf8"));
  const payload = selectPlatformPayload(contract);
  const stored = payload.binding_snapshot;
  payload.binding_snapshot = `CMT-${stored.slice(4)}`;
  await writeFile(path.join(root, "lib", "npm-payload-contract.json"), JSON.stringify(contract));
  const packageRoot = path.join(root, "node_modules", ...payload.package.split("/"));
  const manifestPath = path.join(packageRoot, "package.json");
  const addon = path.join(packageRoot, ...payload.addon.split("/"));
  await mkdir(path.dirname(addon), { recursive: true });
  await writeFile(addon, "Path resolution fixture. The addon is never loaded.");
  const manifest = {
    name: payload.package, version: payload.version, license: payload.license, main: payload.addon,
    os: [payload.os], cpu: [payload.cpu], ...(payload.libc === null ? {} : { libc: [payload.libc] }),
    aitNativeAddon: {
      schema: "ait.node.napi-platform-addon/v2", component: payload.component,
      target: payload.target, libc: payload.libc, addon: payload.addon,
      binding_repository: payload.binding_repository, binding_snapshot: stored,
    },
  };
  await writeFile(manifestPath, JSON.stringify(manifest));
  const { NativeRuntime: FixtureRuntime } = await import(pathToFileURL(path.join(root, "src", "runtime.js")).href);
  assert.equal(new FixtureRuntime().resolveAddonPath(), addon);
  manifest.aitNativeAddon.binding_snapshot = "CMT-000000000000";
  await writeFile(manifestPath, JSON.stringify(manifest));
  assert.throws(() => new FixtureRuntime().resolveAddonPath(), /binding package .* is invalid/);
});

test("binding info and version come from the real in-process addon", () => {
  const runtime = new NativeRuntime();

  const payload = runtime.bindingInfo();

  assert.equal(payload.contract, "ait.language.binding.v1");
  assert.equal(payload.runtime_authority, "rust");
  assert.equal(payload.node_binding, "napi");
  assert.equal(payload.process_transport_allowed, false);
  assert.equal(payload.version, "1.2.0");
  assert.deepEqual(payload.supported_surfaces, ["ait-core"]);
  assert.equal(runtime.version(), payload.version);
});

test("generic call resolves the installed N-API exports directly", () => {
  const runtime = new NativeRuntime();

  for (const name of [...requiredAddonExports(), ...cliAddonExports()]) {
    assert.equal(typeof runtime.resolveCallable(name), "function");
  }
  assert.deepEqual(
    JSON.parse(runtime.call("bindingInfoJson")),
    runtime.bindingInfo(),
  );
  assert.equal(requiredAddonExports().includes("runCli"), false);
  assert.equal("runCli" in runtime, false);
});

test("the native CLI inventory and packaged Core controls are from the same source", async () => {
  const runtime = new NativeRuntime();
  const metadata = runtime.decodeJson(await readFile(new URL("../lib/cli-control-metadata.json", import.meta.url), "utf8"));
  assert.deepEqual(runtime.cliCommandInventory(), metadata);
  const version = runtime.cliVersion();
  assert.deepEqual(version.result, metadata.controls.version.result);
  assert.equal(version.exitCode, metadata.controls.version.exit_code);
  for (const [name, expected] of Object.entries(metadata.controls.help)) {
    const help = runtime.cliHelp(name ? name.split(".") : []);
    assert.deepEqual(help.result, expected.result, name);
    assert.equal(help.exitCode, expected.exit_code, name);
  }
});

test("compatibility symbols remain exported while old task publish operations stay absent", () => {
  const runtime = new NativeRuntime();
  const addon = runtime.loadAddon();

  assert.equal(typeof runtime.agentManagement, "function");
  assert.equal(typeof addon.agentManagementJson, "function");
  for (const name of [
    "taskWorkflowTaskPublish",
    "task_workflow_task_publish",
    "taskPublish",
    "task_publish",
  ]) {
    assert.equal(name in addon, false);
    assert.throws(() => runtime.resolveCallable(name), NativeResolutionError);
  }
});

test("missing addon and missing export fail closed", () => {
  const runtime = new NativeRuntime({
    addonPath: new URL("../native/does-not-exist.node", import.meta.url),
  });

  assert.throws(() => runtime.loadAddon(), NativeResolutionError);
  assert.throws(
    () => new NativeRuntime().resolveCallable("notAnAitNapiExport"),
    NativeResolutionError,
  );
});

test("binding payload validation is explicit", () => {
  const runtime = new NativeRuntime();
  runtime.call = () => "{}";

  assert.throws(() => runtime.bindingInfo(), NativeProtocolError);
});

test("core metadata validation does not call retired capability exports", () => {
  const runtime = new NativeRuntime();
  const info = {
    contract: "ait.language.binding.v1",
    runtime_authority: "rust",
    node_binding: "napi",
    process_transport_allowed: false,
    version: "1.2.0",
    supported_surfaces: ["ait-core"],
  };
  runtime.call = (name) => {
    assert.equal(name, "bindingInfoJson");
    return JSON.stringify(info);
  };
  assert.deepEqual(runtime.bindingInfo(), info);
  for (const surfaces of [undefined, [], ["ait-core", "ait-agent"], ["ait-agent-worker"]]) {
    info.supported_surfaces = surfaces;
    assert.throws(() => runtime.bindingInfo(), /retained ait-core surface/);
  }
});

test("Linux addon selection distinguishes glibc from musl before loading", async () => {
  assert.equal(
    detectRuntimeLibc("linux", {
      header: { glibcVersionRuntime: "2.39" },
      sharedObjects: [],
    }),
    "glibc",
  );
  assert.equal(
    detectRuntimeLibc("linux", {
      header: {},
      sharedObjects: ["/lib/ld-musl-x86_64.so.1"],
    }),
    "musl",
  );
  assert.equal(
    detectRuntimeLibc("linux", { header: {}, sharedObjects: [] }),
    "unknown",
  );
  assert.equal(detectRuntimeLibc("darwin", null), null);

  const contract = JSON.parse(
    await readFile(path.join(ROOT, "lib", "npm-payload-contract.json"), "utf8"),
  );
  const glibc = selectPlatformPayload(contract, {
    os: "linux",
    cpu: "x64",
    libc: "glibc",
  });
  assert.equal(glibc.target, "x86_64-unknown-linux-gnu");
  assert.throws(
    () =>
      selectPlatformPayload(contract, {
        os: "linux",
        cpu: "x64",
        libc: "musl",
      }),
    /does not support Node-API on linux\/x64\/musl/,
  );
});
