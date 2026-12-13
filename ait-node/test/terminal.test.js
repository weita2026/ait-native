import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import os from "node:os";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { readFileSync } from "node:fs";
import { runInNewContext } from "node:vm";

import { runTerminal as runFrontend, terminalExitCode, reportTerminalError, emitCliCompletion } from "../src/terminal.js";
import { NativeResolutionError } from "../src/errors.js";
import { PACKAGE_VERSION } from "../src/contract.js";
import { terminalHelp, terminalHelpPaths } from "../src/terminal-help.js";
import { PARSER_COMMANDS, SCALAR_ARGUMENTS, COMMAND_SYNTAX } from "../src/terminal-generated.js";
import { NativeRuntime, cliAddonExports, readCliCapture } from "../src/index.js";
import { loadCliMetadata, validateCliMetadata, cliCommandDescriptor, cliCanonicalPath, cliHelpCompletion, cliVersionCompletion, cliUsageCompletion } from "../src/cli-metadata.js";

test("recorded CLI readers preserve pre-envelope, v1 and explicit v2 values without conversion", () => {
  const literal = "snapshot/line file.txt";
  const legacy = [{ snapshot_id: "SNP-0123456789AB", line_id: 0,
    parent_snapshot_ids: ["SNP-0123456789AD", "SNP-0123456789AC"], message: literal }];
  const prior = { contract: "ait-cli-result/v1", command: "snapshot.list", outcome: "ok", data: { items: legacy } };
  const current = { contract: "ait-cli-result/v2", command: "commit.list", outcome: "ok", data: {
    items: [{ commit_id: "CMT-0123456789AB", branch_id: 0,
      parent_commit_ids: ["CMT-0123456789AD", "CMT-0123456789AC"], message: literal }],
    source: null, native_evidence: { snapshot_id: "SNP-0123456789AB", line_id: 0 },
    user_fields: { snapshot_id: "literal user key", line: "literal user value" },
  } };
  const expected = { legacyOperation: "snapshot.list", v1Command: "snapshot.list", v2Command: "commit.list" };
  for (const capture of [legacy, prior, current]) assert.equal(readCliCapture(capture, expected), capture);
  assert.equal(current.data.items[0].commit_id, "CMT-0123456789AB");
  assert.equal(current.data.items[0].branch_id, 0);
  assert.deepEqual(current.data.items[0].parent_commit_ids, ["CMT-0123456789AD", "CMT-0123456789AC"]);
  assert.equal(current.data.items[0].message, literal);
  assert.deepEqual(current.data.native_evidence, { snapshot_id: "SNP-0123456789AB", line_id: 0 });
  assert.equal(readCliCapture(9007199254740993n, { legacyOperation: "known.numeric.capture" }), 9007199254740993n);
});

test("released action captures require the matching legacy operation and preserve native fields", () => {
  const status = {
    command: "status", contract: "ait-agent-action/v1",
    evidence: { command: "ait status --json --full" },
    head_snapshot_id: "SNP-9EFDCC036D56", line_name: "feature/lt-0001",
    next_action: null, ok: true, repo_name: "repo",
    workspace: { changed_count: 0, dirty: false, missing_count: 0, modified_count: 0, status: "clean", untracked_count: 0 },
    worktree: { name: "lt-0001" },
  };
  const captured = {
    change_id: null, command: "snapshot.create", contract: "ait-agent-action/v1",
    evidence: { command: "ait snapshot show SNP-9EFDCC036D56 --json" },
    line_name: "feature/lt-0001", message: "Literal snapshot and line message", ok: true,
    parent_snapshot_id: "SNP-35EF3361F46A", snapshot_id: "SNP-9EFDCC036D56", task_id: "LT-0001",
  };
  for (const [record, operation] of [[status, "status"], [captured, "snapshot.create"]]) {
    const original = structuredClone(record);
    assert.equal(readCliCapture(record, { legacyOperation: operation }), record);
    assert.deepEqual(record, original);
    assert.throws(() => readCliCapture(record, { legacyOperation: "commit.create" }), /expected legacy operation/);
    assert.throws(() => readCliCapture(record, { v2Command: operation }), /known legacy operation/);
    assert.throws(() => readCliCapture({ ...record, contract: "ait-agent-action/v2" }, { legacyOperation: operation }),
      /Unsupported CLI result contract/);
  }
});

test("versioned readers preserve all outcomes, partial acceptance and native retry instructions", () => {
  for (const outcome of ["ok", "blocked", "partial", "error"]) {
    const capture = { contract: "ait-cli-result/v2", command: "task.finish", outcome,
      data: { accepted: true, cleanup: null, result_commit_id: "SNP-EXACT", target_branch_id: 0 },
      error: { code: "native.cleanup_failed", message: "Keep snapshot and line literal text.", details: { retry: false } },
      next_action: { code: "inspect", command: "ait commit show SNP-EXACT", message: "Read the original result." } };
    assert.equal(readCliCapture(capture, { v1Command: "task.finish", v2Command: "task.finish" }), capture);
    assert.equal(capture.data.accepted, true);
    assert.equal(capture.next_action.command, "ait commit show SNP-EXACT");
  }
});

test("readers reject unknown contracts and incompatible operations before interpreting identity", () => {
  const inaccessible = (contract, command) => ({ contract, command, outcome: "ok",
    get data() { assert.fail("identity must not be read for an unsupported producer"); } });
  assert.throws(() => readCliCapture(inaccessible("ait-cli-result/v3", "commit.list"), { legacyOperation: "snapshot.list", v2Command: "commit.list" }), /Unsupported CLI result contract/);
  assert.throws(() => readCliCapture(inaccessible("ait-cli-result/v2", "commit.list"), { v1Command: "snapshot.list" }), /does not support/);
  assert.throws(() => readCliCapture(inaccessible("ait-cli-result/v1", "commit.list"), { v1Command: "snapshot.list" }), /expected versioned operation/);
  assert.throws(() => readCliCapture([], { v2Command: "commit.list" }), /known legacy operation/);
  for (const capture of [
    { contract: "ait-cli-result/v2", command: "commit.list", outcome: "ok", data: [] },
    { contract: "ait-cli-result/v2", command: "commit.list", outcome: "success", data: {} },
  ]) assert.throws(() => readCliCapture(capture, { v2Command: "commit.list" }), /Malformed/);
});

test("packaged Core control metadata supplies help/version without loading a native operation", () => {
  const metadata = loadCliMetadata();
  assert.equal(metadata.schema, "ait.language-cli-inventory/v1");
  assert.equal(metadata.result_contract, "ait-cli-result/v2");
  assert.equal(cliVersionCompletion().result.command, "version");
  assert.equal(cliVersionCompletion().result.data.program, "ait");
  const help = cliHelpCompletion(["task", "start"]);
  assert.equal(help.result.command, "help");
  assert.deepEqual(help.result.data.target_path, ["task", "start"]);
  for (const argument of help.result.data.arguments) {
    assert.equal(["json", "full", "include-text"].includes(argument.long), false);
  }
  assert.equal(cliCommandDescriptor(["current-source-cache", "run-cli"]).facade.availability.node, false);
  assert.equal(cliCommandDescriptor(["not-a-command"]), undefined);
  const commitShow = cliHelpCompletion(["commit", "show"]);
  assert.equal(commitShow.result.data.description,
    "Inspect one commit resolved from an exact commit ID or local AIT Tag. Return its identity, tree counts and primary-parent changes. Use --files to select the complete immutable tree inventory.");
  assert.equal(commitShow.result.data.arguments.find((argument) => argument.long === "files").help,
    "Select the complete immutable commit tree inventory in addition to primary-parent changes.");
  for (const long of [false, true]) {
    const text = terminalHelp("commit show", long);
    assert.match(text, /Select the complete immutable commit tree inventory in addition to primary-parent changes\./);
    assert.doesNotMatch(text, /JSON is always complete/);
  }
  const ensure = cliHelpCompletion(["team", "session", "ensure"]);
  for (const id of ["agent", "role"]) {
    assert.equal(ensure.result.data.arguments.find((argument) => argument.id === id).value_type, "integer");
  }
});

test("named CLI bindings match the Core native registry and forward typed admission requests unchanged", () => {
  const names = Object.values(loadCliMetadata().native_requests.napi).map((entry) => entry.export).sort();
  assert.deepEqual(cliAddonExports().sort(), names);
  for (const name of names) assert.equal(typeof NativeRuntime.prototype[name], "function");
  assert.equal(names.includes("cliCurrentSourceCacheRunCli"), false);
  const runtime = new NativeRuntime();
  const calls = [];
  const completion = { result: { contract: "ait-cli-result/v2", command: "task.start", outcome: "ok", data: {} }, exit_code: 0 };
  runtime.call = (name, ...args) => { calls.push([name, ...args]); return completion; };
  const start = { intent: "branch work", source: "docs/sprints/work.md#item", local: true };
  assert.equal(runtime.cliTaskStart("/repo", start), completion);
  assert.deepEqual(calls, [["cliTaskStart", "/repo", start]]);
  assert.equal(Object.hasOwn(NativeRuntime.prototype, "cliTaskQuick"), false);
  assert.equal(Object.hasOwn(start, "targetLineId"), false);
});

