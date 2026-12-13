// Run the original Core workflow cases with the exact installed candidate CLI.
// Cargo builds only the test harness; AIT_TEST_CLI_BIN selects CLI children.
import { createHash } from "node:crypto";
import { lstatSync, mkdirSync, readFileSync, realpathSync } from "node:fs";
import path from "node:path";
import { isBomCutoverVersion, isCmtCommitId, parseSemverParts, readComponentSourceManifestVersion,
  validateComponentSourceVersion } from "./release_runner_dependency.mjs";

const LEGACY_TASK_BINDING_TARGET = "snapshot_task_binding_cli";
const CURRENT_TASK_BINDING_TARGET = "commit_task_binding_cli";

export const installedCoreCases = Object.freeze([
  ["workflow_recovery_cli", "native_lifecycle_preserves_content_history_and_cleanup_without_git"],
  ["workflow_recovery_cli", "four_process_tasks_preserve_ownership_through_overlapping_finish_and_retry"],
  ["workflow_friction_cli", "dirty_and_clean_finish_close_the_bound_plan_once_and_preserve_siblings"],
  ["workflow_friction_cli", "concurrent_plan_items_reject_contention_and_preserve_shared_docs_closeout"],
  [LEGACY_TASK_BINDING_TARGET, "parallel_same_task_attempts_create_only_one_successful_receipt"],
  [LEGACY_TASK_BINDING_TARGET, "old_receipt_retry_preserves_the_newer_target_and_files"],
  ["workflow_package_frozen_candidate_cli", "sealed_batch_survives_later_local_finish_and_explicit_rebase_then_next_batch_is_independent"],
  ["workflow_package_frozen_candidate_cli", "fresh_incompatible_target_and_competing_finish_never_rebase_or_replace_ci"],
  ["workflow_package_accepted_retry_cli", "accepted_ready_and_finish_keep_the_original_batch_without_pin_after_newer_head_and_restart"],
  ["workflow_package_accepted_retry_cli", "accepted_partial_and_lost_responses_resolve_the_original_candidate_without_local_mappings"],
  ["workflow_package_accepted_retry_cli", "accepted_retry_does_not_require_materializable_local_source"],
  ["workflow_package_accepted_retry_cli", "reviewed_routed_server_preserves_sealed_mode_across_real_cli_processes", "paired"],
  ["workflow_package_accepted_retry_cli", "reviewed_routed_server_restart_reprepares_the_original_sealed_candidate", "paired"],
]);

// Recorded pre-1.2.3 receipts retain their original Cargo target names.
const commitBindingCases = Object.freeze(installedCoreCases.map(([target, ...selection]) =>
  [target === LEGACY_TASK_BINDING_TARGET ? CURRENT_TASK_BINDING_TARGET : target, ...selection]));

export function usesCommitBindingCases(version) {
  const parts = parseSemverParts(version);
  if (!parts) throw new Error("an exact family version is required for the installed Core cases");
  const { major, minor, patch } = parts;
  return major > 1 || (major === 1 && (minor > 2 || (minor === 2 && patch >= 3)));
}

export function installedCoreCasesForVersion(version) {
  return usesCommitBindingCases(version) ? commitBindingCases : installedCoreCases;
}

// Pre-RC exports overlay the prior version on the selected source. Cargo
// discovers the integration target from that source tree, not its version.
export function installedCoreCasesForRetainedSource(core) {
  const targets = [LEGACY_TASK_BINDING_TARGET, CURRENT_TASK_BINDING_TARGET].map(name => ({
    name, file: lstatSync(path.join(core, "rust/crates/ait-cli/tests", `${name}.rs`), { throwIfNoEntry: false }),
  })).filter(row => row.file);
  if (targets.length !== 1 || !targets[0].file.isFile()) {
    throw new Error("retained Core requires exactly one regular task binding test target");
  }
  return targets[0].name === CURRENT_TASK_BINDING_TARGET ? commitBindingCases : installedCoreCases;
}

export function requireListedCoreCase(stdout, selector) {
  const lines = String(stdout ?? "").split(/\r?\n/);
  const listed = lines.filter(line => /: (?:test|benchmark)$/.test(line));
  const summaries = lines.filter(line => /^\d+ tests?, \d+ benchmarks?$/.test(line));
  if (listed.length !== 1 || listed[0] !== `${selector}: test` ||
      summaries.length !== 1 || summaries[0] !== "1 test, 0 benchmarks") {
    throw new Error(`installed Core discovery did not list exactly one required case: ${selector}`);
  }
}

