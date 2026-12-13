import { parseArgs } from "node:util";
import { NativeBridgeError, NativeProtocolError } from "./errors.js";
import { readCliCapture } from "./cli-capture.js";
import { terminalHelp, terminalHelpPaths } from "./terminal-help.js";
import { PARSER_COMMANDS, COMMAND_SYNTAX, SCALAR_ARGUMENTS } from "./terminal-generated.js";
import { loadCliMetadata, cliCommandDescriptor, cliCanonicalPath, cliHelpCompletion, cliVersionCompletion, cliUsageCompletion, redactCliText } from "./cli-metadata.js";

class TerminalUsageError extends Error {
  constructor(message, failure = {}) {
    super(message);
    this.name = "TerminalUsageError";
    this.cliUsageFailure = { kind: "invalid_value", message, ...failure };
  }
}

const BOOLEAN = Object.freeze({ type: "boolean" });
const CAPTURE = {
  resultCommand: "commit.create",

  invoke: (runtime, root, values, [task_ref]) => runtime.cliCommitCreate(root, {
    task_ref,
    message: values.message,
    resume_commit_id: values.resume
  }),
};
const CONFIG_FIELDS = Object.freeze({
  industry: "industry",
  "agent-teams": "agent_teams",
  "plan-language": "plan_language",
  "plan-style": "plan_style",
  sprint: "sprint",
  "default-author-mode": "default_author_mode",
  "default-model": "default_model",
  "task-review": "task_review",
  "task-worktree-alias-root": "task_worktree_alias_root",
  "task-worktree-main-seed-ram-max-bytes": "task_worktree_main_seed_ram_max_bytes",
  "id-namespace-prefix": "id_namespace_prefix",
  "user-name": "user_name",
  "user-email": "user_email",
  "post-finish-hooks": "post_finish_hooks",
});
const AUTHOR_MODES = SCALAR_ARGUMENTS["workflow ready"]["author-mode"].choices;
const CONFIG_ENUMS = Object.freeze(Object.fromEntries(Object.entries(SCALAR_ARGUMENTS["config set"])
  .filter(([, metadata]) => metadata.kind === "choice").map(([name, metadata]) => [name, metadata.choices])));