test("Core-generated completion vectors pass through the CLI transport without reinterpretation", () => {
  const fixture = JSON.parse(readFileSync(new URL("./fixtures/cli_result_conformance_v2.json", import.meta.url), "utf8"));
  assert.equal(fixture.result_contract, "ait-cli-result/v2");
  const vectors = fixture.vectors.filter((vector) => vector.completion !== undefined);
  assert.ok(vectors.length > 0);
  for (const vector of vectors) {
    const writes = [];
    assert.equal(emitCliCompletion(vector.completion, {
      runtime: { encodeJson: (value) => JSON.stringify(value) }, write: (value) => writes.push(value),
    }), vector.completion.exit_code, vector.id);
    assert.equal(writes.length, 1, vector.id);
    assert.deepEqual(JSON.parse(writes[0]), vector.completion.result, vector.id);
  }
});

test("historical v1 conformance captures remain readable with their original operation context", () => {
  const fixture = JSON.parse(readFileSync(new URL("./fixtures/cli_result_conformance.json", import.meta.url), "utf8"));
  assert.equal(fixture.result_contract, "ait-cli-result/v1");
  const captures = fixture.vectors.filter((vector) => vector.completion && Object.hasOwn(vector, "command"));
  assert.ok(captures.length > 0);
  for (const { command, completion } of captures) {
    assert.equal(readCliCapture(completion.result, { v1Command: command }), completion.result);
  }
});

test("pre-native usage and bootstrap construction match Core-generated conformance vectors", () => {
  const fixture = JSON.parse(readFileSync(new URL("./fixtures/cli_result_conformance_v2.json", import.meta.url), "utf8"));
  for (const vector of fixture.vectors.filter((entry) => entry.kind === "usage")) {
    const { target_path, corrected_invocation, ...input } = vector.input;
    assert.deepEqual(cliUsageCompletion({ ...input, targetPath: target_path, correctedInvocation: corrected_invocation }), vector.completion, vector.id);
  }
  for (const vector of fixture.vectors.filter((entry) => entry.kind === "bootstrap")) {
    const error = Object.assign(new NativeResolutionError(vector.input.message), {
      cliCommand: vector.input.command, cliOperationStarted: false,
    });
    let result;
    assert.equal(reportTerminalError(error, { write: (text) => { result = JSON.parse(text); }, writeError: assert.fail }), vector.completion.exit_code);
    assert.deepEqual(result, vector.completion.result);
  }
});

test("missing or incompatible Core controls are rejected before native admission", () => {
  for (const corrupt of [
    (metadata) => { delete metadata.controls.help[""]; },
    (metadata) => { metadata.controls.version.result.contract = "old"; },
    (metadata) => { metadata.source_sha256 = "unknown"; },
    (metadata) => { delete metadata.controls.usage.redaction; },
    (metadata) => { delete metadata.native_requests.sources; },
  ]) {
    const metadata = structuredClone(loadCliMetadata());
    corrupt(metadata);
    assert.throws(() => validateCliMetadata(metadata), NativeResolutionError);
  }
});

test("CLI completion emits one compact result and preserves a false evaluation exit", () => {
  const result = { contract: "ait-cli-result/v2", command: "snapshot.is-ancestor", outcome: "ok",
    data: { older_snapshot_id: "SNP-OLD", newer_snapshot_id: "SNP-NEW", is_ancestor: false } };
  const writes = [];
  const exit = emitCliCompletion({ result, exit_code: 1 }, {
    runtime: { encodeJson(value, pretty) { assert.equal(value, result); assert.equal(pretty, false); return JSON.stringify(value); } },
    write: (value) => writes.push(value),
  });
  assert.equal(exit, 1);
  assert.deepEqual(writes, [`${JSON.stringify(result)}\n`]);
  assert.equal(Object.hasOwn(JSON.parse(writes[0]), "exit_code"), false);
});

test("CLI completion retains native partial facts, zero and relevant nulls without projection", () => {
  const data = { repository_index: 0, accepted: true, mapped: false, result_snapshot_id: "SNP-ACCEPTED",
    cleanup: { status: "failed", path: null }, mappings: [{ task_id: "T-1", snapshot_id: "SNP-ACCEPTED" }] };
  const result = { contract: "ait-cli-result/v2", command: "workflow.finish", outcome: "partial", data,
    error: { code: "native.mapping_failed", message: "Resume the original receipt." } };
  let output;
  assert.equal(emitCliCompletion({ result, exit_code: 7 }, {
    runtime: { encodeJson: (value) => JSON.stringify(value) }, write: (value) => { output = value; },
  }), 7);
  assert.deepEqual(JSON.parse(output), result);
  assert.equal(Object.hasOwn(JSON.parse(output), "next_action"), false);
});

test("CLI completion uses the native codec for full-width data without a second encoding", () => {
  const result = { contract: "ait-cli-result/v2", command: "status", outcome: "ok", data: { n: 18446744073709551615n } };
  const encoded = '{"contract":"ait-cli-result/v2","command":"status","outcome":"ok","data":{"n":18446744073709551615}}';
  let output;
  assert.equal(emitCliCompletion({ result, exit_code: 0 }, {
    runtime: { encodeJson(value, pretty) { assert.equal(value, result); assert.equal(pretty, false); return encoded; } },
    write: (value) => { output = value; },
  }), 0);
  assert.equal(output, `${encoded}\n`);
});

test("CLI completion preserves a root process seal and nested native package identities without expansion", () => {
  const nativeIdentity = Object.freeze({ repository_index: 0, package_hash: "a".repeat(64), worker_job_index: 0,
    base_snapshot_id: "SNP-000000000001", revision_snapshot_id: "SNP-000000000002" });
  const processSeal = Object.freeze({ ...nativeIdentity, target_line: "A", target_line_id: "LNE-00000001" });
  const result = { contract: "ait-cli-result/v2", command: "workflow.ready", outcome: "blocked",
    data: { expected_identity: processSeal, package_execution: { expected_identity: nativeIdentity },
      completion: { expected_identity: nativeIdentity } } };
  let output;
  assert.equal(emitCliCompletion({ result, exit_code: 0 }, {
    runtime: { encodeJson(value) { assert.equal(value, result); return JSON.stringify(value); } },
    write: (value) => { output = value; },
  }), 0);
  const emitted = JSON.parse(output).data;
  assert.deepEqual(emitted.expected_identity, processSeal);
  assert.deepEqual(emitted.package_execution.expected_identity, nativeIdentity);
  assert.deepEqual(emitted.completion.expected_identity, nativeIdentity);
  assert.equal(Object.keys(emitted.expected_identity).length, 7);
  assert.equal(Object.keys(emitted.package_execution.expected_identity).length, 5);
  assert.equal(Object.hasOwn(emitted.completion.expected_identity, "target_line_id"), false);
});

test("CLI completion rejects incompatible control before stdout and retains the native response", () => {
  const result = { contract: "ait-cli-result/v2", command: null, outcome: "error", data: {} };
  for (const completion of [null, { result, exitCode: 0 }, { result, exit_code: 256 },
    { result: { ...result, contract: "old-result" }, exit_code: 0 },
    { result: { ...result, data: false }, exit_code: 0 }]) {
    assert.throws(() => emitCliCompletion(completion, {
      runtime: {}, write: () => assert.fail("invalid native control must not reach stdout"),
    }), (error) => {
      assert.match(error.message, /ait-cli-result\/v2/);
      assert.equal(error.nativeCompletion, completion);
      return true;
    });
  }
});

test("CLI encoding failure retains accepted native facts and never writes a substitute result", () => {
  const completion = { result: { contract: "ait-cli-result/v2", command: "task.finish", outcome: "partial",
    data: { applied: true, result_snapshot_id: "SNP-ACCEPTED", cleanup: { status: "failed" } } }, exit_code: 7 };
  const cause = new Error("codec unavailable after native completion");
  assert.throws(() => emitCliCompletion(completion, {
    runtime: { encodeJson() { throw cause; } },
    write: () => assert.fail("failed encoding must not reach stdout"),
  }), (error) => {
    assert.equal(error.cause, cause);
    assert.equal(error.nativeCompletion, completion);
    return true;
  });
});

function mockPublicPatchsetArgument(value) {
  const normalized = value.replace(/^\p{White_Space}+|\p{White_Space}+$/gu, "");
  if (!normalized || /^[0-9]+$/.test(normalized)) {
    throw Object.assign(new Error("native public Patchset argument rejected"), { code: "GenericFailure" });
  }
  return normalized;
}

