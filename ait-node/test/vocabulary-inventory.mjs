import assert from "node:assert/strict";
import { cliMigrationExports } from "../src/runtime.js";
import { runTerminal } from "../src/terminal.js";

const nonScalarRequirements = {
  "commit.restore-lines": ["--line", "1"],
  "task.start": ["--title", "Fixture"],
};

const zeroLimitArgs = {
  "branch.cleanup": ["--limit", "0"],
  "worktree.cleanup": ["--dry-run", "--limit", "0"],
};

function requiredValue(argument) {
  if (argument.possible_values?.length) {
    return argument.possible_values[0].name ?? argument.possible_values[0];
  }
  if (/patchset/.test(argument.id)) return "LNT-1/P-01";
  if (/commit|snapshot/.test(argument.id)) return "CMT-0123456789AB";
  if (/task|reference/.test(argument.id)) return "LNT-1";
  return "fixture";
}

function invocationSuffix(parser, operation) {
  const required = parser.args.filter((argument) => argument.required);
  const positionals = required.filter((argument) => argument.index).sort((a, b) => a.index - b.index);
  const options = required.filter((argument) => argument.long).flatMap((argument) =>
    argument.action === "SetTrue" ? [`--${argument.long}`] : [`--${argument.long}`, requiredValue(argument)]);
  return [...positionals.map(requiredValue), ...options,
    ...(nonScalarRequirements[operation] ?? []), ...(zeroLimitArgs[operation] ?? [])];
}

export function verifyVocabularyInventory(inventory) {
  assert.equal(inventory.schema, "ait.language-cli-inventory/v1");
  const descriptors = inventory.result_descriptors.filter((row) => row.request !== null);
  assert.equal(descriptors.length, 75);
  assert.deepEqual(Object.keys(inventory.result_schemas.operations).sort(),
    inventory.result_descriptors.map((row) => row.operation).sort());
  assert.deepEqual(cliMigrationExports().sort(),
    ["cliCommandInventory", "cliFormatResult", ...descriptors.map((row) => row.napi_export)].sort());
  const parserRows = new Map(inventory.commands.map((row) => [row.path.slice(1).join(" "), row]));
  for (const row of descriptors) {
    const canonical = row.canonical_input.replace(/ <TASK_ID>$/, "");
    const parser = parserRows.get(canonical);
    assert.ok(parser, `${row.operation}: missing native parser row`);
    const suffix = invocationSuffix(parser, row.operation);
    for (const input of [canonical, ...row.compatibility_inputs]) {
      const result = { contract: row.contract, command: row.operation, outcome: "ok", data: {} };
      const calls = [];
      const runtime = {
        encodeJson: JSON.stringify,
        parseSnapshotAuthoringReference: (value) => value,
        validatePublicPatchsetArgument: (value) => value,
        [row.napi_export](root, request) {
          assert.equal(root, "/fixture");
          calls.push(request);
          return { result, exitCode: 0 };
        },
      };
      const writes = [];
      const args = [...input.split(" "), ...suffix];
      assert.equal(runTerminal(args, { cwd: "/fixture", runtime, write: (text) => writes.push(text) }), 0, input);
      assert.equal(calls.length, 1, input);
      const [request] = calls;
      const fields = new Map(row.request.fields.map((field) => [field.name, field]));
      if (Object.hasOwn(zeroLimitArgs, row.operation)) {
        assert.equal(fields.get("limit")?.minimum, 0, `${input}: native limit minimum`);
        assert.equal(request.limit, 0, `${input}: preserve explicit limit zero`);
      }
      for (const name of Object.keys(request)) assert.ok(fields.has(name), `${input}: extra request field ${name}`);
      for (const { name, type, required } of fields.values()) {
        const actual = request[name];
        if (!required && actual === undefined) continue;
        const matches = type === "integer" ? Number.isSafeInteger(actual) || typeof actual === "bigint"
          : type === "array" ? Array.isArray(actual) && actual.every((item) => typeof item === "string")
          : typeof actual === type;
        assert.ok(matches, `${input}: request field ${name} must be ${type}`);
      }
      assert.deepEqual(writes, [JSON.stringify(result) + "\n"], input);
    }
  }
}