const CONFIG_UNSET_KEYS = SCALAR_ARGUMENTS["config unset"]["#0"].choices;
const COMMAND_HANDLERS = Object.freeze({
  "init": {

    invoke: (runtime, root, values) => runtime.cliInit(root, {
      policyProfile: values["policy-profile"],
      repairExisting: values["repair-existing"],
    }),
  },
  "status": {
    resultCommand: "status",

    invoke: (runtime, root) => runtime.cliStatus(root, {}),
  },
  "pull": {
    resultCommand: "pull",

    validate: (values) => {
      if (values.merge && !values.restore) throw new TerminalUsageError("--merge requires --restore");
      if (values.force && !values.restore) throw new TerminalUsageError("--force requires --restore");
      if (values.force && values.merge) throw new TerminalUsageError("--force conflicts with --merge");
    },
    invoke: (runtime, root, values) => runtime.cliPull(root, {
      remote_name: values.remote, branch_name: values.branch,
      merge: values.merge, restore: values.restore, force: values.force
    }),
  },
  "push": {
    resultCommand: "push",

    invoke: (runtime, root, values) => runtime.cliPush(root, { remote_name: values.remote, branch_name: values.branch }),
  },
  "diff": {
    resultCommand: "diff",

    invoke: (runtime, root, _values, paths) => runtime.cliDiff(root, { paths }),
  },
  "blame": {
    resultCommand: "blame",

    validate: (values) => {
      if (values.line !== undefined && (values.start !== undefined || values.end !== undefined)) {
        throw new TerminalUsageError("--line conflicts with --start and --end");
      }
      if ((values.start === undefined) !== (values.end === undefined)) {
        throw new TerminalUsageError("--start and --end require each other");
      }
      if (["commit", "patchset", "plan-id", "plan-ref"].filter((name) => values[name] !== undefined).length > 1) {
        throw new TerminalUsageError("--commit, --patchset, --plan-id and --plan-ref conflict");
      }
      if (values["via-parent"] !== undefined && values.commit === undefined) {
        throw new TerminalUsageError("--via-parent requires --commit");
      }
      if (values.remote !== undefined && values.patchset === undefined) {
        throw new TerminalUsageError("--remote requires --patchset");
      }
    },
    invoke: (runtime, root, values, [path]) => runtime.cliBlame(root, {
      path,
      line: positiveNativeSize(values.line, "--line"),
      start_line: positiveNativeSize(values.start, "--start"),
      end_line: positiveNativeSize(values.end, "--end"),
      commit_id: values.commit, via_parent_commit_id: values["via-parent"],
      patchset_id: values.patchset, remote_name: values.remote,
      plan_id: values["plan-id"], plan_ref: values["plan-ref"]
    }),
  },
  "config show": {

    invoke: (runtime, root) => runtime.cliConfigShow(root),
  },
  "config set": {

    validate: (values) => {
      for (const [name, choices] of Object.entries(CONFIG_ENUMS)) {
        validateChoice(values[name], `--${name}`, choices);
      }
    },
    invoke: (runtime, root, values, _positionals, context) => {
      context.request = Object.fromEntries(Object.entries(CONFIG_FIELDS)
        .filter(([name]) => values[name] !== undefined)
        .map(([name, field]) => [field, ["task-worktree-main-seed-ram-max-bytes", "industry"].includes(name)
          ? signed64(values[name], `--${name}`) : values[name]]));
      return runtime.cliConfigSet(root, context.request);
    },
  },
  "config unset": {

    validate: (_values, [key]) => validateChoice(key, "KEY", CONFIG_UNSET_KEYS),
    invoke: (runtime, root, _values, [key]) => runtime.cliConfigUnset(root, key),
  },
  "remote add": {

    invoke: (runtime, root, values, [name, url]) => runtime.cliRemoteAdd(root, {
      name, url, make_default: values.default ?? false,
    }),
  },
  "remote recover-head": {

    invoke: (runtime, root, values) => runtime.cliRemoteRecoverHead(root, {
      remoteName: values.remote, jobs: parseRemoteRecoveryJobs(values.jobs ?? "8"), apply: values.apply ?? false,
    }),
  },
  "remote list": {

    invoke: (runtime, root) => runtime.cliRemoteList(root),
  },
  "release adapter check": {
    hidden: true,
    hiddenParent: "release",

    validate: (values) => requireOption(values, "version"),
    invoke: (runtime, root, values) => runtime.cliReleaseAdapterCheck(root, values.version, {
      lineName: values.branch ?? "main", target: values.target,
    }),
  },
  "release adapter build": {
    hidden: true,
    hiddenParent: "release",

    validate: (values) => requireOption(values, "version"),
    invoke: (runtime, root, values) => runtime.cliReleaseAdapterBuild(root, values.version, {
      lineName: values.branch ?? "main", target: values.target,
    }),
  },
  "release candidate create": {

    validate: (values) => { requireOption(values, "version"); validateChoice(values.channel, "--channel", ["rc", "stable"]); },
    invoke: (runtime, root, values) => runtime.cliReleaseCandidateCreate(root, values.version, {
      lineName: values.branch ?? "main", profile: values.profile, channel: values.channel,
      publicSourceRoot: values["public-source-root"],
    }),
  },
  "release check": {

    invoke: (runtime, root, values, [releaseId]) => runtime.cliReleaseCheck(root, releaseId, {
      receipts: values.receipts, publicSourceRoot: values["public-source-root"],
      testsCommand: values["tests-command"], skipTestsReason: values["skip-tests-reason"],
    }),
  },
  "release build": {

    invoke: (runtime, root, values, [releaseId]) => runtime.cliReleaseBuild(root, releaseId, {
      receipts: values.receipts, publicSourceRoot: values["public-source-root"],
      nativeMatrixDir: values["native-matrix-dir"], nativeCommandDir: values["native-command-dir"],
    }),
  },
  "release native-source": {

    validate: (values) => {
      for (const name of ["target", "source-dir", "runner", "runner-image", "rust-toolchain", "rustc-path"]) requireOption(values, name);
    },
    invoke: (runtime, root, values, [releaseId]) => runtime.cliReleaseNativeSource(root, {
      releaseId, target: values.target, sourceDir: values["source-dir"], runner: values.runner,
      runnerImage: values["runner-image"], rustToolchain: values["rust-toolchain"], rustcPath: values["rustc-path"],
    }),
  },
  "release native-bundle": {

    validate: (values) => requireOption(values, "native-matrix-dir"),
    invoke: (runtime, root, values, [releaseId]) => runtime.cliReleaseNativeBundle(root, releaseId, values["native-matrix-dir"]),
  },
  "release package": {

    validate: (values) => {
      requireOption(values, "channel"); validateChoice(values.channel, "--channel", ["homebrew", "apt", "winget", "pypi", "npm"]);
    },
    invoke: (runtime, root, values, [releaseId]) => runtime.cliReleasePackage(root, releaseId, values.channel, values["public-source-root"]),
  },
  "release formula": {

    validate: (values) => requireOption(values, "name"),
    invoke: (runtime, root, values, [releaseId]) => runtime.cliReleaseFormula(root, releaseId, values.name, values["python-formula"]),
  },
  "release show": {

    invoke: (runtime, root, values, [releaseId]) => runtime.cliReleaseShow(root, releaseId, {
      remoteName: values.remote, publicSourceRoot: values["public-source-root"],
    }),
  },
  "release publish": {

    invoke: (runtime, root, values, [releaseId]) => runtime.cliReleasePublish(root, releaseId, values.remote),
  },
  "release promote": {

    validate: (values) => { requireOption(values, "channel"); validateChoice(values.channel, "--channel", ["rc", "stable"]); },
    invoke: (runtime, root, values, [releaseId]) => runtime.cliReleasePromote(root, releaseId, values.channel, values["public-source-root"]),
  },
  "external status": {
    resultCommand: "external.status",

    invoke: (runtime, root) => runtime.cliExternalStatus(root, {}),
  },
  "external doctor": {

    invoke: (runtime, root, values) => runtime.cliExternalDoctor(root, values["fail-on-blocking"] ?? false),
  },
  "external update": {
    resultCommand: "external.update",

    validate: (values, [name]) => {
      if (values.to !== undefined && values.latest) throw new TerminalUsageError("--to conflicts with --latest");
      if (values.locked && (name !== undefined || values.to !== undefined || values.latest)) {
        throw new TerminalUsageError("--locked conflicts with NAME, --to and --latest");
      }
      if (name !== undefined && values.to === undefined && !values.latest) {
        throw new TerminalUsageError("NAME requires --to or --latest");
      }
      if (name === undefined && (values.to !== undefined || values.latest)) {
        throw new TerminalUsageError("--to and --latest require NAME");
      }
    },
    invoke: (runtime, root, values, [name]) => runtime.cliExternalUpdate(root, {
      name, commit_id: values.to, latest: values.latest, locked: values.locked,
      validate: values.validate, no_recursive: values["no-recursive"]
    }),
  },
  "external link": {

    invoke: (runtime, root, _values, [name, path]) => runtime.cliExternalLink(root, name, path),
  },
  "external unlink": {
    resultCommand: "external.unlink",

    invoke: (runtime, root, _values, [name]) => runtime.cliExternalUnlink(root, { name }),
  },
  "team contacts": {

    invoke: (runtime, root) => runtime.cliTeamContacts(root),
  },
  "team session ensure": {

    validate: (values) => requireOption(values, "agent"),
    invoke: (runtime, root, values, _positionals, context) => {
      context.agent = unsigned32(values.agent, "--agent");
      return runtime.cliTeamSessionEnsure(root, context.agent, unsigned32(values.role, "--role"));
    },
  },
  "team session acknowledge": {

    validate: (values) => requireOption(values, "activation"),
    invoke: (runtime, root, values) => runtime.cliTeamSessionAcknowledge(root, values.activation),
  },
  "binary-db upgrade-u64-seconds": {
    hidden: true,

    validate: (values) => { requireOption(values, "generation-root"); requireOption(values, "source-time-width"); },
    invoke: (runtime, _root, values) => runtime.cliBinaryDbUpgradeU64Seconds(values["repo-root"] ?? ".",
      values["generation-root"], values["source-time-width"], values.activate ?? false),
  },
  "binary-db agent-pool50": {
    hidden: true,
    hiddenParent: "binary-db",

    validate: (values) => requireOption(values, "generation-root"),
    invoke: (runtime, _root, values) => runtime.cliBinaryDbAgentPool50(values["repo-root"] ?? ".", values["generation-root"], values.activate ?? false),
  },
  "repo show": {

    invoke: (runtime, root, values) => runtime.cliRepoShow(root, values.remote),
  },
  "repo jobs": {

    validate: (values) => {
      validateChoice(values.state, "--state", ["queued", "running", "succeeded", "failed"]);
      if (values["worker-job-index"] !== undefined &&
          (values.state !== undefined || values.limit !== undefined)) {
        throw new TerminalUsageError("--worker-job-index conflicts with --state and --limit");
      }
    },
    invoke: (runtime, root, values, _positionals, context) => {
      const limit = unsigned32(values.limit, "--limit");
      if (limit !== undefined && (limit < 1 || limit > 1000)) {
        throw new TerminalUsageError("--limit must be from 1 through 1000");
      }
      context.selection = {
        remoteName: values.remote,
        workerJobIndex: unsigned32(values["worker-job-index"], "--worker-job-index"),
        state: values.state, limit,
      };
      return runtime.cliRepoJobs(root, context.selection);
    },
  },
  "repo ci-capabilities": {

    invoke: (runtime, root, values) => runtime.cliRepoCiCapabilities(root, values.remote),
  },
  "repo retire": {

    invoke: (runtime, root, values) => runtime.cliRepoRetire(root, values.remote, values.abort),
  },
  "repo restore": {

    invoke: (runtime, root, values) => runtime.cliRepoRestore(root, values.remote),
  },
  "auth whoami": {
    hidden: true,

    invoke: (runtime, root, values) => runtime.cliAuthWhoami(root, {
      remoteName: values.remote, repoName: values.repo,
    }),
  },
  "auth bindings": {
    hidden: true,

    invoke: (runtime, root, values) => runtime.cliAuthBindings(root, {
      remoteName: values.remote, repoName: values.repo,
    }),
  },
  "auth grant": {
    hidden: true,

    validate: (values) => requireOption(values, "actor"),
    invoke: (runtime, root, values) => runtime.cliAuthGrant(root, values.actor, values.role ?? [], {
      remoteName: values.remote, repoName: values.repo,
    }),
  },
  "queue summary": {
    resultCommand: "queue.summary",

    invoke: (runtime, root, values) => runtime.cliQueueSummary(root, { remote_name: values.remote }),
  },
  "doctor memory-root": {

    invoke: (runtime, root) => runtime.cliDoctorMemoryRoot(root),
  },
  "doctor runtime-root": {

    invoke: (runtime, root) => runtime.cliDoctorRuntimeRoot(root),
  },
  "doctor plan-authority": {

    invoke: (runtime, root) => runtime.cliDoctorPlanAuthority(root),
  },
  "git migrate": {

    validate: (values) => requireOption(values, "staging-root"),
    invoke: (runtime, root, values) => runtime.cliGitMigrate(root, values["staging-root"], values.apply ?? false),
  },
  "git recover": {

    invoke: (runtime, root, values) => runtime.cliGitRecover(root, values.apply ?? false),
  },
  "git import": {

    invoke: (runtime, root, values, [source]) => runtime.cliGitImport(root, source, {
      allBranchesAndTags: values["all-branches-and-tags"], dryRun: values["dry-run"],
    }),
  },
  "git export": {

    validate: (values) => {
      if (values["git-object"] !== undefined && values.generation === undefined) {
        throw new TerminalUsageError("--git-object requires --generation");
      }
    },
    invoke: (runtime, root, values, [target]) => runtime.cliGitExport(root, target, {
      dryRun: values["dry-run"],
      generation: values.generation, gitObject: values["git-object"],
    }),
  },
  "git restore": {

    validate: (values) => {
      requireOption(values, "generation"); requireOption(values, "git-object"); requireOption(values, "target");
    },
    invoke: (runtime, root, values) => runtime.cliGitRestore(root, values.generation, values["git-object"], values.target),
  },
  "git mirror": {

    validate: (values) => {
      requireOption(values, "direction");
      validateChoice(values.direction, "--direction", ["inbound", "outbound", "bidirectional"]);
    },
    invoke: (runtime, root, values, [endpoint]) => runtime.cliGitMirror(root, endpoint, values.direction, values["dry-run"] ?? false),
  },
  "current-source-cache contract": {
    hidden: true,

    validate: function requireSourceCacheOptions(values) {
  for (const name of ["namespace-root", "core-repo-root", "ext-suffix"]) requireOption(values, name);
},
    invoke: (runtime, _root, values) => runtime.cliCurrentSourceCacheContract(sourceCacheRequest(values)),
  },
  "current-source-cache mark-building": {
    hidden: true,

    validate: (values) => { requireSourceCacheOptions(values); requireOption(values, "source-mtime-ns"); },
    invoke: (runtime, _root, values) => runtime.cliCurrentSourceCacheMarkBuilding(
      sourceCacheRequest(values), nativeSize(values["source-mtime-ns"], "--source-mtime-ns"), values["extra-json"] ?? "{}"),
  },
  "current-source-cache activate": {
    hidden: true,

    validate: (values) => {
      requireSourceCacheOptions(values); requireOption(values, "source-mtime-ns");
      if (values["owner-pid"] !== undefined && !values["register-lease"]) {
        throw new TerminalUsageError("--owner-pid requires --register-lease");
      }
    },
    invoke: (runtime, _root, values) => runtime.cliCurrentSourceCacheActivate(
      sourceCacheRequest(values), nativeSize(values["source-mtime-ns"], "--source-mtime-ns"), {
        extraJson: values["extra-json"] ?? "{}", registerLease: values["register-lease"] ?? false,
        ownerPid: unsigned32(values["owner-pid"], "--owner-pid"),
      }),
  },
  "current-source-cache release-lease": {
    hidden: true,

    validate: (values) => { requireOption(values, "lease-path"); requireOption(values, "namespace-root"); },
    invoke: (runtime, _root, values) => runtime.cliCurrentSourceCacheReleaseLease(
      values["lease-path"], values["namespace-root"], values["remove-unleased-ready"] ?? false),
  },
  "current-source-cache prune": {
    hidden: true,

    validate: (values) => requireOption(values, "namespace-root"),
    invoke: (runtime, _root, values) => runtime.cliCurrentSourceCachePrune(values["namespace-root"], {
      now: nativeFloat(values.now, "--now"),
      idleTtlSeconds: nativeSize(values["idle-ttl-seconds"] ?? "21600", "--idle-ttl-seconds"),
      buildStaleSeconds: nativeSize(values["build-stale-seconds"] ?? "900", "--build-stale-seconds"),
      maxBytes: nativeSize(values["max-bytes"] ?? "2147483648", "--max-bytes"),
      removeUnleasedReady: values["remove-unleased-ready"] ?? false,
    }),
  },
  "current-source-cache seed-canonical": {
    hidden: true,

    validate: (values) => {
      requireSourceCacheOptions(values);
      for (const name of ["repo-root", "canonical-repo-root", "core-source-mtime-ns"]) requireOption(values, name);
    },
    invoke: (runtime, _root, values) => runtime.cliCurrentSourceCacheSeedCanonical(
      sourceCacheRequest(values), values["repo-root"], values["canonical-repo-root"],
      nativeSize(values["core-source-mtime-ns"], "--core-source-mtime-ns")),
  },
  "current-source-cache extension-fresh": {
    hidden: true,

    validate: (values) => {
      for (const name of ["metadata-path", "extension-path", "source-mtime-ns", "source-fingerprint"]) requireOption(values, name);
    },
    invoke: (runtime, _root, values) => runtime.cliCurrentSourceCacheExtensionFresh({
      metadataPath: values["metadata-path"], extensionPath: values["extension-path"],
      sourceMtimeNs: nativeSize(values["source-mtime-ns"], "--source-mtime-ns"),
      sourceFingerprint: values["source-fingerprint"],
    }),
  },
  "current-source-cache binary-fresh": {
    hidden: true,

    validate: (values) => {
      for (const name of ["metadata-path", "binary-path", "metadata-fingerprint-key", "metadata-source-mtime-key",
        "metadata-mtime-key", "metadata-sha-key", "source-mtime-ns", "source-fingerprint"]) requireOption(values, name);
    },
    invoke: (runtime, _root, values) => runtime.cliCurrentSourceCacheBinaryFresh({
      metadataPath: values["metadata-path"], binaryPath: values["binary-path"],
      metadataFingerprintKey: values["metadata-fingerprint-key"],
      metadataSourceMtimeKey: values["metadata-source-mtime-key"],
      metadataMtimeKey: values["metadata-mtime-key"], metadataShaKey: values["metadata-sha-key"],
      sourceMtimeNs: nativeSize(values["source-mtime-ns"], "--source-mtime-ns"),
      sourceFingerprint: values["source-fingerprint"],
    }),
  },
  "current-source-cache core-fingerprint": {
    hidden: true,

    invoke: (runtime, _root, _values, [repoRoot]) => runtime.cliCurrentSourceCacheCoreFingerprint(repoRoot),
  },
  "current-source-cache server-fingerprint": {
    hidden: true,

    invoke: (runtime, _root, _values, [repoRoot]) => runtime.cliCurrentSourceCacheServerFingerprint(repoRoot),
  },
  "current-source-cache core-mtime": {
    hidden: true,

    invoke: (runtime, _root, _values, [repoRoot]) => runtime.cliCurrentSourceCacheCoreMtime(repoRoot),
  },
  "current-source-cache server-mtime": {
    hidden: true,

    invoke: (runtime, _root, _values, [repoRoot]) => runtime.cliCurrentSourceCacheServerMtime(repoRoot),
  },
  "gc stats": {

    invoke: (runtime, root) => runtime.cliGcStats(root),
  },
  "gc validate": {

    invoke: (runtime, root) => runtime.cliGcValidate(root),
  },
  "gc prune": {

    invoke: (runtime, root, values) => runtime.cliGcPrune(root, values.apply ?? false),
  },
  "branch list": {
    resultCommand: "branch.list",

    validate: (values) => {
      if (values.all && values.archived) throw new TerminalUsageError("--all conflicts with --archived");
    },
    invoke: (runtime, root, values) => runtime.cliBranchList(root, {
      all: values.all,
      archived: values.archived,
      remote_name: values.remote
    }),

  },
  "branch create": {
    resultCommand: "branch.create",

    invoke: (runtime, root, values, [name]) => runtime.cliBranchCreate(root, {
      name,
      from_commit_id: values['from-commit'],
      switch: values.switch
    }),
  },
  "branch switch": {
    resultCommand: "branch.switch",

    validate: (values) => {
      if (values.force && !values.restore) throw new TerminalUsageError("--force requires --restore");
    },
    invoke: (runtime, root, values, [name]) => runtime.cliBranchSwitch(root, {
      name,
      restore: values.restore,
      force: values.force
    }),
  },
  "branch show": {
    resultCommand: "branch.show",

    invoke: (runtime, root, values, [name]) => runtime.cliBranchShow(root, {
      name,
      remote_name: values.remote
    }),
  },
  "branch archive": {
    resultCommand: "branch.archive",

    invoke: (runtime, root, values, [name]) => runtime.cliBranchArchive(root, {
      name,
      remote_name: values.remote
    }),
  },
  "branch rename": {
    resultCommand: "branch.rename",

    invoke: (runtime, root, values, [old_name, new_name]) => runtime.cliBranchRename(root, {
      old_name,
      new_name,
      remote_name: values.remote
    }),
  },
  "branch delete": {
    resultCommand: "branch.delete",

    validate: (values) => {
      if (!values.yes) throw new TerminalUsageError("--yes is required");
    },
    invoke: (runtime, root, values, [name]) => runtime.cliBranchDelete(root, {
      name,
      remote_name: values.remote,
      apply: values.yes ?? false
    }),
  },
  "branch merge": {
    resultCommand: "branch.merge",

    invoke: (runtime, root, values, [source]) => runtime.cliBranchMerge(root, {
      source,
      message: values.message,
      continue_merge: values.continue,
      abort_merge: values.abort
    }),
  },
  "branch cleanup": {
    resultCommand: "branch.cleanup",

    invoke: (runtime, root, values) => runtime.cliBranchCleanup(root, {
      idle_for: values['idle-for'],
      kind: values.kind,
      limit: nativeSize(values.limit, '--limit'),
      include_protected: values['include-protected'],
      apply: values.yes,
      all: values.all
    }),
  },
  "plan list": {

    invoke: (runtime, root, values) => runtime.cliPlanList(root, scope(values)),
  },
  "plan show": {

    invoke: (runtime, root, values, [planId]) => runtime.cliPlanShow(root, planId, planQuery(values)),
  },
  "plan revisions": {

    invoke: (runtime, root, values, [planId]) => runtime.cliPlanRevisions(root, planId, scope(values)),
  },
  "plan items": {

    invoke: (runtime, root, values, [planId]) => runtime.cliPlanItems(root, planId, planQuery(values)),
  },
  "plan inspect": {

    invoke: (runtime, root, values, [planId]) => runtime.cliPlanInspect(root, planId, planQuery(values)),
  },
  "plan candidates": {

    invoke: (runtime, root, values) => runtime.cliPlanCandidates(root, {
      ...scope(values), includeAll: values.all, contains: values.contains,
    }),
  },
  "plan sync": {

    invoke: (runtime, root, values, [target]) => runtime.cliPlanSync(root, target, {
      ...scope(values), planRef: values["plan-ref"], prune: values.prune, reconcile: values.reconcile,
    }),
  },
  "workflow ready": {
    resultCommand: "workflow.ready",

    validate: (values) => {
      requireApply(values, [
        "commit-message", "summary", "tests", "lint", "security", "license",
        "author-mode", "model", "run-ci-once",
      ], "workflow ready");
      validateChoice(values["author-mode"], "--author-mode", AUTHOR_MODES);
    },
    invoke: (runtime, root, values, [task_id]) => runtime.cliWorkflowReady(root, {
      task_id, apply: values.apply, remote_name: values.remote,
      expected_identity_path: values["expected-identity"],
      commit_message: values["commit-message"], summary: values.summary,
      tests: values.tests, lint: values.lint, security: values.security,
      license: values.license, author_mode: values["author-mode"], model: values.model,
      run_ci_once: values["run-ci-once"],
    }),
  },
  "workflow finish": {
    resultCommand: "workflow.finish",

    validate: (values) => requireApply(values, ["reviewer", "review-message"]),
    invoke: (runtime, root, values, [task_id]) => runtime.cliWorkflowFinish(root, {
      task_id, apply: values.apply, remote_name: values.remote,
      expected_identity_path: values["expected-identity"],
      reviewer: values.reviewer, review_message: values["review-message"],
    }),
  },
  "workflow reconcile": {

    invoke: (runtime, root, values) => {
      if (values["dry-run"] && values.apply) {
        throw new TerminalUsageError("--dry-run conflicts with --apply");
      }
      if (values.scheduled && !values.apply) {
        throw new TerminalUsageError("--scheduled requires --apply");
      }
      return runtime.cliWorkflowReconcile(root, {
        remoteName: values.remote, taskId: values.task, apply: values.apply,
        safeOnly: values["safe-only"], scheduled: values.scheduled,
        limit: nativeSize(values.limit, "--limit"),
      });
    },
  },
  "workflow guide": {

    invoke: (runtime, root, _values, [topic]) => runtime.cliWorkflowGuide(root, topic),
  },
  "task list": {
    resultCommand: "task.list",

    invoke: (runtime, root, values) => runtime.cliTaskList(root, {
      ...cliTaskScope(values), all: values.all,
    }),
  },
  "task start": {
    resultCommand: "task.start",

    invoke: (runtime, root, values) => runtime.cliTaskStart(root, taskRequest(values)),
  },
  "task audit": {
    resultCommand: "task.audit",

    invoke: (runtime, root, values, [task_id]) => runtime.cliTaskAudit(root, { task_id, ...cliTaskScope(values) }),
  },
  "task abandon": {
    resultCommand: "task.abandon",

    invoke: (runtime, root, values, [task_id]) => runtime.cliTaskAbandon(root, { task_id, ...cliTaskScope(values) }),
  },
  "task finish": {
    resultCommand: "task.finish",

    invoke: (runtime, root, values, [task_id]) => runtime.cliTaskFinish(root, {
      task_id, ...cliTaskScope(values), message: values.message, sync_plan_markdown: values["sync-plan-markdown"],
    }),
  },
  "task show": {
    resultCommand: "task.show",

    invoke: (runtime, root, values, [task_id]) => runtime.cliTaskShow(root, { task_id, ...cliTaskScope(values) }),
  },
  "change create": {
    resultCommand: "change.create",

    validate: (values) => requireOption(values, "title"),
    invoke: (runtime, root, values, [task_id]) => runtime.cliChangeCreate(root, {
      task_id, title: values.title, base_branch: values["base-branch"],
      fork_commit_id: values["fork-commit"], ...cliTaskScope(values)
    }),
  },
  "change list": {
    resultCommand: "change.list",

    invoke: (runtime, root, values) => runtime.cliChangeList(root, { all: values.all, ...cliTaskScope(values) }),
  },
  "change show": {
    resultCommand: "change.show",

    invoke: (runtime, root, values, [reference]) => runtime.cliChangeShow(root, { reference, ...cliTaskScope(values) }),
  },
  "change revert": {
    resultCommand: "change.revert",

    invoke: (runtime, root, values, [reference]) => runtime.cliChangeRevert(root, {
      reference, ...cliTaskScope(values), force: values.force, dry_run: values["dry-run"]
    }),
  },
  "change replay": {
    resultCommand: "change.replay",

    invoke: (runtime, root, values, [reference]) => runtime.cliChangeReplay(root, {
      reference, onto_branch: values.onto, ...cliTaskScope(values),
      force: values.force, dry_run: values["dry-run"]
    }),
  },
  "change close": {
    resultCommand: "change.close",

    invoke: (runtime, root, values, [reference]) => runtime.cliChangeClose(root, { reference, ...cliTaskScope(values) }),
  },
  "change publish": {
    resultCommand: "change.publish",

    invoke: (runtime, root, values, [reference]) => runtime.cliChangePublish(root, { reference, remote_name: values.remote }),
  },
  "patchset publish": {
    resultCommand: "patchset.publish",

    validate: (values) => {
      requireOption(values, "summary");
      validateChoice(values["author-mode"], "--author-mode", AUTHOR_MODES);
    },
    invoke: (runtime, root, values, [reference]) => runtime.cliPatchsetPublish(root, {
      reference, summary: values.summary, author_mode: values["author-mode"],
      remote_name: values.remote
    }),
  },
  "patchset list": {
    resultCommand: "patchset.list",

    invoke: (runtime, root, values, [reference]) => runtime.cliPatchsetList(root, { reference, remote_name: values.remote }),
  },
  "patchset show": {
    resultCommand: "patchset.show",

    invoke: (runtime, root, values, [patchset_id]) => runtime.cliPatchsetShow(root, { patchset_id, remote_name: values.remote }),
  },
  "patchset select": {
    resultCommand: "patchset.select",

    invoke: (runtime, root, values, [patchset_id]) => runtime.cliPatchsetSelect(root, { patchset_id, remote_name: values.remote }),
  },
  "patchset ci-status": {
    resultCommand: "patchset.ci-status",

    invoke: (runtime, root, values, [patchset_id]) => runtime.cliPatchsetCiStatus(root, { patchset_id, remote_name: values.remote }),
  },
  "patchset rerun-ci": {
    resultCommand: "patchset.rerun-ci",

    invoke: (runtime, root, values, [patchset_id]) => runtime.cliPatchsetRerunCi(root, { patchset_id, remote_name: values.remote }),
  },
  "worktree status": {
    resultCommand: "worktree.status",

    invoke: (runtime, root, values, [name]) => runtime.cliWorktreeStatus(root, { name, commit_id: values.commit, branch_name: values.branch }),
  },
  "worktree show": {
    resultCommand: "worktree.show",

    invoke: (runtime, root, _values, [name]) => runtime.cliWorktreeShow(root, { name }),
  },
  "worktree path": {
    resultCommand: "worktree.path",

    invoke: (runtime, root, _values, [name]) => runtime.cliWorktreePath(root, { name }),
  },
  "worktree restore": {
    resultCommand: "worktree.restore",

    invoke: (runtime, root, values, [name]) => runtime.cliWorktreeRestore(root, {
      name, commit_id: values.commit, branch_name: values.branch, paths: values.path ?? [],
      force: values.force, dry_run: values["dry-run"]
    }),
  },
  "worktree list": {
    resultCommand: "worktree.list",

    invoke: (runtime, root, values) => runtime.cliWorktreeList(root, { refresh: values.refresh }),
  },
  "worktree doctor": {
    resultCommand: "worktree.doctor",

    invoke: (runtime, root, values) => runtime.cliWorktreeDoctor(root, { refresh: values.refresh }),
  },
  "worktree cleanup-candidates": {
    resultCommand: "worktree.cleanup-candidates",

    invoke: (runtime, root, values) => runtime.cliWorktreeCleanupCandidates(root, {
      older_than: values["older-than"], cleanup_policy: values.policy,
      include_protected: values["include-protected"], allow_manual_only: values["allow-manual-only"]
    }),
  },
  "worktree cleanup": {
    resultCommand: "worktree.cleanup",

    invoke: (runtime, root, values) => runtime.cliWorktreeCleanup(root, {
      older_than: values["older-than"], cleanup_policy: values.policy,
      allow_manual_only: values["allow-manual-only"], limit: nativeSize(values.limit, "--limit"),
      dry_run: values["dry-run"], apply: values.yes
    }),
  },
  "worktree prune-stale": {
    resultCommand: "worktree.prune-stale",

    invoke: (runtime, root, values) => runtime.cliWorktreePruneStale(root, { dry_run: values["dry-run"], apply: values.yes }),
  },
  "worktree sync": {
    resultCommand: "worktree.sync",

    invoke: (runtime, root, values, [name]) => runtime.cliWorktreeSync(root, {
      name, branch_name: values.branch, all_worktrees: values.all,
      force: values.force, dry_run: values["dry-run"]
    }),
  },
  "worktree recreate": {
    resultCommand: "worktree.recreate",

    invoke: (runtime, root, values, [name]) => runtime.cliWorktreeRecreate(root, { name, dry_run: values["dry-run"] }),
  },
  "worktree recover-task": {
    resultCommand: "worktree.recover-task",

    invoke: (runtime, root, values, [task_id]) => runtime.cliWorktreeRecoverTask(root, {
      task_id, change_ref: values.change, remote_name: values.remote, dry_run: values["dry-run"]
    }),
  },
  "worktree restore-owned-head": {
    resultCommand: "worktree.restore-owned-head",

    invoke: (runtime, root, values, [name]) => runtime.cliWorktreeRestoreOwnedHead(root, { name, dry_run: values["dry-run"] }),
  },
  "worktree rebase": {
    resultCommand: "worktree.rebase",

    invoke: (runtime, root, values, [name]) => runtime.cliWorktreeRebase(root, {
      name, onto_branch: values.onto, continue_rebase: values.continue,
      abort_rebase: values.abort, dry_run: values["dry-run"]
    }),
  },
  "worktree remove": {
    resultCommand: "worktree.remove",

    invoke: (runtime, root, values, names) => runtime.cliWorktreeRemove(root, {
      names, all_stale: values["all-stale"], delete_path: values["delete-path"],
      force: values.force, dry_run: values["dry-run"], apply: values.yes
    }),
  },
  "review show": {

    invoke: (runtime, root, values, [reference]) => runtime.cliReviewShow(root, reference, values.remote),
  },
  "review team request": {

    validate: (values) => requireOption(values, "group"),
    invoke: (runtime, root, values, [reference]) => runtime.cliReviewTeamRequest(root, reference, values.group, {
      patchsetId: values.patchset, note: values.note, remoteName: values.remote,
    }),
  },
  "review team approve": {

    invoke: (runtime, root, values, [reference]) => runtime.cliReviewTeamApprove(root, reference, reviewTeamOptions(runtime, values)),
  },
  "review team request-changes": {

    invoke: (runtime, root, values, [reference]) => runtime.cliReviewTeamRequestChanges(root, reference, reviewTeamOptions(runtime, values)),
  },
  "review team comment": {

    invoke: (runtime, root, values, [reference]) => runtime.cliReviewTeamComment(root, reference, reviewTeamOptions(runtime, values)),
  },
  "review team defer": {

    invoke: (runtime, root, values, [reference]) => runtime.cliReviewTeamDefer(root, reference, reviewTeamOptions(runtime, values)),
  },
  "review task approve": {

    validate: (values) => { requireOption(values, "patchset"); requireOption(values, "message"); },
    invoke: (runtime, root, values, [reference]) => runtime.cliReviewTaskApprove(root, reference,
      values.patchset, values.message, values.remote),
  },
  "review task request-changes": {

    invoke: (runtime, root, values, [reference]) => runtime.cliReviewTaskRequestChanges(root, reference, reviewTaskOptions(runtime, values)),
  },
  "review task comment": {

    invoke: (runtime, root, values, [reference]) => runtime.cliReviewTaskComment(root, reference, reviewTaskOptions(runtime, values)),
  },
  "review task defer": {

    invoke: (runtime, root, values, [reference]) => runtime.cliReviewTaskDefer(root, reference, reviewTaskOptions(runtime, values)),
  },
  "review code submit": {

    validate: (values) => { requireOption(values, "patchset"); requireOption(values, "message"); },
    invoke: (runtime, root, values, [reference]) => runtime.cliReviewCodeSubmit(root, reference,
      values.patchset, values.message, {
        reviewer: values.reviewer, remoteName: values.remote,
      }),
  },
  "review code template": {

    validate: (values) => validateChoice(values.style, "--style", ["inline", "numbered"]),
    invoke: (runtime, root, values) => runtime.cliReviewCodeTemplate(root, { style: values.style }),
  },
  "attest put": {

    invoke: (runtime, root, values, [reference]) => runtime.cliAttestPut(root, {
      patchsetId: reference,
      tests: values.tests, lint: values.lint, security: values.security, license: values.license,
      authorMode: values["author-mode"], model: values.model, remoteName: values.remote,
    }),
  },
  "attest show": {

    invoke: (runtime, root, values, [reference]) => runtime.cliAttestShow(root, reference, {
      remoteName: values.remote,
    }),
  },
  "policy eval": {

    invoke: (runtime, root, values, [reference]) => runtime.cliPolicyEval(root, reference, {
      remoteName: values.remote,
    }),
  },
  "policy show": {

    invoke: (runtime, root, values, [reference]) => runtime.cliPolicyShow(root, reference, {
      remoteName: values.remote,
    }),
  },
  "policy waive": {

    validate: (values) => { requireOption(values, "rule"); requireOption(values, "reason"); },
    invoke: (runtime, root, values, [reference]) => runtime.cliPolicyWaive(root,
      reference, values.rule, values.reason, {
        expiresAt: values["expires-at"], remoteName: values.remote,
      }),
  },
  "tag create": {
    resultCommand: "tag.create",

    validate: (values) => requireOption(values, "message"),
    invoke: (runtime, root, values, [name]) => runtime.cliTagCreate(root, { name, commit_id: values.commit, message: values.message }),
  },
  "tag list": {
    resultCommand: "tag.list",

    invoke: (runtime, root) => runtime.cliTagList(root, {}),
  },
  "tag show": {
    resultCommand: "tag.show",

    invoke: (runtime, root, _values, [name]) => runtime.cliTagShow(root, { name }),
  },
  "tag delete": {
    resultCommand: "tag.delete",

    invoke: (runtime, root, _values, [name]) => runtime.cliTagDelete(root, { name }),
  },
  "stash save": {
    resultCommand: "stash.save",

    invoke: (runtime, root, values) => runtime.cliStashSave(root, { message: values.message, keep_workspace: values["keep-workspace"] }),
  },
  "stash list": {
    resultCommand: "stash.list",

    invoke: (runtime, root) => runtime.cliStashList(root, {}),
  },
  "stash show": {
    resultCommand: "stash.show",

    invoke: (runtime, root, _values, [stash_id]) => runtime.cliStashShow(root, { stash_id }),
  },
  "stash apply": {
    resultCommand: "stash.apply",

    invoke: (runtime, root, values, [stash_id]) => runtime.cliStashApply(root, { stash_id, force: values.force }),
  },
  "stash pop": {
    resultCommand: "stash.pop",

    invoke: (runtime, root, values, [stash_id]) => runtime.cliStashPop(root, { stash_id, force: values.force }),
  },
  "stash drop": {
    resultCommand: "stash.drop",

    invoke: (runtime, root, _values, [stash_id]) => runtime.cliStashDrop(root, { stash_id }),
  },
  "commit list": {
    resultCommand: "commit.list",

    invoke: (runtime, root, values) => runtime.cliCommitList(root, {
      all: values.all
    }),

  },
  "commit diff": {
    resultCommand: "commit.diff",

    invoke: (runtime, root, values, [old_commit_id, new_commit_id]) => runtime.cliCommitDiff(root, {
      old_commit_id,
      new_commit_id,
      max_bytes: positiveNativeSize(values['max-bytes'], '--max-bytes')
    }),
  },
  "commit revert": {
    resultCommand: "commit.revert",

    invoke: (runtime, root, values, [commit_id]) => runtime.cliCommitRevert(root, {
      commit_id,
      force: values.force,
      dry_run: values['dry-run']
    }),
  },
  "commit replay": {
    resultCommand: "commit.replay",

    invoke: (runtime, root, values, [commit_id]) => runtime.cliCommitReplay(root, {
      commit_id,
      onto_branch: values.onto,
      force: values.force,
      dry_run: values['dry-run']
    }),
  },
  "commit restore-lines": {
    resultCommand: "commit.restore-lines",

    invoke: (runtime, root, values, [commit_id, path]) => runtime.cliCommitRestoreLines(root, {
      commit_id,
      path,
      line: positiveNativeSize(values.line, '--line'),
      start_line: positiveNativeSize(values.start, '--start'),
      end_line: positiveNativeSize(values.end, '--end'),
      apply: values.yes
    }),
  },
  "commit ancestry": {
    resultCommand: "commit.ancestry",

    invoke: (runtime, root, values, [commit_id]) => runtime.cliCommitAncestry(root, {
      commit_id,
      descendants: values.descendants,
      first_parent: values['first-parent'],
      max_depth: positiveNativeSize(values['max-depth'], '--max-depth'),
      limit: positiveNativeSize(values.limit, '--limit')
    }),
  },
  "commit is-ancestor": {
    resultCommand: "commit.is-ancestor",

    invoke: (runtime, root, _values, [older_commit_id, newer_commit_id]) => runtime.cliCommitIsAncestor(root, {
      older_commit_id,
      newer_commit_id
    }),

  },
  "commit merge-base": {
    resultCommand: "commit.merge-base",

    invoke: (runtime, root, values, [left_commit_id, right_commit_id]) => runtime.cliCommitMergeBase(root, {
      left_commit_id,
      right_commit_id,
      all: values.all
    }),

  },
  "commit show": {
    resultCommand: "commit.show",

    invoke: (runtime, root, values, [commit_id]) => runtime.cliCommitShow(root, {
      commit_id,
      files: values.files
    }),

  },
  "commit": CAPTURE,
  "current-source-cache run-cli": {},
});