function runTerminal(args, { runtime = {}, ...options } = {}) {
  const defaults = {
    encodeJson: (value) => JSON.stringify(value),
    validatePublicPatchsetArgument: mockPublicPatchsetArgument,
    parseSnapshotAuthoringReference: (value) => value,
    validateReviewPatchsetSelector: (value) => value.startsWith("@") ? value : mockPublicPatchsetArgument(value),
  };
  return runFrontend(args, { ...options, runtime: new Proxy(defaults, {
    get(target, key) { return runtime[key] ?? target[key]; },
  }) });
}

function completion(command, data = {}, exitCode = 0, outcome = "ok") {
  return { result: { contract: "ait-cli-result/v2", command, outcome, data }, exitCode };
}

function usage(args, runtime = {}) {
  const output = [];
  let error;
  try { runTerminal(args, { runtime, write: (text) => output.push(text) }); }
  catch (caught) { error = caught; }
  assert.ok(error, JSON.stringify(args));
  const exit = reportTerminalError(error, { write: (text) => output.push(text), writeError: assert.fail });
  assert.equal(output.length, 1);
  assert.equal(output[0], `${JSON.stringify(JSON.parse(output[0]))}\n`);
  return { exit, result: JSON.parse(output[0]), error };
}

function exampleValue(argument) {
  if (["agent", "role", "line"].includes(argument.id)) return "1";
  return argument.possible_values?.[0]?.name ?? argument.possible_values?.[0]
    ?? (/u\d|usize|f64|i64|positive|jobs|count|limit/.test(argument.value_type ?? "") ? "1"
      : argument.id.includes("url") ? "https://example.invalid" : argument.index ? "LNT-0007" : argument.id.includes("time") ? "1" : "test");
}

function minimumInvocation(row) {
  const selected = new Set(row.args.filter((arg) => arg.required).map((arg) => arg.id));
  for (const group of row.groups ?? []) if (group.required) selected.add(group.args[0]);
  for (const arg of row.args) {
    if (arg.required_unless_present && ![arg.required_unless_present].flat().some((id) => selected.has(id))) selected.add(arg.id);
  }
  for (let index = 0; index < row.args.length; index++) {
    for (const arg of row.args) if (selected.has(arg.id) && arg.requires) {
      for (const key of [arg.requires].flat()) selected.add(key);
    }
  }
  const args = row.path.slice(1);
  for (const arg of row.args.filter((entry) => selected.has(entry.id))) {
    if (arg.index) args.push(exampleValue(arg));
    else if (arg.long) {
      args.push(`--${arg.long}`);
      if (!["SetTrue", "SetFalse", "Help", "Version"].includes(arg.action)) args.push(exampleValue(arg));
    }
  }
  return args;
}

function assertRequestSchema(value, schema, path) {
  if (schema.anyOf) {
    assert.ok(schema.anyOf.some((branch) => {
      try { assertRequestSchema(value, branch, path); return true; } catch { return false; }
    }), `${path}: no schema branch accepts the request`);
    return;
  }
  const type = Array.isArray(value) ? "array" : value === null ? "null" : typeof value === "bigint" ? "number" : typeof value;
  const types = [schema.type].flat();
  assert.ok(types.includes(type) || type === "number" && types.includes("integer"), `${path}: ${type}`);
  if (type === "object" && schema.properties) {
    for (const key of schema.required ?? []) assert.notEqual(value[key], undefined, `${path}.${key} is required`);
    for (const [key, child] of Object.entries(value)) {
      if (child === undefined) continue;
      if (schema.additionalProperties === false) assert.ok(Object.hasOwn(schema.properties, key), `${path}.${key} is unknown`);
      if (schema.properties[key]) assertRequestSchema(child, schema.properties[key], `${path}.${key}`);
    }
  }
  if (type === "array" && schema.items) value.forEach((child, index) => assertRequestSchema(child, schema.items, `${path}[${index}]`));
}

const nativeCommands = loadCliMetadata().commands.filter((row) => row.facade?.availability.node && row.facade.napi);


test("the actual JavaScript parser inventory classifies every Core path and retained option", () => {
  const source = readFileSync(new URL("../src/terminal.js", import.meta.url), "utf8")
    .replace(/^import .*;\n/gm, "").replace(/^export /gm, "");
  const { commands, syntax } = runInNewContext(`${source}\n({ commands: COMMANDS, syntax: COMMAND_SYNTAX })`, { PARSER_COMMANDS, SCALAR_ARGUMENTS, COMMAND_SYNTAX }, { timeout: 1000 });
  const internalPath = ({ path: [program, ...rest] }) => rest.join(" ");
  const leaves = loadCliMetadata().commands.filter((row) => row.facade);
  assert.deepEqual(Object.keys(commands).sort(), [...new Set(leaves.map(internalPath))].sort());
  for (const row of nativeCommands) {
    const name = internalPath(row);
    const expected = row.args.filter((arg) => arg.long && !["Help", "Version"].includes(arg.action)).map((arg) => arg.long);
    assert.deepEqual(Object.keys(commands[name].options).sort(), expected.sort(), name);
    assert.equal(commands[name].positional.length, row.args.filter((arg) => arg.index).length, name);
    if (["branch", "commit"].includes(row.path[1])) {
      assert.deepEqual(Array.from(syntax[name].groups, (group) => group.key.slice(1)).sort(),
        row.groups.map((group) => group.id).sort(), `${name}: diagnostic groups`);
    }
  }
});

test("every Core operation dispatches once to its named completion facade with schema-valid typed parameters", () => {
  const declarations = Object.values(loadCliMetadata().native_requests.napi);
  for (const row of nativeCommands) {
    const calls = [];
    const native = completion(row.canonical_command, { source: "native", ok: false, payload: { contract: "domain/v1" } });
    const declaration = declarations.find((entry) => entry.export === row.facade.napi);
    let output = "";
    const runtime = new Proxy({}, { get(_target, name) {
      if (name !== row.facade.napi) return undefined;
      return (...parameters) => { calls.push(parameters); return native; };
    } });
    assert.equal(runTerminal(minimumInvocation(row), { cwd: "/repo with spaces", runtime,
      write: (text) => { output += text; } }), 0, row.path.join(" "));
    assert.equal(calls.length, 1, row.path.join(" "));
    assert.ok(calls[0].length <= declaration.parameters.length, row.path.join(" "));
    const request = Object.fromEntries(declaration.parameters.map((key, index) => [key, calls[0][index]]).filter(([_key, value]) => value !== undefined));
    assertRequestSchema(request, declaration.request_schema, row.canonical_command);
    assert.equal(output, `${JSON.stringify(native.result)}\n`, row.path.join(" "));
  }
});

test("removed output switches fail before native operation entry on every supported operation", () => {
  const runtime = new Proxy({}, { get(_target, name) {
    if (name.startsWith("cli")) assert.fail("removed flags must precede native operations");
  } });
  for (const row of nativeCommands) for (const flag of ["--json", "--full", "--include-text"]) {
    const args = [...minimumInvocation(row), flag];
    const { exit, result } = usage(args, runtime);
    assert.equal(exit, 2, args.join(" "));
    assert.equal(result.command, null);
    assert.equal(result.error.code, "cli.removed_output_option");
    assert.equal(result.data.operation_started, false);
    assert.deepEqual(result.error.details.corrected_invocation,
      ["ait", ...cliCanonicalPath(row.path.slice(1)), ...args.slice(row.path.length - 1, -1)]);
  }
});

test("all root, namespace, leaf and alias help uses the packaged Core completion without native loading", () => {
  const runtime = new Proxy({}, { get() { assert.fail("control must not load native code"); } });
  for (const path of Object.keys(loadCliMetadata().controls.help)) {
    let output = "";
    const target = path ? path.split(".") : [];
    if (target.at(-1) === "help") {
      const { exit, result } = usage([...target, "--help"], runtime);
      assert.equal(exit, 2, path);
      assert.equal(result.error.details.kind, "unknown_command");
      assert.deepEqual(result.error.details.target_path, cliCanonicalPath(target));
      continue;
    }
    assert.equal(runTerminal([...target, "--help"], { runtime, write: (text) => { output += text; } }), 0, path);
    assert.deepEqual(JSON.parse(output), cliHelpCompletion(target).result, path);
  }
  for (const args of [[], ["task"], ["help", "task", "start"], ["branch", "--help"], ["worktree", "open", "--help"], ["commit", "--help"], ["--version"], ["-V"]]) {
    let output = "";
    assert.equal(runTerminal(args, { runtime, write: (text) => { output += text; } }), 0);
    const result = JSON.parse(output);
    assert.equal(result.outcome, "ok");
    assert.equal(result.contract, "ait-cli-result/v2");
    if (!args.length) assert.deepEqual(result.data.target_path, []);
  }
});

