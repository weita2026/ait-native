import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { createHash } from 'node:crypto';
import { spawnSync } from 'node:child_process';
import { test } from 'node:test';

const addon = process.env.AIT_NAPI_TEST_ADDON;
const extension = process.env.AIT_PY_TEST_EXTENSION;
const cli = process.env.AIT_CLI_TEST_BINARY;
const python = process.env.AIT_PY_TEST_PYTHON;
for (const [name, value] of Object.entries({ addon, extension, cli, python })) {
  assert.ok(value && path.isAbsolute(value), `Set the exact compiled ${name}`);
}
const nativeModule = { exports: {} };
process.dlopen(nativeModule, addon);
const binding = nativeModule.exports;
const parse = text => binding.decodeJson(text);
const encode = value => binding.encodeJson(value, false);
const inventory = parse(fs.readFileSync(new URL('../../ait-cli/tests/fixtures/language_cli_inventory.json', import.meta.url), 'utf8'));
const hashes = new Map();
let sequence = 0;
function record(frontend, binary, root, argv, completion, stdout, stderr = '') {
  const destination = process.env.AIT_CLI_OUTPUT_CAPTURE_DIR;
  if (!destination) return;
  assert.ok(path.isAbsolute(destination));
  fs.mkdirSync(destination, { recursive: true });
  if (!hashes.has(binary)) hashes.set(binary, createHash('sha256').update(fs.readFileSync(binary)).digest('hex'));
  const stem = `${frontend}-${process.pid}-${sequence++}`;
  const result = completion.result;
  fs.writeFileSync(path.join(destination, `${stem}.result.json`), encode(result) + '\n');
  if (stdout !== undefined) fs.writeFileSync(path.join(destination, `${stem}.stderr.ndjson`), stderr);
  fs.writeFileSync(path.join(destination, `${stem}.observation.json`), encode({
    frontend, test_case: 'compiled CLI facade parity', candidate: { path: binary, sha256: hashes.get(binary) },
    fixture_root: root, argv, exit_code: completion.exitCode ?? completion.exit_code,
    command: result.command, outcome: result.outcome, error_code: result.error?.code,
    json_bytes: Buffer.byteLength(encode(result) + '\n'),
    bytes_kind: stdout === undefined ? 'serialized_native_result' : 'process_stdout',
    stdout_bytes: stdout === undefined ? undefined : Buffer.byteLength(stdout),
    single_result: result.contract === 'ait-cli-result/v2' && typeof result.data === 'object',
    stdout: `${stem}.result.json`, stderr: stdout === undefined ? undefined : `${stem}.stderr.ndjson`,
    diagnostics_mode: stdout === undefined ? 'not_captured_per_call' : 'separate_process_stream',
  }));
}

