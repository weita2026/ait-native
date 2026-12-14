// Hosted results use the existing conductor state and Codex existing-session queue.
// No receiver service, independent ledger, or workflow dispatch is created here.
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import { realpathSync, existsSync, lstatSync, readFileSync } from "node:fs";

const uuid = /^[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}$/i;
const positive = value => Number.isSafeInteger(value) && value > 0;
export const PUBLIC_QUALIFICATION_ACTION = "qualify-public-source";
export const ASSEMBLY_RECOVERY_BRANCH = "release-123-d-assembly";
export const EXACT_RELEASE_WORKFLOWS = new Map([
  ["collect-component-receipts", "component_receipts"],
  ["qualify-frozen-candidate", "clean_host_qualification"],
  ["run-protected-promotion", "protected_promotion"],
  ["publish-endpoints", "endpoint_publication"],
  ["qualify-winget-before-review", "winget_submission"],
  ["promote-latest-aliases", "latest_alias"],
  ["discover-winget", "closeout"],
]);

export function resolveActionBindings(action) {
  const replacements = {};
  for (const [name, binding] of Object.entries(action.bindings ?? {})) {
    if (!existsSync(binding.path)) throw new Error(`${action.id} binding input is missing: ${binding.path}`);
    const stat = lstatSync(binding.path);
    if (!stat.isFile() || stat.isSymbolicLink()) throw new Error(`${action.id} binding input must be a regular file: ${binding.path}`);
    let value;
    if (binding.format === "text") value = readFileSync(binding.path, "utf8").trim();
    else {
      let document;
      try { document = JSON.parse(readFileSync(binding.path, "utf8")); }
      catch { throw new Error(`${action.id} binding input is invalid JSON: ${binding.path}`); }
      value = binding.selector.split(".").reduce((current, part) => current?.[part], document);
      if (!["string", "number", "boolean"].includes(typeof value)) throw new Error(`${action.id} binding value is not scalar: ${name}`);
      value = String(value);
    }
    if (value.length === 0 || value.length > 1024 || value.includes("\0")) throw new Error(`${action.id} binding value is invalid: ${name}`);
    replacements[`{${name}}`] = value;
  }
  return replacements;
}

export function prepareResultHandoff(current, owner, save) {
  const prior = current.result_handoff;
  if (prior?.reviewer_session && owner?.reviewer_session && prior.reviewer_session !== owner.reviewer_session) {
    throw new Error("original release Reviewer differs; acknowledge an ownership transfer before changing the handoff");
  }
  current.result_handoff = {
    ...prior,
    reviewer_session: prior?.reviewer_session ?? owner?.reviewer_session,
    check_at: owner?.check_at ?? prior?.check_at,
    deliveries: prior?.deliveries ?? {},
  };
  save();
  const handoff = current.result_handoff;
  if (!uuid.test(handoff.reviewer_session ?? "") || !/^\d{4}-\d{2}-\d{2}T.*(?:Z|[+-]\d{2}:\d{2})$/.test(handoff.check_at ?? "") || !Number.isFinite(Date.parse(handoff.check_at))) {
    throw new Error("result handoff needs --reviewer-session <original UUID> and --check-at <ISO time>; retain the original run and arrange its one-time readback");
  }
  return handoff;
}

function isEntryPoint() {
  try { return realpathSync(process.argv[1]) === fileURLToPath(import.meta.url); }
  catch { return false; }
}

if (isEntryPoint()) {
  if (process.argv[2] !== "--check-handoff" || process.argv.length !== 3) process.exit(64);
  try {
    const owner = prepareResultHandoff({}, { reviewer_session: process.env.AIT_RELEASE_REVIEWER_SESSION,
      check_at: process.env.AIT_RELEASE_CI_CHECK_AT }, () => {});
    process.stderr.write(`Result handoff: Reviewer ${owner.reviewer_session}; one-time check ${owner.check_at}; use original run/attempt for recovery.\n`);
  } catch (error) { process.stderr.write(`${error.message}\n`); process.exit(75); }
}

