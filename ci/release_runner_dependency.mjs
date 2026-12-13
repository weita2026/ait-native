import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { spawnSync } from "node:child_process";
import { cpSync, existsSync, lstatSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import os from "node:os";
import path from "node:path";

export const RUNNER_CORE_PATH = ".ait-external/ait-core";
export const SOURCE_CACHE_EVIDENCE = "source-cache.evidence.json";
const RETAINED_CARGO_PATH = `${RUNNER_CORE_PATH}/rust/crates/ait-core`;
const SHARED_CARGO_PATH = "../ait-core/rust/crates/ait-core";
const HASH = /^[0-9a-f]{64}$/;
const OPERATIONAL = new Set([".ait", ".ait-external", ".ait-runtime", ".ait-worktree-links", ".git"]);
const CORE_RETIRED_PACKAGES = ["ait-agent-core", "ait-agent-worker"];
const CORE_RETIRED_SOURCE = [
  "rust/crates/ait-agent-core",
  "rust/crates/ait-agent-worker",
  "rust/crates/ait-cli/src/bin/ait-agent.rs",
  "rust/crates/ait-cli/src/agent_surface",
  "rust/crates/ait-cli/tests/agent_cli.rs",
];

const SEMVER_RE = /^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(?:(?:-rc\.|rc)([1-9][0-9]*))?$/;

// Normalize typed AIT commit references before comparing or writing an
// existing shared format. Tag names and arbitrary strings are outside this boundary.
export function nativeCommitId(ref) {
  if (typeof ref !== "string") return null;
  const match = /^(?:CMT|SNP)-([0-9A-F]{12})$/.exec(ref);
  return match ? `SNP-${match[1]}` : null;
}

export function canonicalCommitId(ref) {
  if (typeof ref !== "string") return null;
  const match = /^(?:CMT|SNP)-([0-9A-F]{12})$/.exec(ref);
  return match ? `CMT-${match[1]}` : null;
}

export function isCmtCommitId(ref) {
  return typeof ref === "string" && /^CMT-[0-9A-F]{12}$/.test(ref);
}

export function parseSemverParts(version) {
  const match = SEMVER_RE.exec(version ?? "");
  if (!match) return null;
  return {
    major: Number(match[1]),
    minor: Number(match[2]),
    patch: Number(match[3]),
    rc: match[4] ? Number(match[4]) : null,
  };
}

export function stableAdvance(prior, next, { allowMajor = false } = {}) {
  const versionPattern = /^(\d+)\.(\d+)\.(\d+)$/;
  const before = versionPattern.exec(prior);
  const after = versionPattern.exec(next);
  if (!before || !after) return false;
  const [major, minor, patch] = before.slice(1).map(Number);
  const [nextMajor, nextMinor, nextPatch] = after.slice(1).map(Number);
  if (nextMajor !== major) {
    return allowMajor && nextMajor === major + 1 && nextMinor === 0 && nextPatch === 0;
  }
  return (nextMinor === minor && nextPatch === patch + 1) ||
    (nextMinor === minor + 1 && nextPatch === 0);
}

export function runnerBundleVersion(version) {
  const match = /^(\d+)\.(\d+)\.(\d+)/.exec(version);
  if (!match) return false;
  const [major, minor, patch] = match.slice(1).map(Number);
  return major > 1 || (major === 1 && (minor > 1 || (minor === 1 && patch > 0)));
}

export function cargoVersionForPython(version) {
  return version.replace(/-rc\.([1-9][0-9]*)$/, "rc$1");
}

export function isBomCutoverVersion(version) {
  const parts = parseSemverParts(version);
  if (!parts) return false;
  return parts.major > 1 || (parts.major === 1 && (parts.minor > 2 || (parts.minor === 2 && parts.patch >= 2)));
}

export function requiresSelectedCargoVersions(version) {
  const parts = parseSemverParts(version);
  return Boolean(parts && (parts.major > 1 ||
    (parts.major === 1 && (parts.minor > 2 || (parts.minor === 2 && parts.patch >= 3)))));
}

function sameCommitId(actual, expected) {
  const id = nativeCommitId(expected);
  return id !== null && nativeCommitId(actual) === id;
}

function regularBytes(file) {
  assert(lstatSync(file).isFile(), `dependency input is not a regular file: ${file}`);
  return readFileSync(file);
}

function regular(file) {
  return regularBytes(file).toString("utf8");
}

export function legacyCoreAgentPackages(root) {
  const file = path.join(root, "rust/Cargo.lock");
  const lock = existsSync(file) ? regular(file) : "";
  const names = new Set([...lock.matchAll(/^\[\[package\]\]\r?\nname = "([^"]+)"\r?$/gm)]
    .map(match => match[1]));
  const legacy = CORE_RETIRED_PACKAGES.filter(name => names.has(name));
  assert(legacy.length !== 1, "Core Cargo lock contains a partial retired agent build");
  if (legacy.length === 0) {
    for (const relative of CORE_RETIRED_SOURCE) {
      assert(!lstatSync(path.join(root, relative), { throwIfNoEntry: false }),
        `Core source retains a retired agent build path: ${relative}`);
    }
  }
  return legacy;
}

export function readTomlSectionField(file, section, field) {
  const lines = regular(file).split(/\r?\n/);
  let inSection = false;
  for (const rawLine of lines) {
    const line = rawLine.trim();
    if (!line || line.startsWith("#")) continue;
    if (line.startsWith("[")) {
      inSection = line === `[${section}]`;
      continue;
    }
    if (!inSection) continue;
    const match = /^([A-Za-z0-9_-]+)\s*=\s*("(?:[^"\\]|\\.)*")/.exec(line);
    if (match && match[1] === field) return JSON.parse(match[2]);
  }
  return null;
}

function runReleasePython(argv, options) {
  const interpreters = process.env.PYTHON ? [process.env.PYTHON] :
    process.platform === "win32" ? ["python"] : ["python3.11", "python3"];
  let result;
  for (const python of interpreters) {
    result = spawnSync(python, argv, { ...options, encoding: "utf8" });
    if (result.error?.code !== "ENOENT") break;
  }
  return result;
}