const COMMANDS = Object.freeze(Object.fromEntries(Object.entries(COMMAND_HANDLERS).map(([name, handler]) => {
  const parser = PARSER_COMMANDS[name];
  if (!parser) throw new NativeProtocolError(`Core parser metadata is missing ${name}`);
  return [name, { ...handler, ...parser }];
})));
for (const name of Object.keys(PARSER_COMMANDS)) {
  if (!Object.hasOwn(COMMAND_HANDLERS, name)) throw new NativeProtocolError(`JavaScript operation handler is missing ${name}`);
}

function scope(values) {
  if (values.local && values.remote !== undefined) {
    throw new TerminalUsageError("--local conflicts with --remote");
  }
  return { local: values.local, remoteName: values.remote };
}

function validateChoice(value, name, choices) {
  if (value !== undefined && !choices.includes(value)) {
    throw new TerminalUsageError(`invalid value ${JSON.stringify(value)} for ${name}; expected ${choices.join(", ")}`);
  }
}

function requireOption(values, name) {
  if (values[name] === undefined) throw new TerminalUsageError(`required option --${name} is missing`);
}

// Match the frozen Clap value parsers, including Rust's White_Space trim.
// Reference resolution and identity validation remain in the native service.
function trimReference(value) {
  return value.replace(/^\p{White_Space}+|\p{White_Space}+$/gu, "");
}

