import { createHash } from "node:crypto";
import { execFileSync } from "node:child_process";
import { existsSync, lstatSync, mkdirSync, readFileSync, realpathSync, writeFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { isDeepStrictEqual } from "node:util";
import { readHostedRun, verifyResultIdentity } from "./release_ci_result.mjs";
import { digest } from "./release_receipt_transaction.mjs";

const receiptsAction = "collect-component-receipts";
const receiptWorkflow = ".github/workflows/ait-release-component-receipts.yml";
const qualificationAction = "qualify-frozen-candidate";
const promotionAction = "run-protected-promotion";
const endpointAction = "publish-endpoints";
const aliasAction = "promote-latest-aliases";
export const reviewedWingetActions = ["qualify-winget-before-review", "discover-winget"];
const publicControls = [
  ".github/workflows/ait-release-protected-promotion.yml",
  "ci/release_candidate_promote.sh",
  "ci/release_endpoint_publication.sh",
  "ci/release_operator.sh",
  "ci/release_protected_promotion.sh",
  "ci/release_protected_promotion_test.sh",
];
const qualificationRepairs = [
  "ci/release_clean_host.mjs",
  "ci/release_clean_host_phase.mjs",
  "ci/release_core_installed_cases.mjs",
];
const readmes = ["README.md", "README_CN.md", "README_ZH.md"];
const sha = file => createHash("sha256").update(readFileSync(file)).digest("hex");
const assert = (ok, message) => { if (!ok) throw new Error(message); };
const commit = value => /^[0-9a-f]{40}$/.test(value ?? "");
const positive = value => Number.isSafeInteger(value) && value > 0;

const json = file => {
  const stat = lstatSync(file);
  assert(stat.isFile() && !stat.isSymbolicLink(), `release recovery input must be a regular file: ${file}`);
  return JSON.parse(readFileSync(file, "utf8"));
};

function git(root, ...args) {
  return execFileSync("git", ["-C", root, ...args], { encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] });
}

function verifyReviewedTree(root, source, readmeHead, controlHead) {
  assert([source, readmeHead, controlHead].every(commit) && source !== controlHead, "reviewed Git identities are incomplete");
  const changes = (base, head) => git(root, "diff", "--no-renames", "--name-only", "-z", base, head).split("\0").filter(Boolean);
  const directParent = (head, parent) => git(root, "rev-list", "--parents", "-n", "1", head).trim() === `${head} ${parent}`;
  if (readmeHead !== source) {
    const paths = changes(source, readmeHead);
    assert(directParent(readmeHead, source) && paths.length && paths.every(file => readmes.includes(file)),
      "the reviewed README commit must be a documentation-only direct child of the admitted product");
  }
  assert(directParent(controlHead, readmeHead) && isDeepStrictEqual(changes(readmeHead, controlHead), [receiptWorkflow]),
    "the reviewed workflow commit must change only the retained receipt upload");
  const before = git(root, "show", `${source}:${receiptWorkflow}`);
  const upload = /(^          name: ait-release-retained-receipts\n          path: retained-receipts\n          if-no-files-found: error\n)/gm;
  assert([...before.matchAll(upload)].length === 1, "the admitted product has no unique retained receipt upload");
  const expected = before.replace(upload, "$1          include-hidden-files: true\n");
  assert(git(root, "show", `${controlHead}:${receiptWorkflow}`) === expected &&
    git(root, "ls-tree", source, "--", receiptWorkflow).slice(0, 6) === git(root, "ls-tree", controlHead, "--", receiptWorkflow).slice(0, 6),
    "the successor workflow does not match the exact reviewed retained upload repair");

}

function verifyOriginHead(root, head) {
  assert(git(root, "ls-remote", "--exit-code", "origin", "refs/heads/main").trim() === `${head}\trefs/heads/main`,
    "origin main does not name the exact reviewed workflow commit");
}

function successorRoot(originalRoot, run, attempt, stage = "d") {
  assert(path.isAbsolute(originalRoot ?? "") && realpathSync(originalRoot) === originalRoot &&
    positive(run) && positive(attempt), "the original Gate D operation identity is invalid");
  // One successor per failed attempt, even if another workflow head is proposed.
  return path.join(path.dirname(originalRoot), `successor-${stage}-${run}-${attempt}`);
}

function verifySuccessorDirectory(root) {
  assert(lstatSync(root).isDirectory() && realpathSync(root) === root,
    "the Gate D successor operation requires its canonical directory");
}

function verifySourceCheckRepair(root, source, readmeHead, priorHead, controlHead) {
  assert(commit(controlHead), "the reviewed Gate D workflow head is invalid");
  verifyReviewedTree(root, source, readmeHead, priorHead);
  const nativeRoot = fileURLToPath(new URL("../", import.meta.url));
  const sourceFile = path.join(nativeRoot, receiptWorkflow);
  const marker = "permissions:\n  contents: read\n\nconcurrency:";
  const rendered = readFileSync(sourceFile, "utf8").replace(marker,
    "permissions:\n  contents: read\n\ndefaults:\n  run:\n    working-directory: source/ait-core\n\nconcurrency:");
  const changed = git(root, "diff", "--no-renames", "--name-only", "-z", priorHead, controlHead).split("\0").filter(Boolean);
  assert(git(root, "rev-list", "--parents", "-n", "1", controlHead).trim() === `${controlHead} ${priorHead}` &&
    isDeepStrictEqual(changed, [receiptWorkflow]) && git(root, "show", `${controlHead}:${receiptWorkflow}`) === rendered &&
    git(root, "ls-tree", priorHead, "--", receiptWorkflow).slice(0, 6) === git(root, "ls-tree", controlHead, "--", receiptWorkflow).slice(0, 6),
    "the Gate D control must be the exact reviewed source-check workflow and have no unrelated changes");
  return sourceFile;
}

