#!/usr/bin/env node

import { execFileSync } from "node:child_process";
import path from "node:path";
import { CLI_INVENTORY_PATHS, CLI_INVENTORY_VERSION_MARKER, CORE_CLI_CONFORMANCE_PATH, cliInventoryText, projectCoreCliInventoryVersion,
  projectCoreCliConformanceVersion } from "./release_native_workflow.mjs";
import { isBomCutoverVersion, isCmtCommitId, nativeCommitId, runnerCoreLayout,
  verifyRunnerCoreLayoutChange, withRunnerSourceAtGit } from "./release_runner_dependency.mjs";

function fail(message) {
  process.stderr.write(`${message}\n`);
  process.exit(65);
}

function usage(message) {
  if (message) process.stderr.write(`${message}\n`);
  process.stderr.write(
    "usage: release_pre_rc_delta.mjs --repository <git-root> --qualified-commit <sha> --release-commit <sha>\n",
  );
  process.exit(64);
}

const options = {};
for (let index = 2; index < process.argv.length; index += 2) {
  const key = process.argv[index];
  const value = process.argv[index + 1];
  if (!key?.startsWith("--") || value === undefined || options[key]) {
    usage("invalid or repeated pre-RC delta option");
  }
  options[key] = value;
}

const repository = options["--repository"];
const qualifiedCommit = options["--qualified-commit"];
const releaseCommit = options["--release-commit"];
if (!repository || !qualifiedCommit || !releaseCommit) usage();
if (!/^[0-9a-f]{40}$/.test(qualifiedCommit) || !/^[0-9a-f]{40}$/.test(releaseCommit)) {
  usage("pre-RC commits must be full lowercase Git identities");
}

function git(args, encoding = "utf8") {
  try {
    return execFileSync("git", ["-C", repository, ...args], {
      encoding,
      maxBuffer: 32 * 1024 * 1024,
      stdio: ["ignore", "pipe", "pipe"],
    });
  } catch (error) {
    const detail = error.stderr?.toString().trim();
    fail(detail || `Git operation failed: ${args.join(" ")}`);
  }
}

const root = git(["rev-parse", "--show-toplevel"]).trim();
if (path.resolve(root) !== path.resolve(repository)) {
  fail("pre-RC delta repository must be the canonical Git root");
}

const lineage = git(["rev-list", "--parents", "-n", "1", releaseCommit]).trim().split(/\s+/);
if (lineage.length !== 2 || lineage[0] !== releaseCommit || lineage[1] !== qualifiedCommit) {
  fail("release commit must be the single direct child of the qualified repair commit");
}

function jsonAt(commit, relativePath) {
  const text = git(["show", `${commit}:${relativePath}`]);
  try {
    return JSON.parse(text);
  } catch {
    fail(`invalid JSON at ${commit}:${relativePath}`);
  }
}

function optionalJsonAt(commit, relativePath) {
  const matches = git([
    "ls-tree",
    "-r",
    "--name-only",
    commit,
    "--",
    relativePath,
  ])
    .trim()
    .split("\n")
    .filter(Boolean);
  if (matches.length === 0) return undefined;
  if (matches.length !== 1 || matches[0] !== relativePath) {
    fail(`ambiguous Git path at ${commit}:${relativePath}`);
  }
  return jsonAt(commit, relativePath);
}

const qualifiedFamily = jsonAt(qualifiedCommit, "ait-release-family.json");
const releaseFamily = jsonAt(releaseCommit, "ait-release-family.json");
const oldVersion = qualifiedFamily?.family?.version;
const newVersion = releaseFamily?.family?.version;
const oldMatch = /^([0-9]+\.[0-9]+\.[0-9]+)-rc\.([1-9][0-9]*)$/.exec(oldVersion ?? "");
const newRcMatch = /^([0-9]+\.[0-9]+\.[0-9]+)-rc\.([1-9][0-9]*)$/.exec(newVersion ?? "");
const newStableMatch = /^[0-9]+\.[0-9]+\.[0-9]+$/.exec(newVersion ?? "");
const oldStableMatch = /^([0-9]+)\.([0-9]+)\.([0-9]+)$/.exec(oldVersion ?? "");
const newStableParts = /^([0-9]+)\.([0-9]+)\.([0-9]+)$/.exec(newVersion ?? "");
const rcAdvance =
  oldMatch !== null &&
  newRcMatch !== null &&
  oldMatch[1] === newRcMatch[1] &&
  Number(newRcMatch[2]) === Number(oldMatch[2]) + 1;
