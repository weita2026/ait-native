import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { lstatSync, readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const repository = "weita2026/ait-native";
const workflow = "ait-release-component-receipts.yml";
const version = "1.2.3";
const coordinator = "CMT-18DF2B4B5961";
const oldProduct = "179a6f7f70d2d763c23e6c637a20f920a901d4a5";
const toolControl = "076c42cbf7ce98bb0bac5436d10b8df6d0e03658";
const toolIdentitySha256 = "006a76d7ce956d8ef7e34cb8fee560f4186e069299d6ebae80790174c3471a3a";
const reviewedReaderTree = "c47b1060c0dfa31a2283bf61bea07ab5697773e2d3f0ee62502e50ad0b2bfd31";
export const freshAssemblyContract = "ait.release.sdk-fixture-family-assembly/v1";
const componentCommits = {
  "ait-core": coordinator,
  "ait-node": "CMT-017593F01528",
  "ait-python": "CMT-168EF127A094",
  "ait-runner": "CMT-FD8E822672A3",
  "ait-server": "CMT-CFA053E9AB58",
};
const previousCommits = {
  ...componentCommits,
  "ait-node": "CMT-29086EA8F8B4",
  "ait-python": "CMT-B304AA5BE9BC",
};

const digest = bytes => createHash("sha256").update(bytes).digest("hex");
const validHash = value => /^[0-9a-f]{64}$/.test(value ?? "");
const validCommit = value => /^[0-9a-f]{40}$/.test(value ?? "") && value !== oldProduct;
const positiveInteger = value => Number.isSafeInteger(value) && value > 0;
function bytes(file) {
  assert(lstatSync(file).isFile(), `invalid assembly input: ${file}`);
  return readFileSync(file);
}
const json = file => JSON.parse(bytes(file));
function ordered(value) {
  if (Array.isArray(value)) return value.map(ordered);
  if (value && typeof value === "object") {
    return Object.fromEntries(Object.keys(value).sort().map(key => [key, ordered(value[key])]));
  }
  return value;
}
const toolMatches = tool => digest(JSON.stringify(ordered(tool))) === toolIdentitySha256;

export function usesSdkFixtureTool(mapping) {
  if (mapping.family_version !== version || mapping.coordinator_commit !== coordinator) return false;
  assert(mapping.schema === "ait.release.monorepo-source/v1" && mapping.family_tag === `v${version}` &&
    Array.isArray(mapping.subtrees) && mapping.subtrees.length === Object.keys(componentCommits).length &&
    mapping.subtrees.every(row => row.path === row.source_repository && !Object.hasOwn(row, "source_snapshot")),
    "invalid 1.2.3 source mapping for the family reader");
  const commits = Object.fromEntries(mapping.subtrees.map(row => [row.source_repository, row.source_commit]));
  if (JSON.stringify(ordered(commits)) === JSON.stringify(ordered(previousCommits))) return false;
  assert.deepEqual(commits, componentCommits, "1.2.3 family reader requires the reviewed SDK fixture successors");
  return true;
}

export function verifyReceiptMatrix(matrix, check, product) {
  const jobs = [...matrix.builds.include, ...(matrix.retained?.include ?? [])];
  assert(matrix.contract === "ait.release.receipt-matrix/v1" && matrix.family?.version === version &&
    jobs.length > 0 && jobs.length === matrix.expected_receipt_count &&
    new Set(jobs.map(row => row.receipt_artifact)).size === jobs.length &&
    new Set(jobs.map(row => row.repo_name)).size === Object.keys(componentCommits).length,
  "SDK successor receipt matrix is incomplete");
  assert(check.status === "checked" && check.check_summary?.decision === "pass" &&
    Array.isArray(check.component_receipts) && check.component_receipts.length === jobs.length,
  "SDK successor did not pass family receipt admission");
  const receipts = new Map(check.component_receipts.map(row => [row.path, row]));
  for (const job of jobs) {
    const expectedArtifact = `ait-component-receipt-${job.repo_name}-${job.target || "portable"}`;
    const receipt = receipts.get(`${expectedArtifact}/ait-release.receipt.json`);
    assert(Object.hasOwn(componentCommits, job.repo_name) && job.source_commit === componentCommits[job.repo_name] &&
      job.version === version && job.receipt_artifact === expectedArtifact && receipt?.repo_name === job.repo_name &&
      receipt.version === job.version && receipt.source_commit === job.source_commit && validHash(receipt.sha256) &&
      receipt.git_commit === (job.published_receipt?.git_commit ?? product) &&
      (!job.published_receipt || receipt.sha256 === job.published_receipt.receipt_sha256),
    `SDK successor receipt differs from the selected matrix: ${expectedArtifact}`);
  }
}

function dossierInputs(root, product, admissionSha) {
  const mapping = bytes(path.join(root, "ait-monorepo-source.json"));
  const admission = bytes(path.join(root, "ait-release.pre-tag-admission.json"));
  const matrix = bytes(path.join(root, "ait-release.receipt-matrix.json"));
  const checkBytes = bytes(path.join(root, "ait-release.check.json"));
  const check = JSON.parse(checkBytes);
  const candidate = json(path.join(root, "ait-release.candidate.json"));
  const declared = JSON.parse(admission);
  assert(usesSdkFixtureTool(JSON.parse(mapping)) && validCommit(product) &&
    declared.contract === "ait.release.operator.pre-tag-admission/v1" &&
    declared.status === "ready_for_component_receipts" && declared.release?.source_commit === product &&
    declared.release?.repository === repository && declared.release?.version === version &&
    declared.release?.channel === "stable" && digest(admission) === admissionSha,
  "SDK successor source or Gate C admission differs");
  verifyReceiptMatrix(JSON.parse(matrix), check, product);
  assert(/^REL-FAM-[0-9A-F]{16}$/.test(check.release_id) && candidate.release_id === check.release_id &&
    candidate.commit_id === coordinator, "invalid SDK successor release identity");
  return { release: check.release_id, mapping_sha256: digest(mapping), matrix_sha256: digest(matrix),
    check_sha256: digest(checkBytes), admission_sha256: digest(admission) };
}

export function verifyFreshAssemblyAuthority(authority, proof, mappingSha) {
  const { release, source_dossier: dossier } = authority;
  assert(proof?.contract === freshAssemblyContract && proof.inputs, "SDK successor assembly proof is missing");
  const admission = authority.pre_rc_admission?.admission_sha256 ?? proof.inputs?.admission_sha256;
  assert(release.version === version && release.coordinator_commit === coordinator && validCommit(release.source_commit) &&
    release.source_commit === dossier.workflow_control_commit && positiveInteger(dossier.workflow_run_id) &&
    positiveInteger(dossier.workflow_run_attempt), "SDK successor dossier run differs from its product");
  const inputs = proof.inputs;
  assert.deepEqual(inputs, { release: release.id, mapping_sha256: mappingSha, matrix_sha256: inputs.matrix_sha256,
    check_sha256: inputs.check_sha256, admission_sha256: admission }, "SDK successor input authority differs");
  assert([mappingSha, inputs.matrix_sha256, inputs.check_sha256, admission].every(validHash), "SDK successor input digest is missing");
  assert(toolMatches(proof.tool) && validHash(proof.executable?.sha256), "SDK successor assembly tool differs");
  assert.deepEqual(proof, {
    contract: freshAssemblyContract, repository, workflow, product: release.source_commit, coordinator,
    assembly: { control: dossier.workflow_control_commit, run: dossier.workflow_run_id, attempt: dossier.workflow_run_attempt },
    inputs, tool: proof.tool, reader_tree_sha256: reviewedReaderTree,
    executable: { program: "ait", version, sha256: proof.executable.sha256 },
  }, "SDK successor assembly proof differs from the admitted dossier");
  if (authority.assembly_recovery) {
    assert.deepEqual(proof, authority.assembly_recovery, "SDK successor proof differs from candidate authority");
  }
}

export function verifyFreshAssembly(authority, proof, root) {
  const admission = authority.pre_rc_admission?.admission_sha256 ?? proof.inputs?.admission_sha256;
  const inputs = dossierInputs(root, authority.release.source_commit, admission);
  assert.deepEqual(proof.inputs, inputs, "SDK successor dossier inputs no longer match the reviewed assembler");
  verifyFreshAssemblyAuthority(authority, proof, inputs.mapping_sha256);
}

async function prepareTool(carrier, output) {
  const git = (...args) => execFileSync("git", ["-C", carrier, ...args], { encoding: "utf8" }).trim();
  assert(git("rev-parse", "HEAD") === toolControl && git("status", "--porcelain", "--untracked-files=all") === "",
    "SDK successor requires the exact reviewed tool carrier");
  const { assemblyAuthority, prepareAssemblyTool, verifyToolTree } =
    await import(pathToFileURL(path.join(carrier, "ci/release_d_assembly.mjs")));
  const { tool } = assemblyAuthority();
  assert(toolMatches(tool), "SDK successor assembly tool differs from the reviewed tool");
  prepareAssemblyTool(path.join(carrier, "release-d-assembly-tool"), output, tool);
  const guard = path.join(output, "rust/crates/ait-cli/src/release_surface/family_packages.rs");
  const oldScope = 'component.source_snapshot == "SNP-29086EA8F8B4"';
  const approvedScope = 'matches!(component.source_snapshot.as_str(), "SNP-29086EA8F8B4" | "SNP-017593F01528")';
  const source = bytes(guard).toString("utf8");
  assert.equal(source.split(oldScope).length, 2, "reviewed npm qualification guard changed");
  writeFileSync(guard, source.replace(oldScope, approvedScope));
  verifyToolTree(output, tool, reviewedReaderTree);
  return tool;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const [command, first, second, third, fourth] = process.argv.slice(2);
  if (command === "selected") console.log(usesSdkFixtureTool(json(first)));
  else if (command === "prepare-tool") {
    const tool = await prepareTool(first, second);
    writeFileSync(third, JSON.stringify(tool) + "\n", { flag: "wx" });
  } else if (command === "record") {
    const product = process.env.AIT_SOURCE_GIT_COMMIT;
    const admission = process.env.PRE_TAG_ADMISSION_SHA256;
    const run = Number(process.env.GITHUB_RUN_ID), attempt = Number(process.env.GITHUB_RUN_ATTEMPT);
    const tool = json(second);
    const executable = process.env.AIT_FAMILY_ADMISSION_BIN;
    const sha256 = digest(bytes(executable));
    assert(process.env.GITHUB_REPOSITORY === repository && process.env.GITHUB_REF_NAME === "main" &&
      product === process.env.GITHUB_SHA && validCommit(product) && positiveInteger(run) && positiveInteger(attempt) &&
      toolMatches(tool) && sha256 === process.env.AIT_FAMILY_ADMISSION_SHA256, "SDK successor was not assembled with the reviewed reader");
    const proof = {
      contract: freshAssemblyContract, repository, workflow, product, coordinator,
      assembly: { control: product, run, attempt }, inputs: dossierInputs(first, product, admission),
      tool, reader_tree_sha256: reviewedReaderTree, executable: { program: "ait", version, sha256 },
    };
    writeFileSync(path.join(first, "ait-release.assembly-recovery.json"), JSON.stringify(proof, null, 2) + "\n", { flag: "wx" });
  } else if (command === "verify" || command === "prepare-dossier-tool") {
    const authority = json(first);
    const proof = json(path.join(second, "ait-release.assembly-recovery.json"));
    assert(authority.assembly_recovery, "candidate authority omits the reviewed SDK successor tool");
    verifyFreshAssembly(authority, proof, second);
    if (command === "prepare-dossier-tool") await prepareTool(third, fourth);
  } else if (command === "bind") {
    const root = first, run = json(second), prepare = json(third);
    const proof = json(path.join(root, "ait-release.assembly-recovery.json"));
    assert(run.repository?.full_name === repository && positiveInteger(run.repository.id) &&
      run.head_repository?.id === run.repository.id &&
      run.path === `.github/workflows/${workflow}` && run.head_branch === "main" && run.event === "workflow_dispatch" &&
      run.status === "completed" && run.conclusion === "success", "SDK successor dossier lacks its successful provider run");
    assert.equal(digest(bytes(path.join(root, "ait-monorepo-source.json"))), prepare.release.source_mapping_sha256,
      "SDK successor dossier source mapping differs from preparation");
    verifyFreshAssembly({ release: { ...prepare.release, id: proof.inputs.release }, pre_rc_admission: prepare.pre_rc_admission,
      source_dossier: { workflow_run_id: run.id, workflow_run_attempt: run.run_attempt, workflow_control_commit: run.head_sha } }, proof, root);
    console.log(JSON.stringify(proof));
  } else throw new Error("unknown SDK fixture family assembly operation");
}