export function requireExecutedCoreCase(stdout, selector) {
  const lines = String(stdout ?? "").replaceAll("\r\n", "\n").split("\n").map(line => line.trim());
  const executed = lines.filter(line => /^test .+ \.\.\. (?:ok|FAILED|ignored(?:, .*)?)$/.test(line));
  const summaries = lines.filter(line => line.startsWith("test result:"));
  if (lines.filter(line => line === "running 1 test").length !== 1 ||
      executed.length !== 1 || executed[0] !== `test ${selector} ... ok` || summaries.length !== 1 ||
      !/^test result: ok\. 1 passed; 0 failed; 0 ignored; 0 measured; [0-9]+ filtered out;/.test(summaries[0])) {
    throw new Error(`installed Core case did not execute and pass exactly once: ${selector}`);
  }
}

export function shellCommandText(command, args) {
  return [command, ...args]
    .map((value) => (/^[A-Za-z0-9_./:@%+=,-]+$/.test(value) ? value : JSON.stringify(value)))
    .join(" ");
}

function installedCoreCaseArgs(manifest, target, selector, mode) {
  return ["test", "--locked", "--manifest-path", manifest, "--profile", "ait-ci", "-p", "ait-cli",
    "--test", target, selector, "--", "--exact", ...(mode === "paired" ? ["--ignored"] : []),
    "--test-threads=1", "--nocapture"];
}

export function verifyInstalledCoreCaseCommands(commands, cases) {
  const executionPrefix = "installed Core ";
  const discoveryPrefix = "discover installed Core ";
  if (!Array.isArray(commands) || [executionPrefix, discoveryPrefix].some(prefix =>
    commands.filter(row => typeof row?.label === "string" && row.label.startsWith(prefix)).length !== cases.length)) {
    throw new Error("installed Core command inventory differs");
  }
  for (const [target, selector, mode] of cases) {
    const actualCwds = [];
    for (const [prefix, args, verify] of [
      [discoveryPrefix, ["--list"], requireListedCoreCase],
      [executionPrefix, [], requireExecutedCoreCase],
    ]) {
      const label = `${prefix}${target}/${selector}`;
      const expectedCommand = cwd => {
        if (typeof cwd !== "string") return null;
        const platform = path.posix.isAbsolute(cwd) && !cwd.startsWith("//") ? path.posix : path.win32;
        if (!platform.isAbsolute(cwd) || platform.basename(cwd) !== "ait-core") return null;
        const manifest = platform.join(cwd, "rust", "Cargo.toml");
        return shellCommandText("cargo", [...installedCoreCaseArgs(manifest, target, selector, mode), ...args]);
      };
      const [record, duplicate] = commands.filter(row => row && (row.label === label ||
        (typeof row.command === "string" && row.command === expectedCommand(row.cwd))));
      if (!record || duplicate || record.label !== label || typeof record.command !== "string" ||
          record.command !== expectedCommand(record.cwd) || record.exit_status !== 0 ||
          Object.hasOwn(record, "signal") || Object.hasOwn(record, "spawn_error") ||
          typeof record.stdout_tail !== "string" ||
          createHash("sha256").update(record.stdout_tail).digest("hex") !== record.stdout_sha256) {
        throw new Error(`installed Core command result differs: ${target}/${selector}`);
      }
      verify(record.stdout_tail, selector);
      actualCwds.push(record.cwd);
    }
    if (actualCwds[0] !== actualCwds[1]) {
      throw new Error(`installed Core discovery and execution use different source roots: ${target}/${selector}`);
    }
  }
}

function regular(file, label) {
  if (!path.isAbsolute(file ?? "")) throw new Error(`${label} must be absolute`);
  const stat = lstatSync(file);
  if (!stat.isFile() || stat.isSymbolicLink()) throw new Error(`${label} must be a regular file`);
  return file;
}

function directory(root, label) {
  if (!path.isAbsolute(root ?? "")) throw new Error(`${label} must be absolute`);
  const stat = lstatSync(root);
  if (!stat.isDirectory() || stat.isSymbolicLink()) throw new Error(`${label} must be a real directory`);
  return realpathSync(root);
}

function json(file, label) {
  try { return JSON.parse(readFileSync(regular(file, label), "utf8")); }
  catch (error) { throw new Error(`${label} is invalid: ${error.message}`); }
}

function sha256(file) {
  return createHash("sha256").update(readFileSync(regular(file, "installed binary"))).digest("hex");
}

