#!/usr/bin/env node

import { requiredCleanHostRows } from "./release_clean_host.mjs";
import { createHash } from "node:crypto";
import { existsSync, lstatSync, readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import { isDeepStrictEqual } from "node:util";
import { OWNER_DEFERRED_WEB, ownerDeferredWeb } from "./release_product_acceptance.mjs";
import { digest, hashFileBytes } from "./release_receipt_transaction.mjs";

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
  const originalRoot = source.assembly_recovery?.origin ?? source.reviewed_control?.original_records_root ?? recordsRoot;
  if (!path.isAbsolute(originalRoot)) fail(message);
  const origin = name => path.relative(recordsRoot, path.join(originalRoot, name));
  const recipe = readRecord(path.relative(recordsRoot, source.recipe_path), "conductor recipe");
  const spec = readRecord(origin("release-spec.json"), "compiled release spec");
  const accepted = readRecord(origin("accepted-input.json"), "accepted release input");
  const preparation = readRecord(origin("preparation-state.json"), "completed release preparation");
  const original = source.reviewed_control || source.assembly_recovery ? readRecord(origin("conductor-plan.json"), "original conductor plan") : null;
  const compiled = preparation.document.steps?.compile_accepted_input;
  if (
    recipe.sha256 !== source.recipe_sha256 || recipe.document.contract !== "ait.release.conductor-recipe/v1" ||
    (original && (source.control_files?.[original.file] !== original.sha256 ||
      original.document.source?.spec_sha256 !== spec.sha256 || !isDeepStrictEqual(original.document.release, plan.release))) ||
    !isDeepStrictEqual(recipe.document.phases?.map(phase => phase.id), (original?.document ?? plan).phases?.map(phase => phase.id)) ||
    spec.sha256 !== source.spec_sha256 || spec.document.contract !== "ait.release.conductor-spec/v1" ||
    accepted.document.contract !== "ait.release.accepted-input/v1" ||
    spec.document.records_root !== originalRoot || accepted.document.records_root !== originalRoot ||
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
  return { repository: accepted.document.github_repository,
    evidence: original ? [spec, accepted, preparation, original] : [spec, accepted, preparation] };
}

async function webDisposition(candidate) {
  const relative = "conductor-plan.json";
  if (existsSync(path.join(recordsRoot, relative))) {
    const plan = readRecord(relative, "conductor plan");
    let deferred;
    try { deferred = ownerDeferredWeb(plan.document.release, plan.document.web_admission); }
    catch (error) { fail(error.message); }
    if (deferred) {
      const prepared = preparedDeferral(plan.document);
      const stateRecord = readRecord("conductor-state.json", "conductor state");
      const state = stateRecord.document;
      const qualification = "qualify-frozen-candidate";
      const checkpoint = readRecord(`conductor-checkpoints/${qualification}.json`, "candidate checkpoint");
      const reviewed = plan.document.source?.reviewed_control;
      const head = readEvidence(reviewed ? path.relative(recordsRoot, path.join(reviewed.original_records_root, "public-final/head.txt")) :
        "public-final/head.txt", "final source head");
      const sourceHead = head.bytes.toString("utf8").trim();
      const assembly = plan.document.source?.assembly_recovery;
      let assemblyHead;
      let assemblyReceipt;
      let editorialHead;
      let inheritedQualificationRoot;
      if (assembly && Object.hasOwn(assembly, "qualificationControl")) {
        try {
          const { verifyAssemblyPlan, verifyEditorialMain } = await import("./release_d_assembly_plan.mjs");
          const verified = verifyAssemblyPlan(plan.document, plan.file, stateRecord.file);
          assemblyReceipt = readRecord("receipts.json", "verified assembly receipt");
          if (reviewed || verified.qualificationControl !== assembly.qualificationControl ||
              verified.product !== sourceHead || plan.document.source.control_files?.[head.file] !== head.sha256 ||
              plan.document.source.control_files?.[assemblyReceipt.file] !== assemblyReceipt.sha256 ||
              !isDeepStrictEqual(assemblyReceipt.document.source_dossier, candidate.document.source_dossier) ||
              !isDeepStrictEqual(assemblyReceipt.document.candidate_authority, candidate.document.candidate_authority)) {
            throw new Error("the frozen product or assembly authority differs");
          }
          assemblyHead = verified.qualificationControl;
          inheritedQualificationRoot = verified.editorialQualificationRoot;
          if (verified.editorialHead) editorialHead = verifyEditorialMain(verified);
        } catch (error) { fail(`owner-deferred WT closeout requires the verified assembly qualification: ${error.message}`); }
      }
      const qualificationRoot = inheritedQualificationRoot ?? recordsRoot;
      const receipt = readRecord(path.relative(recordsRoot, path.join(qualificationRoot,
        `conductor-receipts/${qualification}.json`)), "candidate binding receipt");
      const receiptPlan = inheritedQualificationRoot ?
        plan.document.source.control_files[path.join(qualificationRoot, "conductor-plan.json")] : plan.sha256;
      if (inheritedQualificationRoot && plan.document.source.control_files[receipt.file] !== receipt.sha256) {
        fail("the original editorial continuation qualification receipt differs");
      }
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
      const outputs = [candidate.file];
      const retainedCaches = ["candidate-cache", "aggregate-cache"].map(name => path.join(recordsRoot, name));
      const atomicCaches = isDeepStrictEqual(plannedQualification?.bind?.outputs, [candidate.file, ...retainedCaches]);
      if (reviewed || atomicCaches) outputs.push(...retainedCaches);
      const matchesOutput = (file, index) => {
        const expected = index === 0 ? candidateCheckpointDigest : existsSync(file) && digest(file);
        const recorded = receipt.document.outputs?.[index];
        const original = path.join(qualificationRoot, path.relative(recordsRoot, file));
        return expected && recorded?.path === original && recorded.sha256 === expected && action?.outputs?.[file] === expected;
      };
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
        (reviewed ? plannedQualification.head_sha !== reviewed.head || reviewed.source !== sourceHead ||
          plan.document.source.control_files?.[head.file] !== head.sha256 : assemblyHead ?
          plannedQualification.head_sha !== assemblyHead || plannedQualification.head_sha_path !== undefined :
          plannedQualification.head_sha_path !== head.file) ||
        !isDeepStrictEqual(plannedQualification.bind?.outputs, outputs) ||
        cleanHost?.status !== "complete" || action?.status !== "complete" ||
        checkpoint.document.plan_sha256 !== plan.sha256 || !isDeepStrictEqual(checkpoint.document.action, action) ||
        action.outputs?.[candidate.file] !== candidateCheckpointDigest
      ) fail("owner-deferred WT closeout must bind the exact conductor plan and qualified candidate");
      if (
        !Number.isSafeInteger(action.run_id) || action.run_id <= 0 || workflow?.workflow_run_id !== action.run_id ||
        !Number.isSafeInteger(workflow.workflow_run_attempt) || workflow.workflow_run_attempt <= 0 ||
        workflow.clean_host_rows !== requiredCleanHostRows(candidate.document.release) || workflow.tag_state_at_closeout !== "absent" ||
        !/^[0-9a-f]{40}$/.test(action.head_sha ?? "") || workflow.workflow_control_commit !== action.head_sha ||
        candidate.document.release.source_commit !== sourceHead || action.head_sha !== (assemblyHead ?? reviewed?.head ?? sourceHead) ||
        ((assemblyHead || reviewed || atomicCaches) && action.run_attempt !== workflow.workflow_run_attempt) ||
        receipt.document.contract !== "ait.release.action-receipt/v1" || receipt.document.plan_sha256 !== receiptPlan ||
        (inheritedQualificationRoot && receipt.document.bindings?.["{run_attempt}"] !== action.run_attempt) ||
        !isDeepStrictEqual(receipt.document.release, plan.document.release) ||
        receipt.document.bindings?.["{run_id}"] !== action.run_id || receipt.document.bindings?.["{head_sha}"] !== action.head_sha ||
        receipt.document.outputs?.length !== outputs.length || !outputs.every(matchesOutput)
      ) fail("owner-deferred WT closeout must bind the exact clean-host workflow run and head");
      return { status: OWNER_DEFERRED_WEB, editorialHead, evidence: [plan, checkpoint, ...prepared.evidence, receipt, head,
        ...(assemblyReceipt ? [assemblyReceipt] : [])] };
    }
  }
  const web = readRecord("web-admission/web-admission.json", "Web admission");
  if (web.document.status !== "admitted" || web.document.release_id !== candidate.document.release?.id) {
    fail("release closeout evidence is incomplete or inconsistent");
  }
  return { status: "admitted", evidence: [web] };
}