function readCargoToml(manifest) {
  assert(existsSync(manifest), `selected Cargo manifest is unavailable: ${manifest}`);
  // Parse the full document so strings and comments cannot impersonate keys.
  const result = runReleasePython(["-I", "-B", "-c", [
    "import json, sys, tomllib",
    "data = tomllib.load(sys.stdin.buffer)",
    "package = data.get('package', {})",
    "workspace_package = data.get('workspace', {}).get('package', {})",
    "print(json.dumps({'package': {key: package.get(key) for key in ('name', 'version', 'workspace')},",
    "                  'workspaceVersion': workspace_package.get('version')}))",
  ].join("\n")], { input: regularBytes(manifest) });
  assert(result.status === 0, `selected Cargo manifest cannot be parsed: ${manifest}: ${result.error?.message ?? result.stderr?.trim()}`);
  return JSON.parse(result.stdout);
}

function readCargoPackageVersion(manifest, workspaceManifest, packageName) {
  const data = readCargoToml(manifest);
  const pkg = data.package;
  assert.equal(pkg?.name, packageName, `selected Cargo package name differs: ${packageName}`);
  if (typeof pkg.version === "string") {
    assert(parseSemverParts(pkg.version), `selected Cargo package version is invalid: ${packageName}`);
    return pkg.version;
  }

  assert(usesWorkspaceVersion(pkg.version), `selected Cargo version is unavailable: ${packageName}`);
  if (pkg.workspace !== null) {
    assert(typeof pkg.workspace === "string" &&
      path.resolve(path.dirname(manifest), pkg.workspace, "Cargo.toml") === path.resolve(workspaceManifest),
    `selected Cargo package declares a different workspace: ${packageName}`);
  }
  const workspace = manifest === workspaceManifest ? data : readCargoToml(workspaceManifest);
  const version = workspace.workspaceVersion;
  assert(typeof version === "string" && parseSemverParts(version),
    `selected Cargo workspace version is unavailable or invalid: ${packageName}`);
  return version;
}

function usesWorkspaceVersion(value) {
  return value !== null && typeof value === "object" &&
    value.workspace === true && Object.keys(value).length === 1;
}

export function readCoreBindingPackageVersion(tree, packageName) {
  const cargo = path.join(tree, "rust");
  return readCargoPackageVersion(path.join(cargo, "crates", packageName, "Cargo.toml"),
    path.join(cargo, "Cargo.toml"), packageName);
}

const PYTHON_CARGO_MANIFEST = "rust/crates/ait-py/Cargo.toml";
const PYTHON_INTERNAL_MANIFEST = `.ait-external/ait-core/${PYTHON_CARGO_MANIFEST}`;
const PYTHON_PUBLIC_MANIFEST = `../ait-core/${PYTHON_CARGO_MANIFEST}`;