export function runInstalledCoreCases({ recorder, sourceRoot, aitBin, serverBin, runnerBin,
  runtimeRoot, version, sourceCommit }) {
  const source = directory(sourceRoot, "candidate public source");
  const core = directory(path.join(source, "ait-core"), "candidate Core source");
  const runtime = directory(runtimeRoot, "clean-host runtime");
  for (const [file, label] of [[aitBin, "installed CLI"], [serverBin, "installed Server"],
    [runnerBin, "installed Runner"]]) regular(file, label);
  if (!/^[0-9a-f]{40}$/.test(sourceCommit ?? "")) throw new Error("candidate source commit is invalid");
  const head = recorder.run("git", ["-C", source, "rev-parse", "HEAD"],
    { label: "candidate public source commit" }).stdout.trim();
  if (head !== sourceCommit) throw new Error("candidate public source commit differs from frozen candidate");
  const familyFile = path.join(source, "ait-release-family.json");
  const family = json(familyFile, "candidate family manifest");
  const mapping = json(path.join(source, "ait-monorepo-source.json"), "candidate source mapping");
  const coreRelease = json(path.join(core, "ait-release.json"), "candidate Core release adapter");
  const canonical = isBomCutoverVersion(version);
  const sourceKey = canonical ? "source_commit" : "source_snapshot";
  const otherSourceKey = canonical ? "source_snapshot" : "source_commit";
  const coordinatorKey = canonical ? "coordinator_commit" : "coordinator_snapshot";
  const otherCoordinatorKey = canonical ? "coordinator_snapshot" : "coordinator_commit";
  const coreRows = (family.components ?? []).filter(row => row.source_repository === "ait-core");
  const identity = coreRows[0]?.[sourceKey];
  const coreMappings = (mapping.subtrees ?? []).filter(row => row.source_repository === "ait-core" || row.path === "ait-core");
  const coreMapping = coreMappings[0];
  if (family.schema !== "ait.release.family/v3" || family.family?.version !== version ||
      family.family?.tag !== `v${version}` ||
      !(canonical ? isCmtCommitId(identity) : /^SNP-[0-9A-F]{12}$/.test(identity ?? "")) ||
      coreRows.some(row => row[sourceKey] !== identity || Object.hasOwn(row, otherSourceKey)) ||
      mapping.schema !== "ait.release.monorepo-source/v1" ||
      mapping.family_version !== version || mapping.family_tag !== `v${version}` ||
      mapping.family_manifest_sha256 !== sha256(familyFile) ||
      Object.hasOwn(mapping, otherCoordinatorKey) ||
      ((canonical || Object.hasOwn(mapping, coordinatorKey)) && mapping[coordinatorKey] !== identity) ||
      coreMappings.length !== 1 || coreMapping.source_repository !== "ait-core" || coreMapping.path !== "ait-core" ||
      coreMapping[sourceKey] !== identity || Object.hasOwn(coreMapping, otherSourceKey) ||
      coreRelease.package?.name !== "ait-core" || (!canonical && coreRelease.package?.version !== version)) {
    throw new Error("candidate Core source differs from the frozen family identity");
  }
  if (canonical) {
    const [component, duplicate] = family.components.filter(row => row.id === "ait");
    if (!component || duplicate || component.source_repository !== "ait-core" || component.version !== version) {
      throw new Error("candidate Core component version differs from the frozen family identity");
    }
    validateComponentSourceVersion(core, "ait-core", component.version);
    if (readComponentSourceManifestVersion(core, "ait-core") !== component.version) {
      throw new Error("candidate Core Cargo version differs from the frozen component version");
    }
  }
  const cli = realpathSync(aitBin), server = realpathSync(serverBin), runner = realpathSync(runnerBin);
  const ciRoot = path.join(runtime, "core-native-ci");
  mkdirSync(ciRoot, { recursive: true });
  const env = { ...process.env, AIT_TEST_CLI_BIN: cli,
    CARGO_TARGET_DIR: path.join(runtime, "core-cargo-target") };
  for (const key of ["TEST_REVIEWED_SERVER_BIN", "TEST_NATIVE_RUNNER_BIN", "TEST_SERVER_CI_RAM_ROOT"]) {
    delete env[key];
  }
  const pairedEnv = { ...env, TEST_REVIEWED_SERVER_BIN: server,
    TEST_NATIVE_RUNNER_BIN: runner, TEST_SERVER_CI_RAM_ROOT: ciRoot };
  const cases = [];
  for (const [target, selector, mode] of installedCoreCasesForVersion(version)) {
    const args = installedCoreCaseArgs(path.join(core, "rust", "Cargo.toml"), target, selector, mode);
    const discovery = usesCommitBindingCases(version);
    const options = { cwd: core, env: mode === "paired" ? pairedEnv : env,
      timeout: 20 * 60 * 1000, captureFullStdout: discovery };
    if (discovery) {
      const listing = recorder.run("cargo", [...args, "--list"], {
        ...options, label: `discover installed Core ${target}/${selector}`,
      });
      requireListedCoreCase(listing.stdout, selector);
    }
    const result = recorder.run("cargo", args, {
      ...options, label: `installed Core ${target}/${selector}`,
    });
    requireExecutedCoreCase(result.stdout, selector);
    cases.push({ target, selector, mode: mode ?? "fixture" });
  }
  return { source_commit: sourceCommit, [canonical ? "core_commit" : "core_snapshot"]: identity,
    cli_sha256: sha256(cli), server_sha256: sha256(server), runner_sha256: sha256(runner), cases };
}