function latestAliasEvidence(release, cache, endpoints, status, editorialHead) {
  const id = "promote-latest-aliases";
  const workflow = "ait-release-latest-alias.yml";
  const directory = path.join(recordsRoot, "latest-alias-cache");
  const plan = readRecord("conductor-plan.json", "conductor plan");
  const state = readRecord("conductor-state.json", "conductor state");
  const checkpoint = readRecord(`conductor-checkpoints/${id}.json`, "latest-alias checkpoint");
  const receipt = readRecord(`conductor-receipts/${id}.json`, "latest-alias binding receipt");
  const run = readRecord("latest-alias-cache/run.json", "latest-alias workflow run");
  const artifact = readRecord("latest-alias-cache/artifact.json", "latest-alias workflow artifact");
  const apply = readRecord("latest-alias-cache/payload/apply.json", "latest-alias apply");
  const readback = readRecord("latest-alias-cache/payload/readback.json", "latest-alias readback");
  const actions = document => (document.phases ?? []).filter(phase => phase.id === "latest_alias")
    .flatMap(phase => phase.actions).filter(action => action.id === id);
  const [planned, extraPlan] = actions(plan.document);
  const [completed, extraState] = actions(state.document);
  const reviewed = plan.document.source?.reviewed_control;
  const atomic = plan.document.phases?.find(phase => phase.id === "clean_host_qualification")
    ?.actions?.find(action => action.id === "qualify-frozen-candidate")
    ?.bind?.outputs?.includes(path.join(recordsRoot, "aggregate-cache"));
  const headFile = reviewed ? null : readEvidence("public-final/head.txt", "final source head");
  const expectedHead = editorialHead ?? reviewed?.head ?? headFile?.bytes.toString("utf8").trim();
  const boundRun = run.document;
  const boundArtifact = artifact.document;
  const archive = path.join(directory, "artifact.zip");
  if (!existsSync(archive) || !lstatSync(archive).isFile()) fail("latest-alias workflow archive is missing", 66);
  const cacheDigest = digest(directory);
  const name = `ait-release-latest-alias-${release.id}`;
  const started = Date.parse(boundRun.run_started_at);
  const uploaded = Date.parse(boundArtifact.created_at);
  const runId = completed?.run_id;
  const artifactId = cache.document.artifact_id;

  if (plan.document.contract !== "ait.release.conductor-plan/v1" || plan.document.records_root !== recordsRoot ||
      !["version", "tag", "channel", "prior_version"].every(key => plan.document.release?.[key] === release[key]) ||
      state.document.contract !== "ait.release.conductor-state/v1" || state.document.plan_sha256 !== plan.sha256 ||
      !isDeepStrictEqual(state.document.release, plan.document.release) ||
      extraPlan || extraState || planned?.type !== "github_workflow" || planned.workflow !== workflow ||
      planned.repository !== release.repository || !isDeepStrictEqual(planned.bind?.outputs, [directory]) ||
      (editorialHead ? planned.head_sha !== editorialHead || planned.head_branch !== "main" ||
        planned.head_sha_path !== undefined || headFile.bytes.toString("utf8").trim() !== release.source_commit :
        reviewed ? planned.head_sha !== expectedHead || reviewed.source !== release.source_commit :
        planned.head_sha_path !== headFile.file || planned.head_sha !== undefined || expectedHead !== release.source_commit) ||
      completed?.status !== "complete" || completed.head_sha !== expectedHead ||
      !/^[0-9a-f]{40}$/.test(expectedHead ?? "") || !Number.isSafeInteger(runId) || runId <= 0 ||
      !Number.isSafeInteger(completed.run_attempt) || completed.run_attempt <= 0 ||
      !isDeepStrictEqual(completed.outputs, { [directory]: cacheDigest }) ||
      checkpoint.document.plan_sha256 !== plan.sha256 || !isDeepStrictEqual(checkpoint.document.action, completed) ||
      receipt.document.contract !== "ait.release.action-receipt/v1" || receipt.document.plan_sha256 !== plan.sha256 ||
      !isDeepStrictEqual(receipt.document.release, plan.document.release) ||
      receipt.document.bindings?.["{run_id}"] !== runId || receipt.document.bindings?.["{head_sha}"] !== expectedHead ||
      (atomic && !reviewed && receipt.document.bindings?.["{run_attempt}"] !== completed.run_attempt) ||
      receipt.document.outputs?.length !== 1 || receipt.document.outputs[0]?.path !== directory ||
      receipt.document.outputs[0]?.sha256 !== cacheDigest) {
    fail("release closeout must bind the completed latest-alias operation");
  }
  if (cache.document.repository !== release.repository || cache.document.workflow_run_id !== runId ||
      cache.document.artifact_name !== name || !Number.isSafeInteger(artifactId) || artifactId <= 0 ||
      boundRun.id !== runId || boundRun.run_attempt !== completed.run_attempt || boundRun.head_sha !== expectedHead ||
      boundRun.head_branch !== (planned.head_branch ?? "main") || boundRun.path !== `.github/workflows/${workflow}` ||
      boundRun.status !== "completed" || boundRun.conclusion !== "success" ||
      boundArtifact.id !== artifactId || boundArtifact.name !== name || boundArtifact.expired !== false ||
      boundArtifact.workflow_run?.id !== runId || boundArtifact.workflow_run?.head_sha !== expectedHead ||
      !Number.isFinite(started) || !Number.isFinite(uploaded) || uploaded < started ||
      !/^sha256:[0-9a-f]{64}$/.test(boundArtifact.digest ?? "") ||
      boundArtifact.digest !== `sha256:${hashFileBytes(createHash("sha256"), archive).digest("hex")}`) {
    fail("release closeout latest-alias workflow run or artifact differs");
  }
  const sameRelease = document => ["id", "version", "tag", "channel", "python_version", "source_commit"]
    .every(key => document.release?.[key] === release[key]);
  const tied = (record, expectedStatus) => record.document.contract === "ait.release.latest-alias/v1" &&
    record.document.status === expectedStatus && sameRelease(record.document) &&
    record.document.source_evidence?.endpoint_config_sha256 === endpoints.sha256 &&
    record.document.source_evidence?.operator_status_sha256 === status.sha256;
  if (typeof release.python_version !== "string" || !release.python_version ||
      !sameRelease(endpoints.document) || !sameRelease(status.document) ||
      !tied(apply, "promoted_and_read_back") || !tied(readback, "verified")) {
    fail("release closeout latest-alias evidence differs from the published release");
  }
  return [plan, state, checkpoint, receipt, run, artifact, apply, readback, ...(headFile ? [headFile] : [])];
}