function failedSuccessor(root, prepared, reviewer) {
  const planPath = path.join(root, "conductor-plan.json");
  const statePath = path.join(root, "conductor-state.json");
  const plan = json(planPath);
  verifyReviewedControlLocation(plan, planPath, statePath);
  const state = json(statePath);
  const action = plan.phases[0]?.actions[0];
  const current = state.phases[0]?.actions[0];
  const handoff = state.ci_result_handoffs?.[receiptsAction];
  const dispatch = handoff?.dispatch;
  const delivery = handoff?.result_handoff?.deliveries?.[
    `${action?.repository}/${action?.workflow}/${action?.head_sha}/${current?.run_id}/${current?.run_attempt}`];
  const result = delivery?.result;
  assert(plan.source?.reviewed_control?.source === prepared.release.source_commit && action?.id === receiptsAction &&
    current?.id === receiptsAction && current.head_sha === action.head_sha && positive(current.run_id) && current.run_attempt === 1 &&
    state.plan_sha256 === sha(planPath) && state.ci_result_owner?.reviewer_session === reviewer &&
    Object.entries(plan.source.control_files).every(([file, hash]) => sha(file) === hash) &&
    dispatch?.phase === "bound" && dispatch.run_id === current.run_id && dispatch.attempt === current.run_attempt &&
    dispatch.identity?.head_sha === current.head_sha && dispatch.identity?.reviewer_session === reviewer &&
    dispatch.identity?.record_sha256 === sha(path.join(plan.source.reviewed_control.original_records_root, "prepare.json")) &&
    delivery?.status === "delivered" && delivery.reviewer_session === reviewer && result?.status === "completed" &&
    result.conclusion === "failure" && result.head_sha === current.head_sha && result.run_id === current.run_id && result.attempt === current.run_attempt,
    "Gate D requires its previously dispatched attempt and the original supervisor's delivered terminal failure");
  const live = readHostedRun(action, current.run_id, current.head_sha, current.run_attempt);
  assert(live.status === "completed" && live.conclusion === "failure", "the reviewed prior Gate D attempt is no longer a verified failure");
  return { plan: planPath, root, head: current.head_sha, run: current.run_id, attempt: current.run_attempt };
}

function verifyNextControl(root, dHead, controlHead, nativeRoot, failedQualification) {
  assert(commit(dHead) && commit(controlHead), "the reviewed control identities are invalid");
  const changedPaths = (from, to) => git(root, "diff", "--no-renames", "--name-only", "-z", from, to).split("\0").filter(Boolean);
  const verifyHistory = (from, to, allowed) => {
    const history = git(root, "rev-list", "--parents", `${from}..${to}`).trim().split("\n");
    assert(history.every((entry, index) => {
      const [head, parent, merge] = entry.split(" ");
      return commit(head) && !merge && parent === (history[index + 1]?.split(" ")[0] ?? from) &&
        changedPaths(parent, head).every(file => allowed.includes(file));
    }), "the approved hosted controls must descend linearly through only the reviewed release controls");
    return changedPaths(from, to);
  };
  const priorHead = failedQualification?.head ?? controlHead;
  assert(verifyHistory(dHead, priorHead, publicControls).includes("ci/release_operator.sh"),
    "the next control head must carry the reviewed operator and only approved hosted controls");
  if (failedQualification) {
    assert(isDeepStrictEqual(verifyHistory(priorHead, controlHead, qualificationRepairs).sort(), qualificationRepairs),
      "the next Gate E control must carry all reviewed qualification repairs");
  }
  for (const file of [...publicControls, ...(failedQualification ? qualificationRepairs : [])]) {
    const expected = path.join(nativeRoot, file);
    const gitMode = lstatSync(expected).mode & 0o100 ? "100755" : "100644";
    assert(git(root, "ls-tree", controlHead, "--", file).slice(0, 6) === gitMode &&
      git(root, "show", `${controlHead}:${file}`) === readFileSync(expected, "utf8"),
    `the public control differs from the reviewed Native control: ${file}`);
  }
}

function verifyBoundControlFiles(plan, historicalNativeRoot) {
  const selected = plan.source.reviewed_control;
  let inventory;
  for (const [file, hash] of Object.entries(plan.source.control_files)) {
    if (existsSync(file) && sha(file) === hash) continue;
    // An already dispatched failed attempt can outlive the Native checkout's
    // control bytes. Its pinned Native commit still authenticates those bytes.
    assert(historicalNativeRoot && /^CMT-[0-9A-F]{12}$/.test(selected.native_commit ?? "") &&
      file.startsWith(selected.native_root + path.sep), "the reviewed successor control inputs drifted");
    if (!inventory) {
      const prior = JSON.parse(execFileSync("ait", ["commit", "show", selected.native_commit, "--files"],
        { cwd: historicalNativeRoot, encoding: "utf8", maxBuffer: 16 * 1024 * 1024 }));
      assert(prior.outcome === "ok" && prior.data?.commit_id === selected.native_commit && Array.isArray(prior.data.files),
        "the original Gate E Native control inventory is unavailable");
      inventory = new Map(prior.data.files.map(row => [row.path, row.sha256]));
    }
    assert(inventory.get(path.relative(selected.native_root, file)) === hash, "the reviewed successor control inputs drifted");
  }
}