test("removed flags require explicit literal values and remain positional values after the separator", () => {
  for (const flag of ["--json", "--full", "--include-text"]) {
    for (const tail of [[`--message=${flag}`], [`-m${flag}`]]) {
      let received;
      runTerminal(["commit", "LNT-0007", ...tail], {
        runtime: { cliCommitCreate(...parameters) { received = parameters; return completion("commit.create"); } }, write: () => {},
      });
      assert.equal(received[1].message, flag);
    }
    for (const option of ["--message", "-m"]) {
      const { exit, result } = usage(["commit", "LNT-0007", option, flag]);
      assert.equal(exit, 2);
      assert.equal(result.error.code, "cli.removed_output_option");
      assert.equal(result.data.operation_started, false);
    }
    let received;
    runTerminal(["commit", "show", "--", flag], { runtime: {
      cliCommitShow(...parameters) { received = parameters; return completion("commit.show"); },
    }, write: () => {} });
    assert.equal(received[1].commit_id, flag);
  }
  assert.equal(usage(["status", "--json=false"]).result.error.code, "cli.removed_output_option");
});

test("retired flags respect token order, pending string arguments and help/version precedence", () => {
  const runtime = new Proxy({}, { get() { assert.fail("parser controls must precede native entry"); } });
  for (const [args, expected] of [
    [["--version", "--json"], cliVersionCompletion().result],
    [["status", "--help", "--json"], cliHelpCompletion(["status"]).result],
  ]) {
    let output;
    assert.equal(runTerminal(args, { runtime, write: (text) => { output = JSON.parse(text); } }), 0);
    assert.deepEqual(output, expected);
  }
  for (const [args, path, corrected] of [
    [["--json", "--version"], [], ["ait", "--version"]],
    [["task", "start", "--title", "repro", "--intent", "--json", "--edit-root", "/fresh", "--local"],
      ["task", "start"], ["ait", "task", "start", "--title", "repro", "--intent", "--edit-root", "/fresh", "--local"]],
    [["git", "export", "--generation", "--json", "out"], ["git", "export"], ["ait", "git", "export", "--generation", "out"]],
    [["commit", "show", "--json"], ["commit", "show"], ["ait", "commit", "show"]],
  ]) {
    const { exit, result } = usage(args, runtime);
    assert.equal(exit, 2);
    assert.deepEqual(result, { contract: "ait-cli-result/v2", command: null, outcome: "error",
      data: { operation_started: false }, error: { code: "cli.removed_output_option",
        message: "AIT emits one compact JSON result. Remove the retired output option and invoke the command explicitly.",
        details: { kind: "removed_output_option", target_path: path, argument: "--json",
          constraints: cliHelpCompletion(path).result.data.constraints, corrected_invocation: corrected } } });
  }
});

test("Git export usage errors retain Core argument, constraints and full diagnostic", () => {
  const path = ["git", "export"];
  const constraints = cliHelpCompletion(path).result.data.constraints;
  const footer = "\nFor more information, try '--help'.\n";
  for (const flag of ["--all-branches-and-tags", "--all-lines-and-tags"]) {
    for (const token of [flag, flag + "=false"]) {
      const { exit, result } = usage([...path, "out", token]);
      assert.equal(exit, 2);
      assert.deepEqual(result, { contract: "ait-cli-result/v2", command: null, outcome: "error",
        data: { operation_started: false }, error: { code: "USAGE_ERROR",
          message: `error: unexpected argument '${flag}' found\n\n  tip: to pass '${flag}' as a value, use '-- ${flag}'\n\nUsage: ait git export <TARGET>\n${footer}`,
          details: { kind: "unknown_option", target_path: path, argument: flag, constraints } } });
    }
  }
  const { result } = usage([...path, "out", "--git-object", "abc"]);
  assert.deepEqual(result.error, { code: "USAGE_ERROR",
    message: `error: the following required arguments were not provided:\n  --generation <GENERATION>\n\nUsage: ait git export --generation <GENERATION> --git-object <GIT_OBJECT> <TARGET>\n${footer}`,
    details: { kind: "missing_argument", target_path: path, argument: "--generation <GENERATION>", constraints } });
});

test("explicit help subcommands reject flag tokens while ordinary help remains available", () => {
  for (const flag of ["--help", "-h"]) {
    const { exit, result } = usage(["commit", "help", flag]);
    assert.equal(exit, 2);
    assert.deepEqual(result.error, { code: "USAGE_ERROR",
      message: `error: unrecognized subcommand '${flag}'\n\nUsage: ait commit [OPTIONS] <TASK_ID>\n       ait commit <COMMAND>\n\nFor more information, try '--help'.\n`,
      details: { kind: "unknown_command", target_path: ["commit", "help"], constraints: [] } });
  }
  let output;
  assert.equal(runTerminal(["commit", "--help"], { write: (text) => { output = JSON.parse(text); } }), 0);
  assert.deepEqual(output, cliHelpCompletion(["commit"]).result);
});

test("an intermediate help node ends explicit help traversal without dropping its path", () => {
  for (const [args, owner, child, target] of [
    [["git", "help", "help", "export"], "git", "export", ["git", "export"]],
    [["help", "git", "help", "export"], "git", "export", ["git", "export"]],
    [["commit", "help", "help", "show"], "commit", "show", ["commit", "show"]],
  ]) {
    const { exit, result } = usage(args);
    assert.equal(exit, 2);
    assert.deepEqual(result.error, { code: "USAGE_ERROR",
      message: `error: unrecognized subcommand '${child}'\n\nUsage: ait ${owner} help [COMMAND]...\n`,
      details: { kind: "unknown_command", target_path: target,
        constraints: cliHelpCompletion(target).result.data.constraints } });
  }
  for (const [args, target] of [
    [["git", "help", "help"], ["git"]], [["git", "help", "export"], ["git", "export"]],
    [["git", "help", "help", "help"], ["git"]], [["help", "help", "git"], ["git"]],
  ]) {
    let output;
    assert.equal(runTerminal(args, { write: (text) => { output = JSON.parse(text); } }), 0);
    assert.deepEqual(output, cliHelpCompletion(target).result);
  }
});

test("boolean values and duplicate options preserve Core structured arguments", () => {
  const target = ["git", "export"];
  const constraints = cliHelpCompletion(target).result.data.constraints;
  const footer = "\nFor more information, try '--help'.\n";
  const { exit, result } = usage([...target, "--dry-run=true", "out"]);
  assert.equal(exit, 2);
  assert.deepEqual(result.error, { code: "USAGE_ERROR",
    message: `error: unexpected value 'true' for '--dry-run' found; no more were expected\n\nUsage: ait git export --dry-run <TARGET>\n${footer}`,
    details: { kind: "invalid_value", target_path: target, argument: "--dry-run", value: "true", constraints } });
  for (const [options, argument] of [
    [["--dry-run", "--dry-run"], "--dry-run"],
    [["--generation", "a", "--generation", "b"], "--generation <GENERATION>"],
  ]) {
    const duplicate = usage([...target, "out", ...options]);
    assert.equal(duplicate.exit, 2);
    assert.deepEqual(duplicate.result.error, { code: "USAGE_ERROR",
      message: `error: the argument '${argument}' cannot be used multiple times\n\nUsage: ait git export [OPTIONS] <TARGET>\n${footer}`,
      details: { kind: "conflicting_arguments", target_path: target, argument, constraints } });
  }
});

test("canonical branch commands preserve native explicit help paths", () => {
  for (const name of ["branch"]) {
    for (const [tail, target] of [
      [["help", "help"], ["branch"]], [["help", "list"], ["branch", "list"]],
    ]) {
      let output;
      assert.equal(runTerminal([name, ...tail], { write: (text) => { output = JSON.parse(text); } }), 0);
      assert.deepEqual(output, cliHelpCompletion(target).result);
    }
    const nested = usage([name, "help", "help", "list"]);
    assert.equal(nested.exit, 2);
    assert.deepEqual(nested.result.error, { code: "USAGE_ERROR",
      message: "error: unrecognized subcommand 'list'\n\nUsage: ait branch help [COMMAND]...\n",
      details: { kind: "unknown_command", target_path: ["branch", "list"],
        constraints: cliHelpCompletion(["branch", "list"]).result.data.constraints } });
    const short = usage([name, "help", "-h"]);
    assert.equal(short.exit, 2);
    assert.deepEqual(short.result.error, { code: "USAGE_ERROR",
      message: "error: unrecognized subcommand '-h'\n\nUsage: ait branch <COMMAND>\n\nFor more information, try '--help'.\n",
      details: { kind: "unknown_command", target_path: ["branch", "help"], constraints: [] } });
  }
});