function parseWorkReference(value) {
  const reference = trimReference(value);
  if (reference.length === 0 || /^[0-9]+$/.test(reference)) {
    throw new TerminalUsageError("Task ID must be non-empty and non-numeric");
  }
  return reference;
}

function nativeParserValue(validate) {
  try {
    return validate();
  } catch (error) {
    if (error instanceof NativeBridgeError || error?.code !== "GenericFailure") throw error;
    throw new TerminalUsageError(error.message);
  }
}

function parsePatchsetReference(runtime, value) {
  return value === undefined ? undefined
    : nativeParserValue(() => runtime.validatePublicPatchsetArgument(value));
}

function parseReviewPatchsetSelector(runtime, value) {
  return value === undefined ? undefined
    : nativeParserValue(() => runtime.validateReviewPatchsetSelector(value));
}

function reviewTeamOptions(runtime, values) {
  return {
    patchsetId: values.patchset,
    reviewer: values.reviewer, message: values.message, remoteName: values.remote,
  };
}

function reviewTaskOptions(runtime, values) {
  return {
    patchsetId: values.patchset,
    message: values.message, remoteName: values.remote,
  };
}

function cliTaskScope(values) {
  const { local, remoteName } = scope(values);
  return { local, remote_name: remoteName };
}

function taskRequest(values) {
  if (values.intent === undefined) {
    throw new TerminalUsageError("required option --intent is missing");
  }
  if (values.title !== undefined && values.from !== undefined) {
    throw new TerminalUsageError("--title conflicts with --from");
  }
  if (values.title === undefined && values.from === undefined) {
    throw new TerminalUsageError("task start requires --title or --from");
  }
  const request = {
    ...cliTaskScope(values), intent: values.intent, title: values.title, edit_root: values["edit-root"],
  };
  if (values["target-branch"] !== undefined) request.target_branch = values["target-branch"];
  request.source = values.from;
  return request;
}