function wingetDiscoveryEvidence(release, plan, state, editorialHead) {
  const id = "discover-winget";
  const workflow = "ait-release-winget-discovery.yml";
  const directory = path.join(recordsRoot, "winget-discovery-cache");
  const cache = readRecord("winget-discovery-cache/cache.json", "WinGet discovery cache");
  const run = readRecord("winget-discovery-cache/run.json", "WinGet discovery workflow run");
  const artifact = readRecord("winget-discovery-cache/artifact.json", "WinGet discovery artifact");
  const checkpoint = readRecord(`conductor-checkpoints/${id}.json`, "WinGet discovery checkpoint");
  const receipt = readRecord(`conductor-receipts/${id}.json`, "WinGet discovery binding receipt");
  const actions = document => document.phases.find(phase => phase.id === "closeout")?.actions?.filter(action => action.id === id) ?? [];
  const [planned, extraPlan] = actions(plan.document);
  const [completed, extraState] = actions(state.document);
  const archive = readEvidence("winget-discovery-cache/artifact.zip", "WinGet discovery workflow archive");
  const cacheDigest = digest(directory);
  const name = `ait-winget-discovery-${release.version}`;
  const { run_id: runId, run_attempt: attempt, head_sha: head } = completed ?? {};
  const uploaded = Date.parse(artifact.document.created_at);
  const started = Date.parse(run.document.run_started_at);
  if (extraPlan || extraState || planned?.type !== "github_workflow" || planned.workflow !== workflow ||
      planned.repository !== release.repository ||
      (editorialHead ? planned.head_sha !== editorialHead || planned.head_branch !== "main" || planned.head_sha_path !== undefined :
        planned.head_sha_path !== path.join(recordsRoot, "public-final/head.txt")) ||
      !isDeepStrictEqual(planned.bind?.outputs, [directory]) || completed?.status !== "complete" ||
      !Number.isSafeInteger(runId) || runId <= 0 || !Number.isSafeInteger(attempt) || attempt <= 0 ||
      head !== (editorialHead ?? release.source_commit) ||
      !isDeepStrictEqual(completed.outputs, { [directory]: cacheDigest }) ||
      checkpoint.document.plan_sha256 !== plan.sha256 || !isDeepStrictEqual(checkpoint.document.action, completed) ||
      receipt.document.contract !== "ait.release.action-receipt/v1" || receipt.document.plan_sha256 !== plan.sha256 ||
      !isDeepStrictEqual(receipt.document.release, plan.document.release) ||
      receipt.document.bindings?.["{run_id}"] !== runId || receipt.document.bindings?.["{run_attempt}"] !== attempt ||
      receipt.document.bindings?.["{head_sha}"] !== head ||
      receipt.document.outputs?.length !== 1 || receipt.document.outputs[0]?.path !== directory ||
      receipt.document.outputs[0]?.sha256 !== cacheDigest ||
      cache.document.contract !== "ait.release.artifact-cache/v1" || cache.document.status !== "complete" ||
      cache.document.repository !== release.repository || cache.document.workflow_run_id !== runId || cache.document.artifact_name !== name ||
      run.document.id !== runId || run.document.run_attempt !== attempt || run.document.head_sha !== head ||
      run.document.head_branch !== "main" || run.document.path !== `.github/workflows/${workflow}` ||
      run.document.event !== "workflow_dispatch" || run.document.status !== "completed" || run.document.conclusion !== "success" ||
      !Number.isSafeInteger(artifact.document.id) || artifact.document.id <= 0 || artifact.document.id !== cache.document.artifact_id ||
      artifact.document.name !== name || artifact.document.expired !== false || artifact.document.workflow_run?.id !== runId ||
      artifact.document.workflow_run?.head_sha !== head || !Number.isFinite(started) || !Number.isFinite(uploaded) || uploaded < started ||
      artifact.document.digest !== `sha256:${archive.sha256}`) {
    fail("release closeout WinGet discovery workflow run or artifact differs");
  }
  return [cache, run, artifact, checkpoint, receipt, archive];
}

