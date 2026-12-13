#!/usr/bin/env node

import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, lstatSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import path from "node:path";
import { canonicalCommitId, runnerCoreLayout, verifyRunnerCoreLayoutChange, withRunnerSourceAtGit } from "./release_runner_dependency.mjs";

const sha256 = bytes => createHash("sha256").update(bytes).digest("hex");
const readJson = file => JSON.parse(readFileSync(file, "utf8"));

function requireMatch(condition, detail) {
  if (!condition) throw new Error(detail);
}

const published121Git = "af275c842ffc2614cecb1cf64f8ff99c7e2ddea3";
// These two files existed in the published Git tree before the Native export
// began excluding operational controls. The exception belongs to that tree.
const published121ControlFiles = new Map([
  ["ait-server", ".ait-github-publish-ignore"],
  ["ait-runner", ".ait-external/ait-core/.ait-github-publish-ignore"],
]);

function git(root, args) {
  const result = spawnSync("git", ["--no-replace-objects", "-C", root, ...args], { maxBuffer: 8 * 1024 * 1024 });
  requireMatch(result.status === 0, `published Git evidence unavailable: ${args[0]}`);
  return result.stdout;
}

function selectedCommit(row, field, legacy) {
  const commit = canonicalCommitId(row?.[field]);
  const previous = canonicalCommitId(row?.[legacy]);
  requireMatch((commit || previous) && (!row[field] || commit) && (!row[legacy] || previous) &&
    (!commit || !previous || commit === previous), `invalid or conflicting retained source identity: ${field}`);
  return commit ?? previous;
}

function publishedSourceFiles(gitRoot, gitCommit, repo, excluded) {
  const expected = new Map();
  const prefix = `${repo}/`;
  const listing = git(gitRoot, ["ls-tree", "-r", "-l", "-z", gitCommit, "--", repo]);
  const records = new TextDecoder("utf-8", { fatal: true }).decode(listing).split("\0");
  requireMatch(records.pop() === "", `published Git listing is incomplete: ${repo}`);
  for (const record of records) {
    const match = /^(100644|100755) blob ([0-9a-f]{40}) +([0-9]+)\t(.+)$/u.exec(record);
    requireMatch(match?.[4].startsWith(prefix), `invalid published Git source file in ${repo}`);
    const relative = match[4].slice(prefix.length);
    const size = Number(match[3]);
    requireMatch(Number.isSafeInteger(size) && !expected.has(relative) &&
      relative.split("/").every(part => part !== "" && part !== "." && part !== ".." && !/[\t\r\n]/u.test(part)),
    `invalid published Git source entry: ${relative}`);
    expected.set(relative, { mode: match[1], blob: match[2], size });
  }
  requireMatch(expected.size > 0 && (!excluded || expected.delete(excluded)), `published Git source inventory differs: ${repo}`);
  return expected;
}

function gitFileIdentity(bytes, mode) {
  return { mode, blob: createHash("sha1").update(`blob ${bytes.length}\0`).update(bytes).digest("hex"), size: bytes.length };
}

function verifyCurrentTree(root, expected, declaredDigest) {
  const directories = new Set();
  for (const file of expected.keys()) {
    for (let directory = path.posix.dirname(file); directory !== "."; directory = path.posix.dirname(directory)) {
      directories.add(directory);
    }
  }
  const inventory = [];
  function walk(relative) {
    const absolute = path.join(root, relative);
    requireMatch(lstatSync(absolute).isDirectory(), `retained source directory is missing or linked: ${absolute}`);
    for (const entry of readdirSync(absolute, { withFileTypes: true })) {
      const file = relative ? `${relative}/${entry.name}` : entry.name;
      if (entry.isDirectory() && directories.has(file)) {
        walk(file);
        continue;
      }
      const original = expected.get(file);
      requireMatch(entry.isFile() && original, `unexpected retained source entry: ${file}`);
      const filePath = path.join(root, file);
      const metadata = lstatSync(filePath);
      const mode = (metadata.mode & 0o100) === 0 ? "100644" : "100755";
      requireMatch(metadata.isFile() && metadata.size === original.size && mode === original.mode,
        `retained source size or Git executable mode differs: ${file}`);
      const bytes = readFileSync(filePath);
      requireMatch(gitFileIdentity(bytes, mode).blob === original.blob, `retained source bytes differ from published Git: ${file}`);
      inventory.push({ path: Buffer.from(file, "utf8"), row: `${bytes.length}\t${sha256(bytes)}\t${file}\n` });
    }
  }
  walk("");
  inventory.sort((left, right) => Buffer.compare(left.path, right.path));
  const measured = createHash("sha256");
  for (const file of inventory) measured.update(file.row);
  requireMatch(inventory.length === expected.size && measured.digest("hex") === declaredDigest,
    `retained source inventory or declared export digest differs: ${root}`);
}