test("named facade completions retain original errors, exits and partial closeout without payload extraction", () => {
  for (const [outcome, exit] of [["ok", 0], ["blocked", 0], ["partial", 7], ["error", 2]]) {
    const native = completion("workflow.finish", { accepted: true, mapped: false, cleanup: null,
      payload: { ok: false, contract: "domain/v1" }, hook: { status: "failed" } }, exit, outcome);
    native.result.error = { code: "native.closeout_failed", message: "Recover using the original receipt." };
    let output = "";
    assert.equal(runTerminal(["workflow", "finish", "LNT-0007", "--apply"], {
      runtime: { cliWorkflowFinish: () => native }, write: (text) => { output += text; },
    }), exit);
    assert.deepEqual(JSON.parse(output), native.result);
  }
});

test("workflow ready keeps summary optional and delegates fresh publication and recovery validation to native code", () => {
  const cases = [
    { apply: false, summary: undefined, expected: undefined, outcome: "ok", exit: 0 },
    { apply: true, summary: undefined, expected: undefined, outcome: "error", exit: 1 },
    { apply: true, summary: undefined, expected: "original-identity.json", outcome: "ok", exit: 0 },
    { apply: true, summary: "", expected: undefined, outcome: "error", exit: 1 },
    { apply: true, summary: " \n\t ", expected: "original-identity.json", outcome: "error", exit: 1 },
    { apply: true, summary: '{"task_id":"LNT-0007"}', expected: undefined, outcome: "error", exit: 1 },
    { apply: true, summary: "  Preserve the supplied description.\nKeep its whitespace.  ", expected: undefined, outcome: "ok", exit: 0 },
  ];
  for (const entry of cases) {
    const native = completion("workflow.ready", {}, entry.exit, entry.outcome);
    if (entry.outcome === "error") native.result.error = { code: "native.operation_failed", message: "Native description validation refused publication." };
    const args = ["workflow", "ready", "LNT-0007", ...(entry.apply ? ["--apply", "--commit-message", "Never use this as the description"] : []),
      ...(entry.expected ? ["--expected-identity", entry.expected] : []),
      ...(entry.summary !== undefined ? ["--summary", entry.summary] : [])];
    let calls = 0;
    let output;
    const exit = runTerminal(args, { cwd: "/repo", runtime: {
      cliWorkflowReady(root, options) {
        calls++;
        assert.equal(root, "/repo");
        assert.equal(options.task_id, "LNT-0007");
        assert.equal(options.apply, entry.apply ? true : undefined);
        assert.equal(options.summary, entry.summary);
        assert.equal(options.expected_identity_path, entry.expected);
        return native;
      },
    }, write: (text) => { output = text; } });
    assert.equal(calls, 1);
    assert.equal(exit, entry.exit);
    assert.deepEqual(JSON.parse(output), native.result);
  }
});

test("Commit diff forwards its independent byte bound and Commit show has no presentation parameter", () => {
  for (const bound of [undefined, "128000", "18446744073709551615"]) {
    let received;
    runTerminal(["commit", "diff", "SNP-OLD", "SNP-NEW", ...(bound ? ["--max-bytes", bound] : [])], {
      runtime: { cliCommitDiff(...parameters) { received = parameters; return completion("commit.diff", { files: [{ path: "a", diff: "-old\n+new\n" }] }); } }, write: () => {},
    });
    assert.deepEqual(received.slice(1), [{ old_commit_id: "SNP-OLD", new_commit_id: "SNP-NEW", max_bytes: bound ? BigInt(bound) > BigInt(Number.MAX_SAFE_INTEGER) ? BigInt(bound) : Number(bound) : undefined }]);
  }
  for (const tail of [[], ["--files"]]) {
    let received;
    runTerminal(["commit", "show", "SNP-EXACT", ...tail], { runtime: {
      cliCommitShow(...parameters) { received = parameters; return completion("commit.show"); },
    }, write: () => {} });
    assert.equal(received.length, 2);
  }
});

test("Task admission delegates an omitted target to native main", () => {
  let received;
  runTerminal(["task", "start", "--title", "work", "--intent", "repair", "--local", "--edit-root", "worktree with spaces"], {
    cwd: "/repository", runtime: {
      cliTaskStart(...parameters) { received = parameters; return completion("task.start"); },
    }, write: () => {},
  });
  assert.equal(received[0], "/repository");
  assert.equal(received[1].edit_root, "worktree with spaces");
  assert.equal(received[1].local, true);
  assert.equal(Object.hasOwn(received[1], "target_branch"), false);
});

test("Task admission passes the canonical branch option once without changing its value", () => {
  for (const flag of ["--target-branch"]) {
    const calls = [];
    const exportName = "cliTaskStart";
    runTerminal(["task", "start", "--title", "literal snapshot line", "--intent", "Bind the branch", flag, "snapshot-line"], {
      cwd: "/repository", runtime: {
        [exportName](...args) {
          calls.push(args);
          return completion("task.start");
        },
      }, write: () => {},
    });
    assert.equal(calls.length, 1);
    assert.equal(calls[0][0], "/repository");
    assert.equal(calls[0][1].target_branch, "snapshot-line");
    const declaration = Object.values(loadCliMetadata().native_requests.napi).find((entry) => entry.export === exportName);
    assertRequestSchema({ root: calls[0][0], request: calls[0][1] }, declaration.request_schema, exportName);
  }
});

test("retired VCS options reject before native entry and canonical options retain their values", () => {
  const commit = "CMT-0123456789AB";
  const cases = [
    [["pull"], [], "line", "branch", "topic", "pull", "branch_name"],
    [["push"], [], "line", "branch", "topic", "push", "branch_name"],
    [["blame"], ["file.txt"], "snapshot", "commit", commit, "blame", "commit_id"],
    [["branch", "create"], ["topic"], "from-snapshot", "from-commit", commit, "branch.create", "from_commit_id"],
    [["workflow", "ready"], ["LNT-7", "--apply"], "snapshot-message", "commit-message", "Message", "workflow.ready", "commit_message"],
    [["task", "start"], ["--title", "Work", "--intent", "Scope"], "target-line", "target-branch", "topic", "task.start", "target_branch"],
    [["change", "create"], ["LNT-7", "--title", "Change"], "base-line", "base-branch", "topic", "change.create", "base_branch"],
    [["change", "create"], ["LNT-7", "--title", "Change"], "fork-snapshot", "fork-commit", commit, "change.create", "fork_commit_id"],
    [["worktree", "status"], [], "snapshot", "commit", commit, "worktree.status", "commit_id"],
    [["worktree", "status"], [], "line", "branch", "topic", "worktree.status", "branch_name"],
    [["worktree", "restore"], [], "snapshot", "commit", commit, "worktree.restore", "commit_id"],
    [["worktree", "restore"], [], "line", "branch", "topic", "worktree.restore", "branch_name"],
    [["worktree", "sync"], [], "line", "branch", "topic", "worktree.sync", "branch_name"],
    [["tag", "create"], ["v-test", "--message", "Tag"], "snapshot", "commit", commit, "tag.create", "commit_id"],
    [["release", "adapter", "check"], ["--version", PACKAGE_VERSION], "line", "branch", "topic", "release.adapter.check", "lineName", 2],
    [["release", "adapter", "build"], ["--version", PACKAGE_VERSION], "line", "branch", "topic", "release.adapter.build", "lineName", 2],
    [["release", "candidate", "create"], ["--version", PACKAGE_VERSION], "line", "branch", "topic", "release.candidate.create", "lineName", 2],
  ];
  for (const [path, required, retired, canonical, value, operation, field, requestIndex = 1] of cases) {
    const calls = [];
    const runtime = new Proxy({}, { get(_target, key) {
      if (typeof key === "string" && key.startsWith("cli")) return (...parameters) => {
        calls.push({ key, parameters });
        return completion(operation);
      };
      return undefined;
    } });
    for (const option of [[`--${retired}`, value], [`--${retired}=${value}`]]) {
      const rejected = usage([...path, ...required, ...option], runtime);
      assert.equal(rejected.exit, 2);
      assert.equal(rejected.result.error.details.kind, "unknown_option");
      assert.equal(rejected.result.error.details.argument, `--${retired}`);
      assert.equal(rejected.result.data.operation_started, false);
      assert.deepEqual(calls, [], [...path, ...option].join(" "));
    }
    runTerminal([...path, ...required, `--${canonical}`, value], { runtime, write: () => {} });
    assert.equal(calls.length, 1, [...path, canonical].join(" "));
    assert.equal(calls[0].parameters[requestIndex][field], value, `${operation}: ${field}`);
  }
});

