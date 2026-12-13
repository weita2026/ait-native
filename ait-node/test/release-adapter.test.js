import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { cp, lstat, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { PACKAGE_VERSION } from "../src/contract.js";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

test("release adapter rejects description drift before producing an artifact", async (context) => {
  const root = await mkdtemp(path.join(os.tmpdir(), "ait-node-description-reject-"));
  context.after(() => rm(root, { recursive: true, force: true }));
  await Promise.all(["release", "scripts", "src", "lib", "ait-release.json", "ait-external.toml"].map((name) =>
    cp(path.join(ROOT, name), path.join(root, name), { recursive: true })));
  const manifest = JSON.parse(await readFile(path.join(ROOT, "package.json"), "utf8"));
  manifest.description = "Agent-first, language-neutral workflow for verified repository changes";
  await writeFile(path.join(root, "package.json"), JSON.stringify(manifest));
  const result = spawnSync(process.execPath, ["release/release-adapter.mjs", "build", "portable", PACKAGE_VERSION], {
    cwd: root, encoding: "utf8", windowsHide: true,
  });
  assert.ifError(result.error);
  assert.equal(result.signal, null);
  assert.equal(result.status, 1);
  assert.equal(result.stdout, "");
  assert.ok(result.stderr.includes(manifest.description));
  assert.ok(result.stderr.includes("AIT is AI-native version control for agent teams: every agent delivery is verifiable and traceable."));
  await assert.rejects(lstat(path.join(root, "dist", `wa120-ait-native-${PACKAGE_VERSION}.tgz`)), { code: "ENOENT" });
});

test("release adapter declares the portable envelope and six native addons", async () => {
  const manifest = JSON.parse(
    await readFile(path.join(ROOT, "ait-release.json"), "utf8"),
  );
  assert.equal(manifest.schema, "ait.release.adapter/v1");
  assert.deepEqual(manifest.package, {
    name: "@wa120/ait-native",
    version: PACKAGE_VERSION,
    description: "AIT is AI-native version control for agent teams: every agent delivery is verifiable and traceable.",
    license_files: [
      { path: "LICENSE", role: "license" },
      { path: "NOTICE", role: "notice" },
    ],
  });
  assert.equal(manifest.components.length, 1);
  const component = manifest.components[0];
  assert.equal(component.id, "ait-node");
  assert.equal(component.ecosystem, "node");
  assert.equal(component.artifacts.length, 7);
  assert.deepEqual(component.artifacts[0], {
    path: `dist/wa120-ait-native-${PACKAGE_VERSION}.tgz`,
    kind: "npm-napi-envelope",
  });
  assert.equal(component.artifacts[0].target, undefined);
  assert.deepEqual(
    component.artifacts.slice(1).map((artifact) => artifact.kind),
    Array(6).fill("npm-napi-addon"),
  );
  assert.deepEqual(
    component.artifacts.map((artifact) => artifact.path),
    [
      `dist/wa120-ait-native-${PACKAGE_VERSION}.tgz`,
      `dist/npm-addons/wa120-ait-native-darwin-arm64-${PACKAGE_VERSION}.tgz`,
      `dist/npm-addons/wa120-ait-native-darwin-x64-${PACKAGE_VERSION}.tgz`,
      `dist/npm-addons/wa120-ait-native-linux-arm64-${PACKAGE_VERSION}.tgz`,
      `dist/npm-addons/wa120-ait-native-linux-x64-${PACKAGE_VERSION}.tgz`,
      `dist/npm-addons/wa120-ait-native-win32-arm64-${PACKAGE_VERSION}.tgz`,
      `dist/npm-addons/wa120-ait-native-win32-x64-${PACKAGE_VERSION}.tgz`,
    ],
  );
  assert.deepEqual(
    new Set(component.artifacts.slice(1).map((artifact) => artifact.target)),
    new Set([
      "aarch64-apple-darwin",
      "x86_64-apple-darwin",
      "aarch64-unknown-linux-gnu",
      "x86_64-unknown-linux-gnu",
      "aarch64-pc-windows-msvc",
      "x86_64-pc-windows-msvc",
    ]),
  );
  for (const dependency of [
    "ait-external.toml",
    "ait-external.lock",
    "bin/ait.mjs",
    "src/terminal.js",
    "src/terminal-help.js",
    "src/terminal-generated.js",
    "ci/generate_notice.sh",
    "lib/npm-payload-contract.json",
    "src/runtime.js",
    "release/npm-payload-package.mjs",
    "release/npm-readme.txt",
    "scripts/native-build.mjs",
    "scripts/npm-command.mjs",
    "scripts/fixture-payloads.mjs",
    "scripts/package-inventory.mjs",
    "scripts/sync-manifests.mjs",
    "scripts/generate-cli-frontend.mjs",
    "scripts/cli-frontend-model.mjs",
    "scripts/test-selection.mjs",
    "scripts/cli-generated-files.mjs",
    "test/fixtures/native-ready-handshake.json",
  ]) {
    assert.equal(component.dependency_files.includes(dependency), true);
  }
  assert.equal(
    component.dependency_files.some((entry) => entry.startsWith("native/")),
    false,
  );

  for (const action of ["test", "build", "smoke"]) {
    const driverAction = action === "test" ? "check" : action;
    assert.deepEqual(component.commands[action], [
      [
        "node",
        "release/release-adapter.mjs",
        driverAction,
        "$AIT_RELEASE_TARGET",
        "$AIT_RELEASE_VERSION",
      ],
    ]);
  }
});

test("release tools are registry-inert and package direct addon fixtures", async () => {
  const adapter = await readFile(
    path.join(ROOT, "release", "release-adapter.mjs"),
    "utf8",
  );
  const packager = await readFile(
    path.join(ROOT, "release", "npm-payload-package.mjs"),
    "utf8",
  );
  assert.doesNotMatch(adapter, /npm\.cmd/);
  assert.doesNotMatch(adapter, /createRequire/);
  assert.doesNotMatch(adapter, /const addon = require\(packageRoot\)/);
  assert.match(adapter, /const addon = require\(process\.argv\[1\]\)/);
  assert.match(adapter, /run\(process\.execPath/);
  assert.doesNotMatch(`${adapter}\n${packager}`, /npm\s+publish/i);
  const releaseSources = `${adapter}\n${packager}`
    .replaceAll("git+https://github.com/weita2026/ait-native.git", "")
    .replaceAll("https://ait-native.dev/", "");
  assert.doesNotMatch(releaseSources, /https?:\/\//);
  assert.match(adapter, /--ignore-scripts/);
  assert.match(adapter, /--offline/);
  assert.match(adapter, /PORTABLE_TARGET = "portable"/);
  assert.match(adapter, /payload_package_count: 6/);
  assert.match(adapter, /runtime_transport: "direct-napi"/);
  assert.match(adapter, /README\.md/);
  assert.match(adapter, /npm-readme\.txt/);
  assert.doesNotMatch(packager, /ait-core release receipt/);
  assert.match(packager, /ait-node built addon/);

  const npmReadme = await readFile(
    path.join(ROOT, "release", "npm-readme.txt"),
    "utf8",
  );
  assert.match(npmReadme, /direct in-process Node-API binding/);
  assert.match(npmReadme, /npm install --global @wa120\/ait-native@@AIT_NPM_VERSION@/);
  assert.equal(npmReadme.match(/@AIT_NPM_VERSION@/g)?.length, 1);
  assert.match(npmReadme, /taskWorkflowConfigShow/);
  assert.match(npmReadme, /https:\/\/ait-native\.dev\//);
  assert.match(npmReadme, /JavaScript CLI/);
  assert.doesNotMatch(npmReadme, /runCli|entry_with_args/);
  assert.match(packager, /ait\.node\.napi-platform-addon\/v2/);
  assert.match(packager, /ait-node built addon/);
  assert.match(packager, /libc: \[payload\.libc\]/);
  assert.match(packager, /libc: payload\.libc/);

  const ci = await readFile(path.join(ROOT, "ci", "run.sh"), "utf8");
  assert.match(ci, /npm run native:build/);
  assert.match(ci, /sync-manifests\.mjs --check/);
  assert.match(ci, /release-adapter\.mjs build portable "\$package_version"/);
  assert.match(ci, /release-adapter\.mjs smoke portable "\$package_version"/);
});
