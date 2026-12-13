import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { readCargoPackageVersion } from "../scripts/cargo-version.mjs";
import { copyFile, cp, lstat, mkdir, mkdtemp, readFile, realpath, rm, writeFile } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { fileURLToPath, pathToFileURL } from "node:url";
import { resolveNativeManifest } from "../scripts/native-build.mjs";
import { syncDerivedManifests } from "../scripts/sync-manifests.mjs";
import { stageSelectedCore } from "./core-source-fixture.mjs";
import {
  CORE_BINDING_COMMIT,
  CORE_BINDING_SNAPSHOT,
  PACKAGE_VERSION,
  readCoreBinding,
  sameSourceCommit,
} from "../src/contract.js";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const VERSION = PACKAGE_VERSION;
const CORE_SNAPSHOT = CORE_BINDING_SNAPSHOT;
const PACKAGE_NAME = "@wa120/ait-native";
const PRODUCT_DESCRIPTION =
  "AIT is AI-native version control for agent teams: every agent delivery is verifiable and traceable.";
const OFFICIAL_WEBSITE = "https://ait-native.dev/";
const REPOSITORY = {
  type: "git",
  url: "git+https://github.com/weita2026/ait-native.git",
  directory: "ait-node",
};
const TARGETS = new Map([
  ["aarch64-apple-darwin", { os: "darwin", cpu: "arm64", libc: null }],
  ["x86_64-apple-darwin", { os: "darwin", cpu: "x64", libc: null }],
  ["aarch64-unknown-linux-gnu", { os: "linux", cpu: "arm64", libc: "glibc" }],
  ["x86_64-unknown-linux-gnu", { os: "linux", cpu: "x64", libc: "glibc" }],
  ["aarch64-pc-windows-msvc", { os: "win32", cpu: "arm64", libc: null }],
  ["x86_64-pc-windows-msvc", { os: "win32", cpu: "x64", libc: null }],
]);

async function json(relativePath) {
  return JSON.parse(await readFile(path.join(ROOT, relativePath), "utf8"));
}

async function resolvedCoreSource() {
  const source = await resolveNativeManifest();
  return {
    ...source,
    coreRoot: path.resolve(
      path.dirname(source.manifestPath),
      "..",
      "..",
      "..",
    ),
  };
}

test("top-level package is one portable direct Node-API envelope", async () => {
  const packageJson = await json("package.json");

  assert.equal(packageJson.name, PACKAGE_NAME);
  assert.equal(packageJson.private, undefined);
  assert.equal(packageJson.version, VERSION);
  assert.equal(packageJson.description, PRODUCT_DESCRIPTION);
  assert.equal(packageJson.homepage, OFFICIAL_WEBSITE);
  assert.equal(packageJson.license, "Apache-2.0");
  assert.deepEqual(packageJson.repository, REPOSITORY);
  assert.deepEqual(packageJson.bin, { ait: "bin/ait.mjs" });
  assert.deepEqual(packageJson.exports, {
    ".": {
      types: "./src/index.d.ts",
      import: "./src/index.js",
      default: "./src/index.js",
    },
  });
  assert.equal(packageJson.types, "./src/index.d.ts");
  assert.equal(packageJson.main, undefined);
  assert.equal(packageJson.dependencies, undefined);
  assert.equal(packageJson.os, undefined);
  assert.equal(packageJson.cpu, undefined);
  assert.equal(packageJson.libc, undefined);
  assert.deepEqual(packageJson.files, [
    "bin/ait.mjs",
    "lib",
    "src",
    "LICENSE",
    "NOTICE",
  ]);
  for (const hook of ["preinstall", "install", "postinstall", "prepack"]) {
    assert.equal(packageJson.scripts[hook], undefined);
  }
  assert.equal(packageJson.scripts["native:build"], "node scripts/native-build.mjs build");

  assert.match(await readFile(path.join(ROOT, "LICENSE"), "utf8"), /Apache License/);
  const notice = await readFile(path.join(ROOT, "NOTICE"), "utf8");
  assert.match(notice, /ait-node/);
  assert.equal(
    notice.split("----- BEGIN GENERATED THIRD-PARTY NOTICES -----").length - 1,
    1,
  );
  assert.doesNotMatch(notice, /\/\.cargo\/registry\/|\/Users\/|\/Volumes\//);
  const { coreRoot } = await resolvedCoreSource();
  const cargoLock = await readFile(
    path.join(coreRoot, "rust", "Cargo.lock"),
    "utf8",
  );
  for (const block of cargoLock.split("[[package]]").slice(1)) {
    if (!/^source\s*=\s*"/m.test(block)) {
      continue;
    }
    const name = block.match(/^name\s*=\s*"([^"]+)"/m)?.[1];
    const version = block.match(/^version\s*=\s*"([^"]+)"/m)?.[1];
    assert.ok(name && version, "Cargo.lock package identity is incomplete");
    assert.match(
      notice,
      new RegExp(`^${escapeRegExp(name)}\\t${escapeRegExp(version)}\\t`, "m"),
      `NOTICE is missing ${name} ${version}`,
    );
  }
  for (const removed of ["bin/ait-server.mjs", "bin/launch.mjs"]) {
    await assert.rejects(lstat(path.join(ROOT, removed)), { code: "ENOENT" });
  }
});