test("canonical Commit and Branch entrypoints retain file-line selectors and literal option text", () => {
  for (const legacy of ["snapshot", "line"]) {
    for (const tail of [[], ["list"], ["--help"]]) {
      const rejected = usage([legacy, ...tail]);
      assert.equal(rejected.exit, 2);
      assert.equal(rejected.result.error.details.kind, "unknown_command");
      assert.equal(rejected.result.data.operation_started, false);
    }
  }
  let request;
  runTerminal(["blame", "file.txt", "--line", "7"], { runtime: {
    cliBlame(_root, value) { request = value; return completion("blame"); },
  }, write: () => {} });
  assert.equal(request.line, 7);
  runTerminal(["commit", "restore-lines", "SNP-0123456789AB", "file.txt", "--line", "7"], { runtime: {
    cliCommitRestoreLines(_root, value) { request = value; return completion("commit.restore-lines"); },
  }, write: () => {} });
  assert.equal(request.line, 7);
  assert.equal(request.commit_id, "SNP-0123456789AB");
  runTerminal(["blame", "--", "--snapshot"], { runtime: {
    cliBlame(_root, value) { request = value; return completion("blame"); },
  }, write: () => {} });
  assert.equal(request.path, "--snapshot");
});

test("task Quick is absent from live help and rejects before native entry", () => {
  assert.equal(cliCommandDescriptor(["task", "quick"]), undefined);
  assert.equal(terminalHelpPaths().includes("task quick"), false);
  const help = cliHelpCompletion(["task"]);
  assert.equal(help.result.data.children.some((child) => child.name === "quick"), false);
  let entered = false;
  assert.equal(usage(["task", "quick", "--intent", "retired admission"], {
    cliTaskQuick() { entered = true; },
  }).exit, 2);
  assert.equal(entered, false);
});

test("Team admission preserves zero u32 values and rejects negative or overflowing inputs before entry", () => {
  let received;
  const runtime = { cliTeamSessionEnsure(...parameters) { received = parameters; return completion("team.session.ensure", { work_started: false }, 1, "blocked"); } };
  assert.equal(runTerminal(["team", "session", "ensure", "--agent", "0", "--role", "0"], { runtime, write: () => {} }), 1);
  assert.deepEqual(received.slice(1), [0, 0]);
  for (const agent of [99, 100, 101]) {
    assert.equal(runTerminal(["team", "session", "ensure", "--agent", String(agent)], { runtime, write: () => {} }), 1);
    assert.deepEqual(received.slice(1), [agent, undefined]);
  }
  for (const [name, value] of [["agent", "-1"], ["agent", "4294967296"], ["role", "-1"], ["role", "4294967296"]]) {
    received = undefined;
    const args = ["team", "session", "ensure", ...(name === "agent" ? [] : ["--agent", "0"]), `--${name}=${value}`];
    assert.equal(usage(args, runtime).exit, 2);
    assert.equal(received, undefined);
  }
});

test("Team contacts preserve all 100 Codex and unbound native rows without reinterpretation", () => {
  const native = completion("team.contacts", {
    team_enabled: true, planned_seat_count: 4, actual_member_count: 100,
    bound_session_count: 4, mutated: false,
    members: Array.from({ length: 100 }, (_unused, agent_index) => ({
      agent_index, name: `recorded member ${agent_index}`,
      provider: agent_index < 4 ? "codex" : null,
      session_id: agent_index < 4 ? `recorded-session-${agent_index}` : "",
    })),
  });
  const before = structuredClone(native);
  let output;
  assert.equal(runTerminal(["team", "contacts"], {
    runtime: { cliTeamContacts: () => native }, write: (text) => { output = JSON.parse(text); },
  }), 0);
  assert.deepEqual(output, native.result);
  assert.deepEqual(native, before);
  assert.equal(output.data.mutated, false);
  assert.equal(output.data.members.length, 100);
  assert.ok(output.data.members.slice(0, 4).every((member) => member.provider === "codex" && member.session_id));
  assert.ok(output.data.members.slice(4).every((member) => member.provider === null && member.session_id === ""));
  assert.equal(output.data.members[99].agent_index, 99);
});

test("industry selection forwards signed native integers and leaves profile validation to Core", () => {
  for (const value of ["0", "1", "8", "-1", "9", "9223372036854775807"]) {
    let request;
    const native = completion("config.set");
    assert.equal(runTerminal(["config", "set", `--industry=${value}`], { runtime: {
      cliConfigSet(_root, payload) { request = payload; return native; },
    }, write: () => {} }), 0);
    assert.equal(request.industry, BigInt(value));
  }
  for (const value of ["manufacturing", "1.5", "9223372036854775808", "-9223372036854775809"]) {
    let entered = false;
    assert.equal(usage(["config", "set", `--industry=${value}`], {
      cliConfigSet() { entered = true; },
    }).exit, 2);
    assert.equal(entered, false);
  }
  let key;
  assert.equal(runTerminal(["config", "unset", "industry"], { runtime: {
    cliConfigUnset(_root, value) { key = value; return completion("config.unset"); },
  }, write: () => {} }), 0);
  assert.equal(key, "industry");
});

test("semantic all selectors and exact Change references retain canonical native dispatch", () => {
  for (const [path, facade, operation] of [[["task", "list"], "cliTaskList", "task.list"], [["change", "list"], "cliChangeList", "change.list"],
    [["commit", "list"], "cliCommitList", "commit.list"], [["branch", "list"], "cliBranchList", "branch.list"]]) {
    for (const all of [false, true]) {
      let received;
      runTerminal([...path, ...(all ? ["--all"] : [])], { runtime: {
        [facade](...parameters) { received = parameters; return completion(operation); },
      }, write: () => {} });
      assert.equal(received[1].all ?? false, all);
    }
  }
  for (const path of [["commit"]]) {
    let received;
    runTerminal([...path, "LNT-0007/C-01", "--resume", "SNP-EXACT"], { runtime: {
      cliCommitCreate(...parameters) { received = parameters; return completion("commit.create"); },
    }, write: () => {} });
    assert.deepEqual(received.slice(1), [{ task_ref: "LNT-0007/C-01", message: undefined, resume_commit_id: "SNP-EXACT" }]);
  }
});

test("normal Git export delegates complete scope to Core and rejects removed export selectors before entry", () => {
  for (const args of [
    ["git", "export", "target"],
    ["git", "export", "target", "--generation", "GEN-EXACT", "--git-object", "abc123", "--dry-run"],
  ]) {
    const calls = [];
    runTerminal(args, { cwd: "/repo", runtime: {
      cliGitExport(...parameters) { calls.push(parameters); return completion("git.export"); },
    }, write: () => {} });
    assert.equal(calls.length, 1);
    assert.deepEqual(calls[0].slice(0, 2), ["/repo", "target"]);
    assert.equal(Object.hasOwn(calls[0][2], "allLinesAndTags"), false);
    assert.equal(calls[0][2].generation, args.includes("--generation") ? "GEN-EXACT" : undefined);
    assert.equal(calls[0][2].gitObject, args.includes("--git-object") ? "abc123" : undefined);
    assert.equal(calls[0][2].dryRun, args.includes("--dry-run") ? true : undefined);
  }
  const noEntry = new Proxy({}, { get() { assert.fail("removed export flags must fail before native entry"); } });
  for (const flag of ["--all-branches-and-tags", "--all-lines-and-tags"]) {
    for (const token of [flag, flag + "=false"]) {
      const { exit, result } = usage(["git", "export", "target", token], noEntry);
      assert.equal(exit, 2);
      assert.equal(result.data.operation_started, false);
      assert.ok(result.error.message.includes(flag));
    }
  }
  for (const flag of ["--all-branches-and-tags", "--all-lines-and-tags"]) {
    const calls = [];
    runTerminal(["git", "export", "--", flag], { runtime: {
      cliGitExport(...args) { calls.push(args); return completion("git.export"); },
    }, write: () => {} });
    assert.equal(calls[0][1], flag);
  }
  let imported;
  runTerminal(["git", "import", "source", "--all-branches-and-tags"], { runtime: {
    cliGitImport(...args) { imported = args; return completion("git.import"); },
  }, write: () => {} });
  assert.equal(imported[2].allBranchesAndTags, true);
});

test("Rust-only forwarding is refused with canonical identity and no native relay", () => {
  const { result, exit } = usage(["current-source-cache", "run-cli", "--", "status"], new Proxy({}, {
    get() { assert.fail("a Rust-only forwarder cannot enter an addon"); },
  }));
  assert.equal(exit, 2);
  assert.equal(result.command, "current-source-cache.run-cli");
  assert.equal(result.error.code, "cli.unavailable_frontend_operation");
  assert.equal(result.data.operation_started, false);
});