function boundAction(planPath, statePath, id, historicalNativeRoot) {
  const plan = json(planPath);
  const selected = plan.source?.reviewed_control;
  assert(selected, "the binding requires a reviewed successor plan");
  verifyReviewedControlLocation(plan, planPath, statePath);
  verifyBoundControlFiles(plan, historicalNativeRoot);
  const state = json(statePath);
  const action = plan.phases.flatMap(phase => phase.actions).find(row => row.id === id);
  const row = state.phases.flatMap(phase => phase.actions).find(item => item.id === id);
  const dispatch = state.ci_result_handoffs?.[id]?.dispatch;
  assert(state.plan_sha256 === sha(planPath) && state.ci_result_owner?.reviewer_session === selected.reviewer_session &&
    action?.head_sha === selected.head && row?.head_sha === selected.head && row.run_attempt === 1 && positive(row.run_id),
    "the selected workflow has no unambiguous attempt in the reviewed successor");
  if (!reviewedWingetActions.includes(id)) {
    assert(dispatch?.phase === "bound" && dispatch.run_id === row.run_id && dispatch.attempt === row.run_attempt &&
      dispatch.identity?.head_sha === row.head_sha && dispatch.identity?.record_sha256 === sha(dispatch.identity.record),
    "the selected workflow does not bind its original dispatch acknowledgement");
  }
  return { plan, selected, action, row, dispatch, handoff: state.ci_result_handoffs?.[id]?.result_handoff };
}

function failedQualification(root, receipt, source, reviewer, historicalNativeRoot) {
  const planPath = path.join(root, "conductor-plan.json");
  const statePath = path.join(root, "conductor-state.json");
  const { selected, action, row, dispatch, handoff } = boundAction(planPath, statePath, qualificationAction, historicalNativeRoot);
  const delivery = handoff?.deliveries?.[`${action.repository}/${action.workflow}/${row.head_sha}/${row.run_id}/${row.run_attempt}`];
  const result = delivery?.result;
  assert(!selected.failed_qualification && selected.source === source && selected.reviewer_session === reviewer &&
    isDeepStrictEqual(selected.receipts, receipt) && action.workflow === "ait-release-pre-tag-qualification.yml" &&
    dispatch.identity.repository === action.repository && dispatch.identity.workflow === action.workflow &&
    dispatch.identity.reviewer_session === reviewer && dispatch.identity.record === receipt.record &&
    dispatch.identity.selector === "pre_tag_qualification_dispatch" && handoff?.reviewer_session === reviewer &&
    row.status === "dispatched" && delivery?.status === "delivered" && delivery.reviewer_session === reviewer &&
    result?.status === "completed" && result.conclusion === "failure" && result.repository === action.repository &&
    result.workflow === action.workflow && result.head_sha === row.head_sha && result.run_id === row.run_id && result.attempt === row.run_attempt,
  "Gate E requires the original dispatch and the original supervisor's delivered terminal failure");
  const endpoint = `repos/${action.repository}/actions/runs/${row.run_id}/attempts/${row.run_attempt}`;
  const run = JSON.parse(execFileSync("gh", ["api", endpoint], { cwd: action.cwd, encoding: "utf8" }));
  verifyResultIdentity(action, row.run_id, row.head_sha, run, row.run_attempt);
  assert(run.status === "completed" && run.conclusion === "failure", "the original Gate E attempt is not a verified failure");
  return { plan: planPath, state: statePath, head: row.head_sha, run: row.run_id, attempt: row.run_attempt };
}

function requireHostedSuccess({ action, row }) {
  const run = readHostedRun(action, row.run_id, row.head_sha, row.run_attempt);
  assert(run.status === "completed" && run.conclusion === "success", "the original reviewed workflow attempt has not passed");
  return run;
}

function fetchArtifact(action, id, receiptDigest, run, name) {
  assert(positive(id), "the qualified artifact identifier is invalid");
  const record = JSON.parse(execFileSync("gh", ["api", `repos/${action.repository}/actions/artifacts/${id}`],
    { cwd: action.cwd, encoding: "utf8" }));
  assert(/^sha256:[0-9a-f]{64}$/.test(receiptDigest ?? "") && record.id === id && record.digest === receiptDigest &&
    record.workflow_run?.id === run && record.expired === false && record.name === name,
  "the reviewed artifact identity does not match the original workflow receipt");
  return record;
}

function verifyReceipts(record, d, prepareFile) {
  const prepared = json(prepareFile);
  const dossier = record.source_dossier;
  assert(record.contract === "ait.release.operator.receipt-binding/v2" && record.status === "ready_for_pre_tag_qualification" &&
    record.release?.source_commit === d.selected.source && record.release?.version === prepared.release?.version &&
    record.release?.coordinator_commit === prepared.release?.coordinator_commit && !Object.hasOwn(record.release, "coordinator_snapshot") &&
    dossier?.workflow_control_commit === d.row.head_sha && dossier.workflow_run_id === d.row.run_id &&
    dossier.workflow_run_attempt === d.row.run_attempt && isDeepStrictEqual(record.pre_rc_admission, prepared.pre_rc_admission),
    "Gate E must bind the successful reviewed Gate D dossier, the admitted product and the original Q");
  const run = requireHostedSuccess(d);
  const artifact = fetchArtifact(d.action, dossier.artifact_id, dossier.artifact_digest, run.id, `ait-family-dossier-${record.release.id}`);
  return { run, artifact };
}