function ghJson(action, endpoint, paginate = false) {
  const args = ["api", ...(paginate ? ["--paginate", "--slurp"] : []), endpoint];
  const result = spawnSync("gh", args, { cwd: action.cwd, encoding: "utf8", maxBuffer: 32 * 1024 * 1024 });
  if (result.error || result.status !== 0) throw new Error("hosted result readback unavailable; retain the original run");
  try { return JSON.parse(result.stdout); }
  catch { throw new Error("hosted result readback is not JSON; retain the original run"); }
}

export function verifyResultIdentity(action, runId, head, run, attempt) {
  const workflow = action.workflow.replace(/^\.github\/workflows\//, "");
  if (!positive(runId) || run?.id !== runId || run.repository?.full_name !== action.repository ||
      run.path?.split("@")[0] !== `.github/workflows/${workflow}` || run.head_sha !== head ||
      ((action.id === PUBLIC_QUALIFICATION_ACTION || EXACT_RELEASE_WORKFLOWS.has(action.id)) && run.head_branch !== (["collect-component-receipts",
        "qualify-frozen-candidate", "run-protected-promotion", "publish-endpoints"].includes(action.id) &&
        action.head_branch === ASSEMBLY_RECOVERY_BRANCH ? action.head_branch : "main")) ||
      (action.head_branch !== undefined && run.head_branch !== action.head_branch) ||
      run.event !== "workflow_dispatch" || !positive(run.run_attempt) ||
      (attempt !== undefined && run.run_attempt !== attempt)) {
    throw new Error("hosted result repository/workflow/head/run/attempt mismatch; retain the original binding");
  }
  const expected = `https://github.com/${action.repository}/actions/runs/${runId}`;
  if (run.html_url !== expected && run.html_url !== `${expected}/attempts/${run.run_attempt}`) {
    throw new Error("hosted result link differs from the original run");
  }
}

export function inspectHostedResult(action, runId, head, attempt, event) {
  if (event) {
    if (event.action !== "completed" || event.repository?.full_name !== action.repository || event.workflow_run?.status !== "completed") {
      throw new Error("completion event is not the selected repository's terminal workflow event");
    }
    verifyResultIdentity(action, runId, head, event.workflow_run, attempt);
  }
  const endpoint = `repos/${action.repository}/actions/runs/${runId}`;
  const run = readHostedRun(action, runId, head, attempt);
  if (event && (event.workflow_run.run_attempt !== run.run_attempt || event.workflow_run.conclusion !== run.conclusion)) {
    throw new Error("completion event is stale; retain the original run and read its current attempt");
  }
  const result = { repository: action.repository, workflow: action.workflow, head_sha: head,
    run_id: runId, attempt: run.run_attempt, status: run.status, conclusion: run.conclusion, url: run.html_url };
  if (run.status !== "completed") return result;
  if (typeof run.conclusion !== "string" || !run.conclusion) throw new Error("terminal result has no conclusion");
  result.findings = [];
  if (run.conclusion !== "success") {
    const pages = ghJson(action, `${endpoint}/attempts/${run.run_attempt}/jobs?per_page=100`, true);
    if (!Array.isArray(pages) || !pages.length || pages.some(page => !Array.isArray(page.jobs))) {
      throw new Error("independent job findings are unavailable; retain the failed run");
    }
    const jobs = pages.flatMap(page => page.jobs);
    const total = pages[0].total_count;
    if (!Number.isSafeInteger(total) || total !== jobs.length || new Set(jobs.map(job => job.id)).size !== jobs.length ||
        jobs.some(job => !positive(job.id) || job.run_id !== runId || job.status !== "completed" ||
          typeof job.conclusion !== "string" || !job.conclusion ||
          (job.run_attempt !== undefined && job.run_attempt !== run.run_attempt))) {
      throw new Error("independent job findings are incomplete; wait for all jobs on the original attempt");
    }
    result.findings = jobs.filter(job => !["success", "skipped", "neutral"].includes(job.conclusion)).map(job => ({
      job: job.name, conclusion: job.conclusion, url: job.html_url,
      steps: (job.steps ?? []).filter(step => !["success", "skipped", "neutral"].includes(step.conclusion))
        .map(step => ({ number: step.number, name: step.name, conclusion: step.conclusion })),
    }));
    // A workflow-level cancellation/timeout can precede any job creation.
    if (!result.findings.length) result.findings.push({ job: "workflow", conclusion: run.conclusion, url: run.html_url, steps: [] });
  }
  return result;
}

export function readHostedRun(action, runId, head, attempt, { allowNotVisible = false } = {}) {
  const exact = action.id === PUBLIC_QUALIFICATION_ACTION || EXACT_RELEASE_WORKFLOWS.has(action.id);
  const selectedAttempt = exact && positive(attempt) ? `/attempts/${attempt}` : "";
  const run = ghJson(action, `repos/${action.repository}/actions/runs/${runId}${selectedAttempt}`);
  if (run === null) {
    if (allowNotVisible) return null;
    throw new Error("hosted run is not visible; retain the original acknowledgement");
  }
  verifyResultIdentity(action, runId, head, run, attempt);
  return run;
}

export function deliverHostedResult(current, result, save, { retryUnsent = false, receivedBy } = {}) {
  const handoff = current.result_handoff;
  const key = `${result.repository}/${result.workflow}/${result.head_sha}/${result.run_id}/${result.attempt}`;
  const prior = handoff.deliveries[key];
  if (receivedBy !== undefined) {
    if (retryUnsent || receivedBy !== handoff.reviewer_session || !prior ||
        !["sending", "unknown", "delivered"].includes(prior.status) ||
        (prior.reviewer_session ?? handoff.reviewer_session) !== receivedBy ||
        prior.result.conclusion !== result.conclusion) {
      throw new Error("receipt confirmation must match the original uncertain recipient/run/attempt");
    }
    prior.status = "delivered";
    prior.reconciliation = "confirmed_received";
    save();
    return;
  }
  if (prior?.status === "delivered") {
    if (prior.result.conclusion !== result.conclusion) throw new Error("terminal conclusion drifted after delivery");
    return;
  }
  if (["sending", "unknown"].includes(prior?.status) && !retryUnsent) {
    throw new Error("delivery outcome unknown; check the original inbox, then use --delivery-received <original UUID> or --delivery-retry confirmed-unsent; retain the original run");
  }
  const message = [
    `Hosted CI result ${key}: ${result.conclusion}.`,
    `Repository ${result.repository}; workflow ${result.workflow}; head ${result.head_sha}; run ${result.run_id}; attempt ${result.attempt}.`,
    result.url,
    ...(result.findings ?? []).map(finding => `Finding: ${JSON.stringify(finding)}`),
    result.conclusion === "success" ? "Continue only through the original bind step and release stage gates." : "Complete independent findings above; return affected work to its Developer. Preserve the original run.",
    "Deduplicate this exact run/attempt; this notification grants no new dispatch or publication authority.",
  ].join("\n");
  handoff.deliveries[key] = { status: "sending", reviewer_session: handoff.reviewer_session, result };
  save();
  const queued = spawnSync("codex", ["queue", "--thread", handoff.reviewer_session, "--message", message],
    { encoding: "utf8", maxBuffer: 4 * 1024 * 1024, timeout: 60_000 });
  if (queued.error || queued.status !== 0) {
    // ENOENT proves nothing was sent. A lost response or interrupted queue does not.
    handoff.deliveries[key].status = queued.error?.code === "ENOENT" ? "unsent" : "unknown";
    handoff.next_owner = handoff.reviewer_session;
    save();
    throw new Error(`result delivery ${handoff.deliveries[key].status}; Reviewer ${handoff.reviewer_session} must recover notification for run ${result.run_id} attempt ${result.attempt}; check at ${handoff.check_at}`);
  }
  handoff.deliveries[key].status = "delivered";
  save();
}