const candidate = readRecord("candidate.json", "candidate record");
const web = await webDisposition(candidate);
const tag = readRecord("public-tag/receipt.json", "tag receipt");
const endpoints = readRecord("endpoints.json", "endpoint configuration");
const status = readRecord("operator-status.json", "endpoint status");
const winget = readRecord("winget-submission.json", "WinGet submission");
const wingetStatus = readRecord("winget-status.json", "WinGet merge status");
const discovery = readRecord("winget-discovery-cache/payload/winget-discovery.json", "WinGet discovery");
const installation = readRecord("winget-discovery-cache/payload/winget-installation.json", "WinGet public-source installation");
const latest = readRecord("latest-alias-cache/cache.json", "latest-alias cache");
const releaseId = candidate.document.release?.id;
const reviewedCloseout = web.evidence[0]?.document?.source?.reviewed_control;
const assemblyCloseout = web.evidence[0]?.document?.source?.assembly_recovery;
const atomicCloseout = web.evidence[0]?.document?.phases?.find(phase => phase.id === "clean_host_qualification")
  ?.actions?.find(action => action.id === "qualify-frozen-candidate")
  ?.bind?.outputs?.includes(path.join(recordsRoot, "aggregate-cache"));
if (reviewedCloseout || atomicCloseout) {
  const qualified = candidate.document.qualification;
  const published = endpoints.document.pre_tag_qualification;
  const artifactKeys = ["candidate_artifact_id", "aggregate_artifact_id"];
  const digestKeys = ["candidate_artifact_digest", "aggregate_artifact_digest"];
  const predecessor = assemblyCloseout?.qualificationPredecessor;
  if (predecessor !== undefined) {
    const prepublication = status.document.prepublication;
    if (qualified.candidate_workflow_run_id !== predecessor || published?.candidate_workflow_run_id !== predecessor ||
        prepublication?.candidate_workflow_run_id !== predecessor ||
        status.document.publication_workflow?.control_commit !== assemblyCloseout.qualificationControl ||
        status.document.release.endpoint_config_sha256 !== endpoints.sha256 ||
        ![...digestKeys, "aggregate_status_sha256"].every(key => prepublication[key] === qualified[key])) {
      fail("recovered release closeout must bind the original candidate and reviewed endpoint readback");
    }
  } else if ([qualified, published, status.document.prepublication].some(row => Object.hasOwn(row ?? {}, "candidate_workflow_run_id"))) {
    fail("retained candidate origin requires its reviewed qualification continuation");
  }
  if (tag.document.head_sha !== candidate.document.release.source_commit ||
      !artifactKeys.every(key => Number.isSafeInteger(qualified[key]) && qualified[key] > 0 && published?.[key] === qualified[key]) ||
      !digestKeys.every(key => /^sha256:[0-9a-f]{64}$/.test(qualified[key] ?? "") && published?.[key] === qualified[key]) ||
      !["workflow_run_id", "workflow_run_attempt", "workflow_control_commit"].every(key => published?.[key] === qualified[key])) {
    fail("reviewed release closeout must bind the exact tagged source and clean-host artifacts");
  }
}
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