function compilePostReceipts({ original, originalPath, originalRoot, recordsRoot, specPath, recipePath,
  planPath, prepareFile, admissionFile, qFile, publicRoot, source, controlHead, readmeHead, reviewer }) {
  const first = boundAction(path.join(recordsRoot, "conductor-plan.json"), path.join(recordsRoot, "conductor-state.json"), receiptsAction);
  const laterRoot = successorRoot(originalRoot, first.row.run_id, first.row.run_attempt);
  const laterPlan = path.join(laterRoot, "conductor-plan.json");
  if (existsSync(laterPlan)) failedSuccessor(recordsRoot, json(prepareFile), reviewer);
  const dRoot = existsSync(laterPlan) ? laterRoot : recordsRoot;
  const dPlan = path.join(dRoot, "conductor-plan.json");
  const dState = path.join(dRoot, "conductor-state.json");
  const d = dRoot === recordsRoot ? first : boundAction(dPlan, dState, receiptsAction);
  assert(!d.selected.receipts && d.selected.source === source && d.selected.readme_head === readmeHead &&
    d.selected.reviewer_session === reviewer && d.action.cwd === publicRoot && d.dispatch.identity.record === prepareFile,
    "the reviewed Gate D result does not belong to the original release operation");
  const receiptsFile = path.join(dRoot, "receipts.json");
  verifyReceipts(json(receiptsFile), d, prepareFile);
  const receipts = { plan: dPlan, state: dState, record: receiptsFile, run: d.row.run_id, attempt: d.row.run_attempt, head: d.row.head_sha };
  const dispatcher = fileURLToPath(new URL("./release_workflow_dispatch.mjs", import.meta.url));
  const nativeRoot = path.dirname(path.dirname(dispatcher));
  const authorizationRoot = realpathSync(json(specPath).values.native_root);
  const firstERoot = successorRoot(originalRoot, receipts.run, receipts.attempt, "e");
  const predecessor = planPath === path.join(firstERoot, "conductor-plan.json") ? null :
    failedQualification(firstERoot, receipts, source, reviewer, authorizationRoot);
  const root = predecessor ? successorRoot(originalRoot, predecessor.run, predecessor.attempt, "e") : firstERoot;
  assert(planPath === path.join(root, "conductor-plan.json"), `use the canonical Gate E successor plan: ${path.join(root, "conductor-plan.json")}`);
  const native = JSON.parse(execFileSync("ait", ["status"], { cwd: authorizationRoot, encoding: "utf8" }));
  assert(native.outcome === "ok" && native.data?.current_branch === "main" && native.data.workspace_dirty === false &&
    /^CMT-[0-9A-F]{12}$/.test(native.data.head_commit_id ?? ""), "the Native release authority must be clean canonical main");
  verifyBoundDTree(d);
  verifyNextControl(publicRoot, d.row.head_sha, controlHead, nativeRoot, predecessor);
  const relocate = value => value.startsWith(originalRoot + path.sep) ? path.join(root, path.relative(originalRoot, value)) :
    value.startsWith(path.join(authorizationRoot, "ci") + path.sep) ? path.join(nativeRoot, "ci", path.basename(value)) : value;
  const previousAction = id => original.phases.flatMap(phase => phase.actions).find(row => row.id === id);
  const action = (id, record, selector, workflow, output, statusRecord) => {
    const previous = previousAction(id);
    assert(previous?.workflow === workflow && previous.repository === d.action.repository && previous.bind,
      `the original release operation lacks the ${id} workflow action`);
    const args = previous.bind.argv.map((value, index) => index === 0 ? path.join(nativeRoot, "ci", path.basename(value)) :
      value === path.join(originalRoot, "receipts.json") ? receiptsFile :
      value.startsWith(originalRoot + path.sep) ? path.join(root, path.relative(originalRoot, value)) : value);
    const outputs = [path.join(root, output)];
    if (id === qualificationAction) {
      const candidateCache = path.join(root, "candidate-cache"), aggregateCache = path.join(root, "aggregate-cache");
      args.push("--candidate-root", candidateCache, "--aggregate-root", aggregateCache);
      outputs.push(candidateCache, aggregateCache);
    }
    return {
      id, type: "github_workflow", cwd: publicRoot, repository: previous.repository, workflow,
      head_sha: controlHead, head_branch: "main",
      dispatch_argv: ["node", dispatcher, "--record", record, "--selector", selector,
        ...(statusRecord ? ["--status-record", statusRecord] : [])],
      bind: { cwd: publicRoot, argv: args, outputs },
      ...(previous.approve_environments ? { approve_environments: previous.approve_environments } : {}),
    };
  };
  const wingetAction = id => {
    const previous = previousAction(id);
    assert(previous?.type === "github_workflow" && previous.repository === d.action.repository && previous.bind,
      `the original release operation lacks its ${id} action`);
    const dispatch = previous.dispatch_argv.map(relocate);
    if (id === "discover-winget") {
      const ref = dispatch.indexOf("--ref");
      assert(ref >= 0 && dispatch[ref + 1] === "{head_sha}", "the existing WinGet discovery branch binding differs");
      dispatch[ref + 1] = "main";
    }
    return {
      id, type: "github_workflow", cwd: publicRoot, repository: previous.repository, workflow: previous.workflow,
      head_sha: controlHead, head_branch: "main", dispatch_argv: dispatch,
      ...(previous.bindings ? { bindings: Object.fromEntries(Object.entries(previous.bindings).map(([key, binding]) =>
        [key, { ...binding, path: relocate(binding.path) }])) } : {}),
      bind: { cwd: publicRoot, argv: previous.bind.argv.map(relocate), outputs: previous.bind.outputs.map(relocate) },
    };
  };
  const controls = [specPath, recipePath, originalPath, prepareFile, admissionFile, qFile, dPlan, receiptsFile,
    ...["accepted-input.json", "preparation-state.json", "public-final/head.txt"].map(file => path.join(originalRoot, file)),
    ...publicControls.map(file => path.join(nativeRoot, file)),
    ...["release_ci_result.mjs", "release_conductor.mjs", "release_operation_owner.mjs", "release_reviewed_control.mjs",
      "release_workflow_dispatch.mjs", "release_receipt_transaction.mjs", "release_public_source.sh", "release_stable_prepare.mjs",
      "release_web_applicability.mjs", "release_product_acceptance.mjs", "release_closeout.mjs", "release_artifact_cache.sh",
      "release_winget_submit.mjs", "release_winget_pre_review_verify.mjs"].map(file => path.join(nativeRoot, "ci", file))];
  if (predecessor) controls.push(predecessor.plan, predecessor.state, ...qualificationRepairs.map(file => path.join(nativeRoot, file)));
  const plan = {
    contract: "ait.release.conductor-plan/v1", records_root: root, release: original.release, web_admission: original.web_admission,
    source: {
      spec_sha256: sha(specPath), recipe_sha256: sha(recipePath), recipe_path: recipePath,
      preparation_sha256: sha(path.join(originalRoot, "preparation-state.json")),
      control_files: Object.fromEntries(controls.map(file => [file, sha(file)])),
      reviewed_control: { ...d.selected, head: controlHead, native_root: nativeRoot, native_commit: native.data.head_commit_id,
        receipts, ...(predecessor ? { failed_qualification: predecessor } : {}) },
    },
    phases: [
      { id: "clean_host_qualification", actions: [action(qualificationAction, receiptsFile, "pre_tag_qualification_dispatch",
        "ait-release-pre-tag-qualification.yml", "candidate.json")] },
      { id: "web_admission", actions: [] },
      { id: "protected_promotion", actions: [action(promotionAction, path.join(root, "tag-binding.json"), "protected_dispatch",
        "ait-release-protected-promotion.yml", "endpoints.json")] },
      { id: "endpoint_publication", actions: [action(endpointAction, path.join(root, "endpoints.json"), "endpoint_publication",
        "pypi-publish.yml", "operator-status.json")] },
      { id: "winget_submission", actions: [wingetAction("qualify-winget-before-review")] },
      { id: "latest_alias", actions: [action(aliasAction, path.join(root, "endpoints.json"), "latest_alias",
        "ait-release-latest-alias.yml", "latest-alias-cache", path.join(root, "operator-status.json"))] },
      { id: "closeout", actions: [wingetAction("discover-winget")] },
    ],
  };
  try { mkdirSync(root, { mode: 0o700 }); }
  catch (error) { if (error.code !== "EEXIST") throw error; }
  verifySuccessorDirectory(root);
  writeFileSync(planPath, JSON.stringify(plan, null, 2) + "\n", { mode: 0o600, flag: "wx" });
}