const stablePromotion =
  oldMatch !== null &&
  newStableMatch !== null &&
  oldMatch[1] === newVersion;
const stablePatchAdvance =
  oldStableMatch !== null &&
  newStableParts !== null &&
  oldStableMatch[1] === newStableParts[1] &&
  oldStableMatch[2] === newStableParts[2] &&
  Number(newStableParts[3]) === Number(oldStableMatch[3]) + 1;
const stableMinorAdvance =
  oldStableMatch !== null &&
  newStableParts !== null &&
  oldStableMatch[1] === newStableParts[1] &&
  Number(newStableParts[2]) === Number(oldStableMatch[2]) + 1 &&
  Number(newStableParts[3]) === 0;
if (
  !(rcAdvance || stablePromotion || stablePatchAdvance || stableMinorAdvance) ||
  releaseFamily.family.tag !== `v${newVersion}`
) {
  fail(
    "release delta must advance exactly one canonical RC ordinal, promote the qualified RC base to its stable version, or advance a qualified stable base by exactly one patch version or one minor version with a reset patch",
  );
}

const expectedSourceRepositories = [
  "ait-core",
  "ait-node",
  "ait-python",
  "ait-runner",
  "ait-server",
];

function pep440Form(version) {
  return version.replace(/-rc\.([1-9][0-9]*)$/, "rc$1");
}

function semverForm(version) {
  return version.replace(/rc([1-9][0-9]*)$/, "-rc.$1");
}

function repositoryVersions(family, label) {
  const familyVer = family?.family?.version;
  const map = new Map();
  for (const repo of expectedSourceRepositories) {
    const rows = (family?.components ?? []).filter((c) =>
      c?.source_repository === repo ||
      (!c?.source_repository && (c?.id === repo || (repo === "ait-core" && c?.id === "ait"))));
    if (rows.length === 0) {
      map.set(repo, repo === "ait-python" ? pep440Form(familyVer) : familyVer);
      continue;
    }
    const versions = [...new Set(rows.map((r) => r.version))];
    if (versions.length !== 1 || typeof versions[0] !== "string") {
      fail(`${label} repository version for ${repo} is ambiguous`);
    }
    const ver = versions[0];
    const scheme = rows[0].version_scheme;
    if (scheme === "family" && ver !== familyVer) fail(`${label} ${repo} differs from family version`);
    if (scheme === "pep440" && ver !== pep440Form(familyVer)) fail(`${label} ${repo} differs from family python version`);
    map.set(repo, ver);
  }
  return map;
}

const qualifiedRepoVersions = repositoryVersions(qualifiedFamily, "qualified");
const releaseRepoVersions = repositoryVersions(releaseFamily, "release");
for (const repo of expectedSourceRepositories) {
  const qVer = qualifiedRepoVersions.get(repo);
  const rVer = releaseRepoVersions.get(repo);
  const isPython = repo === "ait-python";
  const expectedNew = isPython ? pep440Form(newVersion) : newVersion;
  if (qVer === rVer) {
    if (newStableMatch && /(?:-rc\.|rc)/.test(rVer)) {
      fail(`${repo} retains prerelease version ${rVer} in stable release ${newVersion}`);
    }
    continue;
  }
  if (rVer !== expectedNew) {
    fail(`${repo} version transition ${qVer} -> ${rVer} does not match release target ${expectedNew}`);
  }
}
const oldPython = qualifiedRepoVersions.get("ait-python");
const newPython = releaseRepoVersions.get("ait-python");