test("CLI diagnostics use public commit and branch labels while preserving file-line and supplied tokens", () => {
  const runtime = new Proxy({}, { get() { assert.fail("usage failures must precede native calls"); } });
  for (const [args, expected] of [
    [["pull", "--branch"], "--branch <BRANCH>"],
    [["push", "--branch"], "--branch <BRANCH>"],
    [["release", "adapter", "check", "--branch"], "--branch <BRANCH_NAME>"],
    [["release", "adapter", "build", "--branch"], "--branch <BRANCH_NAME>"],
    [["release", "candidate", "create", "--branch"], "--branch <BRANCH_NAME>"],
    [["commit", "replay", "CMT-0123456789AB", "--onto"], "--onto <BRANCH>"],
    [["change", "replay", "LNT-1", "--onto"], "--onto <BRANCH>"],
    [["worktree", "rebase", "--onto"], "--onto <BRANCH_NAME>"],
    [["blame", "file.txt", "--commit"], "--commit <COMMIT_ID>"],
    [["blame", "file.txt", "--via-parent"], "--via-parent <VIA_PARENT_COMMIT_ID>"],
    [["workflow", "ready", "LNT-1", "--commit-message"], "--commit-message <COMMIT_MESSAGE>"],
    [["commit", "restore-lines", "CMT-0123456789AB", "file.txt", "--line", "zero"], "--line <LINE>"],
    [["spanshot"], "unrecognized subcommand 'spanshot'"],
    [["land", "LNT-1"], "unrecognized subcommand 'land'"],
  ]) {
    const { exit, result } = usage(args, runtime);
    assert.equal(exit, 2);
    assert.equal(result.data.operation_started, false);
    assert.ok(result.error.message.includes(expected), result.error.message);
  }
});

test("bootstrap failures preserve pre-entry versus uncertain entry and redact credentials", () => {
  for (const started of [false, null]) {
    const failure = Object.assign(new NativeResolutionError("Cannot load https://user:password@example.invalid/addon --token=secret"), { cliOperationStarted: started });
    const { exit, result } = usage(["status"], { cliStatus() { throw failure; } });
    assert.equal(exit, 1);
    assert.equal(result.command, "status");
    assert.equal(result.error.code, "cli.native_binding_unavailable");
    assert.equal(result.data.operation_started, started);
    assert.doesNotMatch(result.error.message, /user:password|=secret/);
  }
});

test("a failed output write retains its native completion and emits no replacement stdout", () => {
  const native = completion("task.finish", { accepted: true, result_commit_id: "CMT-ACCEPTED" });
  let received;
  assert.throws(() => runTerminal(["task", "finish", "LNT-0007"], { runtime: { cliTaskFinish: () => native },
    write() { throw new Error("EPIPE"); },
  }), (error) => { received = error; return error.nativeCompletion === native; });
  let event;
  assert.equal(reportTerminalError(received, { write: assert.fail, writeError: (text) => { event = JSON.parse(text); } }), 1);
  assert.equal(event.contract, "ait-cli-event/v1");
  assert.equal(event.details.native_exit_code, 0);
  assert.deepEqual(event.details.native_completion, native);
  assert.equal(native.result.data.accepted, true);
});

test("the installed JavaScript entry emits exactly one result for help, version and invalid usage without a repository", () => {
  const entry = fileURLToPath(new URL("../bin/ait.mjs", import.meta.url));
  for (const [args, exit, command] of [[[], 0, "help"], [["--version"], 0, "version"], [["task"], 0, "help"],
    [["status", "--full"], 2, null], [["task", "show"], 2, null], [["nonexistent"], 2, null]]) {
    const result = spawnSync(process.execPath, [entry, ...args], { cwd: os.tmpdir(), encoding: "utf8" });
    assert.equal(result.status, exit, JSON.stringify(args));
    assert.equal(result.stderr, "", JSON.stringify(args));
    const decoded = JSON.parse(result.stdout);
    assert.equal(decoded.command, command);
    assert.equal(decoded.contract, "ait-cli-result/v2");
    assert.equal(result.stdout, `${JSON.stringify(decoded)}\n`);
  }
});

test("conflicting scope fails before any native operation", () => {
  let called = false;
  assert.throws(() => runTerminal(["task", "list", "--local", "--remote", "origin"], {
    runtime: { taskWorkflowTaskList() { called = true; } },
  }), (error) => {
    assert.equal(terminalExitCode(error), 2);
    assert.match(error.message, /conflicts/);
    return true;
  });
  assert.equal(called, false);
});

test("unknown flags and invalid terminal values do not reach native code", () => {
  for (const args of [
    ["init", "--invented-option"],
    ["task", "show"],
    ["status", "unexpected"],
    ["status", "\0"],
    ["not-a-command"],
  ]) {
    assert.throws(() => runTerminal(args, { runtime: {} }), (error) => {
      assert.equal(terminalExitCode(error), 2);
      return true;
    });
  }
});

test("Task and commit syntax conflicts fail before mutation", () => {
  for (const args of [
    ["task", "start", "--title", "work", "--from", "card.md#ref", "--intent", "repair"],
    ["task", "start", "--intent", "repair"],
    ["task", "quick", "--title", "work"],
    ["task", "quick", "--intent", "one", "--intent", "two"],
    ["task", "finish", "LNT-0007", "--full"],
    ["commit", "LNT-0007", "--resume", "SNP-EXACT", "-m", "replace"],
  ]) {
    assert.throws(() => runTerminal(args), (error) => terminalExitCode(error) === 2);
  }
});

test("Branch parser guards fail before reaching Rust mutations", () => {
  for (const args of [
    ["list", "--all", "--archived"],
    ["switch", "feature", "--force"],
    ["delete", "feature"],
    ["merge", "feature", "--continue"],
    ["merge", "feature", "--abort"],
    ["merge", "--continue", "--abort"],
    ["merge", "--abort", "--message", "message"],
    ["cleanup", "--limit", "18446744073709551616"],
  ]) assert.throws(() => runTerminal(["branch", ...args]), (error) => terminalExitCode(error) === 2);
});

test("repository Job syntax rejects conflicts, invalid state and invalid bounds before native calls", () => {
  for (const args of [
    ["--worker-job-index", "1", "--state", "running"],
    ["--worker-job-index", "1", "--limit", "50"],
    ["--worker-job-index", "4294967296"],
    ["--worker-job-index=-1"],
    ["--state", "pending"],
    ["--limit", "0"],
    ["--limit", "1001"],
    ["--limit", "4294967296"],
    ["--limit", "1.5"],
  ]) assert.throws(() => runTerminal(["repo", "jobs", ...args]), (error) => terminalExitCode(error) === 2);
});

test("Commit mutation syntax is checked before native calls", () => {
  for (const args of [
    ["diff", "old", "new", "--max-bytes", "0"],
    ["diff", "old", "new", "--max-bytes", "18446744073709551616"],
    ["restore-lines", "SNP-X", "file.txt", "--line", "1", "--start", "1", "--end", "2"],
    ["restore-lines", "SNP-X", "file.txt", "--start", "1"],
    ["restore-lines", "SNP-X", "file.txt", "--end", "2"],
    ["restore-lines", "SNP-X", "file.txt", "--line", "0"],
  ]) assert.throws(() => runTerminal(["commit", ...args]), (error) => terminalExitCode(error) === 2);
});

test("nested Review syntax retains required and repeatable flags", () => {
  for (const args of [
    ["review", "team", "request", "LNT-7"],
    ["review", "team", "approve", "LNT-7", "--blocking"],
    ["review", "task", "approve", "LNT-7", "--message", "Review"],
    ["review", "task", "approve", "LNT-7", "--patchset", "LNT-7/P-01"],
    ["review", "task", "comment", "LNT-7", "--patchset", "123"],
    ["review", "code", "submit", "LNT-7", "--message", "Review"],
    ["review", "code", "template", "--style", "unknown"],
  ]) assert.throws(() => runTerminal(args), (error) => terminalExitCode(error) === 2);
  let help = "";
  runTerminal(["help", "review", "team"], { write: (text) => { help += text; } });
  assert.deepEqual(JSON.parse(help).data.target_path, ["review", "team"]);
  assert.ok(JSON.parse(help).data.children.some((child) => child.name === "request-changes"));
});

test("Blame syntax enforces only the frozen argument relationships and bounds", () => {
  for (const args of [
    ["--line", "1", "--start", "1", "--end", "2"],
    ["--start", "1"], ["--end", "2"],
    ["--line", "0"], ["--line", "18446744073709551616"],
    ["--commit", "SNP-X", "--patchset", "LNT-7/P-01"],
    ["--commit", "SNP-X", "--plan-id", "PR-7"],
    ["--patchset", "LNT-7/P-01", "--plan-ref", "plan/ref"],
    ["--plan-id", "PR-7", "--plan-ref", "plan/ref"],
    ["--remote", "secondary"], ["--via-parent", "SNP-PARENT"],
    ["--patchset", "123"],
  ]) assert.throws(() => runTerminal(["blame", "file.txt", ...args]), (error) => terminalExitCode(error) === 2);
});