function verifyBoundDTree(d) {
  const selected = d.selected;
  if (selected.failed_successor) {
    verifySourceCheckRepair(d.action.cwd, selected.source, selected.readme_head, selected.failed_successor.head, selected.head);
    return;
  }
  verifyReviewedTree(d.action.cwd, selected.source, selected.readme_head, selected.head);
}

export function verifyReviewedWingetDispatch(plan, action, owner) {
  const selected = plan.source?.reviewed_control;
  assert(selected?.receipts && reviewedWingetActions.includes(action.id) && owner.reviewer_session === selected.reviewer_session &&
    action.head_sha === selected.head && action.head_branch === "main", "WinGet must retain the supervised reviewed release control");
  verifyNextControl(action.cwd, selected.receipts.head, selected.head, selected.native_root, selected.failed_qualification);
  verifyOriginHead(action.cwd, selected.head);
  const candidate = json(path.join(plan.records_root, "candidate.json"));
  assert(candidate.release?.source_commit === selected.source && candidate.release?.version === plan.release.version &&
    candidate.qualification?.workflow_control_commit === selected.head, "WinGet must retain the qualified product");
  if (action.id === "discover-winget") {
    const submissionPath = path.join(plan.records_root, "winget-submission.json");
    const status = json(path.join(plan.records_root, "winget-status.json"));
    assert(status.contract === "ait.release.winget-status/v1" && status.status === "merged" &&
      status.version === plan.release.version && status.submission_sha256 === sha(submissionPath),
    "WinGet discovery requires the original merged submission");
  }
}