function sourceSnapshots(mapping, version, label) {
  if (
    mapping?.schema !== "ait.release.monorepo-source/v1" ||
    mapping.family_version !== version ||
    mapping.family_tag !== `v${version}` ||
    !Array.isArray(mapping.subtrees) ||
    mapping.subtrees.length !== expectedSourceRepositories.length
  ) {
    fail(`${label} monorepo mapping authority is invalid`);
  }
  const snapshots = new Map();
  for (const subtree of mapping.subtrees) {
    const repositoryName = subtree?.source_repository;
    const rawPin = subtree?.source_commit ?? subtree?.source_snapshot;
    const snapshot = nativeCommitId(rawPin);
    if (
      !expectedSourceRepositories.includes(repositoryName) ||
      !snapshot ||
      snapshots.has(repositoryName)
    ) {
      fail(`${label} monorepo mapping Snapshot authority is invalid`);
    }
    snapshots.set(repositoryName, snapshot);
  }
  if (expectedSourceRepositories.some((name) => !snapshots.has(name))) {
    fail(`${label} monorepo mapping repository inventory is invalid`);
  }
  if (new Set(snapshots.values()).size !== snapshots.size) {
    fail(`${label} monorepo mapping Snapshot authority is ambiguous`);
  }
  return snapshots;
}

const qualifiedMapping = jsonAt(qualifiedCommit, "ait-monorepo-source.json");
const releaseMapping = jsonAt(releaseCommit, "ait-monorepo-source.json");
const qualifiedSnapshots = sourceSnapshots(qualifiedMapping, oldVersion, "qualified");
const releaseSnapshots = sourceSnapshots(releaseMapping, newVersion, "release");
const authoritySnapshotTransitions = expectedSourceRepositories
  .map((sourceRepository) => ({
    source_repository: sourceRepository,
    qualified_snapshot: qualifiedSnapshots.get(sourceRepository),
    release_snapshot: releaseSnapshots.get(sourceRepository),
  }))
  .filter((row) => row.qualified_snapshot !== row.release_snapshot);

function canonicalJson(value) {
  if (Array.isArray(value)) return value.map(canonicalJson);
  if (value !== null && typeof value === "object") {
    return Object.fromEntries(
      Object.keys(value)
        .sort()
        .map((key) => [key, canonicalJson(value[key])]),
    );
  }
  return value;
}

function familyWithoutComponentSnapshots(family, label) {
  if (!Array.isArray(family?.components)) {
    fail(`${label} family component inventory is invalid`);
  }
  return canonicalJson({
    ...family,
    components: family.components.map((component) => {
      if (
        component === null ||
        typeof component !== "object" ||
        Array.isArray(component)
      ) {
        fail(`${label} family component inventory is invalid`);
      }
      const normalized = { ...component };
      delete normalized.source_snapshot;
      delete normalized.source_commit;
      return normalized;
    }),
  });
}

function componentSourceSnapshots(family, label, allowUnbound = false) {
  if (!Array.isArray(family?.components)) {
    fail(`${label} component family Snapshot inventory is invalid`);
  }
  const bomCommitMode = family.components.some((c) =>
    Object.hasOwn(c ?? {}, "source_commit") || ["component", "component_pep440"].includes(c?.version_scheme));
  const rawPin = (c) => c?.source_commit ?? c?.source_snapshot;
  const unbound = family.components.filter((component) => rawPin(component) === "unbound").length;
  if (unbound > 0) {
    if (!allowUnbound || unbound !== family.components.length) {
      fail(`${label} component family must be either completely bound or completely unbound`);
    }
    if (family.components.some((component) => !expectedSourceRepositories.includes(component?.source_repository))) {
      fail(`${label} component family Snapshot authority is invalid`);
    }
    return null;
  }
  const snapshots = new Map();
  for (const component of family.components) {
    const repositoryName = component?.source_repository;
    const raw = rawPin(component);
    if (bomCommitMode && (Object.hasOwn(component ?? {}, "source_snapshot") || !isCmtCommitId(component?.source_commit))) {
      fail(`${label} BOM component must use source_commit with CMT- commit IDs`);
    }
    const snapshot = nativeCommitId(raw);
    if (
      !expectedSourceRepositories.includes(repositoryName) ||
      !snapshot
    ) {
      fail(`${label} component family Snapshot authority is invalid`);
    }
    const existing = snapshots.get(repositoryName);
    if (existing !== undefined && existing !== snapshot) {
      fail(`${label} component family Snapshot authority is ambiguous`);
    }
    snapshots.set(repositoryName, snapshot);
  }
  if (expectedSourceRepositories.some((name) => !snapshots.has(name))) {
    fail(`${label} component family Snapshot inventory is invalid`);
  }
  if (new Set(snapshots.values()).size !== snapshots.size) {
    fail(`${label} component family Snapshot authority is ambiguous`);
  }
  return snapshots;
}