const [major, minor, patch] = version.split(".").map(Number);
const currentEvidence = major > 1 || (major === 1 && (minor > 2 || (minor === 2 && patch >= 3)));
let aliasEvidence = [];
let discoveryEvidence = [];
if (currentEvidence) {
  const release = candidate.document.release;
  if (tag.document.contract !== "ait.release.public-source/v1" || release.tag !== `v${version}` ||
      !/^REL-FAM-[0-9A-F]{16}$/.test(release.id ?? "") || !/^[^/]+\/[^/]+$/.test(release.repository ?? "") ||
      !/^[0-9a-f]{40}$/.test(release.source_commit ?? "") || tag.document.head_sha !== release.source_commit) {
    fail("release closeout tagged source differs from the qualified candidate");
  }
  aliasEvidence = latestAliasEvidence(release, latest, endpoints, status, web.editorialHead);
  const [plan, state] = aliasEvidence;
  const cleanHost = plan.document.phases.find(phase => phase.id === "clean_host_qualification");
  const qualify = cleanHost?.actions?.find(action => action.id === "qualify-frozen-candidate");
  if (!plan.document.source?.reviewed_control &&
      qualify?.bind?.outputs?.includes(path.join(recordsRoot, "aggregate-cache"))) {
    discoveryEvidence = wingetDiscoveryEvidence(release, plan, state, web.editorialHead);
  }
}

for (const relative of ["conductor-plan.json", "conductor-state.json"]) {
  const file = path.join(recordsRoot, relative);
  if (existsSync(file) && /[A-Z]+T-[0-9]{4}\/C-[0-9]{2}/.test(readFileSync(file, "utf8"))) {
    fail(`release conductor exposes an internal Change reference: ${relative}`);
  }
}

const records = [candidate, ...web.evidence, tag, endpoints, status, winget, wingetStatus, discovery, installation, latest,
  ...aliasEvidence, ...discoveryEvidence];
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
  evidence: [...new Map(records.map(row => [row.relative, { path: row.relative, sha256: row.sha256 }])).values()],
  completed_at: new Date().toISOString(),
};
writeFileSync(output, `${JSON.stringify(closeout, null, 2)}\n`, { mode: 0o600, flag: "wx" });
process.stdout.write(`${closeout.release.tag}: ${closeout.status}\n`);