function verifyPostReceiptsDispatch(plan, state, action, current, record, owner) {
  const selected = plan.source.reviewed_control;
  assert(owner.reviewer_session === selected.reviewer_session && action.head_sha === selected.head &&
    action.head_branch === "main" && record.release?.source_commit === selected.source,
    "the successor must retain the exact product, reviewed workflow head and result owner");
  if (current.run_id || state.ci_result_handoffs?.[action.id]?.dispatch) return;
  const receipt = selected.receipts;
  const d = boundAction(receipt.plan, receipt.state, receiptsAction);
  const prepare = path.join(selected.original_records_root, "prepare.json");
  assert(d.row.run_id === receipt.run && d.row.run_attempt === receipt.attempt && d.row.head_sha === receipt.head &&
    d.selected.source === selected.source && d.selected.reviewer_session === selected.reviewer_session,
    "the reviewed Gate D binding drifted before release continuation");
  verifyBoundDTree(d);
  verifyNextControl(action.cwd, receipt.head, selected.head, selected.native_root, selected.failed_qualification);
  verifyOriginHead(action.cwd, selected.head);
  if (action.id === qualificationAction) {
    verifyReceipts(record, d, prepare);
    if (selected.failed_qualification) {
      const firstERoot = successorRoot(selected.original_records_root, receipt.run, receipt.attempt, "e");
      const { values } = json(path.join(selected.original_records_root, "release-spec.json"));
      const prior = failedQualification(firstERoot, receipt, selected.source, selected.reviewer_session, realpathSync(values.native_root));
      assert(isDeepStrictEqual(prior, selected.failed_qualification), "the failed Gate E predecessor binding drifted");
    }
    return;
  }
  const candidate = json(path.join(plan.records_root, "candidate.json"));
  if (action.id === endpointAction || action.id === aliasAction) {
    const completed = (phase, file) => {
      const row = state.phases.find(item => item.id === phase)?.actions[0];
      assert(row?.status === "complete", `the reviewed ${phase} result must be bound first`);
      const checkpoint = json(path.join(plan.records_root, "conductor-checkpoints", `${row.id}.json`));
      assert(row.head_sha === selected.head && row.outputs?.[file] === digest(file) &&
        checkpoint.plan_sha256 === state.plan_sha256 && isDeepStrictEqual(checkpoint.action, row), `the completed ${phase} binding drifted`);
      return row;
    };
    const protectedRun = completed("protected_promotion", path.join(plan.records_root, "endpoints.json"));
    assert(record.protected_authorization?.workflow_run_id === protectedRun.run_id &&
      record.protected_authorization?.workflow_run_attempt === protectedRun.run_attempt &&
      record.protected_authorization?.workflow_control_commit === protectedRun.head_sha &&
      isDeepStrictEqual(record.pre_tag_qualification, candidate.qualification),
    "endpoint publication must retain the protected run and qualified candidate");
    if (action.id === aliasAction) {
      completed("endpoint_publication", path.join(plan.records_root, "operator-status.json"));
      completed("winget_submission", path.join(plan.records_root, "winget-pre-review.json"));
      const spec = json(path.join(selected.original_records_root, "release-spec.json"));
      execFileSync(process.execPath, [path.join(selected.native_root, "ci/release_winget_submit.mjs"), "probe",
        "--version", plan.release.version, "--manifests", path.join(plan.records_root, "candidate-cache/payload"),
        "--output", path.join(plan.records_root, "winget-submission.json"), "--release-repository", action.repository,
        "--fork", spec.values.winget_fork, "--upstream", "microsoft/winget-pkgs"], { cwd: action.cwd });
    }
    return;
  }
  const e = state.phases.find(phase => phase.id === "clean_host_qualification")?.actions[0];
  const tag = record.release?.tag;
  assert(action.id === promotionAction && record.contract === "ait.release.operator.tag-binding/v1" &&
    record.status === "ready_for_protected_authorization" && record.tag?.verified === true &&
    isDeepStrictEqual(record.release, candidate.release) && isDeepStrictEqual(record.qualification, candidate.qualification) &&
    isDeepStrictEqual(record.source_dossier, candidate.source_dossier) && e?.status === "complete" &&
    e.head_sha === selected.head && candidate.qualification.workflow_run_id === e.run_id &&
    candidate.qualification.workflow_run_attempt === e.run_attempt &&
    git(action.cwd, "ls-remote", "origin", `refs/tags/${tag}^{}`).trim() === `${selected.source}\trefs/tags/${tag}^{}`,
    "protected promotion requires the exact qualified product tag and reviewed clean-host attempt");
}