function planQuery(values) {
  return { ...scope(values), revision: values.revision };
}

function requireApply(values, names, command) {
  if (!values.apply) {
    const provided = names.find((name) => values[name] !== undefined);
    if (provided) throw new TerminalUsageError(`--${provided} requires --apply`);
  }
}

function requireSourceCacheOptions(values) {
  for (const name of ["namespace-root", "core-repo-root", "ext-suffix"]) requireOption(values, name);
}

function sourceCacheRequest(values) {
  return {
    namespaceRoot: values["namespace-root"], coreRepoRoot: values["core-repo-root"],
    extSuffix: values["ext-suffix"], rustflags: values.rustflags ?? "", workerId: values["worker-id"] ?? "shared",
    coreSourceFingerprint: values["core-source-fingerprint"], serverSourceFingerprint: values["server-source-fingerprint"],
  };
}

function nativeFloat(value, name) {
  if (value === undefined) return undefined;
  if (/^[+-]?(?:inf(?:inity)?|nan)$/i.test(value)) {
    if (/nan$/i.test(value)) return NaN;
    return value.startsWith("-") ? -Infinity : Infinity;
  }
  if (!/^[+-]?(?:[0-9]+\.?[0-9]*|\.[0-9]+)(?:e[+-]?[0-9]+)?$/i.test(value)) {
    throw new TerminalUsageError(`${name} must be a floating-point number`);
  }
  return Number(value);
}

function parseRemoteRecoveryJobs(value) {
  if (!/^\+?[0-9]+$/.test(value) || BigInt(value) < 1n || BigInt(value) > 64n) {
    throw new TerminalUsageError("jobs must be an integer from 1 through 64");
  }
  return Number(value);
}

function unsigned32(value, name) {
  if (value === undefined) return undefined;
  if (!/^[+-]?\d+$/.test(value) || BigInt(value) < 0n || BigInt(value) > 4294967295n) {
    throw new TerminalUsageError(`${name} must be an unsigned 32-bit integer`);
  }
  return Number(BigInt(value));
}

function signed64(value, name) {
  if (!/^[+-]?\d+$/.test(value)) throw new TerminalUsageError(`${name} must be an integer`);
  const integer = BigInt(value);
  if (integer < -9223372036854775808n || integer > 9223372036854775807n) {
    throw new TerminalUsageError(`${name} is outside the signed 64-bit range`);
  }
  return integer;
}

function nativeSize(value, name, minimum = 0n) {
  if (value === undefined) return undefined;
  if (!/^\+?\d+$/.test(value)) throw new TerminalUsageError(`${name} must be an unsigned integer`);
  const integer = BigInt(value);
  // Every platform in the declared addon matrix has a 64-bit native usize.
  if (integer < minimum || integer > 18446744073709551615n) {
    throw new TerminalUsageError(`${name} is outside the native-size range`);
  }
  return integer <= BigInt(Number.MAX_SAFE_INTEGER) ? Number(integer) : integer;
}

function positiveNativeSize(value, name) {
  return nativeSize(value, name, 1n);
}

function branchListOptions(values) {
  return { includeAll: values.all, archived: values.archived, remoteName: values.remote };
}

const SYNTAX_FOOTER = "\nFor more information, try '--help'.\n";

function usageText(name) {
  return terminalHelp(name, false).match(/^Usage: [^\n]+(?:\n {7}[^\n]+)*/m)[0]
    .replaceAll(" [--json]", "").replaceAll(" [--full]", "");
}

function optionLabel(name, key, command) {
  const declared = COMMAND_SYNTAX[name]?.args.find((arg) => arg.key === key);
  if (declared) return declared.label;
  if (SCALAR_ARGUMENTS[name]?.[key]) return SCALAR_ARGUMENTS[name][key].label;
  const escaped = key.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const label = terminalHelp(name, false).split("\nOptions:\n")[1]
    ?.match(new RegExp(`^\\s+(?:-\\S,\\s+)?(--${escaped}(?: <[^>]+>)?)`, "m"))?.[1];
  return label ?? `--${key}${command.options[key]?.type === "string" ? ` <${key.replaceAll("-", "_").toUpperCase()}>` : ""}`;
}

function selectedUsage(name, command, keys, requiredKeys = [], includeDependencies = true) {
  const usage = usageText(name);
  if (["external update", "task start", "commit restore-lines"].includes(name)) return usage;
  const syntax = COMMAND_SYNTAX[name];
  const requiredFlags = new Set([...(syntax?.args.filter((arg) => arg.required).map((arg) => arg.key) ?? []), ...requiredKeys]);
  const pending = [...keys, ...requiredFlags];
  const visited = new Set();
  for (let index = 0; includeDependencies && index < pending.length; index++) {
    const key = pending[index];
    if (visited.has(key)) continue;
    visited.add(key);
    for (const dependency of syntax?.args.find((arg) => arg.key === key)?.requires ?? []) {
      requiredFlags.add(dependency);
      pending.push(dependency);
    }
  }
  const flagArguments = syntax?.args.filter((arg) => !arg.key.startsWith("#") && !arg.hidden);
  const flags = syntax ? [
    ...flagArguments.filter((arg) => requiredFlags.has(arg.key)),
    ...flagArguments.filter((arg) => !requiredFlags.has(arg.key) && keys.includes(arg.key)),
  ].map((arg) => arg.label)
    : keys.map((key) => optionLabel(name, key, command));
  if (syntax && keys.includes("help")) flags.push("--help");
  const required = command.positional.length - (command.optionalPositionals ?? 0);
  const positionals = syntax ? syntax.args.filter((arg) => arg.key.startsWith("#")).map((arg) =>
    keys.includes(arg.key) ? arg.label.replace(/^\[([^\]]+)\]/, "<$1>") : arg.label)
    : command.positional.map((item, index) =>
      `${index < required ? `<${item}>` : `[${item}]`}${command.variadic && index === command.positional.length - 1 ? "..." : ""}`);
  return `Usage: ait ${name}${[...flags, ...positionals].map((item) => ` ${item}`).join("")}`;
}