function requireEqualSnapshots(left, right, message) {
  if (
    expectedSourceRepositories.some(
      (sourceRepository) => left.get(sourceRepository) !== right.get(sourceRepository),
    )
  ) {
    fail(message);
  }
}

const nestedFamilyPath = "ait-core/ait-release-family.json";
const qualifiedNestedFamily = optionalJsonAt(qualifiedCommit, nestedFamilyPath);
const releaseNestedFamily = optionalJsonAt(releaseCommit, nestedFamilyPath);
if ((qualifiedNestedFamily === undefined) !== (releaseNestedFamily === undefined)) {
  fail("nested core family authority must be present in both pre-RC commits");
}

let componentAuthoritySnapshotTransitions = [];
if (qualifiedNestedFamily !== undefined) {
  const qualifiedRootShape = familyWithoutComponentSnapshots(
    qualifiedFamily,
    "qualified root",
  );
  const qualifiedNestedShape = familyWithoutComponentSnapshots(
    qualifiedNestedFamily,
    "qualified nested core",
  );
  const releaseRootShape = familyWithoutComponentSnapshots(
    releaseFamily,
    "release root",
  );
  const releaseNestedShape = familyWithoutComponentSnapshots(
    releaseNestedFamily,
    "release nested core",
  );
  if (JSON.stringify(qualifiedRootShape) !== JSON.stringify(qualifiedNestedShape)) {
    fail(
      "qualified nested core family may differ from the root family only in component source_snapshot values",
    );
  }
  if (JSON.stringify(releaseRootShape) !== JSON.stringify(releaseNestedShape)) {
    fail(
      "release nested core family may differ from the root family only in component source_snapshot values",
    );
  }

  const qualifiedComponentSnapshots = componentSourceSnapshots(
    qualifiedNestedFamily,
    "qualified nested core",
    true,
  );
  const releaseNestedSnapshots = componentSourceSnapshots(
    releaseNestedFamily,
    "release nested core",
    true,
  );
  if ((qualifiedComponentSnapshots === null) !== (releaseNestedSnapshots === null)) {
    fail("nested core family binding state must agree between pre-RC commits");
  }
  const qualifiedRootSnapshots = componentSourceSnapshots(
    qualifiedFamily,
    "qualified root",
  );
  const releaseComponentSnapshots = componentSourceSnapshots(
    releaseFamily,
    "release root",
  );
  requireEqualSnapshots(
    qualifiedRootSnapshots,
    qualifiedSnapshots,
    "qualified root family and monorepo mapping Snapshot authorities disagree",
  );
  requireEqualSnapshots(
    releaseComponentSnapshots,
    releaseSnapshots,
    "release root family and monorepo mapping Snapshot authorities disagree",
  );
  if (qualifiedComponentSnapshots !== null) {
    requireEqualSnapshots(
      qualifiedComponentSnapshots,
      releaseNestedSnapshots,
      "release nested core family rewrites qualified component source_snapshot values",
    );
    componentAuthoritySnapshotTransitions = expectedSourceRepositories
      .map((sourceRepository) => ({
        source_repository: sourceRepository,
        qualified_snapshot: qualifiedComponentSnapshots.get(sourceRepository),
        release_snapshot: releaseComponentSnapshots.get(sourceRepository),
      }))
      .filter((row) => row.qualified_snapshot !== row.release_snapshot);
  }
}