export function compileReviewedControlSuccessor({ specPath, recipePath, planPath, controlHead, readmeHead }) {
  const spec = json(specPath);
  const originalRoot = realpathSync(spec.records_root);
  const originalPath = path.join(originalRoot, "conductor-plan.json");
  const original = json(originalPath);
  const state = json(path.join(originalRoot, "conductor-state.json"));
  assert(spec.contract === "ait.release.conductor-spec/v1" && original.contract === "ait.release.conductor-plan/v1" &&
    original.records_root === originalRoot && original.release.version === "1.2.2" &&
    original.web_admission === "owner-deferred" && state.plan_sha256 === sha(originalPath) &&
    original.source.spec_sha256 === sha(specPath) && original.source.recipe_sha256 === sha(recipePath),
    "the original reviewed release operation differs");
  const byAction = id => original.phases.flatMap(phase => phase.actions).find(action => action.id === id);
  const oldD = byAction(receiptsAction);
  assert(oldD?.workflow === "ait-release-component-receipts.yml" && oldD.repository === "weita2026/ait-native",
    "the original operation lacks its exact Gate D action");
  const publicRoot = realpathSync(oldD.cwd);
  const prepareFile = path.join(originalRoot, "prepare.json");
  const admissionFile = path.join(originalRoot, "pre-tag-admission.json");
  const qFile = path.join(originalRoot, "pre-rc-qualification.json");
  const prepared = json(prepareFile);
  const admission = json(admissionFile);
  const q = json(qFile);
  const source = prepared.release?.source_commit;
  const oldDispatch = state.ci_result_handoffs?.[receiptsAction]?.dispatch;
  const reviewer = state.ci_result_owner?.reviewer_session;
  const completedQ = state.phases.flatMap(phase => phase.actions).find(action => action.id === "qualify-public-source");
  assert(commit(source) && git(publicRoot, "rev-parse", "HEAD").trim() === source &&
    git(publicRoot, "status", "--porcelain", "--untracked-files=all") === "" &&
    readFileSync(oldD.head_sha_path, "utf8").trim() === source &&
    prepared.contract === "ait.release.operator.prepare/v3" && prepared.status === "ready_for_component_receipts" &&
    admission.contract === "ait.release.operator.pre-tag-admission/v1" && admission.status === "ready_for_component_receipts" &&
    admission.release?.source_commit === source && prepared.pre_rc_admission?.admission_sha256 === sha(admissionFile) &&
    Buffer.from(prepared.receipt_dispatch?.inputs?.pre_tag_admission_b64 ?? "", "base64").equals(readFileSync(admissionFile)) &&
    prepared.receipt_dispatch?.inputs?.source_commit === source && prepared.receipt_dispatch?.ref === "main" &&
    prepared.receipt_dispatch?.workflow === oldD.workflow, "the prepared Gate D input does not bind the admitted product");
  assert(q.contract === "ait.release.operator.qualification-binding/v1" && q.status === "qualified_for_version_only_release" &&
    completedQ?.status === "complete" && completedQ.outputs?.[qFile] === digest(qFile) &&
    admission.qualification?.binding_sha256 === sha(qFile) && q.source?.git_commit === admission.qualification?.source_commit &&
    q.workflow?.run_id === admission.qualification?.workflow_run_id && q.workflow?.run_attempt === admission.qualification?.workflow_run_attempt &&
    q.workflow?.artifact_id === admission.qualification?.artifact_id && q.workflow?.artifact_digest === admission.qualification?.artifact_digest,
    "the successor requires the original successful Q binding");
  assert(oldDispatch?.phase === "bound" && positive(oldDispatch.run_id) && positive(oldDispatch.attempt) &&
    oldDispatch.identity?.head_sha === source && oldDispatch.identity?.record_sha256 === sha(prepareFile) &&
    typeof reviewer === "string", "the original Gate D run and supervisor must be bound");
  const firstRoot = successorRoot(originalRoot, oldDispatch.run_id, oldDispatch.attempt);
  const firstPath = path.join(firstRoot, "conductor-plan.json");
  if (path.basename(path.dirname(planPath)).startsWith("successor-e-")) {
    return compilePostReceipts({ original, originalPath, originalRoot, recordsRoot: firstRoot, specPath, recipePath,
      planPath, prepareFile, admissionFile, qFile, publicRoot, source, controlHead, readmeHead, reviewer });
  }
  const prior = planPath !== firstPath && /^successor-d-[1-9][0-9]*-[1-9][0-9]*$/.test(path.basename(path.dirname(planPath))) ?
    failedSuccessor(firstRoot, prepared, reviewer) : null;
  const recordsRoot = prior ? successorRoot(originalRoot, prior.run, prior.attempt) : firstRoot;
  assert(planPath === path.join(recordsRoot, "conductor-plan.json"),
    `use the canonical Gate D successor plan: ${path.join(recordsRoot, "conductor-plan.json")}`);
  const dispatcher = fileURLToPath(new URL("./release_workflow_dispatch.mjs", import.meta.url));
  const sourceWorkflow = prior ? verifySourceCheckRepair(publicRoot, source, readmeHead, prior.head, controlHead) : null;
  if (!prior) verifyReviewedTree(publicRoot, source, readmeHead, controlHead);
  const oldRun = readHostedRun(oldD, oldDispatch.run_id, source, oldDispatch.attempt);
  assert(oldRun.status === "completed" && oldRun.conclusion === "failure", "the original Gate D attempt is not a verified failure");
  try { mkdirSync(recordsRoot, { mode: 0o700 }); }
  catch (error) { if (error.code !== "EEXIST") throw error; }
  verifySuccessorDirectory(recordsRoot);

  const controls = [specPath, recipePath, originalPath, prepareFile, admissionFile, qFile, oldD.head_sha_path, dispatcher];
  if (prior) controls.push(prior.plan, sourceWorkflow);
  for (const name of ["release_ci_result.mjs", "release_operation_owner.mjs", "release_reviewed_control.mjs", "release_receipt_transaction.mjs"]) {
    controls.push(path.join(path.dirname(dispatcher), name));
  }
  const plan = {
    contract: "ait.release.conductor-plan/v1", records_root: recordsRoot, release: original.release, web_admission: original.web_admission,
    source: {
      spec_sha256: sha(specPath), recipe_sha256: sha(recipePath),
      control_files: Object.fromEntries(controls.map(file => [file, sha(file)])),
      reviewed_control: { source, readme_head: readmeHead, head: controlHead, original_records_root: originalRoot,
        original_run: oldDispatch.run_id, original_attempt: oldDispatch.attempt, reviewer_session: reviewer,
        ...(prior ? { failed_successor: prior } : {}) },
    },
    phases: [{ id: "component_receipts", actions: [{
      id: receiptsAction, type: "github_workflow", cwd: publicRoot, repository: oldD.repository, workflow: oldD.workflow,
      head_sha: controlHead, head_branch: "main",
      dispatch_argv: ["node", dispatcher, "--record", prepareFile, "--selector", "receipt_dispatch"],
    }] }],
  };
  writeFileSync(planPath, JSON.stringify(plan, null, 2) + "\n", { mode: 0o600, flag: "wx" });
}

export function verifyReviewedControlLocation(plan, planPath, statePath) {
  const selected = plan.source?.reviewed_control;
  if (!selected) return;
  const predecessor = selected.failed_successor;
  const receipts = selected.receipts;
  const qualification = selected.failed_qualification ?? receipts;
  const root = receipts ? successorRoot(selected.original_records_root, qualification.run, qualification.attempt, "e") :
    successorRoot(selected.original_records_root, predecessor?.run ?? selected.original_run, predecessor?.attempt ?? selected.original_attempt);
  assert(plan.records_root === root && planPath === path.join(root, "conductor-plan.json") &&
    statePath === path.join(root, "conductor-state.json"),
    "release dispatch and recovery must use the canonical successor plan and state paths");
  verifySuccessorDirectory(root);
}