function syntaxFailure(message, diagnostic, kind = "invalid_value", details = {}) {
  const error = new TerminalUsageError(message, { kind, message: diagnostic, ...details });
  error.terminalDiagnostic = diagnostic;
  throw error;
}

function booleanValueUsage(name, command, key, processed) {
  if (["external update", "task start", "commit restore-lines"].includes(name)) return usageText(name);
  const syntax = COMMAND_SYNTAX[name];
  const matched = processed.map((item) => command.variadic && item.startsWith("#")
    ? `#${Math.min(Number(item.slice(1)), command.positional.length - 1)}` : item);
  const pending = matched.at(-1);
  if (pending?.startsWith("#") || command.options[pending]?.type === "string") {
    matched.pop();
    if (command.variadic && pending.startsWith("#")) while (matched.at(-1) === pending) matched.pop();
  }
  // Attached boolean-value errors retain Clap's already resolved argument groups.
  const groups = syntax.groups.filter((group) => group.members.some((member) => matched.includes(member)));
  if (groups.length === 0) return selectedUsage(name, command, [key], [], false);
  const covered = new Set(groups.flatMap((group) => group.members));
  const included = new Set([...matched, key]);
  const args = syntax.args.filter((arg) => !covered.has(arg.key) && !arg.hidden);
  const flags = args.filter((arg) => !arg.key.startsWith("#") && (arg.required || included.has(arg.key))).map((arg) => arg.label);
  if (key === "help") flags.push("--help");
  const groupLabels = groups.map((group) => `<${group.members.map((member) => {
    const arg = syntax.args.find((arg) => arg.key === member);
    return member.startsWith("#") ? arg.label.replace(/^[<\[]([^>\]]+)[>\]](?:\.\.\.)?$/, "$1") : arg.label;
  }).join("|")}>`);
  const positionals = args.filter((arg) => arg.key.startsWith("#")).map((arg) => included.has(arg.key)
    ? arg.label.replace(/^\[([^\]]+)\]/, "<$1>") : arg.label);
  return `Usage: ait ${name}${[...flags, ...groupLabels, ...positionals].map((value) => ` ${value}`).join("")}`;
}

function similarValues(value, candidates) {
  function confidence(candidate) {
    const left = Array.from(value), right = Array.from(candidate);
    if (value === candidate) return 1;
    if (left.length === 0 || right.length === 0) return 0;
    const distance = Math.max(0, Math.floor(Math.max(left.length, right.length) / 2) - 1);
    const usedLeft = new Set(), usedRight = new Set();
    for (let index = 0; index < left.length; index++) {
      for (let other = Math.max(0, index - distance); other <= Math.min(index + distance, right.length - 1); other++) {
        if (!usedRight.has(other) && left[index] === right[other]) {
          usedLeft.add(index); usedRight.add(other); break;
        }
      }
    }
    const matches = usedLeft.size;
    if (matches === 0) return 0;
    const matchedLeft = [...usedLeft].map((index) => left[index]);
    const matchedRight = [...usedRight].sort((left, right) => left - right).map((index) => right[index]);
    const transpositions = Math.floor(matchedLeft.filter((value, index) => value !== matchedRight[index]).length / 2);
    return (matches / left.length + matches / right.length + (matches - transpositions) / matches) / 3;
  }
  return candidates.map((value) => ({ value, score: confidence(value) }))
    .filter((candidate) => candidate.score > 0.7)
    .sort((left, right) => left.score - right.score).map((candidate) => candidate.value);
}

function childCommandNames(name) {
  const prefix = name ? `${name} ` : "";
  return [...(name === "current-source-cache" ? ["run-cli"] : []), ...terminalHelpPaths().filter((path) => path.startsWith(prefix) && path !== name &&
    !path.slice(prefix.length).includes(" ")).flatMap((path) => {
      const child = path.slice(prefix.length);
      return name === "worktree" && child === "path" ? [child, "open"] : [child];
    }), "help"];
}

function longFlagNames(name) {
  return COMMAND_SYNTAX[name]?.args.filter((arg) => !arg.key.startsWith("#")).map((arg) => arg.key)
    .concat("help") ?? (name === "" ? ["help", "version"] : ["help"]);
}

function unrecognizedSubcommand(name, value, remaining = [], asPositional = false) {
  const argument = !asPositional && value.length > 1 && value.startsWith("-");
  const message = argument ? `unexpected argument '${value}' found` : `unrecognized subcommand '${value}'`;
  let tip = "";
  let usage = usageText(name);
  if (argument && value.startsWith("--")) {
    const candidate = similarValues(value.slice(2), longFlagNames(name)).at(-1);
    if (candidate) {
      tip = `\n  tip: a similar argument exists: '--${candidate}'\n`;
      usage = `Usage: ait${name ? ` ${name}` : ""} --${candidate} <COMMAND>`;
    }
    else {
      const children = childCommandNames(name).filter((child) => remaining.includes(child));
      children.sort((left, right) => remaining.indexOf(left) - remaining.indexOf(right));
      for (const child of children) {
        const suggestion = similarValues(value.slice(2), longFlagNames(name ? `${name} ${child}` : child)).at(-1);
        if (suggestion) { tip = `\n  tip: '${child} --${suggestion}' exists\n`; break; }
      }
    }
  } else if (!argument) {
    const candidates = similarValues(value, childCommandNames(name).filter((candidate) => candidate !== value));
    if (candidates.length > 0) tip = `\n  tip: ${candidates.length === 1 ? "a similar subcommand exists" : "some similar subcommands exist"}: ${candidates.map((candidate) => `'${candidate}'`).join(", ")}\n`;
  }
  syntaxFailure(message, `error: ${message}\n${tip}\n${usage}\n${SYNTAX_FOOTER}`,
    argument ? "unknown_option" : "unknown_command", argument ? { argument: value } : {});
}

function validateTerminalConstraints(name, command, tokens) {
  const syntax = COMMAND_SYNTAX[name];
  if (!syntax) return;
  let positional = 0;
  const ordered = tokens.filter((token) => token.kind !== "option-terminator")
    .map((token) => token.kind === "positional" ? `#${positional++}` : token.name);
  const present = new Set(ordered);
  const byKey = new Map(syntax.args.map((arg) => [arg.key, arg]));
  const groups = new Map((syntax.groups ?? []).map((group) => [group.key, group]));
  const has = (key) => present.has(key) || groups.get(key)?.members.some((member) => present.has(member));
  const label = (key) => byKey.get(key)?.label
    ?? `<${groups.get(key).members.map((member) => byKey.get(member).label).join("|")}>`;
  for (const key of ordered) {
    const arg = byKey.get(key);
    const conflicts = arg?.conflicts?.filter((other) => present.has(other)) ?? [];
    if (conflicts.length === 0) continue;
    const detail = conflicts.length === 1 ? `'${label(conflicts[0])}'`
      : `:\n${conflicts.map((other) => `  ${label(other)}`).join("\n")}`;
    const message = `the argument '${arg.label}' cannot be used with${conflicts.length === 1 ? " " : ""}${detail}`;
    const usage = selectedUsage(name, command, ordered.filter((other) => !conflicts.includes(other)));
    syntaxFailure(`${arg.label} conflicts with ${conflicts.map(label).join(", ")}`,
      `error: ${message}\n\n${usage}\n${SYNTAX_FOOTER}`, "conflicting_arguments", { argument: arg.label });
  }
  const required = new Set(syntax.args.filter((arg) => arg.required).map((arg) => arg.key));
  for (const group of syntax.groups ?? []) if (group.required) required.add(group.key);
  const pending = [...ordered, ...required];
  const visited = new Set();
  for (let index = 0; index < pending.length; index++) {
    const key = pending[index];
    if (visited.has(key)) continue;
    visited.add(key);
    for (const dependency of byKey.get(key)?.requires ?? []) {
      required.add(dependency);
      pending.push(dependency);
    }
  }
  for (const arg of syntax.args) {
    if (arg.unless && !arg.unless.some(has)) required.add(arg.key);
  }
  const missing = [...required].filter((key) => !has(key));
  missing.sort((left, right) => Number(left.startsWith("#")) - Number(right.startsWith("#")));
  if (missing.length > 0) {
    const usage = selectedUsage(name, command, [...present, ...required], [...required]);
    const message = `the following required arguments were not provided:\n${missing.map((key) => `  ${key.startsWith("#") ? label(key).replace(/^\[([^\]]+)\]/, "<$1>") : label(key)}`).join("\n")}`;
    syntaxFailure(message, `error: ${message}\n\n${usage}\n${SYNTAX_FOOTER}`, "missing_argument", {
      argument: missing.map((key) => key.startsWith("#") ? label(key).replace(/^\[([^\]]+)\]/, "<$1>") : label(key)).join(", "),
    });
  }
}

function unexpectedArgument(name, command, value, positional = false, keys = [], suppressSuggestions = false) {
  const candidate = !positional && value.startsWith("--") ? similarValues(value.slice(2), longFlagNames(name)).at(-1) : undefined;
  const tip = suppressSuggestions ? "" : candidate ? `\n  tip: a similar argument exists: '--${candidate}'\n`
    : !positional && command.positional.length > 0 ? `\n  tip: to pass '${value}' as a value, use '-- ${value}'\n` : "";
  const selected = candidate ? [...keys, candidate] : keys;
  const usage = !positional && value.startsWith("--") && selected.length > 0
    ? selectedUsage(name, command, selected, [], false) : usageText(name);
  syntaxFailure(`unexpected argument '${value}' found`,
    `error: unexpected argument '${value}' found\n${tip}\n${usage}\n${SYNTAX_FOOTER}`, "unknown_option", { argument: value });
}