function verifyRetainedSources(matrix, published, publicRoot, publishedGitRoot) {
  requireMatch(lstatSync(publicRoot).isDirectory(), "current source root must be a real directory");
  const jobs = matrix.retained.include;
  const currentMap = readJson(path.join(publicRoot, "ait-monorepo-source.json"));
  const familyBytes = readFileSync(path.join(publicRoot, "ait-release-family.json"));
  const family = JSON.parse(familyBytes);
  const verifiedMap = git(publishedGitRoot, ["show", `${published.gitCommit}:ait-monorepo-source.json`]);
  requireMatch(verifiedMap.equals(published.mappingBytes), "published source map bytes differ from original Git");
  requireMatch(currentMap.schema === "ait.release.monorepo-source/v1" &&
    currentMap.public_source_identity === published.mapping.public_source_identity &&
    currentMap.family_version === family.family?.version && currentMap.family_tag === family.family?.tag &&
    currentMap.family_version === matrix.family?.version && currentMap.family_tag === matrix.family?.tag &&
    currentMap.family_manifest_sha256 === sha256(familyBytes), "current family and source map authority differs");
  const repositories = new Set(jobs.map(job => job.repo_name));
  for (const repo of repositories) {
    requireMatch(typeof repo === "string" && /^ait-[a-z]+$/u.test(repo), `invalid retained repository: ${repo}`);
    const priorRows = published.mapping.subtrees.filter(row => row.source_repository === repo);
    const currentRows = currentMap.subtrees.filter(row => row.source_repository === repo);
    const [prior] = priorRows;
    const [current] = currentRows;
    requireMatch(priorRows.length === 1 && currentRows.length === 1 && prior.path === repo && current.path === repo &&
      prior.source_manifest_hash === current.source_manifest_hash &&
      prior.source_snapshot_created_at === current.source_snapshot_created_at,
    `retained source map identity differs: ${repo}`);
    const commit = selectedCommit(current, "source_commit", "source_snapshot");
    const components = family.components.filter(component => component.source_repository === repo);
    requireMatch(components.length > 0 && commit === selectedCommit(prior, "source_commit", "source_snapshot") &&
      jobs.filter(job => job.repo_name === repo).every(job => job.source_commit === commit &&
        components.every(component => selectedCommit(component, "source_commit", "source_snapshot") === commit &&
          component.version === job.version)), `retained component version or source commit differs: ${repo}`);
    const excluded = published.gitCommit === published121Git && currentMap.coordinator_commit
      ? published121ControlFiles.get(repo) : undefined;
    const layoutChanged = repo === "ait-runner" && runnerCoreLayout(published.mapping) !== runnerCoreLayout(currentMap);
    requireMatch(excluded || layoutChanged || prior.exported_content_sha256 === current.exported_content_sha256,
      `retained source export digest differs: ${repo}`);
    const expected = publishedSourceFiles(publishedGitRoot, published.gitCommit, repo, excluded);
    if (layoutChanged) {
      withRunnerSourceAtGit(publishedGitRoot, published.gitCommit, (original, originalMode) => {
        const transition = verifyRunnerCoreLayoutChange(original, publicRoot, published.mapping, currentMap, originalMode);
        for (const relative of transition.removed) {
          requireMatch(expected.delete(relative.slice("ait-runner/".length)) || excluded === relative.slice("ait-runner/".length),
            `Runner's original published dependency path was not verified: ${relative}`);
        }
        for (const relative of transition.added) {
          const file = path.join(publicRoot, relative);
          const mode = (lstatSync(file).mode & 0o100) === 0 ? "100644" : "100755";
          expected.set(relative.slice("ait-runner/".length), gitFileIdentity(readFileSync(file), mode));
        }
        if (transition.beforePath !== transition.afterPath) {
          const cargo = readFileSync(path.join(original, "ait-runner/Cargo.toml"), "utf8");
          const originalPath = `path = "${transition.beforePath}"`;
          requireMatch(cargo.split(originalPath).length === 2, "published Runner Cargo path rewrite is ambiguous");
          expected.set("Cargo.toml", gitFileIdentity(
            Buffer.from(cargo.replace(originalPath, `path = "${transition.afterPath}"`)), expected.get("Cargo.toml").mode));
        }
      });
    }
    verifyCurrentTree(path.join(publicRoot, repo), expected, current.exported_content_sha256);
  }
}

function safeRelative(file) {
  requireMatch(typeof file === "string" && file.split("/").every(part =>
    /^[A-Za-z0-9_.-]+$/u.test(part) && part !== "." && part !== ".." && !part.startsWith("-")),
  `invalid retained artifact path: ${file}`);
  return file;
}