export function verifyReviewedControlDispatch(plan, state, action, current, record, owner) {
  const selected = plan.source?.reviewed_control;
  if (!selected) return;
  if (selected.receipts) {
    verifyPostReceiptsDispatch(plan, state, action, current, record, owner);
    return;
  }
  assert(action.id === receiptsAction && owner.reviewer_session === selected.reviewer_session &&
    action.head_sha === selected.head && action.head_branch === "main" && record.release?.source_commit === selected.source,
    "the successor must retain the original supervisor, admitted product, and reviewed workflow head");
  if (current.run_id || state.ci_result_handoffs?.[action.id]?.dispatch) return;
  if (selected.failed_successor) {
    const firstRoot = successorRoot(selected.original_records_root, selected.original_run, selected.original_attempt);
    const prior = failedSuccessor(firstRoot, record, selected.reviewer_session);
    assert(isDeepStrictEqual(prior, selected.failed_successor), "the failed Gate D successor binding drifted");
    verifySourceCheckRepair(action.cwd, selected.source, selected.readme_head, prior.head, selected.head);
  } else verifyReviewedTree(action.cwd, selected.source, selected.readme_head, selected.head);
  verifyOriginHead(action.cwd, selected.head);
}

function verifyReviewedBind(planPath, statePath, id, runFile) {
  const { action, row } = boundAction(planPath, statePath, id);
  const run = json(runFile);
  verifyResultIdentity(action, row.run_id, row.head_sha, run, row.run_attempt);
  assert(run.status === "completed" && run.conclusion === "success", "the original reviewed workflow attempt is unavailable or ambiguous");
}

async function verifyReviewedTag(planPath, statePath, sourceRoot, candidateFile) {
  const e = boundAction(planPath, statePath, qualificationAction);
  const { plan, selected } = e;
  const receipt = selected.receipts;
  assert(receipt && realpathSync(sourceRoot) === e.action.cwd && candidateFile === path.join(plan.records_root, "candidate.json"),
    "tag verification requires the admitted product checkout and the reviewed E candidate");
  const d = boundAction(receipt.plan, receipt.state, receiptsAction);
  const prepared = path.join(selected.original_records_root, "prepare.json");
  const receipts = json(receipt.record);
  const { run: dRun, artifact: dArtifact } = verifyReceipts(receipts, d, prepared);
  const eRun = requireHostedSuccess(e);
  const candidate = json(candidateFile);
  const qualification = candidate.qualification;
  const checkpoint = json(path.join(plan.records_root, "conductor-checkpoints", `${qualificationAction}.json`));
  assert(candidate.contract === "ait.release.operator.pre-tag-candidate-binding/v1" &&
    candidate.status === "ready_for_immutable_tag" && candidate.release?.source_commit === selected.source &&
    candidate.release?.version === plan.release.version && isDeepStrictEqual(candidate.source_dossier, receipts.source_dossier) &&
    qualification?.workflow_run_id === eRun.id && qualification.workflow_run_attempt === eRun.run_attempt &&
    qualification.workflow_control_commit === eRun.head_sha && e.row.status === "complete" &&
    checkpoint.plan_sha256 === sha(planPath) && isDeepStrictEqual(checkpoint.action, e.row) &&
    [candidateFile, path.join(plan.records_root, "candidate-cache"), path.join(plan.records_root, "aggregate-cache")]
      .every(file => e.row.outputs?.[file] === digest(file)), "the tag candidate does not bind completed D and E evidence");
  verifyBoundDTree(d);
  verifyNextControl(sourceRoot, d.row.head_sha, selected.head, selected.native_root, selected.failed_qualification);
  verifyOriginHead(sourceRoot, selected.head);
  for (const [id, sha256, name] of [
    [qualification.candidate_artifact_id, qualification.candidate_artifact_digest, "ait-pre-tag-candidate"],
    [qualification.aggregate_artifact_id, qualification.aggregate_artifact_digest, "ait-pre-tag-clean-host"],
  ]) fetchArtifact(e.action, id, sha256, eRun.id, `${name}-${candidate.release.id}`);
  const { inspectPreparedOperation, readAdmissionJson } = await import("./release_stable_prepare.mjs");
  const { embeddedCliContract } = await import("./release_native_workflow.mjs");
  const { verifyLocalQualificationAtTag } = await import("./release_web_applicability.mjs");
  const { requireProductAcceptance } = await import("./release_product_acceptance.mjs");
  const original = selected.original_records_root;
  const acceptedFile = path.join(original, "accepted-input.json");
  const accepted = json(acceptedFile);
  const binary = process.env.AIT_RELEASE_AIT_BIN ?? path.join(accepted.paths.core_root, ".ait/cargo-target/release/ait-cli");
  const contract = embeddedCliContract(readFileSync(binary));
  const formal = inspectPreparedOperation(path.join(original, "preparation-state.json"), acceptedFile,
    (cwd, argv, missing) => readAdmissionJson(binary, cwd, argv, missing, contract),
    { requireOrigin: true, reviewedNativeCommit: selected.native_commit });
  verifyLocalQualificationAtTag(original, plan.release, formal, plan.records_root,
    { head: d.row.head_sha, eHead: e.action.head_sha, dRun, dArtifact, receipts: receipt.record });
  requireProductAcceptance(plan.release.version, plan.web_admission);
}

if (process.argv[1] && existsSync(process.argv[1]) && pathToFileURL(realpathSync(process.argv[1])).href === import.meta.url) {
  try {
    const [command, ...args] = process.argv.slice(2);
    assert(["bind", "tag"].includes(command) && args.length === 4, "invalid reviewed release control invocation");
    if (command === "bind") verifyReviewedBind(...args);
    else await verifyReviewedTag(...args);
  } catch (error) {
    process.stderr.write(`${error.message}\n`);
    process.exitCode = 75;
  }
}