function dotEscaped(value, slashCount) {
  return value.replaceAll(".", `${"\\".repeat(slashCount)}.`);
}

const tokenTransitions = [
  ...(oldPython !== newPython ? [{ release: newPython, qualified: oldPython }] : []),
  { release: newVersion, qualified: oldVersion },
  ...[1, 2].flatMap((slashCount) => [
    ...(oldPython !== newPython ? [{
      release: dotEscaped(newPython, slashCount),
      qualified: dotEscaped(oldPython, slashCount),
    }] : []),
    {
      release: dotEscaped(newVersion, slashCount),
      qualified: dotEscaped(oldVersion, slashCount),
    },
  ]),
  ...expectedSourceRepositories.flatMap((repo) => {
    const qVer = qualifiedRepoVersions.get(repo);
    const rVer = releaseRepoVersions.get(repo);
    if (qVer === rVer) return [];
    return [
      { release: rVer, qualified: qVer },
      { release: dotEscaped(rVer, 1), qualified: dotEscaped(qVer, 1) },
      { release: dotEscaped(rVer, 2), qualified: dotEscaped(qVer, 2) },
    ];
  }),
  ...authoritySnapshotTransitions.map((row) => ({
    release: row.release_snapshot,
    qualified: row.qualified_snapshot,
  })),
  ...componentAuthoritySnapshotTransitions.map((row) => ({
    release: row.release_snapshot,
    qualified: row.qualified_snapshot,
  })),
];
// Normalization replaces qualified tokens with release tokens, so the
// qualified side must stay unambiguous. The release side is allowed to
// collide: a stable promotion maps both the family and Python qualified
// forms onto the same stable version string. A stable patch advance makes
// the family and Python transitions byte-identical, so exact duplicate
// pairs collapse before ambiguity is judged; distinct release targets for
// one qualified token remain an error.
const dedupedTransitions = [
  ...new Map(
    tokenTransitions.map((transition) => [
      `${transition.qualified}\u0000${transition.release}`,
      transition,
    ]),
  ).values(),
];
tokenTransitions.length = 0;
tokenTransitions.push(...dedupedTransitions);
if (
  tokenTransitions.some(
    (transition) =>
      !transition.release ||
      !transition.qualified ||
      transition.release === transition.qualified,
  ) ||
  new Set(tokenTransitions.map((transition) => transition.qualified)).size !==
    tokenTransitions.length
) {
  fail("release delta token authority is invalid or ambiguous");
}

const requiredAuthorityPaths = new Set([
  "ait-release-family.json",
  "ait-monorepo-source.json",
  "ci/native_bootstrap_matrix.json",
  "ci/release_repository_authorities.json",
]);
const structuralAuthorityPaths = new Set([
  ...requiredAuthorityPaths,
  "ait-core/ait-release-family.json",
  "ait-core/ci/release_repository_authorities.json",
]);
const changed = git(["diff", "--no-renames", "--name-only", "-z", qualifiedCommit, releaseCommit], null)
  .toString("utf8")
  .split("\0")
  .filter(Boolean);
if (changed.length === 0) fail("release delta is empty");