function archiveEntry(archive, entry, limit) {
  const result = spawnSync("unzip", ["-p", archive, safeRelative(entry)], { maxBuffer: limit });
  requireMatch(result.status === 0, `retained archive entry unavailable: ${entry}`);
  return result.stdout;
}

function stageArchiveArtifact(archive, receiptFile, entry, size, digest, mode) {
  const bytes = archiveEntry(archive, entry, size + 1);
  requireMatch(bytes.length === size && sha256(bytes) === digest, `published artifact digest differs: ${receiptFile}/${entry}`);
  const output = path.join(path.dirname(receiptFile), entry);
  mkdirSync(path.dirname(output), { recursive: true });
  writeFileSync(output, bytes, { flag: "wx", mode });
}

function readPublishedAuthority(root) {
  const release = readJson(path.join(root, "github-release.json"));
  const run = readJson(path.join(root, "prior-run.json"));
  const artifacts = readJson(path.join(root, "prior-run-artifacts.json")).artifacts;
  const tag = readJson(path.join(root, "prior-tag.json"));
  const frozenBytes = readFileSync(path.join(root, "ait-release-family.manifest.json"));
  const authorityBytes = readFileSync(path.join(root, "ait-release.pre-tag-candidate-authority.json"));
  const mappingBytes = readFileSync(path.join(root, "ait-monorepo-source.json"));
  const frozen = JSON.parse(frozenBytes);
  const authority = JSON.parse(authorityBytes);
  const mapping = JSON.parse(mappingBytes);
  const { release: prior, source_dossier: dossier } = authority;
  const gitCommit = prior?.source_commit;
  const publishedAsset = (name, bytes) => release.assets.some(asset =>
    asset.name === name && asset.size === bytes.length && asset.digest === `sha256:${sha256(bytes)}`);
  requireMatch(release.draft === false && release.prerelease === false && release.tag_name === prior?.tag &&
    tag.tag === prior.tag && tag.object?.type === "commit" && tag.object.sha === gitCommit &&
    /^[0-9a-f]{40}$/u.test(gitCommit ?? "") &&
    authority.contract === "ait.release.family.pre-tag-candidate-authority/v1" &&
    publishedAsset("ait-release.pre-tag-candidate-authority.json", authorityBytes) &&
    publishedAsset("ait-release-family.manifest.json", frozenBytes) &&
    prior.frozen_manifest_sha256 === sha256(frozenBytes) &&
    frozen.contract === "ait.release.family.frozen/v1" && frozen.release_id === prior.id &&
    frozen.version === prior.version && frozen.tag === prior.tag && frozen.channel === "stable" &&
    mapping.schema === "ait.release.monorepo-source/v1" && mapping.family_tag === prior.tag &&
    mapping.family_manifest_sha256 === frozen.family_manifest_sha256 &&
    run.id === dossier?.workflow_run_id && run.run_attempt === dossier.workflow_run_attempt &&
    run.name === "ait release component receipts" && run.path === ".github/workflows/ait-release-component-receipts.yml" &&
    run.status === "completed" && run.conclusion === "success" && run.head_sha === gitCommit &&
    dossier.workflow_control_commit === gitCommit, "published family or original Gate D authority differs");
  return { release, frozen, frozenBytes, mapping, mappingBytes, gitCommit, run, artifacts };
}

