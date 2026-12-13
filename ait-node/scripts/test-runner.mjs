import { spawnSync } from "node:child_process";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { ROUTINE_SELECTION } from "./test-selection.mjs";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

// TAP escapes literal backslashes and Node's displayed control sequences.
const TAP_LABEL_ESCAPES = Object.freeze({
  "\\": "\\\\", "#": "\\#",
  "\b": "\\\\b", "\f": "\\\\f", "\t": "\\\\t",
  "\n": "\\\\n", "\r": "\\\\r", "\v": "\\\\v",
});

function count(output, name) {
  const matches = [...output.matchAll(new RegExp(`^# ${name} (\\d+)\\s*$`, "gm"))];
  return matches.length === 0 ? null : Number(matches.at(-1)[1]);
}

export function runRequiredSuites(files, {
  cwd = ROOT,
  arguments: testArguments = [],
  writeOut = (text) => process.stdout.write(text),
  writeError = (text) => process.stderr.write(text),
  requiredFiles = files,
  requiredCases = {},
} = {}) {
  if (!Array.isArray(files) || files.length === 0) {
    writeError("required test suite list is empty\n");
    return 1;
  }
  const normalized = files.map((file) => path.resolve(cwd, file));
  const expected = requiredFiles.map((file) => path.resolve(cwd, file));
  if (new Set(normalized).size !== normalized.length || new Set(expected).size !== expected.length
      || normalized.length !== expected.length || normalized.some((file) => !expected.includes(file))) {
    writeError("required suite membership differs: missing, duplicate or unexpected suite\n");
    return 1;
  }
  let status = 0;
  const environment = { ...process.env };
  delete environment.NODE_TEST_CONTEXT;
  for (const file of files) {
    const result = spawnSync(process.execPath, [
      "--test", "--test-reporter=tap", ...testArguments, file,
    ], { cwd, env: environment, encoding: "utf8", windowsHide: true });
    writeOut(result.stdout ?? "");
    writeError(result.stderr ?? "");
    if (result.error) {
      writeError(`${result.error.message}\n`);
      status = 1;
      continue;
    }
    const tests = count(result.stdout, "tests");
    const skipped = count(result.stdout, "skipped");
    const todo = count(result.stdout, "todo");
    const failed = count(result.stdout, "fail");
    const fileNames = new Set([
      file, path.resolve(cwd, file), path.basename(file),
      pathToFileURL(path.resolve(cwd, file)).href,
    ].map((name) => name.replace(/[\b\f\t\n\r\v\\#]/g, (character) => TAP_LABEL_ESCAPES[character])));
    // Node may count an empty module as a successful file test. Require an
    // explicitly registered case/suite in addition to non-skipped test counts.
    // Known file identities use the same escaping as the TAP reporter.
    const declaredCase = [...result.stdout.matchAll(/^# Subtest: (.+)$/gm)]
      .some((match) => !fileNames.has(match[1].trim()));
    if (tests === null || skipped === null || todo === null || tests - skipped - todo <= 0 || !declaredCase) {
      writeError(`required suite executed zero tests: ${file}\n`);
      status = 1;
    }
    const required = requiredCases[file] ?? [];
    if (new Set(required).size !== required.length) {
      writeError(`duplicate required case declaration: ${file}\n`);
      status = 1;
    }
    const lines = result.stdout.split(/\r?\n/);
    for (const name of required) {
      const label = name.replace(/[\b\f\t\n\r\v\\#]/g, (character) => TAP_LABEL_ESCAPES[character]);
      const declarations = lines.filter((line) => line === `# Subtest: ${label}`).length;
      const successes = lines.filter((line) => /^ok \d+ - /.test(line) && line.replace(/^ok \d+ - /, "") === label).length;
      if (declarations !== 1 || successes !== 1) {
        writeError(`required case did not execute exactly once successfully: ${file}: ${name}\n`);
        status = 1;
      }
    }
    if (failed === null || failed !== 0) status = 1;
    if (result.status !== 0) status = 1;
  }
  return status;
}

if (process.argv[1] && import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href) {
  const files = ROUTINE_SELECTION.map((suite) => suite.file);
  process.exitCode = runRequiredSuites(files, {
    arguments: process.argv.slice(2), requiredFiles: files,
    requiredCases: Object.fromEntries(ROUTINE_SELECTION.map((suite) => [suite.file, suite.cases])),
  });
}