let runnerLayoutChange;
const runnerLayoutPaths = new Set();
if (runnerCoreLayout(qualifiedMapping) !== runnerCoreLayout(releaseMapping)) {
  try {
    if (runnerCoreLayout(qualifiedMapping) !== "retained" || runnerCoreLayout(releaseMapping) !== "shared") {
      fail("release delta may only resolve an overlaid qualification Runner to shared Core");
    }
    runnerLayoutChange = withRunnerSourceAtGit(repository, qualifiedCommit, (prior, priorMode) =>
      withRunnerSourceAtGit(repository, releaseCommit, (current, currentMode) =>
        verifyRunnerCoreLayoutChange(prior, current, qualifiedMapping, releaseMapping, priorMode, currentMode)));
    for (const relative of [...runnerLayoutChange.removed, ...runnerLayoutChange.added]) {
      runnerLayoutPaths.add(relative);
    }
    const rewritesCargoPath = runnerLayoutChange.beforePath !== runnerLayoutChange.afterPath;
    if (!runnerLayoutChange.sameReceipt || ![...runnerLayoutPaths].every(relative => changed.includes(relative)) ||
        (rewritesCargoPath && !changed.includes("ait-runner/Cargo.toml"))) {
      fail("release delta does not preserve the Runner Core receipt or complete the declared layout change");
    }
  } catch (error) {
    fail(error.message);
  }
}

const cliVersionAssets = new Map(Object.entries(CLI_INVENTORY_PATHS).map(([component, relative]) =>
  [`ait-${component}/${relative}`, {
    repo: `ait-${component}`,
    compressed: component === "python",
    project: projectCoreCliInventoryVersion,
    name: "Core CLI inventory",
  }]));
cliVersionAssets.set(`ait-core/${CORE_CLI_CONFORMANCE_PATH}`, {
  repo: "ait-core",
  compressed: false,
  project: projectCoreCliConformanceVersion,
  name: "Core CLI conformance",
});
const assetModeAt = (commit, relative) => {
  const entry = git(["ls-tree", commit, "--", relative]).trim();
  if (!entry) return null;
  const match = /^(100644|100755) blob [0-9a-f]{40}\t(.+)$/.exec(entry);
  if (match?.[2] !== relative) fail(`invalid CLI version asset Git tree entry: ${relative}`);
  return match[1];
};
const unchangedCliAssets = new Set();
for (const [relative, { repo, compressed, project, name }] of cliVersionAssets) {
  const qualifiedMode = assetModeAt(qualifiedCommit, relative);
  if (qualifiedMode !== assetModeAt(releaseCommit, relative)) {
    fail(`release delta adds, removes, or changes the mode of a CLI version asset: ${relative}`);
  }
  if (qualifiedMode === null) continue;
  const before = git(["show", `${qualifiedCommit}:${relative}`], null);
  const after = git(["show", `${releaseCommit}:${relative}`], null);
  const compOld = qualifiedRepoVersions.get(repo);
  const compNew = releaseRepoVersions.get(repo);
  if (compOld === compNew) {
    if (!before.equals(after)) {
      fail(`unchanged component ${repo} modified ${relative}`);
    }
    unchangedCliAssets.add(relative);
    continue;
  }
  try {
    const original = cliInventoryText(before, compressed);
    const projected = project(original, semverForm(compOld), semverForm(compNew));
    const document = JSON.parse(original);
    const originalVersion = (relative === `ait-core/${CORE_CLI_CONFORMANCE_PATH}`
      ? document.vectors.find(vector => vector.id === "version").completion
      : document.controls.version).result.data.version;
    const dynamic = originalVersion === CLI_INVENTORY_VERSION_MARKER;
    if (dynamic ? !before.equals(after) : projected === original || !Buffer.from(projected).equals(compressed
      ? Buffer.from(cliInventoryText(after, true)) : after) ||
      (compressed && !before.subarray(0, 10).equals(after.subarray(0, 10)))) {
      fail(`release delta must advance only the ${name} version field: ${relative}`);
    }
  } catch (error) {
    fail(`${relative}: ${error.message}`);
  }
}

