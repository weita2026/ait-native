import test from 'node:test';
import assert from 'node:assert/strict';
import { mkdtemp, readFile, readdir, writeFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { createNativePorts } from './native-ports.mjs';
import { classifyCI, deliverSealedCandidate, HANDOFF_CONTRACT } from './workflow-adapter.mjs';
import { DirectedContextCache } from './context-cache.mjs';
function publicIdentity(data) {
  const { base_snapshot_id, revision_snapshot_id, ...identity } = data;
  const commit = id => typeof id === 'string' ? id.replace(/^SNP-([0-9A-F]{12})$/, 'CMT-$1') : id;
  return { ...identity, base_commit_id: commit(base_snapshot_id), revision_commit_id: commit(revision_snapshot_id) };
}

function wire(command, data, outcome = 'ok') {
  if (command === 'patchset.ci-status') data = publicIdentity(data);
  if ((command === 'workflow.ready' || command === 'workflow.finish') && data.identity) {
    data = { ...data, identity: publicIdentity(data.identity) };
  }
  return JSON.stringify({ contract: 'ait-cli-result/v2', command, outcome, data }) + '\n';
}

test('native bridge uses named remote compact results and optional identity with raw receipts', async () => {
  const dir = await mkdtemp(join(tmpdir(), 'ait-openrig-native-'));
  try {
    const request = { remote: 'review', local_task_id: 'LT-1', identity: { repository_index: 7, patchset_id: 'RT-1/P-01', revision_snapshot_id: 'R', base_snapshot_id: 'B' }, review: { summary: 'Real review supplied by the assigned owner' } };
    const calls = [];
    const ports = createNativePorts({ request, cwd: dir, evidenceDir: dir, verifyDelivery: async () => ({}), execute: async (binary, args) => {
      calls.push({ binary, args });
      return { exit_code: 0, stderr: '', stdout: wire('workflow.finish', { identity: request.identity, apply_status: 'stopped', next_action: { code: 'record_review' } }, 'blocked') };
    } });
    const result = await ports.finish();
    assert.equal(result.apply_status, 'stopped');
    assert.deepEqual(calls[0].args.slice(0, 6), ['workflow', 'finish', 'LT-1', '--remote', 'review', '--apply']);
    assert.ok(calls[0].args.includes('--expected-identity'));
    assert.ok(!calls[0].args.includes('--reviewer'));
    assert.ok(!calls[0].args.includes('--run-ci-once'));
    assert.deepEqual(JSON.parse(await readFile(join(dir, 'expected-identity.json'), 'utf8')), request.identity);
    const receipt = JSON.parse(await readFile(join(dir, '0001-finish-process.json'), 'utf8'));
    assert.equal(receipt.exit_code, 0);
    assert.ok(receipt.stdout.includes('record_review'));
  } finally { await rm(dir, { recursive: true, force: true }); }
});

test('native bridge fails closed when an old CLI emits text despite exit zero', async () => {
  const dir = await mkdtemp(join(tmpdir(), 'ait-openrig-old-cli-'));
  try {
    const ports = createNativePorts({ request: { remote: 'review', local_task_id: 'LT-1', identity: {} }, cwd: dir, evidenceDir: dir, verifyDelivery: async () => ({}), execute: async () => ({ exit_code: 0, stdout: 'status: review', stderr: '' }) });
    await assert.rejects(ports.readIdentity(), { code: 'native_json_required' });
  } finally { await rm(dir, { recursive: true, force: true }); }
});

test('native partial finish preserves proven apply and recovery without another invocation', async () => {
  const dir = await mkdtemp(join(tmpdir(), 'ait-openrig-partial-'));
  try {
    let calls = 0;
    const data = { task_land_contract: {}, apply_status: 'done', closeout_status: 'partial', task_status: 'completed', change_status: 'landed', land_id: 'L-01', closeout_recovery: { code: 'resume_closeout', command: 'ait task finish LT-1 --remote review' } };
    const ports = createNativePorts({ request: { remote: 'review', local_task_id: 'LT-1', identity: {}, review: { summary: 'Existing review' } }, cwd: dir, evidenceDir: dir, verifyDelivery: async () => ({}), execute: async () => {
      calls++;
      return { exit_code: 2, stderr: '', stdout: wire('workflow.finish', data, 'partial') };
    } });
    const result = await ports.finish();
    assert.equal(calls, 1);
    assert.equal(result.land_id, 'L-01');
    assert.equal(result.closeout.status, 'partial');
    assert.equal(result.next_action.code, 'resume_closeout');
  } finally { await rm(dir, { recursive: true, force: true }); }
});

for (const closeoutStatus of ['partial', 'complete', 'complete_unbound', 'execution_complete_plan_separate']) {
  test(`compact native ${closeoutStatus} closeout reaches the workflow adapter without internal policy fields`, async () => {
    const dir = await mkdtemp(join(tmpdir(), 'ait-openrig-compact-closeout-'));
    try {
      const identity = { repository_index: 7, patchset_id: 'RT-1/P-01', revision_snapshot_id: 'SNP-0123456789AB', base_snapshot_id: 'SNP-FEDCBA987654' };
      const request = { contract: HANDOFF_CONTRACT, remote: 'review', local_task_id: 'LT-1', remote_task_id: 'RT-1', owner: 'reviewer', authors: ['a', 'b', 'c'], identity, review: { accepted: true, owner: 'reviewer', identity, summary: 'Existing independent review', evidence: 'review.json' } };
      const partial = closeoutStatus === 'partial';
      const recovery = { code: 'resume_task_land_closeout', command: 'ait task finish LT-1 --remote review', detail: 'Apply succeeded; resume only the failed cleanup' };
      const finish = { identity, apply_status: 'done', closeout_status: closeoutStatus, task_status: 'completed', change_status: 'landed', land_id: 'L-01', next_action: { code: 'done' }, ...(partial ? { closeout_recovery: recovery, bound_worktree_cleanup: { status: 'failed', error: 'Fixture cleanup failure' } } : {}) };
      const ci = { ...identity, available: true, patchset_index: 3, ci_run_seq: 1, ci_completed_at_s: 10, overall_status: 'pass', tests_status: 'pass', has_runnable_evidence: true, blocking_failure_count: 0, latest_job: { repository_index: 7, patchset_index: 3, state: 'succeeded', worker_job_index: 8, patchset_ci: { ci_run_seq: 1, ci_worker_job_index: 8 } } };
      const calls = [];
      let verifiedFinish;
      let verificationCalls = 0;
      const ports = createNativePorts({ request, cwd: dir, evidenceDir: dir, execute: async (binary, args) => {
        calls.push({ binary, args });
        if (binary === 'rig') return { exit_code: 0, stderr: '', stdout: JSON.stringify({ identity: { logicalId: request.owner } }) };
        if (args[0] === 'patchset') return { exit_code: 0, stderr: '', stdout: wire('patchset.ci-status', ci) };
        if (args[1] === 'finish') return { exit_code: partial ? 2 : 0, stderr: '', stdout: wire('workflow.finish', finish, partial ? 'partial' : 'ok') };
        return { exit_code: 0, stderr: '', stdout: wire('workflow.ready', { identity, apply_status: 'done', patchset_ci_status: { ci_run_seq: 1 }, next_action: { code: 'done' } }) };
      }, verifyDelivery: async (actualRequest, nativeFinish) => {
        assert.equal(actualRequest, request);
        verifiedFinish = nativeFinish;
        verificationCalls++;
        return { identity, remote_main: identity.revision_snapshot_id, ci: 'pass', policy: 'pass', review: 'pass', tasks_completed: true };
      } });
      const result = await deliverSealedCandidate(request, ports);
      assert.equal(result.completed, !partial);
      assert.equal(result.phase, partial ? 'finish' : 'finished');
      assert.equal(verificationCalls, partial ? 0 : 1);
      const nativeFinish = partial ? result.native : verifiedFinish;
      assert.equal(nativeFinish.apply_status, 'done');
      assert.equal(nativeFinish.land_id, 'L-01');
      assert.deepEqual(nativeFinish.identity, identity);
      assert.deepEqual(nativeFinish.closeout, { status: closeoutStatus, task_status: 'completed', change_status: 'landed' });
      assert.equal(Object.hasOwn(nativeFinish, 'task_land_contract'), false);
      if (partial) {
        assert.deepEqual(nativeFinish.next_action, recovery);
        assert.deepEqual(nativeFinish.closeout_recovery, recovery);
        assert.deepEqual(nativeFinish.bound_worktree_cleanup, finish.bound_worktree_cleanup);
      } else {
        assert.deepEqual(result.closeout, nativeFinish.closeout);
      }
      assert.equal(calls.filter(({ binary, args }) => binary === 'ait' && args[1] === 'finish').length, 1);
      assert.equal(calls.filter(({ binary, args }) => binary === 'ait' && args.includes('--apply')).length, 2);
      const receiptName = (await readdir(dir)).find(name => name.endsWith('-finish-process.json'));
      const processReceipt = JSON.parse(await readFile(join(dir, receiptName), 'utf8'));
      assert.equal(processReceipt.exit_code, partial ? 2 : 0);
      assert.equal(processReceipt.stdout, wire('workflow.finish', finish, partial ? 'partial' : 'ok'));
    } finally { await rm(dir, { recursive: true, force: true }); }
  });
}

test('native bridge rejects an unversioned JSON result and preserves handled output errors', async () => {
  const dir = await mkdtemp(join(tmpdir(), 'ait-openrig-contract-'));
  try {
    let stdout = JSON.stringify({ identity: {} }) + '\n';
    const ports = createNativePorts({ request: { remote: 'review', local_task_id: 'LT-1', identity: {} }, cwd: dir, evidenceDir: dir, verifyDelivery: async () => ({}), execute: async () => ({ exit_code: 0, stderr: '', stdout }) });
    await assert.rejects(ports.readIdentity(), { code: 'native_json_required' });
    stdout = JSON.stringify({ contract: 'ait-cli-result/v2', command: 'workflow.ready', outcome: 'error', data: { native_result: { apply_status: 'done' }, native_exit_code: 0 }, error: { code: 'RESULT_PROJECTION_FAILED', message: 'Original result is retained.' } }) + '\n';
    await assert.rejects(ports.readIdentity(), error => error.code === 'native_command_failed' && error.evidence.result.data.native_result.apply_status === 'done');
  } finally { await rm(dir, { recursive: true, force: true }); }
});

test('native CI provenance is preserved and conflicting Repository or Patchset cannot be overwritten', async () => {
  const dir = await mkdtemp(join(tmpdir(), 'ait-openrig-ci-provenance-'));
  try {
    const identity = { repository_index: 7, patchset_id: 'RT-1/P-01', revision_snapshot_id: 'R', base_snapshot_id: 'B' };
    let ci = { available: true, repository_index: 7, patchset_id: 'RT-1/C-01/P-01', patchset_index: 3, ci_run_seq: 1, latest_job: { repository_index: 7, patchset_index: 3, state: 'running', worker_job_index: 8, patchset_ci: { ci_run_seq: 1, ci_worker_job_index: 8 } } };
    const ports = createNativePorts({ request: { remote: 'review', local_task_id: 'LT-1', identity }, cwd: dir, evidenceDir: dir, verifyDelivery: async () => ({}), execute: async (binary, args) => ({ exit_code: 0, stderr: '', stdout: wire(args[0] === 'patchset' ? 'patchset.ci-status' : 'workflow.ready', args[0] === 'patchset' ? ci : { identity, patchset_ci_status: { ci_run_seq: 1 }, next_action: { code: 'waiting_for_ci' } }) }) });
    assert.equal((await ports.readCI()).patchset_index, 3);
    ci = { ...ci, repository_index: 8 };
    await assert.rejects(ports.readCI(), { code: 'candidate_changed' });
    ci = { ...ci, repository_index: 7, patchset_id: 'RT-2/P-01' };
    await assert.rejects(ports.readCI(), { code: 'candidate_changed' });
  } finally { await rm(dir, { recursive: true, force: true }); }
});

test('captured live embedded pending reads the exact complete native CI job without submitting', async () => {
  const dir = await mkdtemp(join(tmpdir(), 'ait-openrig-live-ci-'));
  try {
    const state = JSON.parse(await readFile(new URL('./fixtures/core-embedded-pending.json', import.meta.url), 'utf8'));
    const captured = JSON.parse(await readFile(new URL('./fixtures/core-full-ci-running.json', import.meta.url), 'utf8'));
    let ci = structuredClone(captured);
    const commands = [];
    const ports = createNativePorts({ request: { remote: 'origin', local_task_id: 'LCT-1058', identity: state.identity }, cwd: dir, evidenceDir: dir, verifyDelivery: async () => ({}), execute: async (binary, args) => {
      commands.push(args);
      return { exit_code: 0, stderr: '', stdout: wire(args[0] === 'patchset' ? 'patchset.ci-status' : 'workflow.ready', args[0] === 'patchset' ? ci : state) };
    } });
    assert.equal(state.patchset_ci_status.latest_job, null);
    assert.equal(classifyCI(await ports.readCI(), state.identity), 'pending');
    assert.deepEqual(commands[1], ['patchset', 'ci-status', state.identity.patchset_id, '--remote', 'origin']);
    assert.ok(commands.every(args => !args.includes('--apply') && !args.includes('rerun-ci')));
    ci = JSON.parse(await readFile(new URL('./fixtures/core-full-ci-pass.json', import.meta.url), 'utf8'));
    assert.equal(classifyCI(await ports.readCI(), state.identity), 'passed');
    ci.latest_job.state = 'running';
    assert.equal(classifyCI(await ports.readCI(), state.identity), 'pending');
    ci.latest_job.state = 'failed';
    assert.equal(classifyCI(await ports.readCI(), state.identity), 'failed');
    ci = structuredClone(captured); ci.latest_job.patchset_ci.ci_run_seq++;
    await assert.rejects(ports.readCI(), { code: 'ci_run_changed' });
    ci = structuredClone(captured); ci.ci_run_seq = 0;
    await assert.rejects(ports.readCI(), { code: 'ci_run_changed' });
    ci = structuredClone(captured); ci.available = false;
    await assert.rejects(ports.readCI(), { code: 'ci_run_changed' });
    ci = structuredClone(captured); ci.latest_job.patchset_ci.ci_worker_job_index++;
    await assert.rejects(ports.readCI(), { code: 'ci_run_changed' });
  } finally { await rm(dir, { recursive: true, force: true }); }
});

test('native owner recovery uses compact whoami and rejects a partial managed identity', async () => {
  const dir = await mkdtemp(join(tmpdir(), 'ait-openrig-owner-'));
  try {
    let partial = false;
    const ports = createNativePorts({ request: { remote: 'review', local_task_id: 'LT-1', identity: {} }, cwd: dir, evidenceDir: dir, verifyDelivery: async () => ({}), execute: async (binary, args) => {
      assert.equal(binary, 'rig'); assert.deepEqual(args, ['whoami', '--json']);
      return { exit_code: 0, stderr: '', stdout: JSON.stringify({ partial, identity: { logicalId: partial ? null : 'review-team/reviewer' } }) };
    } });
    assert.equal(await ports.readOwner(), 'review-team/reviewer');
    partial = true;
    await assert.rejects(ports.readOwner(), { code: 'owner_unavailable' });
  } finally { await rm(dir, { recursive: true, force: true }); }
});

test('fresh source digest avoids repeated context get and reloads after installed content changes', async () => {
  const dir = await mkdtemp(join(tmpdir(), 'ait-openrig-context-'));
  try {
    const source = join(dir, 'SKILL.md');
    await writeFile(source, '# Skill\n## Chosen\nfirst\n');
    const cache = new DirectedContextCache();
    const metadata = { version: '0.6.7', ref: 'skills/exact/SKILL.md#chosen', sourcePaths: [source], scope: 'reviewer:RT-1/P-01' };
    let reads = 0;
    const load = async ref => { assert.equal(ref, metadata.ref); reads++; return (await readFile(source, 'utf8')).split('## Chosen\n')[1]; };
    assert.equal((await cache.readSelectedSource(metadata, load)).text, 'first\n');
    assert.equal((await cache.readSelectedSource(metadata, load)).cached, true);
    assert.equal(reads, 1);
    await writeFile(source, '# Skill\n## Chosen\nsecond\n');
    assert.equal((await cache.readSelectedSource(metadata, load)).text, 'second\n');
    cache.invalidate('handover');
    await cache.readSelectedSource(metadata, load);
    assert.equal(reads, 3);
  } finally { await rm(dir, { recursive: true, force: true }); }
});