function tomlSection(file, section) {
  return regular(file).split(/^(?=\s*\[)/m)
    .find(block => block.trimStart().startsWith(`[${section}]`)) ?? "";
}

export function pythonUsesDynamicVersion(tree) {
  const pyproject = path.join(tree, "pyproject.toml");
  return existsSync(pyproject) && /^\s*dynamic\s*=\s*\[\s*["']version["']\s*,?\s*\]\s*(?:#.*)?$/m.test(tomlSection(pyproject, "project"));
}

function checkPythonBinding(tree, coreCommit) {
  const pins = [["ait-external.toml", "external"], ["ait-external.lock", "node"]].map(([name, table]) => {
    const rows = parseExternalRows(path.join(tree, name), table);
    assert(rows.length === 1 && rows[0].repo_name === "ait-core" && rows[0].materialize_to === ".ait-external/ait-core",
      `${name} must select one Core source for the Python binding`);
    return validateExternalRowSchema(rows[0], { requireCmtOnly: true, context: `Python ${name}` });
  });
  assert.deepEqual(pins[0], pins[1], "Python manifest and lock disagree on the Core binding");
  if (coreCommit !== undefined) assert(sameCommitId(pins[0].pin, coreCommit),
    `Python Core binding differs from selected ${coreCommit}`);
}

export function pythonReleaseDefinition(tree, { coreRoot, coreCommit } = {}) {
  const pyproject = path.join(tree, "pyproject.toml");
  assert(pythonUsesDynamicVersion(tree) && readTomlSectionField(pyproject, "project", "version") === null,
    "Python version must be dynamic in the Cargo-derived release layout");
  assert(readTomlSectionField(pyproject, "build-system", "build-backend") === "build_backend" &&
    /^\s*backend-path\s*=\s*\[\s*["']release["']\s*,?\s*\]\s*(?:#.*)?$/m.test(tomlSection(pyproject, "build-system")) &&
    /^\s*requires\s*=\s*\[\s*["']maturin==[0-9]+\.[0-9]+\.[0-9]+["']\s*,?\s*\]\s*(?:#.*)?$/m.test(tomlSection(pyproject, "build-system")),
  "Python dynamic release requires the local delegating backend and pinned Maturin");
  regular(path.join(tree, "release", "build_backend.py"));
  checkPythonBinding(tree, coreCommit);

  const declared = readTomlSectionField(pyproject, "tool.maturin", "manifest-path");
  assert(declared === PYTHON_INTERNAL_MANIFEST || declared === PYTHON_PUBLIC_MANIFEST,
    "Python release metadata does not select the admitted ait-py Cargo manifest");
  const coreRelative = declared === PYTHON_INTERNAL_MANIFEST ? ".ait-external/ait-core" : "../ait-core";
  const selectedCore = realpathSync(coreRoot ?? path.resolve(tree, coreRelative));
  const cargoVersion = readCoreBindingPackageVersion(selectedCore, "ait-py");
  const version = cargoVersionForPython(cargoVersion);
  const adapter = JSON.parse(regular(path.join(tree, "ait-release.json")));
  assert(adapter.schema === "ait.release.adapter/v1" && adapter.package?.name === "ait-python" &&
    ["$AIT_RELEASE_VERSION", version].includes(adapter.package.version) && adapter.components?.length === 1 &&
    adapter.components[0].id === "ait-python", "Python Cargo-derived release adapter template is invalid");
  const artifacts = adapter.components[0].artifacts;
  assert(Array.isArray(artifacts) && artifacts.length === 6 && new Set(artifacts.map(row => row.target)).size === 6 &&
    artifacts.every(row => row.kind === "python-wheel" && typeof row.path === "string" &&
      row.path.includes("ait_python-$AIT_RELEASE_VERSION-") && row.path.endsWith(".whl")),
  "Python Cargo-derived wheel template is invalid");
  adapter.package.version = version;
  for (const artifact of artifacts) artifact.path = artifact.path.replace("$AIT_RELEASE_VERSION", version);
  return { adapter, declared, selectedCore, coreRelative };
}

export function readPythonReleaseMetadata(tree, options) {
  const { adapter, declared, selectedCore, coreRelative } = pythonReleaseDefinition(tree, options);
  let metadataRoot = tree;
  let temporary;
  try {
    const manifest = path.resolve(tree, declared);
    if (!existsSync(manifest) || realpathSync(manifest) !== realpathSync(path.join(selectedCore, PYTHON_CARGO_MANIFEST))) {
      // The metadata operation needs only the two selected Cargo manifests.
      // Leave operational externals and locked checkouts untouched.
      temporary = mkdtempSync(path.join(os.tmpdir(), "ait-python-release-metadata-"));
      metadataRoot = path.join(temporary, "ait-python");
      mkdirSync(path.join(metadataRoot, "src"), { recursive: true });
      for (const entry of ["ait-release.json", "pyproject.toml", "release", "src/ait_python"]) {
        cpSync(path.join(tree, entry), path.join(metadataRoot, entry), { recursive: true });
      }
      const metadataCore = path.resolve(metadataRoot, coreRelative);
      for (const entry of ["rust/Cargo.toml", PYTHON_CARGO_MANIFEST]) {
        const output = path.join(metadataCore, entry);
        mkdirSync(path.dirname(output), { recursive: true });
        writeFileSync(output, regular(path.join(selectedCore, entry)), { flag: "wx" });
      }
    }
    const result = runReleasePython(["-B", "release/release_adapter.py", "metadata"], { cwd: metadataRoot });
    assert(result.status === 0, `Python release adapter metadata requires Python 3.11 or newer: ${result.error?.message ?? result.stderr?.trim()}`);
    const concrete = JSON.parse(result.stdout);
    assert.deepEqual(concrete, adapter, "Python release adapter metadata differs from the selected Core Cargo version or wheel template");
    return concrete;
  } finally {
    if (temporary) rmSync(temporary, { recursive: true, force: true });
  }
}

export function nodeRequiresCargoVersion(tree, version) {
  return isBomCutoverVersion(version) || ["ait-external.toml", "ait-external.lock"].some(name => {
    const file = path.join(tree, name);
    return existsSync(file) && /^\s*commit\s*=/m.test(regular(file));
  });
}

function nodeCargoVersion(tree, { coreRoot, coreCommit } = {}) {
  assert(typeof coreRoot === "string" && path.isAbsolute(coreRoot) && nativeCommitId(coreCommit) !== null,
    "Node version requires the exact selected Core source and commit");
  const pins = [["ait-external.toml", "external"], ["ait-external.lock", "node"]].map(([name, table]) => {
    const file = path.join(tree, name);
    assert(existsSync(file), `Node Core binding is unavailable: ${name}`);
    const rows = parseExternalRows(file, table);
    assert(rows.length === 1 && rows[0].name === "ait-core" && rows[0].repo_name === "ait-core" &&
      (rows[0].parent_path ?? "") === "" && rows[0].materialize_to === ".ait-external/ait-core",
    `Node ${name} must select one direct Core binding`);
    return validateExternalRowSchema(rows[0], { requireCmtOnly: true, context: `Node ${name}` });
  });
  assert.deepEqual(pins[0], pins[1], "Node manifest and lock disagree on the Core binding");
  assert(sameCommitId(pins[0].pin, coreCommit), `Node Core binding differs from selected ${coreCommit}`);
  return readCoreBindingPackageVersion(coreRoot, "ait-napi");
}

export function readComponentSourceManifestVersion(tree, repoName, options = {}) {
  if (options.requireCargo) {
    if (repoName === "ait-core") return readCoreBindingPackageVersion(tree, "ait-cli");
    if (repoName === "ait-server") return readCoreBindingPackageVersion(tree, "ait-server");
    if (repoName === "ait-runner") {
      const manifest = path.join(tree, "Cargo.toml");
      return readCargoPackageVersion(manifest, manifest, "ait-runner");
    }
  }
  if (repoName === "ait-core") {
    const cli = path.join(tree, "rust/crates/ait-cli/Cargo.toml");
    if (existsSync(cli)) return readCoreBindingPackageVersion(tree, "ait-cli");
  }
  if (repoName === "ait-server") {
    const crate = path.join(tree, "rust/crates/ait-server/Cargo.toml");
    const crateVersion = existsSync(crate) ? readTomlSectionField(crate, "package", "version") : null;
    if (crateVersion !== null) return crateVersion;
  }
  if (repoName === "ait-core" || repoName === "ait-server") {
    const cargo = path.join(tree, "rust/Cargo.toml");
    if (!existsSync(cargo)) return null;
    return readTomlSectionField(cargo, "package", "version")
      ?? readTomlSectionField(cargo, "workspace.package", "version");
  }
  if (repoName === "ait-runner") {
    const cargo = path.join(tree, "Cargo.toml");
    if (!existsSync(cargo)) return null;
    return readTomlSectionField(cargo, "package", "version");
  }
  if (repoName === "ait-python") {
    const pyproject = path.join(tree, "pyproject.toml");
    if (!options.requireCargo) {
      if (!existsSync(pyproject)) return null;
      if (pythonUsesDynamicVersion(tree)) return readPythonReleaseMetadata(tree, options).package.version;
      return readTomlSectionField(pyproject, "project", "version");
    }
    assert(typeof options.coreRoot === "string" && path.isAbsolute(options.coreRoot) && nativeCommitId(options.coreCommit) !== null,
      "Python version requires the exact selected Core source and commit");
    if (pythonUsesDynamicVersion(tree)) return readPythonReleaseMetadata(tree, options).package.version;
    checkPythonBinding(tree, options.coreCommit);
    const version = cargoVersionForPython(readCoreBindingPackageVersion(options.coreRoot, "ait-py"));
    assert(existsSync(pyproject), "Python pyproject.toml is unavailable");
    assert.equal(readTomlSectionField(pyproject, "project", "version"), version,
      "Python project version differs from the selected ait-py Cargo version");
    return version;
  }
  if (repoName === "ait-node") {
    const pkg = path.join(tree, "package.json");
    const version = existsSync(pkg) ? JSON.parse(regular(pkg)).version ?? null : null;
    if (!(options.requireCargo || options.requireNodeCargo || nodeRequiresCargoVersion(tree, options.expectedNodeVersion) ||
        isBomCutoverVersion(version))) return version;
    assert(version !== null, "Node package.json version is unavailable");
    const cargoVersion = nodeCargoVersion(tree, options);
    assert.equal(version, cargoVersion,
      `Node package.json version differs from the selected ait-napi Cargo version (${version} != ${cargoVersion})`);
    return cargoVersion;
  }
  return null;
}

export function validateComponentSourceVersion(tree, repoName, expectedVersion, options = {}) {
  const adapterPath = path.join(tree, "ait-release.json");
  const adapter = JSON.parse(regular(adapterPath));
  assert.equal(adapter.schema, "ait.release.adapter/v1",
    `component release adapter schema is invalid: ${repoName}`);
  const declaredVersion = adapter.package?.version;
  const usesManifestVersion = declaredVersion === "$AIT_RELEASE_VERSION" &&
    (repoName === "ait-core" || repoName === "ait-python");
  const adapterVersion = typeof declaredVersion === "string" && declaredVersion.length > 0 && !usesManifestVersion
    ? declaredVersion : null;
  const requireCargo = options.requireCargo ?? requiresSelectedCargoVersions(options.familyVersion ?? expectedVersion ?? adapterVersion);
  if (requireCargo && repoName === "ait-core") {
    assert(usesManifestVersion, "Core source release adapter must use $AIT_RELEASE_VERSION");
  }
  if (requireCargo && (!["ait-server", "ait-runner"].includes(repoName) || Object.hasOwn(adapter.package ?? {}, "version"))) {
    assert(adapterVersion !== null || usesManifestVersion, `component release adapter version is unavailable: ${repoName}`);
  }
  const authority = { ...options, requireCargo, expectedNodeVersion: expectedVersion ?? adapterVersion };
  const manifestVersion = readComponentSourceManifestVersion(tree, repoName, authority);
  if (repoName === "ait-node" && (requireCargo || authority.requireNodeCargo || nodeRequiresCargoVersion(tree, expectedVersion ?? manifestVersion))) {
    assert.equal(adapterVersion, manifestVersion, "Node release adapter version differs from the selected ait-napi Cargo version");
  }
  if (requireCargo && repoName === "ait-core" && options.familyVersion !== undefined) {
    assert.equal(manifestVersion, options.familyVersion, "family release version differs from the selected ait-cli Cargo version");
  }
  const version = expectedVersion ?? manifestVersion ?? adapterVersion;
  assert((adapterVersion ?? manifestVersion) !== null && (adapterVersion === null || adapterVersion === version),
    `component release adapter version differs from the family version: ${repoName}`);
  if (manifestVersion !== null) {
    assert.equal(manifestVersion, version,
      `component source manifest version differs from BOM version: ${repoName} (${manifestVersion} != ${version})`);
  }
  return version;
}

function validateRunnerCoreBuildLayout(mainCore, runnerCore) {
  if (legacyCoreAgentPackages(mainCore).length > 0) return;
  assert.equal(legacyCoreAgentPackages(runnerCore).length, 0, "Runner Core dependency still contains the retired agent build");
}

export function parseExternalRows(file, table, { requireWriterSyntax = false } = {}) {
  const source = regular(file);
  const field = /^([a-z_]+)\s*=\s*("(?:[^"\\]|\\.)*"|\d+)\s*$/;
  if (requireWriterSyntax) {
    // A writer check must fail on syntax the field reader would otherwise skip.
    const tables = new Set([`[[${table}]]`, `[[${table}.binding]]`]);
    for (const line of source.split(/\r?\n/)) {
      assert(!line.trim() || line.trimStart().startsWith("#") || tables.has(line) || field.test(line),
        `unsupported serialized dependency syntax in ${file}`);
    }
  }
  const rows = source.split(new RegExp(`^\\[\\[${table}\\]\\]\\s*$`, "m")).slice(1);
  return rows.map(text => {
    const result = {};
    for (const line of text.split(/^\s*\[/m)[0].split("\n")) {
      const item = field.exec(line);
      if (!item) continue;
      assert(!Object.hasOwn(result, item[1]), `duplicate dependency key in ${file}`);
      result[item[1]] = JSON.parse(item[2]);
    }
    return result;
  });
}

export function validateExternalRowSchema(row, { requireCmtOnly = false, context = "external dependency" } = {}) {
  const hasCommit = Object.hasOwn(row, "commit");
  const hasSnapshot = Object.hasOwn(row, "snapshot");
  const hasBranch = Object.hasOwn(row, "branch");
  const hasLine = Object.hasOwn(row, "line");
  assert(!(hasCommit && hasSnapshot), `${context} mixes commit and snapshot pin fields`);
  assert(!(hasBranch && hasLine), `${context} mixes branch and line fields`);
  if (requireCmtOnly) {
    assert(!hasSnapshot && !hasLine && !Object.hasOwn(row, "version"),
      `${context} must use CMT-only branch/commit fields without snapshot, line, or version`);
    assert(isCmtCommitId(row.commit), `${context} must pin a CMT- commit ID`);
    assert(typeof row.branch === "string" && row.branch.length > 0, `${context} is missing branch`);
    return { pin: row.commit, branch: row.branch };
  }
  const pin = row.commit ?? row.snapshot;
  const branch = row.branch ?? row.line ?? null;
  if (hasCommit) {
    assert(isCmtCommitId(row.commit), `${context} commit field must use a CMT- ID`);
    assert(typeof row.branch === "string" && row.branch.length > 0, `${context} commit row is missing branch`);
  } else {
    assert(nativeCommitId(pin) !== null, `${context} is missing a valid commit or snapshot pin`);
  }
  return { pin, branch };
}

function directCoreRow(file, table) {
  const matches = parseExternalRows(file, table).filter(row => row.name === "ait-core" && (row.parent_path ?? "") === "");
  assert.equal(matches.length, 1, `Runner must declare exactly one direct Core dependency: ${file}`);
  return matches[0];
}

export function readSelectedSdkCoreBindings(root, expectedCore) {
  const selection = runnerCoreDeclaration(root, { requireCmtOnly: true });
  assert.equal(selection.snapshot, expectedCore, "selected SDK Core commit differs");
  assert.equal(selection.branch, "main", "selected SDK Core branch differs");
  assert.equal(selection.remote, "origin", "selected SDK Core lock authority differs");
  const result = runReleasePython(["-I", "-B", "-c", [
    "import json, sys, tomllib",
    "manifest, lock = [tomllib.loads(text) for text in json.load(sys.stdin)]",
    "print(json.dumps([manifest.get('external'), lock.get('node')]))",
  ].join("\n")], { input: JSON.stringify(["ait-external.toml", "ait-external.lock"].map(file => regular(path.join(root, file)))) });
  assert.equal(result.status, 0, `selected SDK Core dependencies cannot be parsed: ${result.stderr?.trim()}`);
  const [declarations, pins] = JSON.parse(result.stdout);
  assert(Array.isArray(declarations) && declarations.length === 1 && Array.isArray(pins) && pins.length === 1,
    "selected SDK must have exactly one Core dependency");
  const [declaration] = declarations, [pin] = pins;
  assert.equal(declaration.remote, selection.remote, "selected SDK Core manifest authority differs");
  assert.equal(pin.parent_path ?? "", "", "selected SDK Core lock is not direct");
  const known = new Set(["language", "kind", "path", "package", "format"]);
  const normalize = binding => {
    assert(binding && Object.keys(binding).every(key => known.has(key)) &&
      (!Object.hasOwn(binding, "format") || binding.format === "ait.external.lock"),
    "selected SDK Core binding format differs");
    const { language, kind, path: bindingPath, package: crate } = binding;
    assert(language === "rust" && kind === "cargo-path" && typeof bindingPath === "string" && typeof crate === "string",
      "selected SDK Core binding is incomplete");
    return { language, kind, path: bindingPath, package: crate };
  };
  assert(declaration.bindings && Array.isArray(pin.binding) && pin.binding.length === 1,
    "selected SDK Core binding is missing");
  const declared = Object.entries(declaration.bindings).map(([language, binding]) => normalize({ ...binding, language }));
  const locked = pin.binding.map(normalize);
  assert.deepEqual(declared, locked, "selected SDK Core manifest and lock bindings differ");
  return locked;
}

export function runnerCoreDeclaration(runner, options = {}) {
  const manifest = directCoreRow(path.join(runner, "ait-external.toml"), "external");
  const locked = directCoreRow(path.join(runner, "ait-external.lock"), "node");
  const manifestSchema = validateExternalRowSchema(manifest, { ...options, context: "Runner Core manifest" });
  const lockedSchema = validateExternalRowSchema(locked, { ...options, context: "Runner Core lock" });
  for (const key of ["name", "repo_name", "repository_index", "materialize_to", "license"]) {
    assert.equal(manifest[key], locked[key], `Runner Core manifest/lock mismatch: ${key}`);
  }
  assert.equal(manifestSchema.branch, lockedSchema.branch, "Runner Core manifest/lock mismatch: branch");
  assert.equal(manifest.version ?? null, locked.version ?? null, "Runner Core manifest/lock mismatch: version");
  assert.equal(locked.repo_name, "ait-core");
  assert.equal(locked.repository_index, 0);
  assert.equal(locked.materialize_to, RUNNER_CORE_PATH);
  assert.equal(locked.license, "Apache-2.0");
  assert(sameCommitId(manifestSchema.pin, lockedSchema.pin), "Runner Core manifest/lock mismatch: snapshot");
  if (locked.version !== undefined) {
    assert(/^\d+\.\d+\.\d+(?:-rc\.\d+)?$/.test(locked.version));
  }
  return {
    ...locked,
    snapshot: nativeCommitId(lockedSchema.pin),
    commit: canonicalCommitId(lockedSchema.pin),
    branch: lockedSchema.branch,
  };
}

export function validateReleaseDependencyGraph(root, status) {
  const direct = status.externals.filter(row => row.parent_path === "");
  const core = direct.filter(row => row.name === "ait-core");
  assert.equal(core.length, 1, "release needs one direct Core producer");
  const nested = status.externals.filter(row => row.parent_path !== "");
  assert.equal(nested.length, 3, "release must retain the three declared Core dependencies");
  for (const owner of ["ait-node", "ait-python", "ait-runner"]) {
    const parent = `.ait-external/${owner}`;
    const rows = nested.filter(row => row.parent_path === parent);
    assert.equal(rows.length, 1, `missing or ambiguous declared Core dependency: ${owner}`);
    const row = rows[0];
    assert(row.name === "ait-core" && row.repo_name === "ait-core" && row.repository_index === 0 &&
      row.materialize_to === `${parent}/${RUNNER_CORE_PATH}` && row.state === "materialized" &&
      row.dirty === false && row.linked === false && row.lock_drift === false,
    `declared Core dependency is not clean/materialized: ${owner}`);
    const expected = owner === "ait-runner" ? runnerCoreDeclaration(path.join(root, parent)).snapshot : core[0].snapshot;
    assert(sameCommitId(row.snapshot, expected), `${owner} Core dependency differs from its required producer`);
    const marker = JSON.parse(regular(path.join(root, row.materialize_to, ".ait-external-marker.json")));
    const markerPin = marker.commit_id ?? marker.commit ?? marker.snapshot;
    assert(marker.format === "ait.external.materialized" && marker.repo_name === "ait-core" &&
      sameCommitId(markerPin, expected) && marker.repository_index === 0 && marker.parent_path === parent &&
      marker.materialize_to === row.materialize_to, `${owner} Core materialization differs from the declared Snapshot`);
    if (owner === "ait-runner") {
      validateRunnerCoreBuildLayout(path.join(root, core[0].materialize_to), path.join(root, row.materialize_to));
    }
  }
}

export function dependencyTreeInventory(root, executableMode = stat => Boolean(stat.mode & 0o100)) {
  const files = [];
  function walk(relative) {
    for (const name of readdirSync(path.join(root, relative))) {
      const local = path.join(relative, name), file = path.join(root, local), stat = lstatSync(file);
      assert(!stat.isSymbolicLink(), `dependency source contains a link: ${local}`);
      if (relative === "" && name === SOURCE_CACHE_EVIDENCE) continue;
      assert(!OPERATIONAL.has(name) && name !== ".ait-external-marker.json" && name !== ".gitmodules",
        `dependency source contains operational state: ${local}`);
      if (stat.isDirectory()) walk(local);
      else {
        assert(stat.isFile(), `dependency source contains a special file: ${local}`);
        const bytes = readFileSync(file);
        files.push({ relative: local.split(path.sep).join("/"), size: bytes.length,
          hash: createHash("sha256").update(bytes).digest("hex"), executable: executableMode(stat, file) });
      }
    }
  }
  walk("");
  files.sort((a, b) => Buffer.compare(Buffer.from(a.relative), Buffer.from(b.relative)));
  return files;
}

export function dependencyTreeDigest(root, executableMode) {
  const files = dependencyTreeInventory(root, executableMode);
  return createHash("sha256").update(files.map(row => `${row.size}\t${row.hash}\t${row.executable ? 1 : 0}\t${row.relative}\n`).join("")).digest("hex");
}

function runnerEvidence(declared, receipt) {
  const evidence = JSON.parse(receipt);
  const versionOk = declared.version !== undefined
    ? evidence.version === declared.version
    : /^\d+\.\d+\.\d+(?:-rc\.\d+)?$/.test(evidence.version ?? "");
  assert(evidence.contract === "ait.release.source-cache/v1" && evidence.status === "ready" &&
    evidence.repo_name === "ait-core" && evidence.repository_index === 0 &&
    sameCommitId(evidence.source_commit ?? evidence.source_snapshot, declared.snapshot) && HASH.test(evidence.source_manifest_hash ?? "") &&
    /^\d+$/.test(evidence.source_snapshot_created_at ?? "") && versionOk &&
    [RUNNER_CORE_PATH, `.ait-external/ait-runner/${RUNNER_CORE_PATH}`].includes(evidence.materialize_to) &&
    evidence.license === "Apache-2.0" && evidence.source_authority === "ait_remote_snapshot_boundary" &&
    evidence.workspace_clean === true && evidence.remote_coordinates_embedded === false && evidence.public_publish === false,
  "Runner's immutable Core source provenance differs from its declaration");
  return evidence;
}

function matchesTopCore(declared, evidence, top) {
  return top?.source_repository === evidence.repo_name && top.path === "ait-core" &&
    sameCommitId(top.source_commit ?? top.source_snapshot, declared.snapshot) &&
    top.source_manifest_hash === evidence.source_manifest_hash &&
    top.source_snapshot_created_at === evidence.source_snapshot_created_at;
}

export function planRunnerDependencyExport(runner, immutableCore, mainCore, receiptPath, top, originalCoreDigest) {
  const declared = runnerCoreDeclaration(runner);
  assert.equal(runnerCargoPath(runner), RETAINED_CARGO_PATH, "Runner Core path does not preserve the declared source");
  const receipt = regularBytes(receiptPath);
  const evidence = runnerEvidence(declared, receipt);
  validateRunnerCoreBuildLayout(mainCore, immutableCore);
  const sourceDigest = dependencyTreeDigest(immutableCore);
  const samePin = sameCommitId(top?.source_commit ?? top?.source_snapshot, declared.snapshot);
  assert(!samePin || matchesTopCore(declared, evidence, top), "Runner Core receipt disagrees with the selected Core identity");
  assert(!samePin || sourceDigest === originalCoreDigest, "Runner Core bytes or executable modes differ from the verified selected source");
  const shared = samePin && sourceDigest === dependencyTreeDigest(mainCore);
  return { layout: shared ? "shared" : "retained", content_sha256: sourceDigest,
    source_cache_evidence_sha256: createHash("sha256").update(receipt).digest("hex") };
}

function runnerCargoPath(runner) {
  const cargo = regular(path.join(runner, "Cargo.toml"));
  const matches = [...cargo.matchAll(/^ait-core\s*=\s*\{[^\n]*\bpath\s*=\s*"([^"]+)"[^\n]*\}\s*$/gm)];
  assert.equal(matches.length, 1, "Runner must use one explicit Core Cargo path");
  return matches[0][1];
}

export function validateRunnerDependencySource(runner, mainCore, mapping, executableMode) {
  const declared = runnerCoreDeclaration(runner);
  const row = mapping?.subtrees.find(entry => entry.source_repository === "ait-runner");
  const top = mapping?.subtrees.find(entry => entry.source_repository === "ait-core");
  const record = row?.core_dependency;
  const shared = record?.layout === "shared";
  const nested = path.join(runner, ".ait-external");
  const sharedReceipt = path.join(runner, SOURCE_CACHE_EVIDENCE);
  const source = shared ? mainCore : path.join(runner, RUNNER_CORE_PATH);
  const evidencePath = shared ? sharedReceipt : path.join(source, SOURCE_CACHE_EVIDENCE);
  if (shared) {
    assert(!lstatSync(nested, { throwIfNoEntry: false }), "shared Runner Core must not contain a nested dependency directory");
    assert(!lstatSync(path.join(mainCore, SOURCE_CACHE_EVIDENCE), { throwIfNoEntry: false }),
      "shared Runner Core provenance is present at an unexpected path");
  } else {
    const container = lstatSync(nested);
    assert(container.isDirectory() && !container.isSymbolicLink(), "Runner dependency container is not a regular directory");
    assert.deepEqual(readdirSync(nested), ["ait-core"], "Runner's immutable dependency container contains undeclared content");
    assert(!lstatSync(sharedReceipt, { throwIfNoEntry: false }), "Runner Core provenance is present at an unexpected path");
  }
  assert(lstatSync(source).isDirectory(), "Runner's immutable Core source is missing or linked");
  const receipt = regularBytes(evidencePath);
  const evidence = runnerEvidence(declared, receipt);
  const cargoPath = runnerCargoPath(runner);
  if (record !== undefined) {
    assert(["shared", "retained"].includes(record?.layout) && HASH.test(record.content_sha256 ?? "") &&
      createHash("sha256").update(receipt).digest("hex") === record.source_cache_evidence_sha256,
    "Runner Core dependency source mapping or receipt digest differs");
    assert(cargoPath === (shared ? SHARED_CARGO_PATH : RETAINED_CARGO_PATH),
      "Runner Core Cargo path differs from the recorded layout");
    const receiptMode = lstatSync(evidencePath);
    assert(!(executableMode ? executableMode(receiptMode, evidencePath) : receiptMode.mode & 0o100),
      "Runner Core source receipt must not be executable");
    const samePin = sameCommitId(top?.source_commit ?? top?.source_snapshot, declared.snapshot);
    assert((!shared && !samePin) || matchesTopCore(declared, evidence, top), "Runner Core receipt disagrees with the selected Core identity");
    assert(dependencyTreeDigest(source, executableMode) === record.content_sha256,
      "Runner Core dependency bytes or executable modes differ from the source mapping");
  }
  validateRunnerCoreBuildLayout(mainCore, source);
  const equivalent = shared || dependencyTreeDigest(source, executableMode) === dependencyTreeDigest(mainCore, executableMode);
  if (record === undefined) {
    assert(cargoPath === RETAINED_CARGO_PATH || (equivalent && cargoPath === SHARED_CARGO_PATH),
      "Runner Core path does not preserve the declared source or proven equivalent subtree");
  }
  return { declared, equivalent, source, evidence, evidencePath, shared, cargoPath };
}

const PUBLIC_NESTED = "ait-runner/.ait-external";
const PUBLIC_SHARED_RECEIPT = `ait-runner/${SOURCE_CACHE_EVIDENCE}`;

function publicDependencyInventory(root, mode) {
  // Older non-monorepo release inputs do not contain a Runner subtree.
  if (!existsSync(path.join(root, "ait-runner"))) return null;
  mode ??= publicRunnerExecutableMode(root);
  const mapping = JSON.parse(regular(path.join(root, "ait-monorepo-source.json")));
  const { source, evidencePath, shared } = validateRunnerDependencySource(
    path.join(root, "ait-runner"), path.join(root, "ait-core"), mapping, mode);
  const relativePath = file => path.relative(root, file).split(path.sep).join("/");
  const rows = dependencyTreeInventory(source, mode)
    .map(row => ({ ...row, relative: relativePath(path.join(source, row.relative)) }));
  const bytes = readFileSync(evidencePath);
  rows.push({ relative: relativePath(evidencePath), size: bytes.length,
    hash: createHash("sha256").update(bytes).digest("hex"), executable: mode(lstatSync(evidencePath), evidencePath) });
  rows.sort((a, b) => Buffer.compare(Buffer.from(a.relative), Buffer.from(b.relative)));
  return { rows, paths: [PUBLIC_NESTED, PUBLIC_SHARED_RECEIPT, ...(shared ? ["ait-core"] : [])] };
}

function sourceGit(root, args, input, maxBuffer = 4 * 1024 * 1024) {
  const result = spawnSync("git", ["--no-replace-objects", "--literal-pathspecs", "-C", root, ...args], { input, maxBuffer });
  assert(!result.error && result.status === 0,
    `public dependency Git check failed: ${result.error?.message ?? result.stderr?.toString()}`);
  return result.stdout;
}

function gitDependencyEntries(root, paths, commit) {
  const args = commit ? ["ls-tree", "-r", "-z", "--full-tree", commit, "--", ...paths] :
    ["ls-files", "--stage", "-z", "--", ...paths];
  return sourceGit(root, args).toString("utf8").split("\0").filter(Boolean).map(line => {
    const match = (commit ? /^([0-7]{6}) blob ([0-9a-f]{40,64})\t([\s\S]+)$/ :
      /^([0-7]{6}) ([0-9a-f]{40,64}) 0\t([\s\S]+)$/).exec(line);
    assert(match && ["100644", "100755"].includes(match[1]), "public dependency Git inventory contains a non-regular entry");
    return { mode: match[1], oid: match[2], relative: match[3] };
  });
}

export function publicRunnerExecutableMode(root) {
  if (process.platform !== "win32") return stat => Boolean(stat.mode & 0o100);
  // Windows checkouts cannot represent the Unix execute bit in filesystem modes.
  assert.equal(realpathSync(sourceGit(root, ["rev-parse", "--show-toplevel"]).toString("utf8").trim()), realpathSync(root),
    "Runner Core executable modes require the public source Git checkout on Windows");
  return trackedExecutableMode(root, gitDependencyEntries(root, ["ait-core", PUBLIC_NESTED, PUBLIC_SHARED_RECEIPT]));
}

function trackedExecutableMode(root, gitEntries) {
  const entries = new Map(gitEntries.map(row => [row.relative, row.mode]));
  return (_stat, file) => {
    const relative = path.relative(root, file).split(path.sep).join("/");
    assert(entries.has(relative), `public dependency Git executable mode is unavailable: ${relative}`);
    return entries.get(relative) === "100755";
  };
}

function verifyGitDependencyInventory(root, inventory, commit) {
  if (inventory === null) return;
  const { rows: expected, paths } = inventory;
  const entries = gitDependencyEntries(root, paths, commit);
  assert.deepEqual(entries.map(row => row.relative), expected.map(row => row.relative),
    "public dependency Git file membership differs from the validated export inventory");
  const budget = expected.reduce((total, row) => total + row.size + 256, 4096);
  const blobs = sourceGit(root, ["cat-file", "--batch"], entries.map(row => row.oid + "\n").join(""), budget);
  let offset = 0;
  const actual = entries.map(row => {
    const end = blobs.indexOf(10, offset);
    assert(end >= offset, "public dependency Git blob header is truncated");
    const header = blobs.subarray(offset, end).toString("ascii").split(" ");
    assert(header[0] === row.oid && header[1] === "blob" && /^\d+$/.test(header[2]), "public dependency Git blob header differs");
    const size = Number(header[2]);
    offset = end + 1;
    assert(Number.isSafeInteger(size) && blobs[offset + size] === 10, "public dependency Git blob is truncated");
    const bytes = blobs.subarray(offset, offset + size);
    offset += size + 1;
    return { relative: row.relative, size, hash: createHash("sha256").update(bytes).digest("hex"), executable: row.mode === "100755" };
  });
  assert.equal(offset, blobs.length, "public dependency Git blob output contains unexpected data");
  assert.deepEqual(actual, expected, "public dependency Git bytes or modes differ from the validated export inventory");
}

export function stagePublicRunnerDependency(exportRoot, publicRoot) {
  const expected = publicDependencyInventory(exportRoot);
  assert.deepEqual(publicDependencyInventory(publicRoot), expected,
    "public Runner dependency differs from the validated export inventory");
  if (expected === null) return;
  // Force only the already validated literal file membership, never a directory.
  const paths = Buffer.from(expected.rows.map(row => row.relative + "\0").join(""));
  sourceGit(publicRoot, ["add", "--force", "--pathspec-from-file=-", "--pathspec-file-nul"], paths);
  verifyGitDependencyInventory(publicRoot, expected);
}

export function verifyPublicRunnerDependencyCommit(exportRoot, publicRoot, commit) {
  assert(typeof commit === "string" && /^(?:[0-9a-f]{40}|[0-9a-f]{64})$/.test(commit),
    "public source commit identity is invalid");
  verifyGitDependencyInventory(publicRoot, publicDependencyInventory(exportRoot), commit);
}

export function runnerCoreLayout(mapping) {
  return mapping.subtrees.find(row => row.source_repository === "ait-runner")?.core_dependency?.layout ?? "retained";
}

export function withRunnerSourceAtGit(root, commit, visit) {
  assert(/^[0-9a-f]{40}$/.test(commit), "Runner dependency Git commit is invalid");
  const paths = ["ait-core", "ait-runner", "ait-monorepo-source.json"];
  // Only extract regular tracked files. The release inputs come from a named
  // immutable tree, so a dirty working checkout never supplies the evidence.
  const entries = gitDependencyEntries(root, paths, commit);
  const scratch = mkdtempSync(path.join(os.tmpdir(), "ait-runner-release-source-"));
  try {
    const archive = path.join(scratch, "source.tar");
    sourceGit(root, ["archive", "--format=tar", `--output=${archive}`, commit, "--", ...paths]);
    const extract = spawnSync("tar", ["-xf", archive, "-C", scratch]);
    assert(!extract.error && extract.status === 0, `Runner dependency Git archive cannot be read: ${extract.stderr}`);
    const mode = process.platform === "win32" ? trackedExecutableMode(scratch, entries) : publicRunnerExecutableMode(scratch);
    verifyGitDependencyInventory(root, publicDependencyInventory(scratch, mode), commit);
    return visit(scratch, mode);
  } finally {
    rmSync(scratch, { recursive: true, force: true });
  }
}

export function verifyRunnerCoreLayoutChange(previous, current, previousMapping, currentMapping,
  previousMode = publicRunnerExecutableMode(previous), currentMode = publicRunnerExecutableMode(current)) {
  const verify = (root, mapping, mode) => validateRunnerDependencySource(
    path.join(root, "ait-runner"), path.join(root, "ait-core"), mapping, mode);
  const before = verify(previous, previousMapping, previousMode), after = verify(current, currentMapping, currentMode);
  assert(before.shared !== after.shared && before.declared.commit === after.declared.commit &&
    before.evidence.source_manifest_hash === after.evidence.source_manifest_hash &&
    before.evidence.source_snapshot_created_at === after.evidence.source_snapshot_created_at &&
    before.evidence.version === after.evidence.version &&
    dependencyTreeDigest(before.source, previousMode) === dependencyTreeDigest(after.source, currentMode),
  "Runner layout change does not preserve its verified immutable Core source");

  const dependencyPaths = (root, dependency, mode) => {
    if (dependency.shared) return [PUBLIC_SHARED_RECEIPT];
    return publicDependencyInventory(root, mode).rows.map(row => row.relative);
  };
  return {
    removed: dependencyPaths(previous, before, previousMode), added: dependencyPaths(current, after, currentMode),
    beforePath: before.cargoPath, afterPath: after.cargoPath,
    sameReceipt: readFileSync(before.evidencePath).equals(readFileSync(after.evidencePath)),
  };
}