function scalarErrorReason(kind, value, message) {
  const unsigned = /^\+?[0-9]+$/.test(value);
  if (kind === "jobs") {
    return !unsigned || BigInt(value) > 18446744073709551615n
      ? "jobs must be an integer from 1 through 64" : "jobs must be from 1 through 64";
  }
  if (kind === "jobLimit") {
    return !unsigned || BigInt(value) > 4294967295n
      ? "limit must be an integer from 1 through 1000" : "limit must be from 1 through 1000";
  }
  if (kind === "line" || kind === "positive") {
    const subject = kind === "line" ? "line number" : "value";
    return !unsigned || BigInt(value) > 18446744073709551615n
      ? `${subject} must be a positive integer` : `${subject} must be 1 or greater`;
  }
  if (["u32", "u64", "usize", "i64"].includes(kind)) {
    if (value === "") return "cannot parse integer from empty string";
    if (!(["i64", "u32"].includes(kind) ? /^[+-]?[0-9]+$/ : /^\+?[0-9]+$/).test(value)) {
      return "invalid digit found in string";
    }
    const integer = BigInt(value);
    if (integer < -9223372036854775808n) return "number too small to fit in target type";
    if (integer > (["i64", "u32"].includes(kind) ? 9223372036854775807n : 18446744073709551615n)) {
      return "number too large to fit in target type";
    }
    if (kind === "u32") return `${integer} is not in 0..=4294967295`;
  }
  if (kind === "f64") return value === "" ? "cannot parse float from empty string" : "invalid float literal";
  return message;
}

function parseTerminalScalar(definition, value, runtime) {
  const name = definition.label;
  switch (definition.kind) {
    case "choice": validateChoice(value, name, definition.choices); break;
    case "path":
      if (value === "") throw new TerminalUsageError(`a value is required for '${name}' but none was supplied`);
      break;
    case "u32": unsigned32(value, name); break;
    case "u64":
    case "usize": nativeSize(value, name); break;
    case "i64": signed64(value, name); break;
    case "f64": nativeFloat(value, name); break;
    case "line":
    case "positive": positiveNativeSize(value, name); break;
    case "jobs": parseRemoteRecoveryJobs(value); break;
    case "jobLimit": {
      const limit = unsigned32(value, name);
      if (limit < 1 || limit > 1000) throw new TerminalUsageError("limit must be from 1 through 1000");
      break;
    }
    case "authoring": return nativeParserValue(() => runtime.parseSnapshotAuthoringReference(value));
    case "work": return parseWorkReference(value);
    case "patchset": return parsePatchsetReference(runtime, value);
    case "review": return parseReviewPatchsetSelector(runtime, value);
  }
  return value;
}

function validateTerminalTokens(name, command, tokens, values, positionals, runtime, suppressSuggestions) {
  let positionalIndex = 0;
  const seen = new Set();
  const processed = [];
  for (const token of tokens) {
    if (token.kind === "option-terminator") continue;
    const index = token.kind === "positional" ? positionalIndex++ : undefined;
    const key = index === undefined ? token.name : `#${index}`;
    if (index === undefined) {
      const option = key === "help" ? BOOLEAN
        : Object.hasOwn(command.options, key) ? command.options[key] : undefined;
      if (option === undefined) unexpectedArgument(name, command, token.rawName, false, processed, suppressSuggestions);
      const label = optionLabel(name, key, command);
      if (option.type === "string" && token.inlineValue && !token.rawName.startsWith("--") && token.value.startsWith("=")) {
        token.value = token.value.slice(1);
        values[key] = token.value;
      }
      if (option.type === "string" && (token.value === undefined ||
          !token.inlineValue && token.value.length > 1 && token.value.startsWith("-"))) {
        const next = token.value;
        if (next && next !== "--") {
          const nextKey = next.startsWith("--") ? next.slice(2).split("=", 1)[0]
            : Object.keys(command.options).find((key) => command.options[key].short === next[1]);
          if (nextKey !== "help" && !Object.hasOwn(command.options, nextKey) && !next.startsWith("-h")) {
            unexpectedArgument(name, command, next.startsWith("--") ? next.split("=", 1)[0] : next.slice(0, 2), false, processed, suppressSuggestions);
          }
        }
        const message = `a value is required for '${label}' but none was supplied`;
        const choices = SCALAR_ARGUMENTS[name]?.[key]?.choices;
        syntaxFailure(message, `error: ${message}${choices ? `\n  [possible values: ${choices.join(", ")}]` : ""}\n${SYNTAX_FOOTER}`,
          "invalid_value", { argument: label, value: "" });
      }
      if (option.type === "boolean" && token.value !== undefined) {
        const message = `unexpected value '${token.value}' for '${label}' found; no more were expected`;
        syntaxFailure(message, `error: ${message}\n\n${booleanValueUsage(name, command, key, processed)}\n${SYNTAX_FOOTER}`,
          "invalid_value", { argument: label, value: token.value });
      }
      if (seen.has(key) && !option.multiple) {
        const message = `the argument '${label}' cannot be used multiple times`;
        syntaxFailure(message, `error: ${message}\n\n${usageText(name)}\n${SYNTAX_FOOTER}`,
          "conflicting_arguments", { argument: label });
      }
      seen.add(key);
    } else if (index >= command.positional.length && !command.variadic) {
      unexpectedArgument(name, command, token.value, true, processed, suppressSuggestions);
    }
    processed.push(key);
    const definition = SCALAR_ARGUMENTS[name]?.[key];
    if (!definition || token.value === undefined) continue;
    try {
      const parsed = parseTerminalScalar(definition, token.value, runtime);
      if (index !== undefined) positionals[index] = parsed;
      else values[key] = parsed;
    } catch (error) {
      if (!(error instanceof TerminalUsageError)) throw error;
      if (definition.kind === "path") {
        error.terminalDiagnostic = `error: ${error.message}\n${SYNTAX_FOOTER}`;
      } else {
        const reason = definition.kind === "choice"
          ? `\n  [possible values: ${definition.choices.join(", ")}]`
          : `: ${scalarErrorReason(definition.kind, token.value, error.message)}`;
        const candidate = definition.kind === "choice" && !suppressSuggestions
          ? similarValues(token.value, definition.choices).at(-1) : undefined;
        const tip = candidate ? `\n  tip: a similar value exists: '${candidate}'\n` : "";
        const message = definition.kind === "choice" && token.value === ""
          ? `a value is required for '${definition.label}' but none was supplied`
          : `invalid value '${token.value}' for '${definition.label}'`;
        error.terminalDiagnostic = `error: ${message}${reason}\n${tip}${SYNTAX_FOOTER}`;
      }
      Object.assign(error.cliUsageFailure, {
        message: error.terminalDiagnostic, argument: definition.label, value: token.value,
      });
      throw error;
    }
  }
}

function argumentsThroughHelp(args, options) {
  for (let index = 0; index < args.length; index++) {
    const arg = args[index];
    if (arg === "--") break;
    if (arg === "--help") return args.slice(0, index + 1);
    if (arg.startsWith("--")) {
      const [name] = arg.slice(2).split("=", 1);
      if (!arg.includes("=") && options[name]?.type === "string") index++;
    } else if (arg.startsWith("-")) {
      for (let letter = 1; letter < arg.length; letter++) {
        if (arg[letter] === "h") return [...args.slice(0, index), arg.slice(0, letter + 1)];
        const option = Object.values(options).find((value) => value.short === arg[letter]);
        if (option?.type === "string") {
          if (letter === arg.length - 1) index++;
          break;
        }
      }
    }
  }
  return args;
}

function normalizeCommandArguments(args) {
  if (args[0] === "commit" && args[1] === "help") return ["help", "commit", ...args.slice(2)];
  return args;
}

// A CLI completion is native process control, not another stdout envelope.
// Keep its result intact: classification and operation facts belong to Core.
export function emitCliCompletion(completion, {
  runtime,
  exitField = "exit_code",
  expectedCommand,
  write = (text) => process.stdout.write(text),
} = {}) {
  const result = completion?.result;
  const exitCode = completion?.[exitField];
  if (completion === null || typeof completion !== "object" || Array.isArray(completion) ||
      !Number.isInteger(exitCode) || exitCode < 0 || exitCode > 255 ||
      result === null || typeof result !== "object" || Array.isArray(result) ||
      result.contract !== "ait-cli-result/v2" ||
      expectedCommand !== undefined && result.command !== expectedCommand ||
      !(result.command === null || typeof result.command === "string" && result.command.length > 0) ||
      !["ok", "blocked", "partial", "error"].includes(result.outcome) ||
      result.data === null || typeof result.data !== "object" || Array.isArray(result.data)) {
    throw Object.assign(new NativeProtocolError("native CLI completion does not match ait-cli-result/v2"), {
      nativeCompletion: completion,
    });
  }
  let encoded;
  try {
    encoded = runtime.encodeJson(readCliCapture(result, { v2Command: result.command }), false);
    if (typeof encoded !== "string") throw new TypeError("native JSON codec did not return text");
  } catch (cause) {
    throw Object.assign(new NativeProtocolError("native CLI result encoding failed", { cause }), {
      nativeCompletion: completion,
    });
  }
  try {
    write(`${encoded}\n`);
  } catch (cause) {
    throw Object.assign(new NativeProtocolError("native CLI result write failed", { cause }), {
      nativeCompletion: completion,
    });
  }
  return exitCode;
}

export function terminalExitCode(error) {
  return error instanceof TerminalUsageError ||
    String(error?.code).startsWith("ERR_PARSE_ARGS_") ? 2 : 1;
}

const CONTROL_CODEC = { encodeJson: (value) => JSON.stringify(value) };

export function reportTerminalError(error, {
  runtime,
  write = (text) => process.stdout.write(text),
  writeError = (text) => process.stderr.write(text),
} = {}) {
  if (error?.nativeCompletion !== undefined) {
    // No second final document after a failed encoding/write attempt. Keep the
    // received completion attached to the error for callers and recovery.
    const event = { contract: "ait-cli-event/v1", command: error.nativeCompletion?.result?.command ?? null,
      level: "error", phase: "output", message: "The native result could not be emitted; preserve the original operation and recover through existing reads.",
      details: { code: "cli.result_projection_failed", native_exit_code: error.nativeCompletion?.exitCode ?? error.nativeCompletion?.exit_code ?? null,
        native_completion: error.nativeCompletion } };
    let encoded;
    try {
      encoded = runtime?.encodeJson ? runtime.encodeJson(event, false) : JSON.stringify(event);
    } catch {
      // A malformed or unencodable response may also prevent the diagnostic
      // from carrying it. Retain the response on the error, without claiming
      // that the operation rolled back or did not start.
      delete event.details.native_completion;
      encoded = JSON.stringify(event);
    }
    writeError(`${encoded}\n`);
    return 1;
  }
  if (error?.cliUsageFailure) {
    try {
      return emitCliCompletion(cliUsageCompletion(error.cliUsageFailure), { runtime: CONTROL_CODEC, write });
    } catch (cause) {
      if (cause.nativeCompletion !== undefined) throw cause;
      error = Object.assign(cause, { cliOperationStarted: false });
    }
  }
  let message = "The matching native CLI binding or Core control metadata is unavailable; reinstall the matching package.";
  try { message = redactCliText(error?.message ?? message); } catch { /* Metadata itself may be unavailable. */ }
  return emitCliCompletion({ result: {
    contract: "ait-cli-result/v2", command: error?.cliCommand ?? null, outcome: "error",
    data: { operation_started: error?.cliOperationStarted === false ? false : null },
    error: { code: "cli.native_binding_unavailable", message },
  }, exit_code: 1 }, { runtime: CONTROL_CODEC, write });
}