function stageReceipt(job, published, source, destination) {
  const planned = job.published_receipt;
  const receiptPath = safeRelative(planned.receipt_path);
  const record = published.frozen.component_receipts.find(row => row.path === receiptPath);
  const subtree = published.mapping.subtrees.find(row => row.source_repository === job.repo_name);
  const original = published.artifacts.filter(row => row.name === job.receipt_artifact && row.expired === false &&
    row.workflow_run?.id === published.run.id && /^[0-9]+$/u.test(String(row.id)));
  requireMatch(planned.release_id === published.frozen.release_id && planned.tag === published.frozen.tag &&
    planned.git_commit === published.gitCommit && record?.git_commit === published.gitCommit &&
    record.repo_name === job.repo_name && record.version === job.version &&
    record.sha256 === planned.receipt_sha256 && original.length === 1 &&
    canonicalCommitId(record.source_commit ?? record.snapshot_id) === job.source_commit &&
    canonicalCommitId(subtree?.source_commit ?? subtree?.source_snapshot) === job.source_commit,
  `published receipt identity differs: ${job.receipt_artifact}`);
  const archive = path.join(source, "retained-archives", `${original[0].id}.zip`);
  requireMatch(original[0].digest === `sha256:${sha256(readFileSync(archive))}`,
    `published receipt archive digest differs: ${job.receipt_artifact}`);
  const receiptBytes = archiveEntry(archive, path.posix.basename(receiptPath), 8 * 1024 * 1024);
  requireMatch(sha256(receiptBytes) === record.sha256, `published receipt digest differs: ${receiptPath}`);
  const receipt = JSON.parse(receiptBytes);
  requireMatch(receipt.contract === "ait.release.public-git.receipt/v1" && receipt.repo_name === job.repo_name &&
    receipt.version === job.version && (receipt.target ?? "portable") === job.target &&
    canonicalCommitId(receipt.source_commit ?? receipt.snapshot_id) === job.source_commit &&
    receipt.authority?.git_commit === published.gitCommit &&
    receipt.authority.source_mapping_sha256 === sha256(published.mappingBytes),
  `published raw receipt authority differs: ${receiptPath}`);

  const receiptFile = path.join(destination, "receipts", receiptPath);
  mkdirSync(path.dirname(receiptFile), { recursive: true });
  writeFileSync(receiptFile, receiptBytes, { flag: "wx" });
  const frozenArtifacts = published.frozen.artifacts.filter(row => row.source_receipt === receiptPath);
  requireMatch(planned.artifacts.length === job.expected_component_artifact_count &&
    frozenArtifacts.length === planned.artifacts.length, `published artifact count differs: ${receiptPath}`);
  for (const artifact of planned.artifacts) {
    const { component, ecosystem, kind, target, source_path: entry, size_bytes: size, sha256: digest } = artifact;
    requireMatch(Number.isSafeInteger(size) && size > 0 && frozenArtifacts.some(row => row.component === component &&
      row.ecosystem === ecosystem && row.kind === kind && row.target === target && row.source_path === entry &&
      row.size_bytes === size && row.sha256 === digest) && published.release.assets.some(asset =>
      asset.size === size && asset.digest === `sha256:${digest}`), `published artifact authority differs: ${receiptPath}/${entry}`);
    stageArchiveArtifact(archive, receiptFile, entry, size, digest, kind === "native-executable" ? 0o755 : 0o644);
  }

  const receiptMaterials = receipt.artifacts.filter(row => row.role === "license-material");
  const publishedMaterials = published.frozen.license_material.filter(row => row.source_receipts?.includes(receiptPath));
  requireMatch(receiptMaterials.length === 2 && publishedMaterials.length === 2 &&
    receiptMaterials.some(row => row.material_role === "license") &&
    receiptMaterials.some(row => row.material_role === "notice"), `published license and notice inventory differs: ${receiptPath}`);
  for (const material of receiptMaterials) {
    const { material_role: role, declared_path: declared, path: entry, size_bytes: size, sha256: digest } = material;
    // The frozen ledger may record another target's path for shared material.
    requireMatch(Number.isSafeInteger(size) && size > 0 && publishedMaterials.some(row =>
      row.role === "license-material" && row.material_role === role && row.declared_path === declared &&
      row.source_repository === job.repo_name && row.size_bytes === size && row.sha256 === digest &&
      canonicalCommitId(row.source_commit ?? row.source_snapshot) === job.source_commit),
    `published license material authority differs: ${receiptPath}/${entry}`);
    stageArchiveArtifact(archive, receiptFile, entry, size, digest, 0o644);
  }
}

const [matrixFile, source, output, publicRoot, publishedGitRoot] = process.argv.slice(2);
try {
  requireMatch([matrixFile, source, output, publicRoot, publishedGitRoot].every(file =>
    typeof file === "string" && path.isAbsolute(file)) && !existsSync(output),
  "usage: release_retained_receipts.mjs <receipt-matrix> <published-evidence> <new-output> <current-source-root> <published-git-root> (absolute paths)");
  const matrix = readJson(matrixFile);
  requireMatch(matrix.contract === "ait.release.receipt-matrix/v1" && Array.isArray(matrix.retained?.include) &&
    matrix.retained.include.length > 0, "missing retained component receipt plan");
  const published = readPublishedAuthority(source);
  verifyRetainedSources(matrix, published, publicRoot, publishedGitRoot);
  const temporary = mkdtempSync(path.join(path.dirname(output), ".retained-receipts-"));
  try {
    for (const job of matrix.retained.include) stageReceipt(job, published, source, temporary);
    writeFileSync(path.join(temporary, "ait-release-family.manifest.json"), published.frozenBytes);
    writeFileSync(path.join(temporary, "ait-monorepo-source.json"), published.mappingBytes);
    renameSync(temporary, output);
  } finally {
    rmSync(temporary, { recursive: true, force: true });
  }
  process.stdout.write(`${output}\n`);
} catch (error) {
  process.stderr.write(`${error.message}\n`);
  process.exitCode = 65;
}