const normalizedPaths = [];
for (const relativePath of changed) {
  if (runnerLayoutPaths.has(relativePath)) continue;
  if (relativePath === "ait-runner/source-cache.evidence.json" ||
      relativePath.startsWith("ait-runner/.ait-external/ait-core/")) {
    fail(`release version-only delta changes immutable Runner Core source: ${relativePath}`);
  }
  if (structuralAuthorityPaths.has(relativePath)) continue;
  if (cliVersionAssets.has(relativePath)) {
    normalizedPaths.push(relativePath);
    continue;
  }
  let before;
  let after;
  try {
    before = git(["show", `${qualifiedCommit}:${relativePath}`], null);
    after = git(["show", `${releaseCommit}:${relativePath}`], null);
  } catch {
    fail(`release delta adds or removes a non-authority path: ${relativePath}`);
  }
  if (before.includes(0) || after.includes(0)) {
    fail(`release delta changes a binary non-authority path: ${relativePath}`);
  }
  // Each qualified token occurrence may independently advance to its
  // release form or remain unchanged. Third-party version strings that
  // coincide with a bare stable family version (for example a dependency
  // whose own version equals the qualified family version) therefore stay
  // valid without weakening the rule that every byte outside the token
  // occurrences must match exactly. The walk is a bounded depth-first
  // match over the token occurrence points; regular expressions are
  // deliberately avoided because engine code-size limits reject patterns
  // built from large lockfiles.
  const qualifiedText = before.toString("utf8");
  let releaseText = after.toString("utf8");
  if (relativePath === "ait-runner/Cargo.toml" && runnerLayoutChange?.beforePath !== runnerLayoutChange?.afterPath) {
    const { beforePath, afterPath } = runnerLayoutChange;
    const selectedPath = `path = "${afterPath}"`;
    if (releaseText.split(selectedPath).length !== 2) fail("release delta has an ambiguous Runner Cargo path rewrite");
    releaseText = releaseText.replace(selectedPath, `path = "${beforePath}"`);
  }
  const orderedTransitions = [...tokenTransitions].sort(
    (a, b) => b.qualified.length - a.qualified.length,
  );
  const admissible = (() => {
    const stack = [[0, 0]];
    const seen = new Set();
    while (stack.length > 0) {
      let [qi, ri] = stack.pop();
      const key = `${qi}:${ri}`;
      if (seen.has(key)) continue;
      seen.add(key);
      let diverged = false;
      while (qi < qualifiedText.length) {
        const transition = orderedTransitions.find((row) =>
          qualifiedText.startsWith(row.qualified, qi),
        );
        if (transition === undefined) {
          if (releaseText[ri] !== qualifiedText[qi]) {
            diverged = true;
            break;
          }
          qi += 1;
          ri += 1;
        } else {
          const keepMatches = releaseText.startsWith(transition.qualified, ri);
          const advanceMatches = releaseText.startsWith(transition.release, ri);
          if (advanceMatches && keepMatches) {
            stack.push([qi + transition.qualified.length, ri + transition.qualified.length]);
            qi += transition.qualified.length;
            ri += transition.release.length;
          } else if (advanceMatches) {
            qi += transition.qualified.length;
            ri += transition.release.length;
          } else if (keepMatches) {
            qi += transition.qualified.length;
            ri += transition.qualified.length;
          } else {
            diverged = true;
            break;
          }
        }
      }
      if (!diverged && qi === qualifiedText.length && ri === releaseText.length) {
        return true;
      }
    }
    return false;
  })();
  if (!admissible) {
    fail(`release delta contains non-version changes: ${relativePath}`);
  }
  normalizedPaths.push(relativePath);
}

const requiredAuthorities = [...requiredAuthorityPaths];
for (const required of requiredAuthorities) {
  if (!changed.includes(required)) fail(`release delta is missing authority path: ${required}`);
}
if (normalizedPaths.length === 0) {
  fail("release delta does not update any component version authority");
}

process.stdout.write(
  `${JSON.stringify(
    {
      contract: "ait.release.pre-rc-delta/v1",
      decision: "pass",
      qualified_commit: qualifiedCommit,
      release_commit: releaseCommit,
      qualified_version: oldVersion,
      release_version: newVersion,
      authority_snapshot_transitions: authoritySnapshotTransitions,
      component_authority_snapshot_transitions: componentAuthoritySnapshotTransitions,
      structural_authority_paths: [...structuralAuthorityPaths],
      normalized_version_paths: normalizedPaths,
      changed_paths: changed,
    },
    null,
    2,
  )}\n`,
);