test('compiled Rust N-API and PyO3 controls, inventory and changed output agree', () => {
  const scratch = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'ait-cli-output-')));
  const root = path.join(scratch, 'repo');
  const empty = path.join(scratch, 'empty');
  fs.mkdirSync(root);
  fs.mkdirSync(empty);
  const env = { ...process.env, CODEX_HOME: path.join(scratch, 'codex') };
  for (const name of ['CODEX_THREAD_ID', 'CODEX_SESSION_ID', 'CLAUDE_CODE_HOST_SESSION_ID',
    'OPENCODE_SESSION_ID', 'OPENCODE', 'ANTIGRAVITY_CONVERSATION_ID', 'ANTIGRAVITY_AGENT',
    'ANTIGRAVITY_LS_ADDRESS', 'ANTIGRAVITY_CSRF_TOKEN', 'ANTIGRAVITY_PROJECT_ID',
    'ANTIGRAVITY_APP_DATA_DIR', 'ANTIGRAVITY_EXECUTABLE_DATA_DIR']) {
    delete env[name];
    delete process.env[name];
  }
  process.env.CODEX_HOME = env.CODEX_HOME;
  function rust(cwd, argv) {
    const output = spawnSync(cli, argv, { cwd, env, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 });
    assert.equal(output.error, undefined);
    const result = parse(output.stdout);
    const completion = { result, exit_code: output.status };
    record('rust', cli, cwd, argv, completion, output.stdout, output.stderr);
    assert.equal(result.contract, 'ait-cli-result/v2');
    assert.equal(output.stdout.split('\n').length, 2);
    assert.notEqual(result.error?.code, 'RESULT_PROJECTION_FAILED');
    return completion;
  }
  function ok(cwd, argv) {
    const result = rust(cwd, argv);
    assert.equal(result.exit_code, 0, JSON.stringify(result));
    return result.result;
  }
  try {
    ok(root, ['init']);
    ok(root, ['config', 'set', '--default-author-mode', 'ai_only_experimental',
      '--agent-teams', 'disabled', '--user-name', 'Public output fixture']);
    const edit = path.join(scratch, 'edit');
    const card = 'docs/sprints/compiled-output.md';
    fs.mkdirSync(path.dirname(path.join(root, card)), { recursive: true });
    fs.writeFileSync(path.join(root, card), '# Compiled public output [plan-ref: compiled-output/root]\n\n- [ ] Verify compiled public output [ref: compiled-output/task]\n');
    const started = ok(root, ['task', 'start', '--from', `${card}#compiled-output/task`,
      '--intent', 'Verify compiled public output',
      '--local', '--edit-root', edit]).data;
    const task = started.task_id;
    for (let i = 0; i < 30; i++) fs.writeFileSync(path.join(edit, `file-${i}.rs`), 'fn retained() {}\n');
    ok(edit, ['commit', task, '-m', 'Retain a complete tree']);
    fs.writeFileSync(path.join(edit, 'file-0.rs'), 'fn changed() {}\n');
    const commit = ok(edit, ['commit', task, '-m', 'Change one file']).data.commit_id;
    const first = ok(edit, ['task', 'finish', task, '--local']);
    assert.equal(first.data.local_finish.result_commit_id, commit);
    const cases = [
      { node: 'cliCommitShow', py: 'cli_commit_show', request: { commit_id: commit, files: false }, argv: ['commit', 'show', commit] },
      { node: 'cliCommitShow', py: 'cli_commit_show', request: { commit_id: commit, files: true }, argv: ['commit', 'show', commit, '--files'] },
      { node: 'cliCommitList', py: 'cli_commit_list', request: { all: true }, argv: ['commit', 'list', '--all'] },
      { node: 'cliTaskShow', py: 'cli_task_show', request: { task_id: task, local: true }, argv: ['task', 'show', task, '--local'] },
    ];
    for (const item of cases) {
      item.expected = ok(root, item.argv);
      const completion = binding[item.node](root, item.request);
      record('node', addon, root, [item.node, item.request], completion);
      assert.equal(completion.exitCode, 0);
      assert.deepEqual(completion.result, item.expected);
    }
    assert.equal(cases[0].expected.data.files, undefined);
    assert.equal(cases[0].expected.data.tree_inventory.completeness, 'bounded');
    assert.ok(cases[1].expected.data.files.length >= 30);
    const before = ok(root, ['commit', 'list', '--all']).data;
    const nodeRetry = binding.cliTaskFinish(root, { task_id: task, local: true });
    record('node', addon, root, ['cliTaskFinish', { task_id: task, local: true }], nodeRetry);
    assert.equal(nodeRetry.exitCode, 0);
    assert.deepEqual(nodeRetry.result.data.local_finish, first.data.local_finish);
    const version = binding.cliVersion();
    record('node', addon, empty, ['cliVersion'], version);
    assert.deepEqual(version.result, ok(empty, ['--version']));
    assert.notEqual(version.result.data.version, '$CARGO_PKG_VERSION');
    if (inventory.controls?.version?.result?.data?.version === '$CARGO_PKG_VERSION') {
      inventory.controls.version.result.data.version = version.result.data.version;
    }
    assert.deepEqual(binding.cliCommandInventory(), inventory);
    const controls = inventory.commands.filter(row => row.kind !== 'control').map(row => row.path.slice(1));
    for (const commandPath of controls) {
      const completion = binding.cliHelp(commandPath);
      record('node', addon, empty, ['cliHelp', commandPath], completion);
      assert.equal(completion.exitCode, 0);
      assert.deepEqual(completion.result, ok(empty, [...commandPath, '--help']));
    }
    const available = inventory.commands.filter(row => row.facade?.availability?.python).map(row => row.facade.python);
    for (const row of inventory.commands.filter(row => row.facade?.availability?.node)) {
      assert.equal(typeof binding[row.facade.napi], 'function', row.canonical_command);
    }
    const output = spawnSync(python, ['-c', `
import importlib.machinery, importlib.util, json, sys
loader = importlib.machinery.ExtensionFileLoader('ait_py', sys.argv[1])
module = importlib.util.module_from_spec(importlib.util.spec_from_loader('ait_py', loader))
loader.exec_module(module)
inputs = json.load(sys.stdin)
for name in inputs['available']:
    assert callable(getattr(module, name)), name
results = [getattr(module, item['py'])(sys.argv[2], item['request']) for item in inputs['cases']]
retry = module.cli_task_finish(sys.argv[2], {'task_id': inputs['task'], 'local': True})
print(json.dumps({'cases': results, 'retry': retry, 'version': module.cli_version(),
    'controls': [module.cli_help(p) for p in inputs['controls']],
    'inventory': module.cli_command_inventory()}))
`, extension, root], {
      env, input: encode({ cases, task, controls, available }), encoding: 'utf8', maxBuffer: 64 * 1024 * 1024,
    });
    assert.equal(output.status, 0, output.stderr);
    const py = parse(output.stdout);
    assert.deepEqual(py.inventory, inventory);
    for (let i = 0; i < cases.length; i++) {
      record('python', extension, root, [cases[i].py, cases[i].request], py.cases[i]);
      assert.equal(py.cases[i].exit_code, 0);
      assert.deepEqual(py.cases[i].result, cases[i].expected);
    }
    record('python', extension, root, ['cli_task_finish', { task_id: task, local: true }], py.retry);
    assert.equal(py.retry.exit_code, 0);
    assert.deepEqual(py.retry.result.data.local_finish, first.data.local_finish);
    for (let i = 0; i < controls.length; i++) {
      record('python', extension, empty, ['cli_help', controls[i]], py.controls[i]);
      assert.equal(py.controls[i].exit_code, 0);
      assert.deepEqual(py.controls[i].result, binding.cliHelp(controls[i]).result);
    }
    record('python', extension, empty, ['cli_version'], py.version);
    assert.deepEqual(py.version.result, version.result);
    assert.deepEqual(ok(root, ['commit', 'list', '--all']).data, before, 'binding retries must not apply again');
  } finally {
    fs.rmSync(scratch, { recursive: true, force: true });
  }
});
