import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { lstatSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

export const qualificationRecovery = Object.freeze({
  repository: "weita2026/ait-native",
  release: "REL-FAM-1BCBFA44E8C3E692",
  product: "179a6f7f70d2d763c23e6c637a20f920a901d4a5",
  authoritySha256: "30d856ba1f09e00a6846a4656f39494bde3fba2b4d8c84a3d81b8e51f3d5313b",
  dossier: { run: 49128986832, attempt: 1, artifact: 16682533216,
    digest: "sha256:3ae876fd774deecb760b2a4d715ee7c3b2af5febd26709fc91645e74875fdf3f" },
  run: 49133405215, attempt: 1, control: "4c51c61700c99839f42ae34d4c813c2e0ce682e8",
  stageJob: 151141557892,
  plan: "bfecb13631fac7667040fc7fee3c1577a5ebd222efdfc32dce99be68739842f6",
  candidate: { id: 16684427109, digest: "sha256:3bb4291a4c37346a3f5b8818a9bb28c994666aee5068a0730c6873e6ccf02dfc" },
  aggregate: { id: 16685531535, digest: "sha256:9315ea64e6b4bf3ba46311afbfafd65a8556493c1f13001eb8a26fc16000ebb9",
    status: "6134965151707a6cb500937ce91f715e0490b9e9e468b0bd9ad5ae82e1951d19" },
  priorPublication: { run: 48075235639, artifact: 16175972272,
    digest: "sha256:19b7b30ddd49e5eeb401ae7be424fd878727f3428f6b55fa34a81b8cc87aac76" },
  installs: {
    "oci-standalone-ait-server-aarch64-unknown-linux-gnu": { id: 16683589962,
      digest: "sha256:a50678f4e518242a2cf643eefa98deefd846c1e5a3ae8214fc46e42420aa2f2f" },
    "oci-standalone-ait-server-x86_64-unknown-linux-gnu": { id: 16684652441,
      digest: "sha256:bdadd7e3183164052687f8d54536b9b46417a76e3a06dcbed4fad133f03275d3" },
  },
});
const publishedPrior = Object.freeze({
  release: "REL-FAM-8977ACC2280DD728", tag: "v1.2.2", version: "1.2.2",
  commit: "b796ec1a97dba26335a5b1a54cb4d8112d768ed1",
  manifest: "fd10e8f9eda0c69b62c476e82a79ac1191cb14efdfbf2b55e8b20ea5b6a4ae0f",
  endpoints: "d7dac95fc23594e9971784131c9d700724690aab6f83d3641d86551452847a7f",
  readback: "9fe3f3c28d1961d82effac56780865527edebdeb103b41fcb4f6a80d24754de9",
});
const priorNames = ["ait-release-family.manifest.json", "ait-release.endpoints.json", "ait-release.endpoint-readback.json"];
const recoveryRows = [
  "apt-standalone-ait-runner-aarch64-unknown-linux-gnu", "apt-standalone-ait-runner-x86_64-unknown-linux-gnu",
  "oci-standalone-ait-runner-aarch64-unknown-linux-gnu", "oci-standalone-ait-runner-x86_64-unknown-linux-gnu",
];
const recoveryInstalls = Object.keys(qualificationRecovery.installs);

function bytes(file) {
  assert(lstatSync(file).isFile(), `not a regular recovery input: ${file}`);
  return readFileSync(file);
}
function digest(content) {
  return createHash("sha256").update(content).digest("hex");
}
function pinnedJson(file, sha256) {
  const content = bytes(file);
  assert.equal(digest(content), sha256, `qualification recovery input differs: ${path.basename(file)}`);
  return JSON.parse(content);
}

export function recoveryCandidate(config) {
  return config?.release?.id === qualificationRecovery.release;
}

export function selectQualificationRecovery(authorityFile) {
  const config = JSON.parse(bytes(authorityFile));
  if (!recoveryCandidate(config)) return false;
  pinnedJson(authorityFile, qualificationRecovery.authoritySha256);
  assert.equal(config.release.source_commit, qualificationRecovery.product);
  return true;
}

export function verifiedPriorComponents(directory, version, pythonVersion) {
  assert.equal(version, publishedPrior.version, "prior release version differs from the reviewed predecessor");
  assert.equal(pythonVersion, publishedPrior.version, "prior Python version differs from the reviewed predecessor");
  const manifest = pinnedJson(path.join(directory, priorNames[0]), publishedPrior.manifest);
  const endpoints = pinnedJson(path.join(directory, priorNames[1]), publishedPrior.endpoints);
  assert(manifest.contract === "ait.release.family.frozen/v1" && manifest.release_id === publishedPrior.release &&
    manifest.tag === publishedPrior.tag && manifest.version === version &&
    endpoints.contract === "ait.release.family.endpoints/v1" && endpoints.release.id === manifest.release_id &&
    endpoints.release.tag === manifest.tag && endpoints.release.version === manifest.version &&
    endpoints.release.python_version === pythonVersion && endpoints.release.source_commit === publishedPrior.commit &&
    endpoints.release.frozen_manifest_sha256 === publishedPrior.manifest &&
    endpoints.endpoints.github.repository === qualificationRecovery.repository &&
    endpoints.release.coordinator_commit === manifest.commit_id,
  "published predecessor release, manifest and endpoints differ");
  const components = manifest.family.components;
  const versions = Object.fromEntries(components.map(({ source_repository, version }) => [source_repository, version]));
  assert(components.length === 5 && Object.keys(versions).length === 5 &&
    ["ait-core", "ait-server", "ait-runner", "ait-python", "ait-node"].every(key =>
      typeof versions[key] === "string" && versions[key] === endpoints.component_versions[key]) &&
    Object.keys(endpoints.component_versions).length === 5,
  "published predecessor component inventory differs");
  return versions;
}

export function verifiedPriorOci(directory) {
  const readback = pinnedJson(path.join(directory, priorNames[2]), publishedPrior.readback);
  const oci = readback.endpoints?.oci;
  assert(readback.contract === "ait.release.family.endpoint-readback/v2" &&
    readback.status === "published_after_prepublish_qualification" && readback.release.id === publishedPrior.release &&
    readback.release.source_commit === publishedPrior.commit && readback.release.tag === publishedPrior.tag &&
    readback.release.endpoint_config_sha256 === publishedPrior.endpoints &&
    [oci?.server, oci?.runner].every(value => /^sha256:[0-9a-f]{64}$/.test(value ?? "")),
  "published predecessor OCI digest readback differs");
  return { "ait-server": oci.server, "ait-runner": oci.runner };
}

function verifyPreviousRuns(metadataRoot) {
  const r = qualificationRecovery;
  const read = file => JSON.parse(bytes(path.join(metadataRoot, file)));
  verifyRecoveryOrigin(read("run.json"), read("candidate.json"));
  const jobs = read("jobs.json").flatMap(page => page.jobs);
  const probes = jobs.filter(job => job.name.startsWith("qualify / probe ("));
  const [stage, extraStage] = jobs.filter(job => job.name === "qualify / Freeze the exact non-public installation stage");
  verifyRecoveryStage(stage);
  assert(!extraStage && probes.length === 6 && probes.every(job => job.run_id === r.run && job.run_attempt === r.attempt &&
      job.head_sha === r.control && job.status === "completed" && job.conclusion === "success"),
  "original candidate stage and platform probes did not all pass");
  const selections = [
    ["aggregate", `ait-pre-tag-clean-host-${r.release}`, r.aggregate],
    ...Object.entries(r.installs).map(([id, value]) => [id, `ait-pre-tag-install-${r.release}-${id}`, value]),
  ];
  for (const [key, name, expected] of selections) verifyOriginalArtifact(read(`${key}.json`), name, expected);
  const priorRun = read("prior-publication-run.json");
  const priorArtifact = read("prior-publication-artifact.json");
  assert(priorRun.id === r.priorPublication.run && priorRun.run_attempt === 1 && priorRun.head_branch === "main" &&
    priorRun.head_sha === publishedPrior.commit && priorRun.repository?.full_name === r.repository &&
    priorRun.path === ".github/workflows/pypi-publish.yml" && priorRun.event === "workflow_dispatch" &&
    priorRun.status === "completed" && priorRun.conclusion === "success" &&
    priorArtifact.id === r.priorPublication.artifact && priorArtifact.digest === r.priorPublication.digest &&
    priorArtifact.name === `ait-endpoint-publication-${publishedPrior.release}` && priorArtifact.expired === false &&
    priorArtifact.workflow_run.id === r.priorPublication.run && priorArtifact.workflow_run.head_sha === publishedPrior.commit,
  "published predecessor OCI workflow or artifact differs");
  const tags = bytes(path.join(metadataRoot, "prior-tag.txt")).toString("utf8").trim().split("\n").map(line => line.split("\t"));
  const ref = `refs/tags/${publishedPrior.tag}`;
  const peeled = tags.filter(([, name]) => name === `${ref}^{}`);
  const tag = tags.filter(([, name]) => name === ref);
  assert(tag.length === 1 && peeled.length === 1 && tags.length === 2 && peeled[0][0] === publishedPrior.commit,
    "prior immutable tag no longer resolves to the reviewed product");
}

export function verifyRecoveryOrigin(run, artifact) {
  const r = qualificationRecovery;
  assert(run.id === r.run && run.run_attempt === r.attempt && run.head_sha === r.control &&
    run.head_branch === "release-123-d-assembly" && run.repository?.full_name === r.repository &&
    run.path === ".github/workflows/ait-release-pre-tag-qualification.yml" && run.event === "workflow_dispatch" &&
    run.status === "completed" && run.conclusion === "failure", "original qualification attempt differs");
  verifyOriginalArtifact(artifact, `ait-pre-tag-candidate-${r.release}`, r.candidate);
}

export function verifyRecoveryStage(job) {
  const r = qualificationRecovery;
  assert(job?.id === r.stageJob && job.name === "qualify / Freeze the exact non-public installation stage" &&
    job.run_id === r.run && job.run_attempt === r.attempt && job.head_sha === r.control &&
    job.status === "completed" && job.conclusion === "success",
  "original candidate staging job is not the selected successful job");
}

function verifyOriginalArtifact(artifact, name, expected) {
  const r = qualificationRecovery;
  assert(artifact.id === expected.id && artifact.digest === expected.digest && artifact.expired === false &&
    artifact.workflow_run?.id === r.run && artifact.workflow_run.head_sha === r.control &&
    artifact.name === name, `original qualification artifact differs: ${name}`);
}

export function prepareQualificationRecovery(metadataRoot, priorRoot, aggregateRoot, candidateRoot, outputRoot) {
  verifyPreviousRuns(metadataRoot);
  const r = qualificationRecovery;
  const versions = verifiedPriorComponents(priorRoot, publishedPrior.version, publishedPrior.version);
  const oci = verifiedPriorOci(priorRoot);
  const summary = pinnedJson(path.join(aggregateRoot, "ait-release.clean-host-status.json"), r.aggregate.status);
  const matrix = JSON.parse(bytes(path.join(candidateRoot, "ait-release.clean-host-matrix.json")));
  assert(summary.status === "blocked" && summary.release.id === r.release && summary.release.source_commit === r.product &&
    summary.release.candidate_artifact_digest === r.candidate.digest && summary.matrix.expected_rows === 32 &&
    summary.matrix.admitted_rows === 4 && summary.failures.length === 28 && summary.evidence_inventory.length === 32 &&
    summary.release.endpoint_config_sha256 === r.authoritySha256 &&
    summary.release.operator_status_sha256 === digest(bytes(path.join(candidateRoot, "ait-release.prepublish-candidate.json"))) &&
    matrix.rows.length === 32 && new Set(matrix.rows.map(row => row.id)).size === 32,
  "original qualification aggregate does not preserve the exact blocked candidate");
  pinnedJson(path.join(candidateRoot, "ait-release.endpoints.authority.json"), r.authoritySha256);
  mkdirSync(outputRoot);
  mkdirSync(path.join(outputRoot, "rows"));
  mkdirSync(path.join(outputRoot, "installs"));
  mkdirSync(path.join(outputRoot, "original-install-rows"));
  for (const name of priorNames) writeFileSync(path.join(outputRoot, name), bytes(path.join(priorRoot, name)), { flag: "wx" });
  writeFileSync(path.join(outputRoot, "original-aggregate.json"),
    bytes(path.join(aggregateRoot, "ait-release.clean-host-status.json")), { flag: "wx" });
  for (const id of [...recoveryRows, ...recoveryInstalls]) {
    const relative = `rows/${id}.json`;
    const [entry, extra] = summary.evidence_inventory.filter(row => row.path === relative);
    assert(entry && !extra && matrix.rows.some(row => row.id === id), `missing original qualification row: ${id}`);
    const file = path.join(aggregateRoot, relative);
    const row = pinnedJson(file, entry.sha256);
    const whole = recoveryRows.includes(id);
    assert(row.row.id === id && row.status === (whole ? "pass" : "fail") &&
      row.phases.install.status === "pass" && (!whole || row.phases.upgrade.status === "pass") &&
      (whole ? [row.phases.install, row.phases.upgrade] : [row.phases.install]).every(phase =>
        Number(phase.runner.run_id) === r.run && Number(phase.runner.run_attempt) === r.attempt &&
        phase.release.candidate_artifact_digest === r.candidate.digest),
    `original qualification phase did not pass as recorded: ${id}`);
    if (id.startsWith("oci-standalone-ait-runner-")) {
      const installed = row.phases.upgrade.commands.find(command => command.label === "OCI image digest readback");
      assert(installed?.exit_status === 0 && JSON.parse(installed.stdout_tail).includes(
        `ghcr.io/${r.repository.split("/")[0]}/ait-runner@${oci["ait-runner"]}`),
      `the prior OCI Runner image in the original upgrade differs: ${id}`);
    }
    if (whole) writeFileSync(path.join(outputRoot, relative), bytes(file), { flag: "wx" });
    else {
      const install = bytes(path.join(metadataRoot, id, "install.json"));
      assert.deepEqual(JSON.parse(install), row.phases.install, `standalone install artifact differs from original row: ${id}`);
      writeFileSync(path.join(outputRoot, "installs", `${id}.json`), install, { flag: "wx" });
      writeFileSync(path.join(outputRoot, "original-install-rows", `${id}.json`), bytes(file), { flag: "wx" });
    }
  }
  return {
    install: { include: matrix.rows.filter(row => !recoveryRows.includes(row.id) && !recoveryInstalls.includes(row.id)) },
    upgrade: { include: matrix.rows.filter(row => !recoveryRows.includes(row.id)) },
    prior: versions,
    candidateStatus: summary.release.operator_status_sha256,
  };
}

export function verifyRecoveryQualification(root, config, artifactDigest, run, attempt) {
  const r = qualificationRecovery;
  assert(artifactDigest === r.candidate.digest && Number.isSafeInteger(run) && run > 0 && run !== r.run && attempt === 1,
    "qualification recovery must prove the selected new attempt against the original candidate");
  const versions = verifiedPriorComponents(path.join(root, "published-prior"),
    config.prior_release.version, config.prior_release.python_version);
  const oci = verifiedPriorOci(path.join(root, "published-prior"));
  const original = pinnedJson(path.join(root, "original-aggregate.json"), r.aggregate.status);
  const inventory = new Map(original.evidence_inventory.map(row => [row.path, row.sha256]));
  const rows = readdirSync(path.join(root, "rows"));
  assert.deepEqual(rows.map(name => `rows/${name}`).sort(), [...inventory.keys()].sort(),
    "qualification recovery does not cover the original complete matrix");
  for (const name of rows) {
    assert(/^[a-z0-9_-]+\.json$/.test(name), "qualification recovery row name is invalid");
    const relative = `rows/${name}`;
    const id = name.slice(0, -5);
    if (recoveryRows.includes(id)) {
      pinnedJson(path.join(root, relative), inventory.get(relative));
      continue;
    }
    const row = JSON.parse(bytes(path.join(root, relative)));
    const { install, upgrade } = row.phases;
    assert(row.row.id === id && row.status === "pass" && row.release.candidate_artifact_digest === artifactDigest &&
      upgrade.status === "pass" && Number(upgrade.runner.run_id) === run && Number(upgrade.runner.run_attempt) === attempt,
    `qualification recovery row did not pass in its selected attempt: ${id}`);
    assert.deepEqual(upgrade.observations.verified_prior_components, versions);
    if (recoveryInstalls.includes(id)) {
      const retained = pinnedJson(path.join(root, "original-install-rows", name), inventory.get(relative));
      assert.deepEqual(install, retained.phases.install, `borrowed install evidence differs: ${id}`);
      assert.equal(upgrade.observations.verified_prior_oci_digest, oci["ait-server"], `prior OCI Server digest differs: ${id}`);
    } else {
      assert(install.status === "pass" && Number(install.runner.run_id) === run && Number(install.runner.run_attempt) === attempt,
        `qualification recovery used a different install attempt: ${id}`);
    }
  }
  assert([...recoveryRows, ...recoveryInstalls].every(id => rows.includes(`${id}.json`)),
    "qualification recovery omitted original passing evidence");
  return versions;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const [command, ...args] = process.argv.slice(2);
  try {
    if (command === "select" && args.length === 1) console.log(selectQualificationRecovery(args[0]));
    else if (command === "prepare" && args.length === 5) console.log(JSON.stringify(prepareQualificationRecovery(...args)));
    else if (command === "published-prior" && args.length === 3) console.log(JSON.stringify(verifiedPriorComponents(...args)));
    else if (command === "identity" && args.length === 0) console.log(JSON.stringify(qualificationRecovery));
    else if (command === "origin" && args.length === 2) verifyRecoveryOrigin(...args.map(file => JSON.parse(bytes(file))));
    else if (command === "stage" && args.length === 1) verifyRecoveryStage(JSON.parse(bytes(args[0])));
    else throw new Error("invalid qualification recovery command");
  } catch (error) {
    console.error(error.message);
    process.exitCode = 65;
  }
}
