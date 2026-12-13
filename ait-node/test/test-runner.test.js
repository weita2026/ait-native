import assert from "node:assert/strict";
import childProcess from "node:child_process";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { syncBuiltinESMExports } from "node:module";
import os from "node:os";
import path from "node:path";
import test from "node:test";

import { runRequiredSuites } from "../scripts/test-runner.mjs";

test("required suites fail when empty, entirely skipped, todo, or filtered to zero", async (context) => {
  const root = await mkdtemp(path.join(os.tmpdir(), "ait-node-zero-tests-"));
  context.after(() => rm(root, { recursive: true, force: true }));
  const empty = path.join(root, "empty.mjs");
  const skipped = path.join(root, "skipped.mjs");
  const todo = path.join(root, "todo.mjs");
  const active = path.join(root, "active.mjs");
  await writeFile(empty, "export {};\n");
  await writeFile(skipped, "import test from 'node:test'; test('required', { skip: true }, () => {});\n");
  await writeFile(todo, "import test from 'node:test'; test('required', { todo: true }, () => {});\n");
  await writeFile(active, "import test from 'node:test'; test('required', () => {});\n");
  let errors = "";
  const options = { writeOut: () => {}, writeError: (text) => { errors += text; } };
  assert.equal(runRequiredSuites([], options), 1);
  assert.equal(runRequiredSuites([empty], options), 1);
  assert.equal(runRequiredSuites([skipped], options), 1);
  assert.equal(runRequiredSuites([todo], options), 1);
  assert.equal(runRequiredSuites([active], {
    ...options, arguments: ["--test-name-pattern=does-not-match"],
  }), 1);
  assert.match(errors, /suite list is empty/);
  assert.match(errors, /executed zero tests/);
  assert.equal(runRequiredSuites([active], options), 0);
});

test("TAP-escaped file identities cannot qualify an empty module", async (context) => {
  const root = await mkdtemp(path.join(os.tmpdir(), "ait-node-tap#identity-"));
  context.after(() => rm(root, { recursive: true, force: true }));
  // Windows supplies backslashes in the absolute path. A POSIX filename
  // exercises the same escaping on the other supported hosts.
  const empty = path.join(root, process.platform === "win32" ? "empty#file.mjs" : "empty\\#file.mjs");
  const earlyExit = path.join(root, process.platform === "win32" ? "exit#file.mjs" : "exit\\#file.mjs");
  const active = path.join(root, "active#file.mjs");
  await writeFile(empty, "export {};\n");
  await writeFile(earlyExit, "process.exit(0);\n");
  await writeFile(active, "import test from 'node:test'; test('required # case', () => {});\n");
  let errors = "";
  const options = { writeOut: () => {}, writeError: (text) => { errors += text; } };
  assert.equal(runRequiredSuites([empty], options), 1);
  assert.equal(runRequiredSuites([earlyExit], options), 1);
  assert.match(errors, /executed zero tests/);
  assert.equal(runRequiredSuites([active], options), 0);
});

test("Node 22 implicit file results retain escaped Windows and hash identities", (context) => {
  // Node 22 can count an empty file as one passing implicit test. Keep its
  // reporter format covered even on runtimes that report zero tests instead.
  const windows = String.raw`C:\fixtures#root\empty.mjs`;
  let output = String.raw`TAP version 13
# Subtest: C:\\fixtures\#root\\empty.mjs
ok 1 - C:\\fixtures\#root\\empty.mjs
1..1
# tests 1
# suites 0
# pass 1
# fail 0
# cancelled 0
# skipped 0
# todo 0
`;
  context.mock.method(childProcess, "spawnSync", () => ({ stdout: output, stderr: "", status: 0 }));
  syncBuiltinESMExports();
  const options = { writeOut: () => {}, writeError: () => {} };
  try {
    assert.equal(runRequiredSuites([windows], options), 1);
    output = output.replaceAll(String.raw`C:\\fixtures\#root\\empty.mjs`, String.raw`/fixtures\#root/empty.mjs`);
    assert.equal(runRequiredSuites(["/fixtures#root/empty.mjs"], options), 1);
    output = output.replaceAll(String.raw`/fixtures\#root/empty.mjs`, "registered case");
    assert.equal(runRequiredSuites(["/fixtures#root/empty.mjs"], options), 0);
  } finally {
    context.mock.restoreAll();
    syncBuiltinESMExports();
  }
});