function correctedInvocation(args) {
  const removed = loadCliMetadata().controls.usage.removed_output_options;
  let path = [];
  const rejected = new Set();
  for (let index = 0; index < args.length; index++) {
    const token = args[index];
    if (token === "--") break;
    const flag = token.split("=", 1)[0];
    if (removed.includes(flag)) { rejected.add(index); continue; }
    const options = COMMANDS[path.join(" ")]?.options ?? {};
    if (token.startsWith("--")) {
      if (!token.includes("=") && options[token.slice(2)]?.type === "string" &&
          args[index + 1] !== undefined && (!args[index + 1].startsWith("-") || args[index + 1] === "-")) index++;
    } else if (token.startsWith("-")) {
      for (let letter = 1; letter < token.length; letter++) {
        const option = Object.values(options).find((value) => value.short === token[letter]);
        if (option?.type === "string") {
          if (letter === token.length - 1 && args[index + 1] !== undefined &&
              (!args[index + 1].startsWith("-") || args[index + 1] === "-")) index++;
          break;
        }
      }
    } else if (!COMMANDS[path.join(" ")]) {
      const child = token;
      if (cliCommandDescriptor([...path, child])) path.push(child);
    }
  }
  const corrected = args.filter((_value, index) => !rejected.has(index));
  return ["ait", ...corrected];
}

// Core records the command prefix separately from the help command's traversal.
function usageCommandPrefix(args) {
  const path = [];
  let consumed = 0;
  for (let index = 0; index < args.length; index++) {
    const part = args[index];
    if (part === "help" && Object.hasOwn(loadCliMetadata().controls.help, cliCanonicalPath([...path, part]).join("."))) {
      consumed = index + 1;
      if (["--help", "-h"].includes(args[index + 1])) {
        path.push(part);
        break;
      }
      continue;
    }
    if (!cliCommandDescriptor([...path, part])) break;
    path.push(part);
    consumed = index + 1;
  }
  const target = cliCanonicalPath(path);
  return { path: target, namespaceOnly: consumed === args.length &&
    cliHelpCompletion(target).result.data.children.some((child) => child.name !== "help") };
}

// Parsing stays in JavaScript. Native operations receive typed domain values,
// while control surfaces remain distinct from operations and their results.
function parseTerminalArguments(args, runtime, state) {
  if (!Array.isArray(args) || args.some((arg) => typeof arg !== "string" || arg.includes("\0"))) {
    throw new TerminalUsageError("terminal arguments must be NUL-free strings");
  }
  loadCliMetadata();
  const original = args;
  args = normalizeCommandArguments(args);
  if (args[0] === "worktree" && args[1] === "open") args = ["worktree", "path", ...args.slice(2)];
  if (["--version", "-V"].includes(args[0])) {
    return { kind: "version" };
  }
  if (args.length === 0) {
    return { kind: "help", name: "", long: true };
  }
  let name = "";
  let offset = 0;
  while (!COMMANDS[name] || args[offset] !== undefined && cliCommandDescriptor([...(name ? name.split(" ") : []), args[offset]]) !== undefined) {
    const token = args[offset];
    if (["--help", "-h"].includes(token)) {
      return { kind: "help", name, long: token === "--help" };
    }
    if (token?.startsWith("--help=") || name === "" && token?.startsWith("--version=")) {
      const [flag] = token.split("=", 1);
      const value = token.slice(flag.length + 1);
      const message = `unexpected value '${value}' for '${flag}' found; no more were expected`;
      syntaxFailure(message, `error: ${message}\n\nUsage: ait${name ? ` ${name}` : ""} ${flag} <COMMAND>\n${SYNTAX_FOOTER}`,
        "invalid_value", { argument: flag, value });
    }
    if (token?.startsWith("-") && !token.startsWith("--") && token.length > 2) {
      if (token[1] === "h") return { kind: "help", name, long: false };
      if (token[1] === "V" && name === "") return { kind: "version" };
      unrecognizedSubcommand(name, token.slice(0, 2), args.slice(offset + 1));
    }
    if (token === "help") {
      const prefix = usageCommandPrefix(original);
      if (prefix.namespaceOnly) return { kind: "help", name: prefix.path.join(" "), long: true };
      let path = name;
      let terminalHelp = false;
      for (const part of args.slice(offset + 1)) {
        if (terminalHelp) {
          if (part === "help") continue;
          const message = `unrecognized subcommand '${part}'`;
          syntaxFailure(message, `error: ${message}\n\nUsage: ait${path ? ` ${path}` : ""} help [COMMAND]...\n`,
            "unknown_command", { targetPath: prefix.path });
        }
        if (part === "help" && Object.hasOwn(loadCliMetadata().controls.help,
          cliCanonicalPath([...(path ? path.split(" ") : []), "help"]).join("."))) {
          terminalHelp = true;
          continue;
        }
        const child = path === "worktree" && part === "open" ? "path" : part;
        const next = path ? `${path} ${child}` : child;
        if (cliCommandDescriptor(next.split(" ")) === undefined) {
          const message = `unrecognized subcommand '${part}'`;
          syntaxFailure(message, `error: ${message}\n\n${usageText(path)}\n${SYNTAX_FOOTER}`,
            "unknown_command", { targetPath: prefix.path });
        }
        path = next;
      }
      return { kind: "help", name: path, long: true };
    }
    if (token === "--") {
      const value = args[offset + 1];
      if (value === undefined) return { kind: "help", name, long: false };
      if (childCommandNames(name).includes(value)) {
        const message = `unexpected argument '${value}' found`;
        syntaxFailure(message, `error: ${message}\n\n  tip: subcommand '${value}' exists; to use it, remove the '--' before it\n\n${usageText(name)}\n${SYNTAX_FOOTER}`);
      }
      unrecognizedSubcommand(name, value, args.slice(offset + 2), true);
    }
    if (token === undefined) {
      return { kind: "help", name, long: false };
    }
    const next = name ? `${name} ${token}` : token;
    if (cliCommandDescriptor(next.split(" ")) === undefined) {
      unrecognizedSubcommand(name, token, args.slice(offset + 1));
    }
    name = next;
    state.targetPath = name.split(" ");
    offset++;
  }
  const command = COMMANDS[name];
  const descriptor = cliCommandDescriptor(name.split(" "));
  state.command = descriptor?.canonical_command ?? null;
  if (!state.command) throw new NativeProtocolError("Missing Core command descriptor");
  if (descriptor.facade?.availability.node === false) {
    if (["--help", "-h"].includes(args[offset])) return { kind: "help", name };
    throw new TerminalUsageError("This operation is available only in the Rust CLI; use the selected native ait executable.", {
      kind: "unavailable_frontend_operation", targetPath: name.split(" "),
    });
  }
  const commandArgs = argumentsThroughHelp(args.slice(offset), command.options);
  const { values, positionals, tokens } = parseArgs({
    args: commandArgs,
    options: { ...command.options,
      help: { ...BOOLEAN, short: "h" } },
    allowPositionals: true,
    strict: false,
    tokens: true,
  });
  const suppressSuggestions = false;
  validateTerminalTokens(name, command, tokens, values, positionals, runtime, suppressSuggestions);
  if (values.help) {
    return { kind: "help", name, long: commandArgs.at(-1).startsWith("--") };
  }
  validateTerminalConstraints(name, command, tokens);
  if ((!command.variadic && positionals.length > command.positional.length) ||
      positionals.length < command.positional.length - (command.optionalPositionals ?? 0)) {
    throw new TerminalUsageError(`ait ${name} requires ${command.positional.length} positional argument(s)`);
  }
  command.validate?.(values, positionals, runtime);
  return { kind: "operation", name, command, values, positionals };
}

// Each handler calls a concrete Rust function with domain parameters, never
// a Rust CLI parser or dispatcher. Rendering consumes the completed operation.
export function runTerminal(args, {
  runtime,
  cwd = process.cwd(),
  write = (text) => process.stdout.write(text),
} = {}) {
  const state = { targetPath: [], command: null };
  let parsed;
  try {
    parsed = parseTerminalArguments(args, runtime, state);
  } catch (error) {
    if (String(error?.code).startsWith("ERR_PARSE_ARGS_")) error.cliUsageFailure = { kind: "invalid_value", message: error.message };
    if (error.cliUsageFailure) {
      const failure = error.cliUsageFailure;
      failure.targetPath = cliCanonicalPath(failure.targetPath ?? state.targetPath);
      failure.constraints ??= cliHelpCompletion(failure.targetPath).result.data.constraints;
      if (failure.kind === "unknown_option" &&
          loadCliMetadata().controls.usage.removed_output_options.includes(failure.argument?.split("=", 1)[0])) {
        failure.kind = "removed_output_option";
        failure.message = "AIT emits one compact JSON result. Remove the retired output option and invoke the command explicitly.";
        failure.correctedInvocation = correctedInvocation(args);
      }
    }
    error.cliCommand = state.command;
    error.cliOperationStarted = false;
    throw error;
  }
  if (parsed.kind === "version") return emitCliCompletion(cliVersionCompletion(), { runtime: CONTROL_CODEC, write });
  if (parsed.kind === "help") return emitCliCompletion(cliHelpCompletion(parsed.name ? parsed.name.split(" ") : []), { runtime: CONTROL_CODEC, write });
  const { command, values, positionals } = parsed;
  let completion;
  try {
    completion = command.invoke(runtime, cwd, values, positionals, {});
  } catch (error) {
    if (error.cliUsageFailure) {
      error.cliUsageFailure.targetPath ??= state.targetPath;
      error.cliOperationStarted = false;
    }
    error.cliCommand = state.command;
    throw error;
  }
  return emitCliCompletion(completion, { runtime, write, expectedCommand: state.command,
    exitField: "exitCode" });
}
