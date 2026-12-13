import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { cpSync, createReadStream, closeSync, existsSync, lstatSync, mkdirSync, openSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import path from "node:path";
import { isDeepStrictEqual } from "node:util";
import { fileURLToPath } from "node:url";

const authorityPath = fileURLToPath(new URL("./release_d_assembly_123.json", import.meta.url));
export const toolDeltaPath = fileURLToPath(new URL("./release_d_assembly_npm.patch", import.meta.url));
const json = file => JSON.parse(readFileSync(file, "utf8"));
const digest = bytes => createHash("sha256").update(bytes).digest("hex");
const hex = value => /^[a-f0-9]{64}$/.test(value ?? "");
const git = value => /^[a-f0-9]{40}$/.test(value ?? "");
const gh = (endpoint, pages = false) => JSON.parse(execFileSync("gh",
  ["api", ...(pages ? ["--paginate", "--slurp"] : []), endpoint],
  { encoding: "utf8", maxBuffer: 16 * 1024 * 1024 }));

export function assemblyAuthority() {
  return { ...json(authorityPath), sha256: digest(readFileSync(authorityPath)) };
}

export function verifyPredecessor(authority, run, jobs, artifacts) {
  const { repository, workflow, product, predecessor } = authority;
  assert(run.id === predecessor.run && run.run_attempt === predecessor.attempt &&
    run.repository?.full_name === repository && run.head_repository?.id === run.repository.id &&
    run.path === `.github/workflows/${workflow}` && run.head_branch === "main" && run.head_sha === product &&
    run.event === "workflow_dispatch" && run.status === "completed" && run.conclusion === "failure",
  "assembly recovery requires the original failed Gate D attempt");
  const failed = jobs.filter(job => job.conclusion !== "success");
  assert(jobs.length === 35 && new Set(jobs.map(job => job.id)).size === jobs.length &&
    jobs.every(job => job.status === "completed" && job.run_id === run.id &&
      job.run_attempt === run.run_attempt && job.head_sha === product) &&
    failed.length === 1 && failed[0].id === predecessor.failed_job &&
    failed[0].name === "Admit and freeze the internal family dossier" && failed[0].conclusion === "failure",
  "assembly recovery only accepts the original family job failure");
  assert.deepEqual(failed[0].steps.filter(step => step.conclusion === "failure")
    .map(step => [step.number, step.name]), [[10, "Verify receipt inventory and freeze the family"]],
  "the original job did not fail solely at family assembly");
  assert.deepEqual(jobs.filter(job => job.conclusion === "success").map(job => job.name).sort(),
    predecessor.successful_jobs, "the original producer job set changed");
  assert(artifacts.length === authority.artifacts.length && artifacts.every(artifact =>
    artifact.expired === false && artifact.workflow_run?.id === run.id &&
    artifact.workflow_run.repository_id === run.repository.id && artifact.workflow_run.head_repository_id === run.repository.id &&
    artifact.workflow_run.head_branch === "main" && artifact.workflow_run.head_sha === product),
  "the original GitHub artifact set is incomplete or belongs to another run");
  assert.deepEqual(artifacts.map(({ id, name, digest: sha }) => ({ id, name, digest: sha }))
    .sort((left, right) => left.id - right.id), authority.artifacts,
  "the original GitHub artifact IDs, names or digests differ from reviewed inputs");
}

export function readPredecessor(authority) {
  const prefix = `repos/${authority.repository}/actions/runs/${authority.predecessor.run}`;
  const runPath = `${prefix}/attempts/${authority.predecessor.attempt}`;
  const run = gh(runPath);
  const jobs = gh(`${runPath}/jobs?per_page=100`, true).flatMap(page => page.jobs);
  const artifacts = gh(`${prefix}/artifacts?per_page=100`, true).flatMap(page => page.artifacts);
  verifyPredecessor(authority, run, jobs, artifacts);
  return run;
}

export function verifyPreviousAssembly(authority, run, jobs, previous = authority.previous_assembly) {
  assert(previous && run.id === previous.run && run.run_attempt === previous.attempt &&
    run.repository?.full_name === authority.repository && run.head_repository?.id === run.repository.id &&
    run.path === `.github/workflows/${authority.workflow}` && run.head_branch === authority.ref &&
    run.head_sha === previous.control && run.event === "workflow_dispatch" &&
    run.status === "completed" && run.conclusion === "failure",
  "assembly correction requires the exact previous failed assembly attempt");
  const executed = jobs.filter(job => job.conclusion !== "skipped");
  assert(executed.length === 1 && executed[0].id === previous.failed_job &&
    executed[0].run_id === previous.run && executed[0].run_attempt === previous.attempt &&
    executed[0].head_sha === previous.control && executed[0].name === "Admit and freeze the internal family dossier" &&
    executed[0].status === "completed" && executed[0].conclusion === "failure",
  "the previous assembly job identity changed");
  assert.deepEqual(executed[0].steps.filter(step => step.conclusion === "failure").map(step => [step.number, step.name]),
    [[previous.failed_step, previous.step_name]],
  "the previous assembly did not fail solely at the reviewed step");
}

export function readPreviousAssembly(authority) {
  for (const previous of [authority.first_assembly, authority.previous_assembly]) {
    const endpoint = `repos/${authority.repository}/actions/runs/${previous.run}/attempts/${previous.attempt}`;
    const run = gh(endpoint);
    const jobs = gh(`${endpoint}/jobs?per_page=100`, true).flatMap(page => page.jobs);
    verifyPreviousAssembly(authority, run, jobs, previous);
  }
}

export function verifyOriginalMatrix(authority, matrix) {
  if (Object.hasOwn(matrix, "retained")) {
    assert.deepEqual(matrix.retained, { include: [] }, "the original all-fresh matrix cannot retain artifacts");
  }
  const expected = authority.artifacts.filter(artifact => artifact.name.startsWith("ait-component-receipt-"))
    .map(artifact => artifact.name).sort();
  const builds = matrix.builds?.include;
  assert(matrix.contract === "ait.release.receipt-matrix/v1" && matrix.expected_receipt_count === expected.length &&
    Array.isArray(builds) && builds.length === expected.length, "the original matrix does not contain all fresh builds");
  assert.deepEqual(builds.map(row => row.receipt_artifact).sort(), expected,
    "the original matrix does not name exactly the reviewed fresh receipt artifacts");
  assert(builds.every(row => Object.hasOwn(authority.component_commits, row.repo_name) &&
    row.version === authority.version && row.source_commit === authority.component_commits[row.repo_name] &&
    row.receipt_artifact === `ait-component-receipt-${row.repo_name}-${row.target || "portable"}`),
  "the original fresh matrix build authority differs");
}

export function verifyToolTree(root, tool, expectedTree = tool.tree_sha256) {
  const inventory = [];
  function visit(relative) {
    for (const entry of readdirSync(path.join(root, relative))) {
      const name = relative ? `${relative}/${entry}` : entry;
      const full = path.join(root, name);
      const info = lstatSync(full);
      assert(!/[\r\n\\]/.test(name) && !info.isSymbolicLink(), "assembly tool source contains an unsafe entry");
      if (info.isDirectory()) visit(name);
      else {
        assert(info.isFile(), "assembly tool source contains a non-file entry");
        inventory.push([name, `${digest(readFileSync(full))} ${info.mode & 0o111 ? 1 : 0} ${name}\n`]);
      }
    }
  }
  assert(lstatSync(root).isDirectory() && !lstatSync(root).isSymbolicLink(), "assembly tool source must be a real directory");
  visit("");
  inventory.sort(([a], [b]) => Buffer.compare(Buffer.from(a), Buffer.from(b)));
  assert(inventory.length === tool.file_count &&
    digest(inventory.map(([, row]) => row).join("")) === expectedTree, "assembly tool tree differs from the reviewed inventory");
}

export function prepareAssemblyTool(base, output, tool) {
  verifyToolTree(base, tool);
  assert(lstatSync(toolDeltaPath).isFile() && !lstatSync(toolDeltaPath).isSymbolicLink() &&
    digest(readFileSync(toolDeltaPath)) === tool.delta.sha256, "assembly tool delta differs from the reviewed patch");
  mkdirSync(output, { mode: 0o700 });
  for (const entry of readdirSync(base)) {
    cpSync(path.join(base, entry), path.join(output, entry), { recursive: true, force: false, errorOnExist: true });
  }
  execFileSync("git", ["apply", toolDeltaPath], { cwd: output });
  verifyToolTree(output, tool, tool.delta.tree_sha256);
}

export function verifyAssemblyProof(authority, proof, run) {
  assert(![authority.predecessor, authority.first_assembly, authority.previous_assembly].some(prior => run.id === prior.run) &&
    run.repository?.full_name === authority.repository &&
    run.head_repository?.id === run.repository.id && run.path === `.github/workflows/${authority.workflow}` &&
    run.head_branch === authority.ref && run.event === "workflow_dispatch" &&
    run.run_attempt === 1 && run.status === "completed" && run.conclusion === "success" && git(run.head_sha),
  "the replacement is not the reviewed successful assembly attempt");
  verifyAssemblyRecord(authority, proof, run.head_sha, run.id);
}

function verifyAssemblyRecord(authority, proof, control, run) {
  assert.equal(proof.executable?.program, "ait");
  assert.equal(proof.executable?.version, authority.version);
  assert(hex(proof.executable?.sha256), "the assembly CLI digest is missing");
  assert.deepEqual(proof, assemblyProof(authority, control, run, proof.executable.sha256),
    "the assembler, frozen product, predecessor or original artifacts differ");
}

export function verifyAssemblyDossierRecord(authority, candidate, proof) {
  const dossier = candidate.source_dossier;
  assert(candidate.release.source_commit === authority.product &&
    candidate.release.coordinator_commit === authority.coordinator &&
    candidate.release.version === authority.version &&
    (candidate.contract === "ait.release.family.endpoints/v1" ||
      candidate.pre_rc_admission?.admission_sha256 === authority.pre_tag_admission_sha256) &&
    dossier.workflow_run_attempt === 1 && Number.isSafeInteger(dossier.workflow_run_id) && dossier.workflow_run_id > 0 &&
    ![authority.predecessor, authority.first_assembly, authority.previous_assembly].some(prior => dossier.workflow_run_id === prior.run) &&
    git(dossier.workflow_control_commit) && Number.isSafeInteger(dossier.artifact_id) && dossier.artifact_id > 0 &&
    /^sha256:[a-f0-9]{64}$/.test(dossier.artifact_digest), "assembly dossier authority differs from the frozen release");
  assert.deepEqual(proof, candidate.assembly_recovery, "assembly recovery record differs from candidate authority");
  verifyAssemblyRecord(authority, proof, dossier.workflow_control_commit, dossier.workflow_run_id);
}

export function readBoundAssembly(receipts, selectedControl) {
  const authority = assemblyAuthority();
  const candidate = receipts.candidate_authority?.record;
  const dossier = receipts.source_dossier;
  const proof = candidate?.assembly_recovery;
  assert(receipts.release.source_commit === authority.product && candidate.release.source_commit === authority.product &&
    receipts.release.coordinator_commit === authority.coordinator &&
    candidate.pre_rc_admission.admission_sha256 === authority.pre_tag_admission_sha256 &&
    dossier.workflow_control_commit === selectedControl && dossier.workflow_run_attempt === 1 &&
    Number.isSafeInteger(dossier.workflow_run_id) && Number.isSafeInteger(dossier.artifact_id) &&
    /^sha256:[a-f0-9]{64}$/.test(dossier.artifact_digest) &&
    isDeepStrictEqual(candidate.source_dossier, dossier),
  "Gate E does not select the reviewed assembly provenance");
  readPredecessor(authority);
  readPreviousAssembly(authority);
  const prefix = `repos/${authority.repository}/actions`;
  const run = gh(`${prefix}/runs/${dossier.workflow_run_id}/attempts/1`);
  verifyAssemblyProof(authority, proof, run);
  assert.equal(run.head_sha, selectedControl);
  const latest = gh(`${prefix}/runs/${dossier.workflow_run_id}`);
  assert(latest.id === run.id && latest.run_attempt === run.run_attempt && latest.head_sha === run.head_sha &&
    latest.conclusion === run.conclusion, "the assembly run no longer uniquely owns the selected attempt artifacts");
  const artifact = gh(`${prefix}/artifacts/${dossier.artifact_id}`);
  assert(artifact.id === dossier.artifact_id && artifact.name === `ait-family-dossier-${receipts.release.id}` &&
    artifact.digest === dossier.artifact_digest && artifact.expired === false &&
    artifact.workflow_run?.id === run.id && artifact.workflow_run.head_sha === run.head_sha &&
    artifact.workflow_run.repository_id === run.repository.id && artifact.workflow_run.head_repository_id === run.repository.id &&
    artifact.workflow_run.head_branch === authority.ref,
  "the assembled dossier does not belong to the reviewed workflow attempt");
  return { run, artifact };
}

function assemblyProof(authority, control, run, digest) {
  return {
    authority_sha256: authority.sha256,
    repository: authority.repository,
    product: authority.product,
    pre_tag_admission_sha256: authority.pre_tag_admission_sha256,
    predecessor: { run: authority.predecessor.run, attempt: authority.predecessor.attempt },
    first_assembly: {
      run: authority.first_assembly.run, attempt: authority.first_assembly.attempt, control: authority.first_assembly.control,
    },
    previous_assembly: {
      run: authority.previous_assembly.run, attempt: authority.previous_assembly.attempt, control: authority.previous_assembly.control,
    },
    tool: authority.tool,
    executable: { program: "ait", version: authority.version, sha256: digest },
    assembly: { control, run, attempt: 1 },
    artifacts: authority.artifacts,
  };
}

function assertHostedInputs(authority) {
  const env = process.env;
  assert(env.GITHUB_REPOSITORY === authority.repository && env.GITHUB_REF_NAME === authority.ref &&
    git(env.GITHUB_SHA) && /^[1-9][0-9]*$/.test(env.GITHUB_RUN_ID ?? "") && env.GITHUB_RUN_ATTEMPT === "1" &&
    env.AIT_ASSEMBLY_REQUEST === authority.sha256 && env.AIT_SOURCE_GIT_COMMIT === authority.product &&
    env.AIT_COORDINATOR_ID === authority.coordinator &&
    env.PRE_TAG_ADMISSION_SHA256 === authority.pre_tag_admission_sha256 &&
    digest(Buffer.from(env.PRE_TAG_ADMISSION_B64 ?? "", "base64")) === authority.pre_tag_admission_sha256,
  "assembly request differs from the reviewed frozen release");
}

const extractZip = `
import pathlib, stat, sys, zipfile
archive, root = sys.argv[1:]
with zipfile.ZipFile(archive) as source:
    seen = set()
    for entry in source.infolist():
        name = entry.filename
        parts = name.rstrip('/').split('/')
        if (not name or '\\\\' in name or any(part in ('', '.', '..') for part in parts)
                or name in seen or (entry.external_attr >> 16) & 0o170000 not in
                (0, stat.S_IFREG, stat.S_IFDIR)):
            raise ValueError('invalid original artifact archive member')
        seen.add(name)
    pathlib.Path(root).mkdir(parents=True, exist_ok=False)
    source.extractall(root)
`;

async function recover(authority, work) {
  readPredecessor(authority);
  readPreviousAssembly(authority);
  const staging = path.join(work, "original-artifact-zips");
  mkdirSync(staging);
  for (const artifact of authority.artifacts) {
    const archive = path.join(staging, `${artifact.id}.zip`);
    const fd = openSync(archive, "wx");
    try { execFileSync("gh", ["api", `repos/${authority.repository}/actions/artifacts/${artifact.id}/zip`],
      { stdio: ["ignore", fd, "inherit"] }); }
    finally { closeSync(fd); }
    const hasher = createHash("sha256");
    for await (const chunk of createReadStream(archive)) hasher.update(chunk);
    assert.equal(`sha256:${hasher.digest("hex")}`, artifact.digest, `original archive ${artifact.id} bytes differ`);
    const relative = artifact.name === "ait-release-receipt-matrix" ? "family-receipt-matrix" :
      artifact.name === "ait-release-monorepo-source" ? "monorepo-source" :
      path.join("family-receipt-input", "receipts", artifact.name);
    execFileSync("python3", ["-I", "-B", "-c", extractZip, archive, path.join(work, relative)]);
  }
  const matrix = json(path.join(work, "family-receipt-matrix/release-receipt-matrix.json"));
  verifyOriginalMatrix(authority, matrix);
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const authority = assemblyAuthority();
  const [operation, input, runFile, prepareFile, output] = process.argv.slice(2);
  if (operation === "recover") {
    assertHostedInputs(authority);
    await recover(authority, input);
  } else if (operation === "prepare-tool") {
    assertHostedInputs(authority);
    prepareAssemblyTool(input, runFile, authority.tool);
  } else if (operation === "verify-dossier-record" || operation === "prepare-dossier-tool") {
    assert(lstatSync(runFile).isFile() && !lstatSync(runFile).isSymbolicLink(), "assembly recovery record must be a regular file");
    const proof = json(runFile);
    verifyAssemblyDossierRecord(authority, json(input), proof);
    if (operation === "prepare-dossier-tool") prepareAssemblyTool(prepareFile, output, authority.tool);
  } else if (operation === "bind") {
    const proof = json(input);
    const run = json(runFile);
    const prepare = json(prepareFile);
    assert(prepare.release.source_commit === authority.product && prepare.release.coordinator_commit === authority.coordinator &&
      prepare.release.version === authority.version && prepare.pre_rc_admission.admission_sha256 === authority.pre_tag_admission_sha256,
    "the assembled dossier does not use the original Gate D preparation");
    readPredecessor(authority);
    readPreviousAssembly(authority);
    verifyAssemblyProof(authority, proof, run);
    const jobs = gh(`repos/${authority.repository}/actions/runs/${run.id}/attempts/1/jobs?per_page=100`, true)
      .flatMap(page => page.jobs).filter(job => job.conclusion !== "skipped");
    assert(jobs.length === 1 && jobs[0].name === "Admit and freeze the internal family dossier" &&
      jobs[0].head_sha === run.head_sha && jobs[0].run_id === run.id && jobs[0].run_attempt === 1 &&
      jobs[0].conclusion === "success", "the assembly continuation ran jobs outside its authorized family assembly");
    process.stdout.write(JSON.stringify(proof));
  } else if (operation === "record") {
    assertHostedInputs(authority);
    verifyToolTree(path.join(process.env.RUNNER_TEMP, "reviewed-family-assembly-tool"),
      authority.tool, authority.tool.delta.tree_sha256);
    const binary = process.env.AIT_FAMILY_ADMISSION_BIN;
    assert(existsSync(binary) && lstatSync(binary).isFile() && !lstatSync(binary).isSymbolicLink());
    const version = JSON.parse(execFileSync(binary, ["--version"], { encoding: "utf8" }));
    assert(version.command === "version" && version.outcome === "ok" &&
      version.data.program === "ait" && version.data.version === authority.version, "assembly CLI identity differs");
    const executable = digest(readFileSync(binary));
    assert.equal(executable, process.env.AIT_FAMILY_ADMISSION_SHA256, "assembly CLI changed after the tool build");
    writeFileSync(input, JSON.stringify(assemblyProof(authority, process.env.GITHUB_SHA,
      Number(process.env.GITHUB_RUN_ID), executable), null, 2) + "\n", { flag: "wx" });
  } else throw new Error("unknown release assembly verification operation");
}