test("mixed literal backslashes and controls retain the real TAP reporter encoding", async (context) => {
  const file = "/fixtures\\literal\b\f\t\n\r\v#empty.mjs";
  const label = String.raw`/fixtures\\literal\\b\\f\\t\\n\\r\\v\#empty.mjs`;
  const root = await mkdtemp(path.join(os.tmpdir(), "ait-node-tap-controls-"));
  context.after(() => rm(root, { recursive: true, force: true }));
  const reporter = path.join(root, "reporter.mjs");
  await writeFile(reporter, `import test from 'node:test'; test(${JSON.stringify(file)}, () => {});\n`);
  const environment = { ...process.env };
  delete environment.NODE_TEST_CONTEXT;
  const actual = childProcess.spawnSync(process.execPath, ["--test", "--test-reporter=tap", reporter], {
    env: environment, encoding: "utf8",
  });
  assert.ifError(actual.error);
  assert.equal(actual.status, 0, actual.stderr);
  assert.ok(actual.stdout.includes(`# Subtest: ${label}\n`));
  let output = `TAP version 13\n# Subtest: ${label}\nok 1 - ${label}\n1..1\n# tests 1\n# suites 0\n# pass 1\n# fail 0\n# cancelled 0\n# skipped 0\n# todo 0\n`;
  context.mock.method(childProcess, "spawnSync", () => ({ stdout: output, stderr: "", status: 0 }));
  syncBuiltinESMExports();
  const options = { writeOut: () => {}, writeError: () => {} };
  try {
    assert.equal(runRequiredSuites([file], options), 1);
    output = output.replaceAll(label, "registered ordinary case");
    assert.equal(runRequiredSuites([file], options), 0);
  } finally {
    context.mock.restoreAll();
    syncBuiltinESMExports();
  }
});

test("a test failure cannot be masked by a passing required suite", async (context) => {
  const root = await mkdtemp(path.join(os.tmpdir(), "ait-node-test-failure-"));
  context.after(() => rm(root, { recursive: true, force: true }));
  const failed = path.join(root, "failed.mjs");
  const exited = path.join(root, "exited.mjs");
  const active = path.join(root, "active.mjs");
  await writeFile(failed, "import test from 'node:test'; test('required', () => { throw new Error('expected'); });\n");
  await writeFile(exited, "process.exit(23);\n");
  await writeFile(active, "import test from 'node:test'; test('required', () => {});\n");
  const options = { writeOut: () => {}, writeError: () => {} };
  assert.equal(runRequiredSuites([failed, active], options), 1);
  assert.equal(runRequiredSuites([exited, active], options), 1);
});

test("required suite membership rejects missing and duplicate selections before execution", (context) => {
  let calls = 0;
  context.mock.method(childProcess, "spawnSync", () => { calls++; throw new Error("membership must fail before spawning"); });
  syncBuiltinESMExports();
  const options = { cwd: "/fixture", requiredFiles: ["one.mjs", "two.mjs"], writeOut: () => {}, writeError: () => {} };
  try {
    assert.equal(runRequiredSuites(["one.mjs"], options), 1);
    assert.equal(runRequiredSuites(["one.mjs", "./one.mjs"], options), 1);
    assert.equal(runRequiredSuites(["one.mjs", "extra.mjs"], options), 1);
    assert.equal(calls, 0);
  } finally { context.mock.restoreAll(); syncBuiltinESMExports(); }
});

test("required case execution rejects missing duplicate skipped and wrong observations", async (context) => {
  const root = await mkdtemp(path.join(os.tmpdir(), "ait-node-required-cases-"));
  context.after(() => rm(root, { recursive: true, force: true }));
  const file = path.join(root, "cases.mjs");
  const prefix = "import test from 'node:test'; import assert from 'node:assert/strict'; test('other',()=>{});\n";
  const options = { requiredCases: { [file]: ["required scenario"] }, writeOut: () => {}, writeError: () => {} };
  for (const body of [
    "",
    "test('required scenario',()=>{}); test('required scenario',()=>{});",
    "test('required scenario',{skip:true},()=>{});",
    "test('required scenario',()=>assert.equal('observed wrong result','independent expected result'));",
  ]) {
    await writeFile(file, prefix + body);
    assert.equal(runRequiredSuites([file], options), 1, body);
  }
  await writeFile(file, prefix + "test('required scenario',()=>assert.equal(2+2,4));");
  assert.equal(runRequiredSuites([file], options), 0);
});