test("cache required arguments, numeric bounds and lease syntax fail before native execution", () => {
  const common = ["--namespace-root", "/cache", "--core-repo-root", "/Core", "--ext-suffix", ".node"];
  for (const args of [
    ["contract", "--namespace-root", "/cache"],
    ["mark-building", ...common],
    ["mark-building", ...common, "--source-mtime-ns", "18446744073709551616"],
    ["activate", ...common, "--source-mtime-ns", "1", "--owner-pid", "42"],
    ["activate", ...common, "--source-mtime-ns", "1", "--register-lease", "--owner-pid", "4294967296"],
    ["prune", "--namespace-root", "/cache", "--max-bytes=-1"],
    ["release-lease", "--lease-path", "/lease"],
    ["binary-fresh", "--metadata-path", "/metadata"],
    ["core-mtime"],
  ]) assert.throws(() => runTerminal(["current-source-cache", ...args]), (error) => terminalExitCode(error) === 2);
});

test("release CLI validates frozen required flags and channels before native execution", () => {
  for (const args of [
    ["adapter", "check"], ["candidate", "create"],
    ["candidate", "create", "--version", "1.2.3", "--channel", "dev"],
    ["check"], ["build", "REL-1", "--profile", "family"],
    ["native-source", "REL-1", "--target", "target"], ["native-bundle", "REL-1"],
    ["package", "REL-1"], ["package", "REL-1", "--channel", "github"],
    ["formula", "REL-1"], ["promote", "REL-1"], ["promote", "REL-1", "--channel", "npm"],
  ]) assert.throws(() => runTerminal(["release", ...args]), (error) => terminalExitCode(error) === 2);
  let parentHelp = "";
  runTerminal(["release", "--help"], { write: (text) => { parentHelp += text; } });
  assert.doesNotMatch(parentHelp, /release adapter/);
  let adapterHelp = "";
  runTerminal(["release", "adapter", "--help"], { write: (text) => { adapterHelp += text; } });
  assert.deepEqual(JSON.parse(adapterHelp).data.children.filter((child) => child.kind === "command").map((child) => child.name), ["check", "build"]);
});

test("typed scalar failures preserve invalid values and token order in structured usage", () => {
  const footer = "\nFor more information, try '--help'.\n";
  const cases = [
    [["remote", "recover-head", "--jobs=0", "--help"],
      "error: invalid value '0' for '--jobs <JOBS>': jobs must be from 1 through 64\n"],
    [["remote", "recover-head", "--jobs=x"],
      "error: invalid value 'x' for '--jobs <JOBS>': jobs must be an integer from 1 through 64\n"],
    [["team", "session", "ensure", "--agent=-1"],
      "error: invalid value '-1' for '--agent <AGENT>': -1 is not in 0..=4294967295\n"],
    [["team", "session", "ensure", "--agent=4294967296"],
      "error: invalid value '4294967296' for '--agent <AGENT>': 4294967296 is not in 0..=4294967295\n"],
    [["team", "session", "ensure", "--agent=18446744073709551615"],
      "error: invalid value '18446744073709551615' for '--agent <AGENT>': number too large to fit in target type\n"],
    [["config", "set", "--task-worktree-main-seed-ram-max-bytes="],
      "error: invalid value '' for '--task-worktree-main-seed-ram-max-bytes <TASK_WORKTREE_MAIN_SEED_RAM_MAX_BYTES>': cannot parse integer from empty string\n"],
    [["blame", "--line=x", "--unknown"],
      "error: invalid value 'x' for '--line <LINE>': line number must be a positive integer\n"],
    [["commit", "ancestry", "head", "--limit=0"],
      "error: invalid value '0' for '--limit <COUNT>': value must be 1 or greater\n"],
    [["repo", "jobs", "--state=zzzz", "--help"],
      "error: invalid value 'zzzz' for '--state <STATE>'\n  [possible values: queued, running, succeeded, failed]\n"],
    [["binary-db", "agent-pool50", "--generation-root=", "--help"],
      "error: a value is required for '--generation-root <GENERATION_ROOT>' but none was supplied\n"],
    [["plan", "sync", "", "--help"],
      "error: a value is required for '<TARGET>' but none was supplied\n"],
    [["current-source-cache", "prune", "--now=bad", "--help"],
      "error: invalid value 'bad' for '--now <NOW>': invalid float literal\n"],
  ];
  for (const [args, expected] of cases) {
    let output = "";
    assert.throws(() => runTerminal(args), (error) => {
      assert.equal(reportTerminalError(error, { write: (text) => { output += text; }, writeError: assert.fail }), 2);
      assert.equal(JSON.parse(output).error.message, error.terminalDiagnostic);
      assert.equal(JSON.parse(output).data.operation_started, false);
      assert.equal(error.terminalDiagnostic.split("\n\n")[0].trimEnd(), expected.trimEnd(), args.join(" "));
      return true;
    });
  }
});

test("unknown arguments, duplicates and flag values produce structured usage", () => {
  const cases = [
    [["unknown"], "error: unrecognized subcommand 'unknown'\n\nUsage: ait <COMMAND>\n"],
    [["task", "unknown"], "error: unrecognized subcommand 'unknown'\n\nUsage: ait task <COMMAND>\n"],
    [["status", "--bogus"], "error: unexpected argument '--bogus' found\n\nUsage: ait status [OPTIONS]\n"],
    [["task", "show", "T", "--bogus"], "error: unexpected argument '--bogus' found\n\n  tip: to pass '--bogus' as a value, use '-- --bogus'\n\nUsage: ait task show <TASK_ID>\n"],
    [["status", "extra"], "error: unexpected argument 'extra' found\n\nUsage: ait status [OPTIONS]\n"],
    [["task", "show", "T", "--remote", "one", "--remote", "two"],
      "error: the argument '--remote <REMOTE>' cannot be used multiple times\n\nUsage: ait task show [OPTIONS] <TASK_ID>\n"],
    [["task", "show", "T", "--remote"], "error: a value is required for '--remote <REMOTE>' but none was supplied\n"],
  ];
  for (const [args, prefix] of cases) {
    let output = "";
    assert.throws(() => runTerminal(args), (error) => {
      reportTerminalError(error, { write: (text) => { output += text; }, writeError: assert.fail });
      assert.equal(JSON.parse(output).error.code, "USAGE_ERROR");
      assert.equal(JSON.parse(output).error.message, error.terminalDiagnostic ?? error.message);
      assert.equal(error.terminalDiagnostic.split("\n\n")[0], prefix.split("\n\n")[0].trimEnd());
      return true;
    });
  }
});

test("required flags, conditional inputs and dependency failures retain structured details", () => {
  const cases = [
    [["branch", "switch", "--force"],
      "  --restore\n  <NAME>", "ait branch switch --restore --force <NAME>"],
    [["branch", "delete"], "  --yes\n  <NAME>", "ait branch delete --yes <NAME>"],
    [["review", "team", "request", "T"], "  --group <REVIEWER_GROUPS>", "ait review team request --group <REVIEWER_GROUPS> <TASK_ID>"],
    [["release", "candidate", "create", "--public-source-root", "dir"],
      "  --version <VERSION>", "ait release candidate create --version <VERSION>"],
    [["commit", "restore-lines", "S", "file"],
      "  <--line <LINE>|--start <START_LINE>>", "ait commit restore-lines <COMMIT_ID> <PATH> (--line <N> | --start <N> --end <N>) [--yes]"],
  ];
  for (const [args, missing, usage] of cases) {
    let output = "";
    assert.throws(() => runTerminal(args), (error) => {
      reportTerminalError(error, { write: (text) => { output += text; }, writeError: assert.fail });
      assert.equal(JSON.parse(output).error.details.kind, "missing_argument");
      assert.ok(JSON.parse(output).error.message.startsWith(`error: the following required arguments were not provided:\n${missing}\n`));
      return true;
    });
  }
  for (const args of [["task", "start", "--help"], ["pull", "--force", "--merge", "--help"]]) {
    assert.equal(runTerminal(args, { write: () => {} }), 0);
  }
});

test("conflict diagnostics follow input order and retain surviving dependencies", () => {
  const cases = [
    [["task", "show", "T", "--remote", "one", "--local"],
      "the argument '--remote <REMOTE>' cannot be used with '--local'", "ait task show --remote <REMOTE> <TASK_ID>"],
    [["pull", "--force", "--merge"],
      "the argument '--force' cannot be used with '--merge'", "ait pull --restore --force"],
    [["diff", "--stat", "--name-only"],
      "the argument '--stat' cannot be used with '--name-only'", "ait diff --stat [PATH]..."],
    [["branch", "merge", "source", "--continue"],
      "the argument '[SOURCE]' cannot be used with '--continue'", "ait branch merge <SOURCE>"],
  ];
  for (const [args, message, usage] of cases) {
    let output = "";
    assert.throws(() => runTerminal(args), (error) => {
      reportTerminalError(error, { write: (text) => { output += text; }, writeError: assert.fail });
      assert.equal(JSON.parse(output).error.details.kind, "conflicting_arguments");
      assert.equal(error.terminalDiagnostic.split("\n\n")[0], `error: ${message}`);
      return true;
    });
  }
});
