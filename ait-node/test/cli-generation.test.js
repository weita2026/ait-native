import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { cp, lstat, mkdir, mkdtemp, readFile, realpath, rm, stat, symlink, writeFile } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { resolveNativeManifest } from "../scripts/native-build.mjs";
import { deriveCliFrontend } from "../scripts/cli-frontend-model.mjs";
import { loadCliMetadata } from "../src/cli-metadata.js";
import { CLI_GENERATED_FILES, cliGeneratedOutputs } from "../scripts/cli-generated-files.mjs";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

test("CLI frontend generation follows one changed parser source and checks drift without writes", async (context) => {
  const temporary = await mkdtemp(path.join(os.tmpdir(), "ait-node-generated-cli-"));
  context.after(() => rm(temporary, { recursive: true, force: true }));
  const root = path.join(temporary, "ait-node");
  await mkdir(root);
  const selected = await resolveNativeManifest(ROOT);
  const core = path.resolve(path.dirname(selected.manifestPath), "..", "..", "..");
  const inventoryRelative = "rust/crates/ait-cli/tests/fixtures/language_cli_inventory.json";
  const sourceInventory = path.join(core, inventoryRelative);
  const sourceDigest = async () => createHash("sha256").update(await readFile(sourceInventory)).digest("hex");
  const sourceBefore = await sourceDigest();
  const assertSourceUnchanged = async () => assert.equal(await sourceDigest(), sourceBefore,
    "fixture generation must preserve the selected Core inventory");
  context.after(assertSourceUnchanged);
  // Exercise the CI source symlink even when ROOT uses a physical sibling Core.
  const linkedCore = path.join(temporary, "ci-project", ".ait-external", "ait-core");
  await mkdir(path.dirname(linkedCore), { recursive: true });
  await symlink(await realpath(core), linkedCore, "junction");
  const fixtureCore = selected.layout === "public-monorepo"
    ? path.join(temporary, "ait-core") : path.join(root, ".ait-external", "ait-core");
  await cp(linkedCore, fixtureCore, { recursive: true, dereference: true });
  assert.equal((await lstat(fixtureCore)).isSymbolicLink(), false);
  assert.notEqual(await realpath(fixtureCore), await realpath(core));
  const inventory = path.join(fixtureCore, inventoryRelative);
  const sourceFile = await stat(sourceInventory, { bigint: true });
  const fixtureFile = await stat(inventory, { bigint: true });
  assert.notDeepEqual([fixtureFile.dev, fixtureFile.ino], [sourceFile.dev, sourceFile.ino]);
  if (selected.layout === "public-monorepo") for (const name of ["ait-monorepo-source.json", "ait-release-family.json"]) {
    await cp(path.join(ROOT, "..", name), path.join(temporary, name));
  }
  for (const relative of [
    "package.json", "ait-external.toml", "ait-external.lock", ...CLI_GENERATED_FILES.map((entry) => entry.path),
    "src/contract.js", "src/cli-metadata.js", "src/errors.js", "scripts/native-build.mjs", "scripts/cargo-version.mjs",
    "scripts/generate-cli-frontend.mjs", "scripts/cli-frontend-model.mjs", "scripts/cli-generated-files.mjs",
  ]) {
    await mkdir(path.dirname(path.join(root, relative)), { recursive: true });
    await cp(path.join(ROOT, relative), path.join(root, relative));
  }
  const run = (...args) => spawnSync(process.execPath, ["scripts/generate-cli-frontend.mjs", ...args], {
    cwd: root, encoding: "utf8", windowsHide: true,
  });
  const outputs = CLI_GENERATED_FILES.map((entry) => entry.path);
  const grammar = CLI_GENERATED_FILES.findIndex((entry) => entry.key === "frontend");
  const bytes = () => Promise.all(outputs.map(async (relative) => {
    const file = path.join(root, relative);
    const info = await stat(file, { bigint: true });
    return { bytes: await readFile(file), modified: info.mtimeNs, inode: info.ino };
  }));
  assert.equal(run("--check").status, 0);
  const before = await bytes();
  const source = JSON.parse(await readFile(inventory, "utf8"));
  const init = source.commands.find((row) => row.path.join(" ") === "ait init");
  init.about = "Isolated source-only help change.";
  init.args.find((arg) => arg.long === "repair-existing").long = "repair-fixture";
  await writeFile(inventory, `${JSON.stringify(source, null, 2)}\n`);
  await assertSourceUnchanged();
  const stale = run("--check");
  assert.notEqual(stale.status, 0);
  assert.match(stale.stderr, /CLI frontend drifted/);
  assert.deepEqual(await bytes(), before);
  const generated = run();
  assert.equal(generated.status, 0, generated.stderr);
  const first = await bytes();
  assert.match(first[grammar].bytes.toString(), /Isolated source-only help change/);
  assert.match(first[grammar].bytes.toString(), /repair-fixture/);
  assert.notDeepEqual(first, before);
  assert.equal(run().status, 0);
  assert.deepEqual(await bytes(), first);
  assert.equal(run("--check").status, 0);
  await writeFile(path.join(root, outputs[grammar]), "Deliberately incorrect generated output.\n");
  const corrupted = await bytes();
  assert.notEqual(run("--check").status, 0);
  assert.deepEqual(await bytes(), corrupted);
  await rm(path.join(root, outputs[grammar]));
  assert.notEqual(run("--check").status, 0);
  await assert.rejects(readFile(path.join(root, outputs[grammar])), { code: "ENOENT" });
});

test("CLI frontend generation rejects duplicate parser paths and unknown relationships", () => {
  const source = structuredClone(loadCliMetadata());
  source.commands.push(source.commands[0]);
  assert.throws(() => deriveCliFrontend(source), /duplicate Core parser path/);
  source.commands.pop();
  source.commands.find((row) => row.path.join(" ") === "ait init").args[0].requires = "missing-fixture-argument";
  assert.throws(() => deriveCliFrontend(source), /unknown Core argument reference/);
});

test("generated CLI output membership rejects missing duplicate and unscoped records", () => {
  const contents = { controls: "independent controls", frontend: "independent grammar", handshake: "independent protocol fixture" };
  assert.equal(cliGeneratedOutputs(contents).length, 3);
  for (const declaration of [CLI_GENERATED_FILES.slice(1), [...CLI_GENERATED_FILES, CLI_GENERATED_FILES[0]],
    CLI_GENERATED_FILES.map((entry, index) => index === 0 ? { ...entry, scope: "unspecified" } : entry)]) {
    assert.throws(() => cliGeneratedOutputs(contents, declaration), /invalid generated CLI declaration/);
  }
});
