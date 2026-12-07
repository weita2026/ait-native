#!/usr/bin/env node

import { createHash } from "node:crypto";
import { existsSync, lstatSync, readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import { isDeepStrictEqual } from "node:util";
import { OWNER_DEFERRED_WEB, ownerDeferredWeb } from "./release_product_acceptance.mjs";

function fail(message, code = 65) {
  process.stderr.write(`${message}\n`);
  process.exit(code);
}

const argv = process.argv.slice(2);
const options = {};
while (argv.length > 0) {
  const key = argv.shift();
  const value = argv.shift();
  if (!key?.startsWith("--") || value === undefined || options[key] !== undefined) fail("invalid release closeout arguments", 64);
  options[key] = value;
}
const recordsRoot = options["--records-root"];
const version = options["--version"];
const output = options["--output"];
if (!path.isAbsolute(recordsRoot ?? "") || !path.isAbsolute(output ?? "") || !/^\d+\.\d+\.\d+$/.test(version ?? "")) {
  fail("release closeout arguments are invalid", 64);
}
if (!output.startsWith(`${recordsRoot}${path.sep}`) || existsSync(output)) fail("release closeout output is invalid", 73);

function readEvidence(relative, label) {
  const file = path.join(recordsRoot, relative);
  if (!existsSync(file) || !lstatSync(file).isFile() || lstatSync(file).isSymbolicLink()) fail(`${label} is missing`, 66);
  const bytes = readFileSync(file);
  return { relative, file, bytes, sha256: createHash("sha256").update(bytes).digest("hex") };
}

function readRecord(relative, label) {
  const evidence = readEvidence(relative, label);
  let document;
  try { document = JSON.parse(evidence.bytes); } catch { fail(`${label} is invalid JSON`); }
  return { ...evidence, document };
}

function preparedDeferral(plan) {
  const source = plan.source ?? {};
  const message = "owner-deferred WT closeout must bind the exact prepared disposition";
  if (typeof source.recipe_path !== "string" || !path.isAbsolute(source.recipe_path)) fail(message);
  const recipe = readRecord(path.relative(recordsRoot, source.recipe_path), "conductor recipe");
  const spec = readRecord("release-spec.json", "compiled release spec");
  const accepted = readRecord("accepted-input.json", "accepted release input");
  const preparation = readRecord("preparation-state.json", "completed release preparation");
  const compiled = preparation.document.steps?.compile_accepted_input;
  if (
    recipe.sha256 !== source.recipe_sha256 || recipe.document.contract !== "ait.release.conductor-recipe/v1" ||
    !isDeepStrictEqual(recipe.document.phases?.map(phase => phase.id), plan.phases?.map(phase => phase.id)) ||
    spec.sha256 !== source.spec_sha256 || spec.document.contract !== "ait.release.conductor-spec/v1" ||
    accepted.document.contract !== "ait.release.accepted-input/v1" ||
    spec.document.records_root !== recordsRoot || accepted.document.records_root !== recordsRoot ||
    spec.document.web_admission !== OWNER_DEFERRED_WEB || accepted.document.web_admission !== OWNER_DEFERRED_WEB ||
    !isDeepStrictEqual({ ...spec.document.release, tag: plan.release.tag }, plan.release) ||
    !isDeepStrictEqual(accepted.document.release, spec.document.release) ||
    spec.document.values?.accepted_input_path !== accepted.file || spec.document.values.accepted_input_sha256 !== accepted.sha256 ||
    spec.document.values.github_repository !== accepted.document.github_repository ||
    preparation.sha256 !== source.preparation_sha256 || preparation.document.contract !== "ait.release.preparation-state/v1" ||
    preparation.document.status !== "prepared" || preparation.document.version !== plan.release.version ||
    preparation.document.accepted_input !== accepted.file || compiled?.status !== "pass" ||
    compiled.path !== accepted.file || compiled.sha256 !== accepted.sha256
  ) fail(message);
  return { repository: accepted.document.github_repository, evidence: [spec, accepted, preparation] };
}

function webDisposition(candidate) {
  const relative = "conductor-plan.json";
  if (existsSync(path.join(recordsRoot, relative))) {
    const plan = readRecord(relative, "conductor plan");
    let deferred;
    try { deferred = ownerDeferredWeb(plan.document.release, plan.document.web_admission); }
    catch (error) { fail(error.message); }
    if (deferred) {
      const prepared = preparedDeferral(plan.document);
      const state = readRecord("conductor-state.json", "conductor state").document;
      const qualification = "qualify-frozen-candidate";
      const checkpoint = readRecord(`conductor-checkpoints/${qualification}.json`, "candidate checkpoint");
      const receipt = readRecord(`conductor-receipts/${qualification}.json`, "candidate binding receipt");
      const head = readEvidence("public-final/head.txt", "final source head");
      const planWeb = plan.document.phases?.filter(phase => phase.id === "web_admission");
      const stateWeb = state.phases?.filter(phase => phase.id === "web_admission");
      const plannedQualification = plan.document.phases?.find(phase => phase.id === "clean_host_qualification")
        ?.actions?.find(row => row.id === qualification);
      const cleanHost = state.phases?.find(phase => phase.id === "clean_host_qualification");
      const action = cleanHost?.actions?.find(row => row.id === qualification);
      const workflow = candidate.document.qualification;
      // The conductor's checkpoint hashes the file mode and bytes together.
      const candidateCheckpointDigest = createHash("sha256")
        .update(`f\0.\0${lstatSync(candidate.file).mode & 0o777}\0`)
        .update(candidate.bytes).digest("hex");
      if (
        plan.document.contract !== "ait.release.conductor-plan/v1" || plan.document.records_root !== recordsRoot ||
        candidate.document.contract !== "ait.release.operator.pre-tag-candidate-binding/v1" ||
        !["version", "channel", "tag", "prior_version"].every(key => plan.document.release[key] === candidate.document.release?.[key]) ||
        plan.document.release.tag !== `v${plan.document.release.version}` ||
        state.contract !== "ait.release.conductor-state/v1" || state.plan_sha256 !== plan.sha256 ||
        !isDeepStrictEqual(state.release, plan.document.release) ||
        planWeb?.length !== 1 || !isDeepStrictEqual(planWeb[0].actions, []) ||
        stateWeb?.length !== 1 || stateWeb[0].status !== OWNER_DEFERRED_WEB || !isDeepStrictEqual(stateWeb[0].actions, []) ||
        plannedQualification?.type !== "github_workflow" || plannedQualification.workflow !== "ait-release-pre-tag-qualification.yml" ||
        plannedQualification.repository !== prepared.repository || candidate.document.release?.repository !== prepared.repository ||
        plannedQualification.head_sha_path !== head.file || !isDeepStrictEqual(plannedQualification.bind?.outputs, [candidate.file]) ||
        cleanHost?.status !== "complete" || action?.status !== "complete" ||
        checkpoint.document.plan_sha256 !== plan.sha256 || !isDeepStrictEqual(checkpoint.document.action, action) ||
        action.outputs?.[candidate.file] !== candidateCheckpointDigest
      ) fail("owner-deferred WT closeout must bind the exact conductor plan and qualified candidate");
      if (
        !Number.isSafeInteger(action.run_id) || action.run_id <= 0 || workflow?.workflow_run_id !== action.run_id ||
        !Number.isSafeInteger(workflow.workflow_run_attempt) || workflow.workflow_run_attempt <= 0 ||
        workflow.clean_host_rows !== 32 || workflow.tag_state_at_closeout !== "absent" ||
        !/^[0-9a-f]{40}$/.test(action.head_sha ?? "") || workflow.workflow_control_commit !== action.head_sha ||
        action.head_sha !== candidate.document.release.source_commit || action.head_sha !== head.bytes.toString("utf8").trim() ||
        receipt.document.contract !== "ait.release.action-receipt/v1" || receipt.document.plan_sha256 !== plan.sha256 ||
        !isDeepStrictEqual(receipt.document.release, plan.document.release) ||
        receipt.document.bindings?.["{run_id}"] !== action.run_id || receipt.document.bindings?.["{head_sha}"] !== action.head_sha ||
        receipt.document.outputs?.length !== 1 || receipt.document.outputs[0].path !== candidate.file ||
        receipt.document.outputs[0].sha256 !== candidateCheckpointDigest
      ) fail("owner-deferred WT closeout must bind the exact clean-host workflow run and head");
      return { status: OWNER_DEFERRED_WEB, evidence: [plan, checkpoint, ...prepared.evidence, receipt, head] };
    }
  }
  const web = readRecord("web-admission/web-admission.json", "Web admission");
  if (web.document.status !== "admitted" || web.document.release_id !== candidate.document.release?.id) {
    fail("release closeout evidence is incomplete or inconsistent");
  }
  return { status: "admitted", evidence: [web] };
}

const candidate = readRecord("candidate.json", "candidate record");
const web = webDisposition(candidate);
const tag = readRecord("public-tag/receipt.json", "tag receipt");
const endpoints = readRecord("endpoints.json", "endpoint configuration");
const status = readRecord("operator-status.json", "endpoint status");
const winget = readRecord("winget-submission.json", "WinGet submission");
const wingetStatus = readRecord("winget-status.json", "WinGet merge status");
const discovery = readRecord("winget-discovery-cache/payload/winget-discovery.json", "WinGet discovery");
const installation = readRecord("winget-discovery-cache/payload/winget-installation.json", "WinGet public-source installation");
const latest = readRecord("latest-alias-cache/cache.json", "latest-alias cache");
const releaseId = candidate.document.release?.id;
const componentVersions =
  endpoints.document.component_versions ??
  candidate.document.component_versions ??
  candidate.document.candidate_authority?.record?.component_versions ??
  null;
const expectedCommandVersion = (name) =>
  componentVersions?.[name] ??
  (name === "ait" ? componentVersions?.["ait-core"] : undefined) ??
  version;
if (
  candidate.document.status !== "ready_for_immutable_tag" || candidate.document.release?.version !== version ||
  tag.document.status !== "complete" || tag.document.kind !== "tag" ||
  endpoints.document.release?.id !== releaseId || endpoints.document.release?.version !== version ||
  status.document.status !== "published_readback_complete" || status.document.release?.id !== releaseId ||
  winget.document.contract !== "ait.release.winget-submission/v1" || winget.document.version !== version ||
  !new Set(["submitted", "merged"]).has(winget.document.status) ||
  wingetStatus.document.contract !== "ait.release.winget-status/v1" || wingetStatus.document.status !== "merged" ||
  wingetStatus.document.version !== version || wingetStatus.document.submission_sha256 !== winget.sha256 ||
  wingetStatus.document.pull_request?.number !== winget.document.pull_request?.number ||
  discovery.document.contract !== "ait.release.winget-discovery/v1" || discovery.document.status !== "discoverable" ||
  discovery.document.version !== version || discovery.document.release_id !== releaseId ||
  discovery.document.submission_sha256 !== winget.sha256 ||
  discovery.document.merge_commit_sha !== wingetStatus.document.pull_request?.merge_commit_sha ||
  installation.document.contract !== "ait.release.winget-installation/v1" || installation.document.status !== "installed_verified" ||
  installation.document.version !== version || installation.document.release_id !== releaseId ||
  installation.document.submission_sha256 !== winget.sha256 || installation.document.merge_commit_sha !== wingetStatus.document.pull_request?.merge_commit_sha ||
  installation.document.source !== "winget" || installation.document.package_id !== "Weita.AitNative" ||
  installation.document.architecture !== "x64" || installation.document.fresh_host !== true || installation.document.scope !== "user" ||
  installation.document.commands?.length !== 3 ||
  !["ait", "ait-server", "ait-runner"].every(name => installation.document.commands?.filter(row => row.name === name && row.reported_version === `${name} ${expectedCommandVersion(name)}` && /^[a-f0-9]{64}$/.test(row.sha256)).length === 1) ||
  latest.document.contract !== "ait.release.artifact-cache/v1" || latest.document.status !== "complete"
) fail("release closeout evidence is incomplete or inconsistent");

for (const relative of ["conductor-plan.json", "conductor-state.json"]) {
  const file = path.join(recordsRoot, relative);
  if (existsSync(file) && /[A-Z]+T-[0-9]{4}\/C-[0-9]{2}/.test(readFileSync(file, "utf8"))) {
    fail(`release conductor exposes an internal Change reference: ${relative}`);
  }
}

const records = [candidate, ...web.evidence, tag, endpoints, status, winget, wingetStatus, discovery, installation, latest];
const closeout = {
  contract: "ait.release.closeout/v1",
  release: { id: releaseId, version, tag: `v${version}` },
  status: "published",
  endpoints: "published_readback_complete",
  web_admission: web.status,
  latest_aliases: "promoted",
  winget: {
    status: "discoverable",
    installation: "installed_verified",
    installation_architecture: "x64",
    pull_request: winget.document.pull_request,
  },
  public_cli_identity: { internal_change_references_in_plan_or_state: 0 },
  evidence: records.map((row) => ({ path: row.relative, sha256: row.sha256 })),
  completed_at: new Date().toISOString(),
};
writeFileSync(output, `${JSON.stringify(closeout, null, 2)}\n`, { mode: 0o600, flag: "wx" });
process.stdout.write(`${closeout.release.tag}: ${closeout.status}\n`);
