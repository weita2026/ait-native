#!/usr/bin/env node
import { createHash } from "node:crypto";
import { existsSync, lstatSync, readFileSync, mkdirSync, writeFileSync, renameSync, openSync, closeSync, realpathSync } from "node:fs";
import { execFileSync, spawnSync } from "node:child_process";
import path from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { fileURLToPath } from "node:url";
import { isDeepStrictEqual } from "node:util";
import { ASSEMBLY_RECOVERY_BRANCH, PUBLIC_QUALIFICATION_ACTION, EXACT_RELEASE_WORKFLOWS, prepareResultHandoff, readHostedRun, inspectHostedResult, deliverHostedResult, resolveActionBindings } from "./release_ci_result.mjs";
import { enterOperation } from "./release_operation_owner.mjs";
import { digest } from "./release_receipt_transaction.mjs";
import { verifyReviewedControlDispatch, verifyReviewedControlLocation } from "./release_reviewed_control.mjs";

function fail(message, code = 65) {
  process.stderr.write(`${message}\n`);
  process.exit(code);
}

function usage() {
  fail("usage: release_workflow_dispatch.mjs --record <absolute-json> --selector <dot-path|endpoint_publication|latest_alias> [--status-record <absolute-json>] --plan <absolute-json> --state <absolute-json> --action <id> [--readback true]", 64);
}