function escapeRegExp(value) {
  return value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

test("platform contract declares one exact addon per target", async () => {
  const packageJson = await json("package.json");
  const contract = await json("lib/npm-payload-contract.json");
  assert.deepEqual(Object.keys(contract).sort(), [
    "family_version",
    "payloads",
    "schema",
    "top_level_package",
  ]);
  assert.equal(contract.schema, "ait.node.napi-platform-packages/v2");
  assert.equal(contract.family_version, VERSION);
  assert.equal(contract.top_level_package, PACKAGE_NAME);
  assert.equal(contract.payloads.length, 6);

  const packages = new Set();
  const selections = new Set();
  for (const payload of contract.payloads) {
    assert.deepEqual(Object.keys(payload).sort(), [
      "addon",
      "binding_commit",
      "binding_repository",
      "component",
      "cpu",
      "libc",
      "license",
      "os",
      "package",
      "target",
      "version",
    ]);
    assert.deepEqual(
      { os: payload.os, cpu: payload.cpu, libc: payload.libc },
      TARGETS.get(payload.target),
    );
    assert.equal(payload.component, "ait-node");
    assert.equal(payload.version, VERSION);
    assert.equal(payload.binding_repository, "ait-core");
    assert.equal(payload.binding_commit, CORE_BINDING_COMMIT);
    assert.equal(payload.license, "Apache-2.0");
    assert.equal(payload.addon, "native/ait_napi.node");
    assert.equal(
      payload.package,
      `@wa120/ait-native-${payload.os}-${payload.cpu}`,
    );
    assert.equal(packageJson.optionalDependencies[payload.package], VERSION);
    assert.equal(packages.has(payload.package), false);
    packages.add(payload.package);
    selections.add(payload.target);
  }
  assert.equal(packages.size, 6);
  assert.equal(selections.size, 6);
  assert.equal(Object.keys(packageJson.optionalDependencies).length, 6);
});

test("source build is locked to the restored ait-core binding", async () => {
  const manifest = await readFile(path.join(ROOT, "ait-external.toml"), "utf8");
  const lock = await readFile(path.join(ROOT, "ait-external.lock"), "utf8");

  assert.equal(readCoreBinding(ROOT).snapshot, CORE_SNAPSHOT);
  assert.equal(readCoreBinding(ROOT).commit, CORE_BINDING_COMMIT);
  for (const source of [manifest, lock]) {
    assert.match(source, /repository_index = 0/);
    assert.doesNotMatch(source, /^\s*version\s*=/m);
    assert.doesNotMatch(source, /^\s*(?:snapshot|line)\s*=/m);
    assert.doesNotMatch(source, /SNP-/);
    assert.match(source, /branch = "main"/);
    assert.match(source, new RegExp(`commit = "${CORE_BINDING_COMMIT}"`));
    assert.match(source, /path = "rust\/crates\/ait-napi"/);
    assert.match(source, /package = "ait-napi"/);
  }
  const { layout, manifestPath } = await resolvedCoreSource();
  assert.match(layout, /^(?:materialized-external|public-monorepo)$/);
  const addonManifest = await lstat(manifestPath);
  assert.equal(addonManifest.isFile(), true);

  const localAddon = await lstat(path.join(ROOT, "native", "ait_napi.node"));
  assert.equal(localAddon.isFile(), true);
  assert.equal(localAddon.isSymbolicLink(), false);
  assert.ok(localAddon.size > 0);
});

test("published runtime loads an addon directly and has no process relay", async () => {
  const runtime = await readFile(path.join(ROOT, "src", "runtime.js"), "utf8");
  const source = runtime;

  assert.match(runtime, /require\(addonPath\)/);
  assert.match(runtime, /process\.platform/);
  assert.match(runtime, /process\.arch/);
  assert.match(runtime, /process_transport_allowed/);
  assert.doesNotMatch(source, /node:child_process/);
  assert.doesNotMatch(source, /\bspawn(?:Sync)?\s*\(/);
  assert.doesNotMatch(source, /\bexec(?:File|Sync)?\s*\(/);
  assert.doesNotMatch(source, /pyproject|composer\.json|pom\.xml|csproj|CMakeLists/);
  assert.doesNotMatch(source, /https?:\/\//);
});

test("native build validates the locked external and public monorepo layouts", async () => {
  const build = await readFile(path.join(ROOT, "scripts", "native-build.mjs"), "utf8");

  assert.equal(CORE_BINDING_SNAPSHOT, CORE_SNAPSHOT);
  assert.match(build, /readCoreBinding/);
  assert.match(build, /\.ait-external-marker\.json/);
  assert.match(build, /ait-monorepo-source\.json/);
  assert.match(build, /ait-release-family\.json/);
  assert.match(build, /rust.*crates.*ait-napi.*Cargo\.toml/s);
  assert.match(build, /--locked/);
  assert.doesNotMatch(build, /language.*detect|project.*detect/i);
});

async function copySourceReader(nodeRoot) {
  await mkdir(path.join(nodeRoot, "scripts"), { recursive: true });
  await mkdir(path.join(nodeRoot, "src"));
  await copyFile(path.join(ROOT, "package.json"), path.join(nodeRoot, "package.json"));
  await copyFile(path.join(ROOT, "ait-external.toml"), path.join(nodeRoot, "ait-external.toml"));
  for (const name of ["contract.js", "cli-metadata.js", "errors.js"]) {
    await copyFile(path.join(ROOT, "src", name), path.join(nodeRoot, "src", name));
  }
  const script = path.join(nodeRoot, "scripts", "native-build.mjs");
  await copyFile(path.join(ROOT, "scripts", "native-build.mjs"), script);
  await copyFile(path.join(ROOT, "scripts", "cargo-version.mjs"), path.join(nodeRoot, "scripts", "cargo-version.mjs"));
  return (await import(pathToFileURL(script).href)).resolveNativeManifest;
}

test("current public source validation compares source IDs across spellings", async (context) => {
  const root = await mkdtemp(path.join(os.tmpdir(), "ait-node-public-source-"));
  context.after(() => rm(root, { recursive: true, force: true }));
  const nodeRoot = path.join(root, "ait-node");
  const resolveFixture = await copySourceReader(nodeRoot);
  const coreManifest = path.join(root, "ait-core", "rust", "crates", "ait-napi", "Cargo.toml");
  await mkdir(path.dirname(coreManifest), { recursive: true });
  await writeFile(coreManifest, "# source-resolution fixture\n");
  const repositories = ["ait-core", "ait-server", "ait-runner", "ait-python", "ait-node"];
  const components = ["ait", "ait-server", "ait-runner", "ait-python", "ait-node"];
  const mapping = {
    schema: "ait.release.monorepo-source/v1",
    public_source_identity: "weita2026/ait-native",
    public_publish: false,
    subtrees: repositories.map((repository, index) => ({
      source_repository: repository,
      path: repository,
      source_snapshot: repository === "ait-core" ? CORE_SNAPSHOT : "SNP-000000000001",
      license: "Apache-2.0",
      components: [components[index]],
    })),
  };
  const family = {
    schema: "ait.release.family/v3",
    public_source: { model: "release-monorepo", identity: "weita2026/ait-native" },
    components: repositories.map((repository, index) => ({
      id: components[index],
      source_repository: repository,
      source_snapshot: repository === "ait-core" ? CORE_BINDING_COMMIT : "CMT-000000000001",
    })),
  };
  const writeMetadata = async () => {
    await writeFile(path.join(root, "ait-monorepo-source.json"), JSON.stringify(mapping));
    await writeFile(path.join(root, "ait-release-family.json"), JSON.stringify(family));
  };
  await writeMetadata();
  const source = await resolveFixture();
  assert.equal(source.layout, "public-monorepo");
  assert.equal(await realpath(source.manifestPath), await realpath(coreManifest));

  // Canonical source_commit records work alongside legacy source_snapshot records.
  mapping.subtrees = mapping.subtrees.map((row) => ({
    ...row,
    source_commit: row.source_repository === "ait-core" ? CORE_BINDING_COMMIT : "CMT-000000000001",
  }));
  for (const row of mapping.subtrees) delete row.source_snapshot;
  family.components = family.components.map((component) => ({
    ...component,
    source_commit: component.source_repository === "ait-core" ? CORE_BINDING_COMMIT : "CMT-000000000001",
  }));
  for (const component of family.components) delete component.source_snapshot;
  await writeMetadata();
  assert.equal((await resolveFixture()).layout, "public-monorepo");

  // Conflicting dual keys fail closed.
  family.components[0].source_snapshot = "SNP-000000000000";
  await writeMetadata();
  await assert.rejects(resolveFixture(), /conflicting source_commit and source_snapshot/);
  delete family.components[0].source_commit;

  for (const invalid of ["CMT-000000000000", "CMT-0123456789AZ", "CMT-0123456789A", "0123456789AB"]) {
    family.components[0].source_snapshot = invalid;
    await writeMetadata();
    await assert.rejects(
      resolveFixture(),
      /public family commits differ|invalid public family ait-core\.source_snapshot/,
    );
  }
});

test("the external source reader accepts canonical commit/branch, legacy snapshot/line, and rejects conflicts or version", async (context) => {
  const root = await mkdtemp(path.join(os.tmpdir(), "ait-node-source-pin-"));
  context.after(() => rm(root, { recursive: true, force: true }));
  const resolveFixture = await copySourceReader(root);
  const coreRoot = path.join(root, ".ait-external", "ait-core");
  const manifest = path.join(coreRoot, "rust", "crates", "ait-napi", "Cargo.toml");
  await mkdir(path.dirname(manifest), { recursive: true });
  await writeFile(manifest, "# source-resolution fixture\n");
  const marker = path.join(coreRoot, ".ait-external-marker.json");
  const lock = path.join(root, "ait-external.lock");
  const saved = await readFile(path.join(ROOT, "ait-external.lock"), "utf8");
  const current = CORE_BINDING_COMMIT;
  const legacyLockBase = saved
    .replace(/^(?:branch|line) = "main"$/m, 'line = "main"')
    .replace(/^(?:commit|snapshot) = "(?:CMT|SNP)-[0-9A-F]{12}"$/m, `snapshot = "${CORE_SNAPSHOT}"`);
  for (const [lockId, markerId] of [[CORE_SNAPSHOT, current], [current, CORE_SNAPSHOT]]) {
    const text = legacyLockBase.replace(CORE_SNAPSHOT, lockId);
    await writeFile(lock, text);
    await writeFile(marker, JSON.stringify({
      name: "ait-core", repo_name: "ait-core", repository_index: 0,
      snapshot: markerId, line: "main", materialize_to: ".ait-external/ait-core",
    }));
    assert.equal((await resolveFixture()).layout, "materialized-external");
    assert.equal(await readFile(lock, "utf8"), text);
    const staged = await stageSelectedCore(root, path.join(root, `reused-${lockId}`));
    assert.equal(staged.layout, "materialized-external");
    assert.equal(await realpath(staged.coreRoot), await realpath(coreRoot));
    assert.deepEqual(await readFile(path.join(staged.coreRoot, ".ait-external-marker.json")), await readFile(marker));
  }
  const canonicalLock = legacyLockBase
    .replace('line = "main"', 'branch = "main"')
    .replace(`snapshot = "${CORE_SNAPSHOT}"`, `commit = "${current}"`);
  await writeFile(lock, canonicalLock);
  await writeFile(marker, JSON.stringify({
    name: "ait-core", repo_name: "ait-core", repository_index: 0,
    commit: current, branch: "main", materialize_to: ".ait-external/ait-core",
  }));
  assert.equal((await resolveFixture()).layout, "materialized-external");

  // Conflicting dual keys and version field in ait-external.lock fail closed.
  const insertLockField = (fieldLine) =>
    canonicalLock.replace("[[node.binding]]", `${fieldLine}\n[[node.binding]]`);
  await writeFile(lock, insertLockField('snapshot = "SNP-000000000000"'));
  await assert.rejects(resolveFixture(), /conflicting commit and snapshot/);
  await writeFile(lock, insertLockField('line = "other"'));
  await assert.rejects(resolveFixture(), /conflicting branch and line/);
  await writeFile(lock, insertLockField('version = "9.9.9"'));
  await assert.rejects(resolveFixture(), /must not declare a version field/);

  await writeFile(lock, canonicalLock.replace(current, "CMT-000000000000"));
  await assert.rejects(resolveFixture(), /node commit must identify/);
});

test("single-source contract reader supports canonical CMT, legacy SNP, and installed-package fallback", async (context) => {
  const root = await mkdtemp(path.join(os.tmpdir(), "ait-node-contract-"));
  context.after(() => rm(root, { recursive: true, force: true }));
  await mkdir(path.join(root, "lib"), { recursive: true });
  await copyFile(path.join(ROOT, "package.json"), path.join(root, "package.json"));
  await copyFile(
    path.join(ROOT, "lib", "npm-payload-contract.json"),
    path.join(root, "lib", "npm-payload-contract.json"),
  );

  // Installed-package fallback when ait-external.toml is absent.
  const fallback = readCoreBinding(root);
  assert.equal(fallback.source, "lib/npm-payload-contract.json");
  assert.equal(fallback.snapshot, CORE_SNAPSHOT);
  assert.equal(fallback.commit, CORE_BINDING_COMMIT);

  const payloadPath = path.join(root, "lib/npm-payload-contract.json");
  const currentPayloads = await readFile(payloadPath, "utf8");
  const historical = JSON.parse(currentPayloads);
  for (const payload of historical.payloads) {
    payload.binding_snapshot = `SNP-${payload.binding_commit.slice(4)}`;
    delete payload.binding_commit;
  }
  await writeFile(payloadPath, JSON.stringify(historical));
  assert.equal(readCoreBinding(root).commit, CORE_BINDING_COMMIT);
  historical.payloads[0].binding_commit = "CMT-000000000000";
  await writeFile(payloadPath, JSON.stringify(historical));
  assert.throws(() => readCoreBinding(root), /conflicting/);
  await writeFile(payloadPath, currentPayloads);

  // Canonical commit + branch in ait-external.toml.
  const baseToml = (await readFile(path.join(ROOT, "ait-external.toml"), "utf8"))
    .replace(/^(?:branch|line) = "main"$/m, 'branch = "main"')
    .replace(/^(?:commit|snapshot) = "(?:CMT|SNP)-[0-9A-F]{12}"$/m, `commit = "${CORE_BINDING_COMMIT}"`);
  await writeFile(path.join(root, "ait-external.toml"), baseToml);
  const canonical = readCoreBinding(root);
  assert.equal(canonical.source, "ait-external.toml");
  assert.equal(canonical.commit, CORE_BINDING_COMMIT);
  assert.equal(canonical.snapshot, CORE_SNAPSHOT);
  assert.equal(canonical.branch, "main");

  // Negative checks: version field and conflicting dual keys fail closed.
  const insertTomlField = (fieldLine) =>
    baseToml.replace("[external.bindings.rust]", `${fieldLine}\n[external.bindings.rust]`);
  await writeFile(path.join(root, "ait-external.toml"), insertTomlField('version = "9.9.9"'));
  assert.throws(() => readCoreBinding(root), /must not declare a version field/);
  await writeFile(path.join(root, "ait-external.toml"), insertTomlField('snapshot = "SNP-000000000000"'));
  assert.throws(() => readCoreBinding(root), /conflicting commit and snapshot/);
  await writeFile(path.join(root, "ait-external.toml"), insertTomlField('line = "other"'));
  assert.throws(() => readCoreBinding(root), /conflicting branch and line/);
});

test("sync-manifests check passes on repository and detects drift fail-closed", async (context) => {
  const checked = await syncDerivedManifests(ROOT, { checkOnly: true });
  assert.equal(checked.status, "ok");
  assert.equal(checked.version, VERSION);
  assert.equal(checked.binding_commit, CORE_BINDING_COMMIT);

  const temporary = await mkdtemp(path.join(os.tmpdir(), "ait-node-sync-manifests-"));
  context.after(() => rm(temporary, { recursive: true, force: true }));
  const root = path.join(temporary, "ait-node");
  await mkdir(path.join(root, "lib"), { recursive: true });
  for (const rel of ["package.json", "ait-external.toml", "ait-external.lock", "ait-release.json", "lib/npm-payload-contract.json"]) {
    await cp(path.join(ROOT, rel), path.join(root, rel));
  }
  const selected = await stageSelectedCore(ROOT, root);
  const pkg = JSON.parse(await readFile(path.join(root, "package.json"), "utf8"));
  pkg.version = "9.9.9";
  for (const dep of Object.keys(pkg.optionalDependencies)) {
    pkg.optionalDependencies[dep] = "9.9.9";
  }
  await writeFile(path.join(root, "package.json"), `${JSON.stringify(pkg, null, 2)}\n`);
  await assert.rejects(
    () => syncDerivedManifests(root, { checkOnly: true }),
    /derived release manifests drifted/,
  );
  const synced = await syncDerivedManifests(root, { checkOnly: false });
  assert.deepEqual(synced.changed, ["package.json"]);
  assert.equal((await syncDerivedManifests(root, { checkOnly: true })).version, VERSION);
  const repaired = JSON.parse(await readFile(path.join(root, "package.json"), "utf8"));
  assert.equal(repaired.version, VERSION);
  assert.ok(Object.values(repaired.optionalDependencies).every((version) => version === VERSION));
  const updatedContract = JSON.parse(await readFile(path.join(root, "lib", "npm-payload-contract.json"), "utf8"));
  assert.equal(updatedContract.family_version, VERSION);
  assert.equal(updatedContract.payloads.every((p) => p.binding_commit === CORE_BINDING_COMMIT && !Object.hasOwn(p, "binding_snapshot")), true);

  // Derived labels cannot override the selected Cargo package.
  const releasePath = path.join(root, "ait-release.json");
  const release = JSON.parse(await readFile(releasePath, "utf8"));
  release.package.version = "9.9.9";
  updatedContract.family_version = "9.9.9";
  await writeFile(releasePath, JSON.stringify(release));
  const contractPath = path.join(root, "lib/npm-payload-contract.json");
  await writeFile(contractPath, JSON.stringify(updatedContract));
  await assert.rejects(syncDerivedManifests(root, { checkOnly: true }), /drifted/);
  await syncDerivedManifests(root);
  assert.equal((await syncDerivedManifests(root, { checkOnly: true })).version, VERSION);

  const validContract = await readFile(contractPath, "utf8");
  for (const invalid of [
    { binding_commit: "SNP-000000000000" },
    { binding_commit: CORE_BINDING_COMMIT, binding_snapshot: "SNP-000000000000" },
  ]) {
    const invalidContract = JSON.parse(validContract);
    Object.assign(invalidContract.payloads[0], invalid);
    await writeFile(contractPath, JSON.stringify(invalidContract));
    for (const checkOnly of [false, true]) {
      await assert.rejects(syncDerivedManifests(root, { checkOnly }), /invalid|conflicting/);
    }
  }
  await writeFile(contractPath, validContract);
  const wrongContract = JSON.parse(validContract);
  wrongContract.payloads[0].binding_commit = "CMT-000000000000";
  await writeFile(contractPath, JSON.stringify(wrongContract));
  await assert.rejects(syncDerivedManifests(root, { checkOnly: true }), /drifted/);
  await writeFile(contractPath, validContract);

  // A malformed selected Cargo input fails before any materialized write.
  const selectedCore = selected.coreRoot;
  const marker = selected.layout === "materialized-external"
    ? await readFile(path.join(selectedCore, ".ait-external-marker.json"))
    : null;
  await rm(selectedCore, { recursive: true, force: true });
  const badManifest = path.join(selectedCore, "rust/crates/ait-napi/Cargo.toml");
  await mkdir(path.dirname(badManifest), { recursive: true });
  if (marker !== null) await writeFile(path.join(selectedCore, ".ait-external-marker.json"), marker);
  await writeFile(badManifest, '[package]\nname = "ait-napi"\nversion = "invalid"\n');
  const before = await readFile(path.join(root, "package.json"));
  for (const checkOnly of [false, true]) {
    await assert.rejects(syncDerivedManifests(root, { checkOnly }), /selected Cargo package version/);
    assert.deepEqual(await readFile(path.join(root, "package.json")), before);
  }
});

test("cross-platform CI uses one logical runner and builds the addon first", async () => {
  const catalog = await json("ci/patch_ci.json");
  assert.deepEqual(catalog.suites[0].runner.commands, ["./ci/run"]);
  assert.match(catalog.suites[0].purpose, /direct Node-API package/);

  const unix = await readFile(path.join(ROOT, "ci", "run.sh"), "utf8");
  const windows = await readFile(path.join(ROOT, "ci", "run.ps1"), "utf8");
  for (const source of [unix, windows]) {
    assert.match(source, /native:build/);
    assert.match(source, /sync-manifests\.mjs.*--check/);
    assert.match(source, /generate-cli-frontend\.mjs.*--check/);
    assert.match(source, /package\.json/);
    assert.match(source, /ait-external/);
    assert.doesNotMatch(source, /1\.2\.1|1\.1\.0-rc\.1(?!\d)/);
  }
});


test("isolated Cargo-only version changes propagate through the actual manifest CLI", async (context) => {
  const root = await mkdtemp(path.join(os.tmpdir(), "ait-node-version-propagation-"));
  context.after(() => rm(root, { recursive: true, force: true }));
  const nodeRoot = path.join(root, "ait-node");
  await copySourceReader(nodeRoot);
  await mkdir(path.join(nodeRoot, "lib"));
  for (const relative of ["ait-release.json", "lib/npm-payload-contract.json", "scripts/sync-manifests.mjs"]) {
    await copyFile(path.join(ROOT, relative), path.join(nodeRoot, relative));
  }
  const pin = await readFile(path.join(ROOT, "ait-external.toml"));
  const repositories = ["ait-core", "ait-server", "ait-runner", "ait-python", "ait-node"];
  const components = ["ait", "ait-server", "ait-runner", "ait-python", "ait-node"];
  // Structural source-layout fixtures are not release-source or addon evidence.
  const subtrees = repositories.map((repository, index) => ({
    source_repository: repository, path: repository, license: "Apache-2.0",
    source_commit: repository === "ait-core" ? CORE_BINDING_COMMIT : "CMT-000000000001",
    components: [components[index]],
  }));
  await writeFile(path.join(root, "ait-monorepo-source.json"), JSON.stringify({
    schema: "ait.release.monorepo-source/v1", public_source_identity: "weita2026/ait-native",
    public_publish: false, subtrees,
  }));
  await writeFile(path.join(root, "ait-release-family.json"), JSON.stringify({
    schema: "ait.release.family/v3",
    public_source: { model: "release-monorepo", identity: "weita2026/ait-native" },
    family: { version: "6.5.4" },
    components: subtrees.map((row, index) => ({
      id: components[index], source_repository: row.source_repository, source_commit: row.source_commit,
    })),
  }));
  const rustRoot = path.join(root, "ait-core", "rust");
  const crateRoot = path.join(rustRoot, "crates", "ait-napi");
  const manifest = path.join(crateRoot, "Cargo.toml");
  const workspace = path.join(rustRoot, "Cargo.toml");
  await mkdir(path.join(crateRoot, "src"), { recursive: true });
  await writeFile(path.join(crateRoot, "src", "lib.rs"), "");
  await writeFile(manifest, '[package]\nname = "ait-napi"\nversion.workspace = true\nedition = "2021"\n');
  for (const [name, version] of [["ait-core", "7.7.7"], ["ait-cli", "6.6.6"]]) {
    const crate = path.join(rustRoot, "crates", name);
    await mkdir(path.join(crate, "src"), { recursive: true });
    await writeFile(path.join(crate, "src", "lib.rs"), "");
    await writeFile(path.join(crate, "Cargo.toml"), `[package]\nname = "${name}"\nversion = "${version}"\nedition = "2021"\n`);
  }
  const outputs = ["package.json", "lib/npm-payload-contract.json", "ait-release.json"];
  const outputBytes = () => Promise.all(outputs.map((relative) => readFile(path.join(nodeRoot, relative))));
  const cli = (...args) => spawnSync(process.execPath, [
    "scripts/sync-manifests.mjs", ...args,
  ], { cwd: nodeRoot, encoding: "utf8", windowsHide: true });

  for (const [version, inherited] of [["9.8.7-rc.2", true], ["9.8.8", true], ["8.7.6", false]]) {
    const before = await outputBytes();
    if (inherited) {
      await writeFile(workspace, `[workspace]\nmembers = ["crates/ait-core", "crates/ait-cli", "crates/ait-napi"]\n[workspace.package]\nversion = "${version}"\n`);
    } else {
      await writeFile(manifest, `[package]\nname = "ait-napi"\nversion = "${version}"\nedition = "2021"\n`);
    }
    const locked = spawnSync("cargo", ["generate-lockfile", "--offline", "--manifest-path", manifest], {
      encoding: "utf8", windowsHide: true,
    });
    assert.equal(locked.status, 0, locked.stderr);
    const rejected = cli("--check");
    assert.notEqual(rejected.status, 0);
    assert.match(rejected.stderr, /derived release manifests drifted/);
    assert.deepEqual(await outputBytes(), before, "check must not repair stale outputs");

    const generated = cli();
    assert.equal(generated.status, 0, generated.stderr);
    assert.equal(JSON.parse(generated.stdout).version, version);
    const [packageJson, payloads, adapter] = await Promise.all(outputs.map(async (relative) =>
      JSON.parse(await readFile(path.join(nodeRoot, relative), "utf8"))));
    assert.equal(packageJson.version, version);
    assert.equal(Object.keys(packageJson.optionalDependencies).length, 6);
    assert.ok(Object.values(packageJson.optionalDependencies).every((value) => value === version));
    assert.equal(payloads.family_version, version);
    assert.equal(payloads.payloads.length, 6);
    assert.ok(payloads.payloads.every((payload) => payload.version === version && payload.binding_commit === CORE_BINDING_COMMIT));
    assert.equal(adapter.package.version, version);
    assert.equal(adapter.components[0].artifacts.length, 7);
    assert.ok(adapter.components[0].artifacts.every((artifact) => artifact.path.endsWith(`-${version}.tgz`)));
    const checked = cli("--check");
    assert.equal(checked.status, 0, checked.stderr);
    assert.equal(JSON.parse(checked.stdout).version, version);
    assert.deepEqual(await readFile(path.join(nodeRoot, "ait-external.toml")), pin);
    await assert.rejects(lstat(path.join(nodeRoot, ".ait-external")), { code: "ENOENT" });
  }
  assert.deepEqual(await readFile(path.join(ROOT, "ait-external.toml")), pin);
});

test("Cargo version resolution honors workspace inheritance and rejects invalid selected versions", async (context) => {
  const root = await mkdtemp(path.join(os.tmpdir(), "ait-node-cargo-version-"));
  context.after(() => rm(root, { recursive: true, force: true }));
  const crate = path.join(root, "crate");
  await mkdir(path.join(crate, "src"), { recursive: true });
  await writeFile(path.join(crate, "src/lib.rs"), "");
  const workspace = path.join(root, "Cargo.toml");
  const manifest = path.join(crate, "Cargo.toml");
  await writeFile(workspace, '[workspace]\nmembers = ["crate"]\n[workspace.package]\nversion = "9.8.7-rc.2"\n');
  await writeFile(manifest, '[package]\nname = "ait-napi"\nversion.workspace = true\nedition = "2021"\n');
  const locked = spawnSync("cargo", ["generate-lockfile", "--offline", "--manifest-path", manifest], { encoding: "utf8" });
  assert.equal(locked.status, 0, locked.stderr);
  assert.equal(readCargoPackageVersion(manifest), "9.8.7-rc.2");
  await writeFile(workspace, '[workspace]\nmembers = ["crate"]\n[workspace.package]\nversion = "invalid"\n');
  assert.throws(() => readCargoPackageVersion(manifest), /selected Cargo package version/);
  await writeFile(workspace, '[workspace]\nmembers = ["crate"]\n');
  assert.throws(() => readCargoPackageVersion(manifest), /selected Cargo package version/);
});