const argv = process.argv.slice(2);
const options = {};
while (argv.length > 0) {
  const key = argv.shift();
  const value = argv.shift();
  if (!["--record", "--selector", "--status-record", "--plan", "--state", "--action", "--readback", "--delivery-retry", "--delivery-received"].includes(key) || value === undefined || options[key] !== undefined) usage();
  options[key] = value;
}
const recordPath = options["--record"];
const selector = options["--selector"];
const statusPath = options["--status-record"];
if (
  !path.isAbsolute(recordPath ?? "") ||
  !/^[a-zA-Z0-9_-]+(?:\.[a-zA-Z0-9_-]+)*$/.test(selector ?? "") ||
  (statusPath !== undefined && !path.isAbsolute(statusPath))
) usage();
if (!existsSync(recordPath) || !lstatSync(recordPath).isFile() || lstatSync(recordPath).isSymbolicLink()) {
  fail("release workflow dispatch record must be a regular non-symlink file", 66);
}
let record;
try { record = JSON.parse(readFileSync(recordPath, "utf8")); } catch { fail("release workflow dispatch record is invalid JSON"); }
const hash = (file) => createHash("sha256").update(readFileSync(file)).digest("hex");
const encoded = (file) => readFileSync(file).toString("base64");
let dispatch;
const qualification = selector === "public_qualification";
let repository = record?.release?.repository;
if (qualification) {
  if (record?.contract !== "ait.release.public-source/v1" || record?.kind !== "qualification" ||
      record?.status !== "complete" || record?.branch !== "main" || record?.remote !== "origin" ||
      !/^[0-9a-f]{40}$/.test(record?.head_sha ?? "")) fail("qualification dispatch requires a completed untagged main source receipt");
  dispatch = { workflow: "ait-release-pre-rc-qualification.yml", ref: record.branch, inputs: { source_commit: record.head_sha } };
} else if (selector === "endpoint_publication") {
  repository = record?.publisher?.repository;
  dispatch = {
    workflow: record?.publisher?.workflow,
    ref: record?.pre_tag_qualification?.candidate_workflow_run_id ? ASSEMBLY_RECOVERY_BRANCH : "main",
    inputs: {
      release_id: record?.release?.id,
      protected_run_id: record?.protected_authorization?.workflow_run_id,
      endpoint_config_sha256: hash(recordPath),
      endpoint_config_b64: encoded(recordPath),
      publish_exact_frozen_bytes: true,
    },
  };
} else if (selector === "latest_alias") {
  if (!statusPath || !existsSync(statusPath) || !lstatSync(statusPath).isFile() || lstatSync(statusPath).isSymbolicLink()) {
    fail("latest-alias status record must be a regular non-symlink file", 66);
  }
  let status;
  try { status = JSON.parse(readFileSync(statusPath, "utf8")); } catch { fail("latest-alias status record is invalid JSON"); }
  if (status?.status !== "published_readback_complete" || status?.release?.id !== record?.release?.id) {
    fail("latest-alias status does not admit the endpoint configuration");
  }
  repository = record?.publisher?.repository;
  dispatch = {
    workflow: "ait-release-latest-alias.yml",
    ref: "main",
    inputs: {
      release_id: record?.release?.id,
      endpoint_config_sha256: hash(recordPath),
      endpoint_config_b64: encoded(recordPath),
      operator_status_sha256: hash(statusPath),
      operator_status_b64: encoded(statusPath),
      promote_exact_release: true,
    },
  };
} else {
  dispatch = selector.split(".").reduce((current, part) => current?.[part], record);
}
if (
  (!qualification && !/^[^/]+\/[^/]+$/.test(repository ?? "")) ||
  typeof dispatch?.workflow !== "string" || dispatch.workflow.length === 0 ||
  typeof dispatch?.ref !== "string" || dispatch.ref.length === 0 ||
  dispatch.inputs === null || typeof dispatch.inputs !== "object" || Array.isArray(dispatch.inputs)
) fail("release workflow dispatch contract is invalid");
const inputs = [];
for (const key of Object.keys(dispatch.inputs).sort()) {
  if (!/^[a-zA-Z0-9_-]+$/.test(key)) fail(`release workflow input name is invalid: ${key}`);
  const value = dispatch.inputs[key];
  if (!["string", "number", "boolean"].includes(typeof value)) fail(`release workflow input is not scalar: ${key}`);
  inputs.push("-f", `${key}=${String(value)}`);
}
const planPath = options["--plan"] ?? process.env.AIT_RELEASE_CI_PLAN;
const statePath = options["--state"] ?? process.env.AIT_RELEASE_CI_STATE;
const actionId = options["--action"] ?? process.env.AIT_RELEASE_CI_ACTION;
if (![planPath, statePath].every(value => typeof value === "string" && path.isAbsolute(value)) || !actionId) {
  fail("standalone dispatch needs its existing operation --plan, --state and --action; no workflow was dispatched", 75);
}
const regularJson = file => {
  if (!lstatSync(file).isFile() || lstatSync(file).isSymbolicLink()) throw new Error("operation record must be a regular file");
  return JSON.parse(readFileSync(file, "utf8"));
};
function verifyPlannedInputs(action, head) {
  const replacements = { ...resolveActionBindings(action), "{head_sha}": head };
  const args = action.dispatch_argv?.map(arg => Object.entries(replacements).reduce((value, [key, replacement]) => value.replaceAll(key, replacement), arg));
  if (!Array.isArray(args) || !args.length) throw new Error("original action has no planned dispatch inputs");
  const prefix = path.basename(args[0]);
  const index = ["node", "node.exe", "bash", "sh"].includes(prefix) ? 1 : 0;
  const script = path.basename(args[index] ?? "");
  const tail = args.slice(index + 1);
  const flag = (name, required = true) => {
    const positions = tail.flatMap((arg, at) => arg === name ? [at] : []);
    if ((!required && positions.length === 0)) return undefined;
    if (positions.length !== 1 || !tail[positions[0] + 1] || tail[positions[0] + 1].startsWith("--")) throw new Error(`original dispatch has ambiguous ${name}`);
    return tail[positions[0] + 1];
  };
  let expectedRecord, expectedSelector, expectedStatus;
  if (script === "release_workflow_dispatch.mjs" && (index === 0 || ["node", "node.exe"].includes(prefix))) {
    expectedRecord = flag("--record"); expectedSelector = flag("--selector"); expectedStatus = flag("--status-record", false);
  } else if (script === "release_operator.sh" && (index === 0 || ["bash", "sh"].includes(prefix))) {
    expectedSelector = { prepare: "receipt_dispatch", "bind-receipts": "pre_tag_qualification_dispatch",
      authorize: "protected_dispatch", "bind-authorization": "endpoint_publication" }[tail[0]];
    if (!expectedSelector || tail.filter(arg => arg === "--dispatch").length !== 1) throw new Error("original operator action is not a supported dispatch entrypoint");
    expectedRecord = flag("--output");
  } else throw new Error("original action is not a supported record-based dispatch entrypoint");
  const same = (actual, expected) => actual && expected && path.isAbsolute(expected) && realpathSync(actual) === realpathSync(expected);
  if (!same(recordPath, expectedRecord) || selector !== expectedSelector ||
      (statusPath || expectedStatus) && !same(statusPath, expectedStatus)) {
    throw new Error("dispatch record/selector/status-record differ from the original planned action; no workflow was dispatched");
  }
}
try {
  const plan = regularJson(planPath);
  if (plan.contract !== "ait.release.conductor-plan/v1" || !path.isAbsolute(plan.records_root ?? "") ||
      !path.resolve(statePath).startsWith(path.resolve(plan.records_root) + path.sep)) throw new Error("dispatch operation context is invalid");
  verifyReviewedControlLocation(plan, planPath, statePath);
  const controlFiles = plan.source?.control_files ?? {};
  if (EXACT_RELEASE_WORKFLOWS.has(actionId) && !plan.source?.reviewed_control) {
    const executable = fileURLToPath(import.meta.url);
    if (controlFiles[executable] !== hash(executable)) {
      throw new Error("bounded release continuation requires its own pinned dispatcher control");
    }
  }
  let recovery, verifyEditorialMain;
  if (plan.source?.assembly_recovery) {
    let controls;
    try { controls = await import("./release_d_assembly_plan.mjs"); }
    catch (error) {
      if (error.code !== "ERR_MODULE_NOT_FOUND") throw error;
      throw new Error("the assembly continuation requires the private Native recovery controls");
    }
    recovery = controls.verifyAssemblyPlan(plan, planPath, statePath);
    verifyEditorialMain = controls.verifyEditorialMain;
  } else if (dispatch.ref === ASSEMBLY_RECOVERY_BRANCH || dispatch.inputs?.assembly_recovery !== undefined) {
    throw new Error("the assembly branch requires the original reviewed continuation");
  }
  await enterOperation(recovery?.leaseRoot ?? plan.records_root);
  const planSha = hash(planPath);
  for (const [file, sha] of Object.entries(controlFiles)) {
    if (hash(file) !== sha) throw new Error("dispatch operation control input drifted");
  }
  const matches = plan.phases.flatMap((phase, phaseIndex) => phase.actions.map((action, actionIndex) => ({ action, phaseIndex, actionIndex })))
    .filter(row => row.action.id === actionId);
  if (matches.length !== 1) throw new Error("dispatch needs one original workflow action");
  const { action, phaseIndex, actionIndex } = matches[0];
  if (qualification) {
    if (actionId !== PUBLIC_QUALIFICATION_ACTION || plan.phases[phaseIndex].id !== "public_qualification"
        || !/^[^/]+\/[^/]+$/.test(action.repository ?? "")) throw new Error("qualification receipt requires the existing Q action");
    repository = action.repository;
  }
  if (action.type !== "github_workflow" || action.repository !== repository || action.workflow !== dispatch.workflow) {
    throw new Error("dispatch record differs from the original operation workflow");
  }
  const assembly = recovery && (actionId === "collect-component-receipts" ||
    (recovery.qualificationControl && ["qualify-frozen-candidate", "run-protected-promotion"].includes(actionId)) ||
    (recovery.qualificationPredecessor && actionId === "publish-endpoints"));
  const ordinaryExact = EXACT_RELEASE_WORKFLOWS.has(actionId) && !plan.source?.reviewed_control && !assembly;
  if (ordinaryExact && dispatch.ref !== "main") throw new Error("planned release workflow must dispatch on main");
  const head = action.head_sha ?? readFileSync(action.head_sha_path, "utf8").trim();
  if (!/^[0-9a-f]{40}$/.test(head)) throw new Error("original dispatch head is unavailable");
  if (assembly && (dispatch.ref !== action.head_branch ||
      head !== (actionId === "collect-component-receipts" ? recovery.control : recovery.qualificationControl))) {
    throw new Error("assembly dispatch differs from the reviewed control or supervisor");
  }
  if (recovery && actionId === "qualify-frozen-candidate" && options["--readback"] !== "true") {
    const { readBoundAssembly } = await import("./release_d_assembly.mjs");
    readBoundAssembly(record, recovery.control);
  }
  if (qualification && (record.head_sha !== head || recordPath !== path.join(plan.records_root, "public-qualification/receipt.json"))) {
    throw new Error("qualification receipt differs from the original planned head");
  }
  if (actionId === PUBLIC_QUALIFICATION_ACTION && !qualification) throw new Error("Q requires the qualification receipt handoff");
  verifyPlannedInputs(action, head);
  const state = existsSync(statePath) ? regularJson(statePath) : {
    contract: "ait.release.conductor-state/v1", plan_sha256: planSha, release: plan.release, status: "running",
    phases: plan.phases.map(phase => ({ id: phase.id, status: phase.id === "web_admission" && plan.web_admission === "owner-deferred" ? "owner-deferred" : "pending",
      actions: phase.actions.map(row => ({ id: row.id, status: "pending" })) })),
  };
  if (state.contract !== "ait.release.conductor-state/v1" || state.plan_sha256 !== planSha ||
      JSON.stringify(state.release) !== JSON.stringify(plan.release)) throw new Error("dispatch state does not bind the original immutable operation");
  const current = state.phases[phaseIndex]?.actions[actionIndex];
  if (current?.id !== actionId || (current.head_sha && current.head_sha !== head)) throw new Error("original action binding differs");
  if (qualification && !current.run_id && (state.phases.slice(0, phaseIndex).some(phase => phase.status !== "complete") ||
      !state.phases[phaseIndex].actions.slice(0, actionIndex).some(row => row.id === "publish-qualification-source" && row.status === "complete"))) {
    throw new Error("Q requires the completed Gate B and qualification source publication");
  }
  if ((ordinaryExact || (assembly && actionId !== "collect-component-receipts")) && !current.run_id) {
    const priorPhases = state.phases.slice(0, phaseIndex)
      .filter(phase => !(plan.web_admission === "owner-deferred" && phase.id === "web_admission" &&
        phase.status === "owner-deferred" && phase.actions.length === 0));
    if (plan.phases[phaseIndex].id !== EXACT_RELEASE_WORKFLOWS.get(actionId) ||
        priorPhases.some(phase => phase.status !== "complete")) {
      throw new Error("family dispatch requires all preceding stages to have completed");
    }
    const predecessors = priorPhases.flatMap(phase => phase.actions)
      .concat(state.phases[phaseIndex].actions.slice(0, actionIndex));
    for (const prior of predecessors) {
      if (prior.status !== "complete") throw new Error(`${prior.id} must complete before family dispatch`);
      const checkpoint = regularJson(path.join(plan.records_root, "conductor-checkpoints", `${prior.id}.json`));
      if (checkpoint.plan_sha256 !== planSha || !isDeepStrictEqual(checkpoint.action, prior)) {
        throw new Error(`${prior.id} predecessor checkpoint drifted before family dispatch`);
      }
      for (const [file, expected] of Object.entries(prior.outputs ?? {})) {
        if (digest(file) !== expected) throw new Error(`${prior.id} predecessor output drifted before family dispatch`);
      }
    }
  }
  const originalAttempt = current.run_attempt ?? state.ci_result_handoffs?.[actionId]?.dispatch?.attempt;
  if (current.run_id && (!Number.isSafeInteger(originalAttempt) || originalAttempt <= 0)) throw new Error("original recorded run attempt is unavailable; caller input cannot replace it");
  const owner = { reviewer_session: process.env.AIT_RELEASE_REVIEWER_SESSION ?? state.ci_result_owner?.reviewer_session,
    check_at: process.env.AIT_RELEASE_CI_CHECK_AT ?? state.ci_result_owner?.check_at };
  if (recovery && owner.reviewer_session !== recovery.reviewer) throw new Error("assembly continuation requires the original supervisor");
  if (state.ci_result_owner?.reviewer_session && state.ci_result_owner.reviewer_session !== owner.reviewer_session) {
    throw new Error("original release Reviewer differs; no workflow was dispatched");
  }
  prepareResultHandoff({}, owner, () => {});
  if (options["--readback"] === "true" && (!current.run_id || !state.ci_result_owner?.reviewer_session)) {
    throw new Error("notification recovery requires the original recorded dispatch/Reviewer; no caller-selected run is accepted");
  }
  verifyReviewedControlDispatch(plan, state, action, current, record, owner);
  {
    let dispatchedNow = false;
    const save = () => {
      const next = `${statePath}.new`;
      writeFileSync(next, JSON.stringify(state, null, 2) + "\n", { mode: 0o600 }); renameSync(next, statePath);
    };
    state.ci_result_owner = owner;
    state.ci_result_handoffs ??= {};
    const recordState = state.ci_result_handoffs[actionId] ??= {};
    prepareResultHandoff(recordState, owner, save);
    const identity = { repository, workflow: dispatch.workflow, head_sha: head, record: recordPath, record_sha256: hash(recordPath),
      selector, status_record: statusPath ?? null, status_sha256: statusPath ? hash(statusPath) : null, reviewer_session: owner.reviewer_session };
    if (recordState.dispatch && JSON.stringify(recordState.dispatch.identity) !== JSON.stringify(identity)) {
      throw new Error("original dispatch inputs/recipient differ; preserve its original run");
    }
    if (!recordState.dispatch && !current.run_id) {
      if (recovery?.editorialHead) verifyEditorialMain(recovery);
      if (ordinaryExact || assembly) {
        const branch = assembly ? action.head_branch : "main";
        const main = spawnSync("gh", ["api", `repos/${repository}/git/ref/heads/${branch}`], { cwd: action.cwd, encoding: "utf8" });
        let ref;
        try { ref = JSON.parse(main.stdout); } catch {}
        if (main.status !== 0 || ref?.object?.sha !== head) {
          throw new Error("official dispatch ref differs from the planned workflow head; no workflow was dispatched");
        }
      }
      if (assembly && !recovery.editorialHead) {
        const main = JSON.parse(execFileSync("gh", ["api", `repos/${repository}/git/ref/heads/main`],
          { cwd: action.cwd, encoding: "utf8" }));
        if (main.object?.sha !== recovery.product) throw new Error("official main differs from the frozen product");
      }
      const log = path.join(plan.records_root, "conductor-logs", `${actionId}.standalone-dispatch.log`);
      mkdirSync(path.dirname(log), { recursive: true, mode: 0o700 });
      if (existsSync(log)) throw new Error("original dispatch acknowledgement is unbound; do not dispatch again");
      recordState.dispatch = { identity, phase: "prepared", log };
      save(); // Persist before the only external dispatch.
      const fd = openSync(log, "wx", 0o600);
      let result;
      try { result = spawnSync("gh", ["workflow", "run", dispatch.workflow, "--repo", repository, "--ref", dispatch.ref, ...inputs],
        { cwd: action.cwd, stdio: ["ignore", fd, "pipe"], encoding: "utf8", maxBuffer: 16 * 1024 * 1024 }); }
      finally { closeSync(fd); }
      if (result.stderr) process.stderr.write(result.stderr);
      dispatchedNow = true;
    }
    let runId = current.run_id;
    const acknowledgement = recordState.dispatch?.log ? readFileSync(recordState.dispatch.log, "utf8") : "";
    if (!runId) {
      const urls = acknowledgement.match(/https:\/\/github\.com\/[^\s]+/g) ?? [];
      const ids = new Set(urls.flatMap(value => {
        const url = new URL(value), prefix = `/${repository}/actions/runs/`;
        const tail = url.pathname.startsWith(prefix) ? url.pathname.slice(prefix.length) : "";
        return /^\d+$/.test(tail) ? [Number(tail)] : [];
      }));
      if (ids.size !== 1) throw new Error("original dispatch acknowledgement has no unique run; preserve the intent/log and do not dispatch again");
      runId = [...ids][0];
    }
    const exact = qualification || EXACT_RELEASE_WORKFLOWS.has(actionId) || Boolean(plan.source?.reviewed_control);
    const expectedAttempt = originalAttempt ?? (exact ? 1 : undefined);
    const allowNotVisible = exact && !current.run_id && recordState.dispatch?.phase === "prepared";
    const readAttempt = () => readHostedRun(action, runId, head, expectedAttempt, { allowNotVisible });
    let run = readAttempt();
    // GitHub can acknowledge a submission before its exact attempt endpoint is visible.
    for (const waitMs of [250, 500, 1000, 2000]) {
      if (run !== null) break;
      await delay(waitMs);
      run = readAttempt();
    }
    if (run === null) throw new Error("original acknowledged run attempt is not visible; retain its dispatch and do not submit again");
    if (current.status !== "complete") Object.assign(current, { run_id: runId, run_attempt: run.run_attempt, head_sha: head });
    if (current.status !== "complete") current.status = "dispatched";
    recordState.dispatch ??= { identity };
    Object.assign(recordState.dispatch, { phase: "bound", run_id: runId, attempt: run.run_attempt });
    save();
    if (options["--readback"] === "true") {
      const result = inspectHostedResult(action, runId, head, originalAttempt ?? run.run_attempt);
      if (result.status !== "completed") throw new Error(`original run ${runId} attempt ${run.run_attempt} is ${result.status}; next owner ${owner.reviewer_session}; check ${owner.check_at}`);
      deliverHostedResult(recordState, result, save, { retryUnsent: options["--delivery-retry"] === "confirmed-unsent",
        receivedBy: options["--delivery-received"] });
      process.stdout.write(`${dispatch.workflow}: original result notified; use the original operator bind step and stage gates\n`);
      process.exit(0);
    }
    if (acknowledgement) process.stdout.write(acknowledgement);
    if (dispatchedNow) process.stdout.write(`${dispatch.workflow}: dispatched\n`);
    process.stdout.write(`${dispatch.workflow}: original run ${runId} attempt ${run.run_attempt}; Reviewer ${owner.reviewer_session}\n`);
  }
} catch (error) { fail(error.message, 75); }
