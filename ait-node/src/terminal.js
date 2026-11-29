import { parseArgs } from "node:util";
import { NativeBridgeError, NativeProtocolError } from "./errors.js";
import { readCliCapture } from "./cli-capture.js";
import { terminalHelp, terminalHelpPaths } from "./terminal-help.js";
import { loadCliMetadata, cliCommandDescriptor, cliCanonicalPath, cliHelpCompletion, cliVersionCompletion, cliUsageCompletion, redactCliText } from "./cli-metadata.js";

class TerminalUsageError extends Error {
  constructor(message, failure = {}) {
    super(message);
    this.name = "TerminalUsageError";
    this.cliUsageFailure = { kind: "invalid_value", message, ...failure };
  }
}

const BOOLEAN = Object.freeze({ type: "boolean" });
const STRING = Object.freeze({ type: "string" });
const SCOPE = Object.freeze({ local: BOOLEAN, remote: STRING });
const TASK_START_OPTIONS = Object.freeze({
  ...SCOPE, title: STRING, intent: STRING, "edit-root": STRING, "target-branch": STRING,
});
const CAPTURE = {
  resultCommand: "commit.create",
  options: { message: { ...STRING, short: "m" }, resume: STRING },
  positional: ["TASK_ID"],
  invoke: (runtime, root, values, [task_ref]) => runtime.cliCommitCreate(root, {
    task_ref,
    message: values.message,
    resume_commit_id: values.resume
  }),
};
const CONFIG_FIELDS = Object.freeze({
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
const AUTHOR_MODES = Object.freeze([
  "human_only", "human_with_ai_assist", "ai_with_human_review", "ai_only_experimental",
]);
const CONFIG_ENUMS = Object.freeze({
  "agent-teams": ["enabled", "disabled"],
  "plan-style": ["concise", "detailed"],
  sprint: ["on", "off"],
  "default-author-mode": AUTHOR_MODES,
  "task-review": ["required", "automatic"],
});
const CONFIG_UNSET_KEYS = Object.freeze(Object.keys(CONFIG_FIELDS)
  .filter((key) => !["agent-teams", "sprint"].includes(key)));
const REVIEW_TEAM_OPTIONS = Object.freeze({ patchset: STRING, reviewer: STRING, message: STRING, remote: STRING });
const REVIEW_TASK_OPTIONS = Object.freeze({ patchset: STRING, message: STRING, remote: STRING });
const SOURCE_CACHE_OPTIONS = Object.freeze({
  "namespace-root": STRING, "core-repo-root": STRING, "ext-suffix": STRING,
  rustflags: STRING, "worker-id": STRING,
  "core-source-fingerprint": STRING, "server-source-fingerprint": STRING,
});
const COMMIT_HISTORY_COMMANDS = new Set([
  "list", "show", "diff", "restore-lines", "revert", "replay", "ancestry", "is-ancestor", "merge-base",
]);
// Parser compatibility only. Values and native SDK request fields stay intact;
// the matching Core producer owns the versioned public result vocabulary.
const PUBLIC_OPTION_INPUTS = Object.freeze({
  "task start": { "target-line": "target-branch" },
  "task quick": { "target-line": "target-branch" },
  pull: { branch: "line" },
  push: { branch: "line" },
  blame: { commit: "snapshot" },
  "release adapter check": { branch: "line" },
  "release adapter build": { branch: "line" },
  "release candidate create": { branch: "line" },
  "line create": { "from-commit": "from-snapshot" },
  "workflow ready": { "commit-message": "snapshot-message" },
  "change create": { "base-branch": "base-line", "fork-commit": "fork-snapshot" },
  "worktree status": { commit: "snapshot", branch: "line" },
  "worktree restore": { commit: "snapshot", branch: "line" },
  "worktree sync": { branch: "line" },
  "tag create": { commit: "snapshot" },
});
const COMMANDS = Object.freeze({
  "init": {
    options: {"policy-profile":STRING,"repair-existing":BOOLEAN},
    positional: [],
    invoke: (runtime, root, values) => runtime.cliInit(root, {
      policyProfile: values["policy-profile"],
      repairExisting: values["repair-existing"],
    }),
  },
  "status": {
    resultCommand: "status",
    options: {}, positional: [],
    invoke: (runtime, root) => runtime.cliStatus(root, {}),
  },
  "pull": {
    resultCommand: "pull",
    options: { remote: STRING, line: STRING, merge: BOOLEAN, restore: BOOLEAN, force: BOOLEAN },
    positional: [],
    validate: (values) => {
      if (values.merge && !values.restore) throw new TerminalUsageError("--merge requires --restore");
      if (values.force && !values.restore) throw new TerminalUsageError("--force requires --restore");
      if (values.force && values.merge) throw new TerminalUsageError("--force conflicts with --merge");
    },
    invoke: (runtime, root, values) => runtime.cliPull(root, {
      remote_name: values.remote, branch_name: values.line,
      merge: values.merge, restore: values.restore, force: values.force
    }),
  },
  "push": {
    resultCommand: "push",
    options: { remote: STRING, line: STRING }, positional: [],
    invoke: (runtime, root, values) => runtime.cliPush(root, { remote_name: values.remote, branch_name: values.line }),
  },
  "diff": {
    resultCommand: "diff",
    options: { stat: BOOLEAN, "name-only": BOOLEAN },
    positional: ["PATH"], optionalPositionals: 1, variadic: true,
    invoke: (runtime, root, _values, paths) => runtime.cliDiff(root, { paths }),
  },
  "blame": {
    resultCommand: "blame",
    options: {
      line: STRING, start: STRING, end: STRING, snapshot: STRING,
      "via-parent": STRING, patchset: STRING, remote: STRING, "plan-id": STRING, "plan-ref": STRING,
    },
    positional: ["PATH"],
    validate: (values) => {
      if (values.line !== undefined && (values.start !== undefined || values.end !== undefined)) {
        throw new TerminalUsageError("--line conflicts with --start and --end");
      }
      if ((values.start === undefined) !== (values.end === undefined)) {
        throw new TerminalUsageError("--start and --end require each other");
      }
      if (["snapshot", "patchset", "plan-id", "plan-ref"].filter((name) => values[name] !== undefined).length > 1) {
        throw new TerminalUsageError("--commit, --patchset, --plan-id and --plan-ref conflict");
      }
      if (values["via-parent"] !== undefined && values.snapshot === undefined) {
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
      commit_id: values.snapshot, via_parent_commit_id: values["via-parent"],
      patchset_id: values.patchset, remote_name: values.remote,
      plan_id: values["plan-id"], plan_ref: values["plan-ref"]
    }),
  },
  "config show": {
    options: {},
    positional: [],
    invoke: (runtime, root) => runtime.cliConfigShow(root),
  },
  "config set": {
    options: {"agent-teams":STRING,"plan-language":STRING,"plan-style":STRING,"sprint":STRING,"default-author-mode":STRING,"default-model":STRING,"task-review":STRING,"task-worktree-alias-root":STRING,"task-worktree-main-seed-ram-max-bytes":STRING,"id-namespace-prefix":STRING,"user-name":STRING,"user-email":STRING,"post-finish-hooks":STRING},
    positional: [],
    validate: (values) => {
      for (const [name, choices] of Object.entries(CONFIG_ENUMS)) {
        validateChoice(values[name], `--${name}`, choices);
      }
    },
    invoke: (runtime, root, values, _positionals, context) => {
      context.request = Object.fromEntries(Object.entries(CONFIG_FIELDS)
        .filter(([name]) => values[name] !== undefined)
        .map(([name, field]) => [field, name === "task-worktree-main-seed-ram-max-bytes"
          ? signed64(values[name], `--${name}`) : values[name]]));
      return runtime.cliConfigSet(root, context.request);
    },
  },
  "config unset": {
    options: {},
    positional: ["KEY"],
    validate: (_values, [key]) => validateChoice(key, "KEY", CONFIG_UNSET_KEYS),
    invoke: (runtime, root, _values, [key]) => runtime.cliConfigUnset(root, key),
  },
  "remote add": {
    options: {"default":BOOLEAN},
    positional: ["NAME","URL"],
    invoke: (runtime, root, values, [name, url]) => runtime.cliRemoteAdd(root, {
      name, url, make_default: values.default ?? false,
    }),
  },
  "remote recover-head": {
    options: {"remote":STRING,"jobs":STRING,"apply":BOOLEAN},
    positional: [],
    invoke: (runtime, root, values) => runtime.cliRemoteRecoverHead(root, {
      remoteName: values.remote, jobs: parseRemoteRecoveryJobs(values.jobs ?? "8"), apply: values.apply ?? false,
    }),
  },
  "remote list": {
    options: {},
    positional: [],
    invoke: (runtime, root) => runtime.cliRemoteList(root),
  },
  "release adapter check": {
    hidden: true,
    hiddenParent: "release",
    options: {"version":STRING,"line":STRING,"target":STRING},
    positional: [],
    validate: (values) => requireOption(values, "version"),
    invoke: (runtime, root, values) => runtime.cliReleaseAdapterCheck(root, values.version, {
      lineName: values.line ?? "main", target: values.target,
    }),
  },
  "release adapter build": {
    hidden: true,
    hiddenParent: "release",
    options: {"version":STRING,"line":STRING,"target":STRING},
    positional: [],
    validate: (values) => requireOption(values, "version"),
    invoke: (runtime, root, values) => runtime.cliReleaseAdapterBuild(root, values.version, {
      lineName: values.line ?? "main", target: values.target,
    }),
  },
  "release candidate create": {
    options: {"version":STRING,"line":STRING,"profile":STRING,"channel":STRING,"public-source-root":STRING},
    positional: [],
    validate: (values) => { requireOption(values, "version"); validateChoice(values.channel, "--channel", ["rc", "stable"]); },
    invoke: (runtime, root, values) => runtime.cliReleaseCandidateCreate(root, values.version, {
      lineName: values.line ?? "main", profile: values.profile, channel: values.channel,
      publicSourceRoot: values["public-source-root"],
    }),
  },
  "release check": {
    options: {"receipts":STRING,"public-source-root":STRING,"tests-command":STRING,"skip-tests-reason":STRING},
    positional: ["RELEASE_ID"],
    invoke: (runtime, root, values, [releaseId]) => runtime.cliReleaseCheck(root, releaseId, {
      receipts: values.receipts, publicSourceRoot: values["public-source-root"],
      testsCommand: values["tests-command"], skipTestsReason: values["skip-tests-reason"],
    }),
  },
  "release build": {
    options: {"receipts":STRING,"public-source-root":STRING,"native-matrix-dir":STRING,"native-command-dir":STRING},
    positional: ["RELEASE_ID"],
    invoke: (runtime, root, values, [releaseId]) => runtime.cliReleaseBuild(root, releaseId, {
      receipts: values.receipts, publicSourceRoot: values["public-source-root"],
      nativeMatrixDir: values["native-matrix-dir"], nativeCommandDir: values["native-command-dir"],
    }),
  },
  "release native-source": {
    options: {"target":STRING,"source-dir":STRING,"runner":STRING,"runner-image":STRING,"rust-toolchain":STRING,"rustc-path":STRING},
    positional: ["RELEASE_ID"],
    validate: (values) => {
      for (const name of ["target", "source-dir", "runner", "runner-image", "rust-toolchain", "rustc-path"]) requireOption(values, name);
    },
    invoke: (runtime, root, values, [releaseId]) => runtime.cliReleaseNativeSource(root, {
      releaseId, target: values.target, sourceDir: values["source-dir"], runner: values.runner,
      runnerImage: values["runner-image"], rustToolchain: values["rust-toolchain"], rustcPath: values["rustc-path"],
    }),
  },
  "release native-bundle": {
    options: {"native-matrix-dir":STRING},
    positional: ["RELEASE_ID"],
    validate: (values) => requireOption(values, "native-matrix-dir"),
    invoke: (runtime, root, values, [releaseId]) => runtime.cliReleaseNativeBundle(root, releaseId, values["native-matrix-dir"]),
  },
  "release package": {
    options: {"channel":STRING,"public-source-root":STRING},
    positional: ["RELEASE_ID"],
    validate: (values) => {
      requireOption(values, "channel"); validateChoice(values.channel, "--channel", ["homebrew", "apt", "winget", "pypi", "npm"]);
    },
    invoke: (runtime, root, values, [releaseId]) => runtime.cliReleasePackage(root, releaseId, values.channel, values["public-source-root"]),
  },
  "release formula": {
    options: {"name":STRING,"python-formula":STRING},
    positional: ["RELEASE_ID"],
    validate: (values) => requireOption(values, "name"),
    invoke: (runtime, root, values, [releaseId]) => runtime.cliReleaseFormula(root, releaseId, values.name, values["python-formula"]),
  },
  "release show": {
    options: {"remote":STRING,"public-source-root":STRING},
    positional: ["RELEASE_ID"],
    invoke: (runtime, root, values, [releaseId]) => runtime.cliReleaseShow(root, releaseId, {
      remoteName: values.remote, publicSourceRoot: values["public-source-root"],
    }),
  },
  "release publish": {
    options: {"remote":STRING},
    positional: ["RELEASE_ID"],
    invoke: (runtime, root, values, [releaseId]) => runtime.cliReleasePublish(root, releaseId, values.remote),
  },
  "release promote": {
    options: {"channel":STRING,"public-source-root":STRING},
    positional: ["RELEASE_ID"],
    validate: (values) => { requireOption(values, "channel"); validateChoice(values.channel, "--channel", ["rc", "stable"]); },
    invoke: (runtime, root, values, [releaseId]) => runtime.cliReleasePromote(root, releaseId, values.channel, values["public-source-root"]),
  },
  "external status": {
    resultCommand: "external.status",
    options: {}, positional: [],
    invoke: (runtime, root) => runtime.cliExternalStatus(root, {}),
  },
  "external doctor": {
    options: {"fail-on-blocking":BOOLEAN},
    positional: [],
    invoke: (runtime, root, values) => runtime.cliExternalDoctor(root, values["fail-on-blocking"] ?? false),
  },
  "external update": {
    resultCommand: "external.update",
    options: { to: STRING, latest: BOOLEAN, locked: BOOLEAN, validate: BOOLEAN, "no-recursive": BOOLEAN },
    positional: ["NAME"], optionalPositionals: 1,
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
    options: {},
    positional: ["NAME","PATH"],
    invoke: (runtime, root, _values, [name, path]) => runtime.cliExternalLink(root, name, path),
  },
  "external unlink": {
    resultCommand: "external.unlink",
    options: {}, positional: ["NAME"],
    invoke: (runtime, root, _values, [name]) => runtime.cliExternalUnlink(root, { name }),
  },
  "team contacts": {
    options: {},
    positional: [],
    invoke: (runtime, root) => runtime.cliTeamContacts(root),
  },
  "team session ensure": {
    options: {"agent":STRING,"role":STRING},
    positional: [],
    validate: (values) => requireOption(values, "agent"),
    invoke: (runtime, root, values, _positionals, context) => {
      context.agent = unsigned32(values.agent, "--agent");
      return runtime.cliTeamSessionEnsure(root, context.agent, unsigned32(values.role, "--role"));
    },
  },
  "team session acknowledge": {
    options: {"activation":STRING},
    positional: [],
    validate: (values) => requireOption(values, "activation"),
    invoke: (runtime, root, values) => runtime.cliTeamSessionAcknowledge(root, values.activation),
  },
  "binary-db upgrade-u64-seconds": {
    hidden: true,
    options: {"repo-root":STRING,"generation-root":STRING,"source-time-width":STRING,"activate":BOOLEAN},
    positional: [],
    validate: (values) => { requireOption(values, "generation-root"); requireOption(values, "source-time-width"); },
    invoke: (runtime, _root, values) => runtime.cliBinaryDbUpgradeU64Seconds(values["repo-root"] ?? ".",
      values["generation-root"], values["source-time-width"], values.activate ?? false),
  },
  "binary-db agent-pool50": {
    hidden: true,
    hiddenParent: "binary-db",
    options: {"repo-root":STRING,"generation-root":STRING,"activate":BOOLEAN},
    positional: [],
    validate: (values) => requireOption(values, "generation-root"),
    invoke: (runtime, _root, values) => runtime.cliBinaryDbAgentPool50(values["repo-root"] ?? ".", values["generation-root"], values.activate ?? false),
  },
  "repo show": {
    options: {"remote":STRING},
    positional: [],
    invoke: (runtime, root, values) => runtime.cliRepoShow(root, values.remote),
  },
  "repo jobs": {
    options: {"remote":STRING,"worker-job-index":STRING,"state":STRING,"limit":STRING},
    positional: [],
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
    options: {"remote":STRING},
    positional: [],
    invoke: (runtime, root, values) => runtime.cliRepoCiCapabilities(root, values.remote),
  },
  "repo retire": {
    options: {"remote":STRING,"abort":BOOLEAN},
    positional: [],
    invoke: (runtime, root, values) => runtime.cliRepoRetire(root, values.remote, values.abort),
  },
  "repo restore": {
    options: {"remote":STRING},
    positional: [],
    invoke: (runtime, root, values) => runtime.cliRepoRestore(root, values.remote),
  },
  "auth whoami": {
    hidden: true,
    options: {"remote":STRING,"repo":STRING},
    positional: [],
    invoke: (runtime, root, values) => runtime.cliAuthWhoami(root, {
      remoteName: values.remote, repoName: values.repo,
    }),
  },
  "auth bindings": {
    hidden: true,
    options: {"remote":STRING,"repo":STRING},
    positional: [],
    invoke: (runtime, root, values) => runtime.cliAuthBindings(root, {
      remoteName: values.remote, repoName: values.repo,
    }),
  },
  "auth grant": {
    hidden: true,
    options: {"remote":STRING,"repo":STRING,"actor":STRING,"role":{"type":"string","multiple":true}},
    positional: [],
    validate: (values) => requireOption(values, "actor"),
    invoke: (runtime, root, values) => runtime.cliAuthGrant(root, values.actor, values.role ?? [], {
      remoteName: values.remote, repoName: values.repo,
    }),
  },
  "queue summary": {
    resultCommand: "queue.summary",
    options: { remote: STRING }, positional: [],
    invoke: (runtime, root, values) => runtime.cliQueueSummary(root, { remote_name: values.remote }),
  },
  "doctor memory-root": {
    options: {},
    positional: [],
    invoke: (runtime, root) => runtime.cliDoctorMemoryRoot(root),
  },
  "doctor runtime-root": {
    options: {},
    positional: [],
    invoke: (runtime, root) => runtime.cliDoctorRuntimeRoot(root),
  },
  "doctor plan-authority": {
    options: {},
    positional: [],
    invoke: (runtime, root) => runtime.cliDoctorPlanAuthority(root),
  },
  "git migrate": {
    options: {"staging-root":STRING,"apply":BOOLEAN},
    positional: [],
    validate: (values) => requireOption(values, "staging-root"),
    invoke: (runtime, root, values) => runtime.cliGitMigrate(root, values["staging-root"], values.apply ?? false),
  },
  "git recover": {
    options: {"apply":BOOLEAN},
    positional: [],
    invoke: (runtime, root, values) => runtime.cliGitRecover(root, values.apply ?? false),
  },
  "git import": {
    options: {"all-branches-and-tags":BOOLEAN,"dry-run":BOOLEAN},
    positional: ["SOURCE"],
    invoke: (runtime, root, values, [source]) => runtime.cliGitImport(root, source, {
      allBranchesAndTags: values["all-branches-and-tags"], dryRun: values["dry-run"],
    }),
  },
  "git export": {
    options: {"generation":STRING,"git-object":STRING,"dry-run":BOOLEAN},
    positional: ["TARGET"],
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
    options: {"generation":STRING,"git-object":STRING,"target":STRING},
    positional: [],
    validate: (values) => {
      requireOption(values, "generation"); requireOption(values, "git-object"); requireOption(values, "target");
    },
    invoke: (runtime, root, values) => runtime.cliGitRestore(root, values.generation, values["git-object"], values.target),
  },
  "git mirror": {
    options: {"direction":STRING,"dry-run":BOOLEAN},
    positional: ["ENDPOINT"],
    validate: (values) => {
      requireOption(values, "direction");
      validateChoice(values.direction, "--direction", ["inbound", "outbound", "bidirectional"]);
    },
    invoke: (runtime, root, values, [endpoint]) => runtime.cliGitMirror(root, endpoint, values.direction, values["dry-run"] ?? false),
  },
  "current-source-cache contract": {
    hidden: true,
    options: {"namespace-root":STRING,"core-repo-root":STRING,"ext-suffix":STRING,"rustflags":STRING,"worker-id":STRING,"core-source-fingerprint":STRING,"server-source-fingerprint":STRING},
    positional: [],
    validate: function requireSourceCacheOptions(values) {
  for (const name of ["namespace-root", "core-repo-root", "ext-suffix"]) requireOption(values, name);
},
    invoke: (runtime, _root, values) => runtime.cliCurrentSourceCacheContract(sourceCacheRequest(values)),
  },
  "current-source-cache mark-building": {
    hidden: true,
    options: {"namespace-root":STRING,"core-repo-root":STRING,"ext-suffix":STRING,"rustflags":STRING,"worker-id":STRING,"core-source-fingerprint":STRING,"server-source-fingerprint":STRING,"source-mtime-ns":STRING,"extra-json":STRING},
    positional: [],
    validate: (values) => { requireSourceCacheOptions(values); requireOption(values, "source-mtime-ns"); },
    invoke: (runtime, _root, values) => runtime.cliCurrentSourceCacheMarkBuilding(
      sourceCacheRequest(values), nativeSize(values["source-mtime-ns"], "--source-mtime-ns"), values["extra-json"] ?? "{}"),
  },
  "current-source-cache activate": {
    hidden: true,
    options: {"namespace-root":STRING,"core-repo-root":STRING,"ext-suffix":STRING,"rustflags":STRING,"worker-id":STRING,"core-source-fingerprint":STRING,"server-source-fingerprint":STRING,"source-mtime-ns":STRING,"extra-json":STRING,"register-lease":BOOLEAN,"owner-pid":STRING},
    positional: [],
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
    options: {"lease-path":STRING,"namespace-root":STRING,"remove-unleased-ready":BOOLEAN},
    positional: [],
    validate: (values) => { requireOption(values, "lease-path"); requireOption(values, "namespace-root"); },
    invoke: (runtime, _root, values) => runtime.cliCurrentSourceCacheReleaseLease(
      values["lease-path"], values["namespace-root"], values["remove-unleased-ready"] ?? false),
  },
  "current-source-cache prune": {
    hidden: true,
    options: {"namespace-root":STRING,"now":STRING,"idle-ttl-seconds":STRING,"build-stale-seconds":STRING,"max-bytes":STRING,"remove-unleased-ready":BOOLEAN},
    positional: [],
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
    options: {"namespace-root":STRING,"core-repo-root":STRING,"ext-suffix":STRING,"rustflags":STRING,"worker-id":STRING,"core-source-fingerprint":STRING,"server-source-fingerprint":STRING,"repo-root":STRING,"canonical-repo-root":STRING,"core-source-mtime-ns":STRING},
    positional: [],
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
    options: {"metadata-path":STRING,"extension-path":STRING,"source-mtime-ns":STRING,"source-fingerprint":STRING},
    positional: [],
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
    options: {"metadata-path":STRING,"binary-path":STRING,"metadata-fingerprint-key":STRING,"metadata-source-mtime-key":STRING,"metadata-mtime-key":STRING,"metadata-sha-key":STRING,"source-mtime-ns":STRING,"source-fingerprint":STRING},
    positional: [],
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
    options: {},
    positional: ["REPO_ROOT"],
    invoke: (runtime, _root, _values, [repoRoot]) => runtime.cliCurrentSourceCacheCoreFingerprint(repoRoot),
  },
  "current-source-cache server-fingerprint": {
    hidden: true,
    options: {},
    positional: ["REPO_ROOT"],
    invoke: (runtime, _root, _values, [repoRoot]) => runtime.cliCurrentSourceCacheServerFingerprint(repoRoot),
  },
  "current-source-cache core-mtime": {
    hidden: true,
    options: {},
    positional: ["REPO_ROOT"],
    invoke: (runtime, _root, _values, [repoRoot]) => runtime.cliCurrentSourceCacheCoreMtime(repoRoot),
  },
  "current-source-cache server-mtime": {
    hidden: true,
    options: {},
    positional: ["REPO_ROOT"],
    invoke: (runtime, _root, _values, [repoRoot]) => runtime.cliCurrentSourceCacheServerMtime(repoRoot),
  },
  "gc stats": {
    options: {},
    positional: [],
    invoke: (runtime, root) => runtime.cliGcStats(root),
  },
  "gc validate": {
    options: {},
    positional: [],
    invoke: (runtime, root) => runtime.cliGcValidate(root),
  },
  "gc prune": {
    options: {"apply":BOOLEAN},
    positional: [],
    invoke: (runtime, root, values) => runtime.cliGcPrune(root, values.apply ?? false),
  },
  "line list": {
    resultCommand: "branch.list",
    options: { all: BOOLEAN, archived: BOOLEAN, remote: STRING }, positional: [],
    validate: (values) => {
      if (values.all && values.archived) throw new TerminalUsageError("--all conflicts with --archived");
    },
    invoke: (runtime, root, values) => runtime.cliBranchList(root, {
      all: values.all,
      archived: values.archived,
      remote_name: values.remote
    }),

  },
  "line create": {
    resultCommand: "branch.create",
    options: { "from-snapshot": STRING, switch: BOOLEAN }, positional: ["NAME"],
    invoke: (runtime, root, values, [name]) => runtime.cliBranchCreate(root, {
      name,
      from_commit_id: values['from-snapshot'],
      switch: values.switch
    }),
  },
  "line switch": {
    resultCommand: "branch.switch",
    options: { restore: BOOLEAN, force: BOOLEAN }, positional: ["NAME"],
    validate: (values) => {
      if (values.force && !values.restore) throw new TerminalUsageError("--force requires --restore");
    },
    invoke: (runtime, root, values, [name]) => runtime.cliBranchSwitch(root, {
      name,
      restore: values.restore,
      force: values.force
    }),
  },
  "line show": {
    resultCommand: "branch.show",
    options: { remote: STRING }, positional: ["NAME"], optionalPositionals: 1,
    invoke: (runtime, root, values, [name]) => runtime.cliBranchShow(root, {
      name,
      remote_name: values.remote
    }),
  },
  "line archive": {
    resultCommand: "branch.archive",
    options: { remote: STRING }, positional: ["NAME"],
    invoke: (runtime, root, values, [name]) => runtime.cliBranchArchive(root, {
      name,
      remote_name: values.remote
    }),
  },
  "line rename": {
    resultCommand: "branch.rename",
    options: { remote: STRING }, positional: ["OLD", "NEW"],
    invoke: (runtime, root, values, [old_name, new_name]) => runtime.cliBranchRename(root, {
      old_name,
      new_name,
      remote_name: values.remote
    }),
  },
  "line delete": {
    resultCommand: "branch.delete",
    options: { remote: STRING, yes: BOOLEAN }, positional: ["NAME"],
    validate: (values) => {
      if (!values.yes) throw new TerminalUsageError("--yes is required");
    },
    invoke: (runtime, root, values, [name]) => runtime.cliBranchDelete(root, {
      name,
      remote_name: values.remote,
      apply: values.yes ?? false
    }),
  },
  "line merge": {
    resultCommand: "branch.merge",
    options: { message: STRING, continue: BOOLEAN, abort: BOOLEAN },
    positional: ["SOURCE"], optionalPositionals: 1,
    invoke: (runtime, root, values, [source]) => runtime.cliBranchMerge(root, {
      source,
      message: values.message,
      continue_merge: values.continue,
      abort_merge: values.abort
    }),
  },
  "line cleanup": {
    resultCommand: "branch.cleanup",
    options: {
      "idle-for": STRING, kind: STRING, limit: STRING, "include-protected": BOOLEAN,
      all: BOOLEAN, yes: BOOLEAN,
    },
    positional: [],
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
    options: {"local":BOOLEAN,"remote":STRING,"all":BOOLEAN},
    positional: [],
    invoke: (runtime, root, values) => runtime.cliPlanList(root, scope(values)),
  },
  "plan show": {
    options: {"local":BOOLEAN,"remote":STRING,"revision":STRING},
    positional: ["PLAN"],
    invoke: (runtime, root, values, [planId]) => runtime.cliPlanShow(root, planId, planQuery(values)),
  },
  "plan revisions": {
    options: {"local":BOOLEAN,"remote":STRING,"all":BOOLEAN},
    positional: ["PLAN"],
    invoke: (runtime, root, values, [planId]) => runtime.cliPlanRevisions(root, planId, scope(values)),
  },
  "plan items": {
    options: {"local":BOOLEAN,"remote":STRING,"revision":STRING},
    positional: ["PLAN"],
    invoke: (runtime, root, values, [planId]) => runtime.cliPlanItems(root, planId, planQuery(values)),
  },
  "plan inspect": {
    options: {"local":BOOLEAN,"remote":STRING,"revision":STRING},
    positional: ["PLAN"],
    invoke: (runtime, root, values, [planId]) => runtime.cliPlanInspect(root, planId, planQuery(values)),
  },
  "plan candidates": {
    options: {"local":BOOLEAN,"remote":STRING,"all":BOOLEAN,"contains":STRING},
    positional: [],
    invoke: (runtime, root, values) => runtime.cliPlanCandidates(root, {
      ...scope(values), includeAll: values.all, contains: values.contains,
    }),
  },
  "plan sync": {
    options: {"local":BOOLEAN,"remote":STRING,"plan-ref":STRING,"prune":BOOLEAN,"reconcile":BOOLEAN},
    positional: ["TARGET"],
    invoke: (runtime, root, values, [target]) => runtime.cliPlanSync(root, target, {
      ...scope(values), planRef: values["plan-ref"], prune: values.prune, reconcile: values.reconcile,
    }),
  },
  "workflow ready": {
    resultCommand: "workflow.ready",
    options: {
      apply: BOOLEAN, remote: STRING, "expected-identity": STRING,
      "snapshot-message": STRING, summary: STRING, tests: STRING, lint: STRING,
      security: STRING, license: STRING, "author-mode": STRING, model: STRING,
      "run-ci-once": BOOLEAN,
    },
    positional: ["TASK_ID"],
    validate: (values) => {
      requireApply(values, [
        "snapshot-message", "summary", "tests", "lint", "security", "license",
        "author-mode", "model", "run-ci-once",
      ], "workflow ready");
      validateChoice(values["author-mode"], "--author-mode", AUTHOR_MODES);
    },
    invoke: (runtime, root, values, [task_id]) => runtime.cliWorkflowReady(root, {
      task_id, apply: values.apply, remote_name: values.remote,
      expected_identity_path: values["expected-identity"],
      commit_message: values["snapshot-message"], summary: values.summary,
      tests: values.tests, lint: values.lint, security: values.security,
      license: values.license, author_mode: values["author-mode"], model: values.model,
      run_ci_once: values["run-ci-once"],
    }),
  },
  "workflow finish": {
    resultCommand: "workflow.finish",
    options: {
      apply: BOOLEAN, remote: STRING, "expected-identity": STRING,
      reviewer: STRING, "review-message": STRING,
    },
    positional: ["TASK_ID"],
    validate: (values) => requireApply(values, ["reviewer", "review-message"]),
    invoke: (runtime, root, values, [task_id]) => runtime.cliWorkflowFinish(root, {
      task_id, apply: values.apply, remote_name: values.remote,
      expected_identity_path: values["expected-identity"],
      reviewer: values.reviewer, review_message: values["review-message"],
    }),
  },
  "workflow reconcile": {
    options: {"remote":STRING,"task":STRING,"dry-run":BOOLEAN,"apply":BOOLEAN,"safe-only":BOOLEAN,"scheduled":BOOLEAN,"limit":STRING},
    positional: [],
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
    options: {},
    positional: ["TOPIC"],
    optionalPositionals: 1,
    invoke: (runtime, root, _values, [topic]) => runtime.cliWorkflowGuide(root, topic),
  },
  "task list": {
    resultCommand: "task.list",
    options: { ...SCOPE, all: BOOLEAN }, positional: [],
    invoke: (runtime, root, values) => runtime.cliTaskList(root, {
      ...cliTaskScope(values), all: values.all,
    }),
  },
  "task start": {
    resultCommand: "task.start",
    options: { ...TASK_START_OPTIONS, from: STRING }, positional: [],
    invoke: (runtime, root, values) => runtime.cliTaskStart(root, taskRequest(values, false)),
  },
  "task quick": {
    resultCommand: "task.quick",
    options: TASK_START_OPTIONS, positional: [],
    invoke: (runtime, root, values) => runtime.cliTaskQuick(root, taskRequest(values, true)),
  },
  "task audit": {
    resultCommand: "task.audit",
    options: SCOPE, positional: ["TASK_ID"],
    invoke: (runtime, root, values, [task_id]) => runtime.cliTaskAudit(root, { task_id, ...cliTaskScope(values) }),
  },
  "task abandon": {
    resultCommand: "task.abandon",
    options: SCOPE, positional: ["TASK_ID"],
    invoke: (runtime, root, values, [task_id]) => runtime.cliTaskAbandon(root, { task_id, ...cliTaskScope(values) }),
  },
  "task finish": {
    resultCommand: "task.finish",
    options: { ...SCOPE, message: STRING, "sync-plan-markdown": BOOLEAN },
    positional: ["TASK_ID"],
    invoke: (runtime, root, values, [task_id]) => runtime.cliTaskFinish(root, {
      task_id, ...cliTaskScope(values), message: values.message, sync_plan_markdown: values["sync-plan-markdown"],
    }),
  },
  "task show": {
    resultCommand: "task.show",
    options: SCOPE, positional: ["TASK_ID"],
    invoke: (runtime, root, values, [task_id]) => runtime.cliTaskShow(root, { task_id, ...cliTaskScope(values) }),
  },
  "change create": {
    resultCommand: "change.create",
    options: { ...SCOPE, title: STRING, "base-line": STRING, "fork-snapshot": STRING },
    positional: ["TASK_ID"],
    validate: (values) => requireOption(values, "title"),
    invoke: (runtime, root, values, [task_id]) => runtime.cliChangeCreate(root, {
      task_id, title: values.title, base_branch: values["base-line"],
      fork_commit_id: values["fork-snapshot"], ...cliTaskScope(values)
    }),
  },
  "change list": {
    resultCommand: "change.list",
    options: { ...SCOPE, all: BOOLEAN }, positional: [],
    invoke: (runtime, root, values) => runtime.cliChangeList(root, { all: values.all, ...cliTaskScope(values) }),
  },
  "change show": {
    resultCommand: "change.show",
    options: SCOPE, positional: ["TASK_ID[/C-##]"],
    invoke: (runtime, root, values, [reference]) => runtime.cliChangeShow(root, { reference, ...cliTaskScope(values) }),
  },
  "change revert": {
    resultCommand: "change.revert",
    options: { ...SCOPE, force: BOOLEAN, "dry-run": BOOLEAN }, positional: ["TASK_ID"],
    invoke: (runtime, root, values, [reference]) => runtime.cliChangeRevert(root, {
      reference, ...cliTaskScope(values), force: values.force, dry_run: values["dry-run"]
    }),
  },
  "change replay": {
    resultCommand: "change.replay",
    options: { ...SCOPE, onto: STRING, force: BOOLEAN, "dry-run": BOOLEAN }, positional: ["TASK_ID"],
    invoke: (runtime, root, values, [reference]) => runtime.cliChangeReplay(root, {
      reference, onto_branch: values.onto, ...cliTaskScope(values),
      force: values.force, dry_run: values["dry-run"]
    }),
  },
  "change close": {
    resultCommand: "change.close",
    options: SCOPE, positional: ["TASK_ID"],
    invoke: (runtime, root, values, [reference]) => runtime.cliChangeClose(root, { reference, ...cliTaskScope(values) }),
  },
  "change publish": {
    resultCommand: "change.publish",
    options: { remote: STRING }, positional: ["TASK_ID"],
    invoke: (runtime, root, values, [reference]) => runtime.cliChangePublish(root, { reference, remote_name: values.remote }),
  },
  "patchset publish": {
    resultCommand: "patchset.publish",
    options: { remote: STRING, summary: STRING, "author-mode": STRING }, positional: ["TASK_ID"],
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
    options: { remote: STRING }, positional: ["TASK_ID"],
    invoke: (runtime, root, values, [reference]) => runtime.cliPatchsetList(root, { reference, remote_name: values.remote }),
  },
  "patchset show": {
    resultCommand: "patchset.show",
    options: { remote: STRING }, positional: ["PATCHSET_ID"],
    invoke: (runtime, root, values, [patchset_id]) => runtime.cliPatchsetShow(root, { patchset_id, remote_name: values.remote }),
  },
  "patchset select": {
    resultCommand: "patchset.select",
    options: { remote: STRING }, positional: ["PATCHSET_ID"],
    invoke: (runtime, root, values, [patchset_id]) => runtime.cliPatchsetSelect(root, { patchset_id, remote_name: values.remote }),
  },
  "patchset ci-status": {
    resultCommand: "patchset.ci-status",
    options: { remote: STRING }, positional: ["PATCHSET_ID"],
    invoke: (runtime, root, values, [patchset_id]) => runtime.cliPatchsetCiStatus(root, { patchset_id, remote_name: values.remote }),
  },
  "patchset rerun-ci": {
    resultCommand: "patchset.rerun-ci",
    options: { remote: STRING }, positional: ["PATCHSET_ID"],
    invoke: (runtime, root, values, [patchset_id]) => runtime.cliPatchsetRerunCi(root, { patchset_id, remote_name: values.remote }),
  },
  "worktree status": {
    resultCommand: "worktree.status",
    options: { snapshot: STRING, line: STRING, verbose: BOOLEAN },
    positional: ["NAME"], optionalPositionals: 1,
    invoke: (runtime, root, values, [name]) => runtime.cliWorktreeStatus(root, { name, commit_id: values.snapshot, branch_name: values.line }),
  },
  "worktree show": {
    resultCommand: "worktree.show",
    options: {}, positional: ["NAME"], optionalPositionals: 1,
    invoke: (runtime, root, _values, [name]) => runtime.cliWorktreeShow(root, { name }),
  },
  "worktree path": {
    resultCommand: "worktree.path",
    options: { shell: BOOLEAN }, positional: ["NAME"], optionalPositionals: 1,
    invoke: (runtime, root, _values, [name]) => runtime.cliWorktreePath(root, { name }),
  },
  "worktree restore": {
    resultCommand: "worktree.restore",
    options: { snapshot: STRING, line: STRING, path: { ...STRING, multiple: true }, force: BOOLEAN, "dry-run": BOOLEAN },
    positional: ["NAME"], optionalPositionals: 1,
    invoke: (runtime, root, values, [name]) => runtime.cliWorktreeRestore(root, {
      name, commit_id: values.snapshot, branch_name: values.line, paths: values.path ?? [],
      force: values.force, dry_run: values["dry-run"]
    }),
  },
  "worktree list": {
    resultCommand: "worktree.list",
    options: { refresh: BOOLEAN }, positional: [],
    invoke: (runtime, root, values) => runtime.cliWorktreeList(root, { refresh: values.refresh }),
  },
  "worktree doctor": {
    resultCommand: "worktree.doctor",
    options: { refresh: BOOLEAN }, positional: [],
    invoke: (runtime, root, values) => runtime.cliWorktreeDoctor(root, { refresh: values.refresh }),
  },
  "worktree cleanup-candidates": {
    resultCommand: "worktree.cleanup-candidates",
    options: { "older-than": STRING, policy: STRING, "allow-manual-only": BOOLEAN, "include-protected": BOOLEAN },
    positional: [],
    invoke: (runtime, root, values) => runtime.cliWorktreeCleanupCandidates(root, {
      older_than: values["older-than"], cleanup_policy: values.policy,
      include_protected: values["include-protected"], allow_manual_only: values["allow-manual-only"]
    }),
  },
  "worktree cleanup": {
    resultCommand: "worktree.cleanup",
    options: { "older-than": STRING, policy: STRING, "allow-manual-only": BOOLEAN, limit: STRING, "dry-run": BOOLEAN, yes: BOOLEAN },
    positional: [],
    invoke: (runtime, root, values) => runtime.cliWorktreeCleanup(root, {
      older_than: values["older-than"], cleanup_policy: values.policy,
      allow_manual_only: values["allow-manual-only"], limit: nativeSize(values.limit, "--limit"),
      dry_run: values["dry-run"], apply: values.yes
    }),
  },
  "worktree prune-stale": {
    resultCommand: "worktree.prune-stale",
    options: { "dry-run": BOOLEAN, yes: BOOLEAN }, positional: [],
    invoke: (runtime, root, values) => runtime.cliWorktreePruneStale(root, { dry_run: values["dry-run"], apply: values.yes }),
  },
  "worktree sync": {
    resultCommand: "worktree.sync",
    options: { all: BOOLEAN, line: STRING, force: BOOLEAN, "dry-run": BOOLEAN },
    positional: ["NAME"], optionalPositionals: 1,
    invoke: (runtime, root, values, [name]) => runtime.cliWorktreeSync(root, {
      name, branch_name: values.line, all_worktrees: values.all,
      force: values.force, dry_run: values["dry-run"]
    }),
  },
  "worktree recreate": {
    resultCommand: "worktree.recreate",
    options: { "dry-run": BOOLEAN }, positional: ["NAME"], optionalPositionals: 1,
    invoke: (runtime, root, values, [name]) => runtime.cliWorktreeRecreate(root, { name, dry_run: values["dry-run"] }),
  },
  "worktree recover-task": {
    resultCommand: "worktree.recover-task",
    options: { change: STRING, remote: STRING, "dry-run": BOOLEAN }, positional: ["TASK_ID"],
    invoke: (runtime, root, values, [task_id]) => runtime.cliWorktreeRecoverTask(root, {
      task_id, change_ref: values.change, remote_name: values.remote, dry_run: values["dry-run"]
    }),
  },
  "worktree restore-owned-head": {
    resultCommand: "worktree.restore-owned-head",
    options: { "dry-run": BOOLEAN }, positional: ["NAME"], optionalPositionals: 1,
    invoke: (runtime, root, values, [name]) => runtime.cliWorktreeRestoreOwnedHead(root, { name, dry_run: values["dry-run"] }),
  },
  "worktree rebase": {
    resultCommand: "worktree.rebase",
    options: { onto: STRING, continue: BOOLEAN, abort: BOOLEAN, "dry-run": BOOLEAN },
    positional: ["NAME"], optionalPositionals: 1,
    invoke: (runtime, root, values, [name]) => runtime.cliWorktreeRebase(root, {
      name, onto_branch: values.onto, continue_rebase: values.continue,
      abort_rebase: values.abort, dry_run: values["dry-run"]
    }),
  },
  "worktree remove": {
    resultCommand: "worktree.remove",
    options: { "all-stale": BOOLEAN, "delete-path": BOOLEAN, force: BOOLEAN, "dry-run": BOOLEAN, yes: BOOLEAN },
    positional: ["NAME"], optionalPositionals: 1, variadic: true,
    invoke: (runtime, root, values, names) => runtime.cliWorktreeRemove(root, {
      names, all_stale: values["all-stale"], delete_path: values["delete-path"],
      force: values.force, dry_run: values["dry-run"], apply: values.yes
    }),
  },
  "review show": {
    options: {"remote":STRING},
    positional: ["TASK_ID"],
    invoke: (runtime, root, values, [reference]) => runtime.cliReviewShow(root, reference, values.remote),
  },
  "review team request": {
    options: {"patchset":STRING,"note":STRING,"remote":STRING,"group":{"type":"string","multiple":true}},
    positional: ["TASK_ID"],
    validate: (values) => requireOption(values, "group"),
    invoke: (runtime, root, values, [reference]) => runtime.cliReviewTeamRequest(root, reference, values.group, {
      patchsetId: values.patchset, note: values.note, remoteName: values.remote,
    }),
  },
  "review team approve": {
    options: {"patchset":STRING,"reviewer":STRING,"message":STRING,"remote":STRING},
    positional: ["TASK_ID"],
    invoke: (runtime, root, values, [reference]) => runtime.cliReviewTeamApprove(root, reference, reviewTeamOptions(runtime, values)),
  },
  "review team request-changes": {
    options: {"patchset":STRING,"reviewer":STRING,"message":STRING,"remote":STRING},
    positional: ["TASK_ID"],
    invoke: (runtime, root, values, [reference]) => runtime.cliReviewTeamRequestChanges(root, reference, reviewTeamOptions(runtime, values)),
  },
  "review team comment": {
    options: {"patchset":STRING,"reviewer":STRING,"message":STRING,"remote":STRING},
    positional: ["TASK_ID"],
    invoke: (runtime, root, values, [reference]) => runtime.cliReviewTeamComment(root, reference, reviewTeamOptions(runtime, values)),
  },
  "review team defer": {
    options: {"patchset":STRING,"reviewer":STRING,"message":STRING,"remote":STRING},
    positional: ["TASK_ID"],
    invoke: (runtime, root, values, [reference]) => runtime.cliReviewTeamDefer(root, reference, reviewTeamOptions(runtime, values)),
  },
  "review task approve": {
    options: {"patchset":STRING,"message":STRING,"remote":STRING},
    positional: ["TASK_ID"],
    validate: (values) => { requireOption(values, "patchset"); requireOption(values, "message"); },
    invoke: (runtime, root, values, [reference]) => runtime.cliReviewTaskApprove(root, reference,
      values.patchset, values.message, values.remote),
  },
  "review task request-changes": {
    options: {"patchset":STRING,"message":STRING,"remote":STRING},
    positional: ["TASK_ID"],
    invoke: (runtime, root, values, [reference]) => runtime.cliReviewTaskRequestChanges(root, reference, reviewTaskOptions(runtime, values)),
  },
  "review task comment": {
    options: {"patchset":STRING,"message":STRING,"remote":STRING},
    positional: ["TASK_ID"],
    invoke: (runtime, root, values, [reference]) => runtime.cliReviewTaskComment(root, reference, reviewTaskOptions(runtime, values)),
  },
  "review task defer": {
    options: {"patchset":STRING,"message":STRING,"remote":STRING},
    positional: ["TASK_ID"],
    invoke: (runtime, root, values, [reference]) => runtime.cliReviewTaskDefer(root, reference, reviewTaskOptions(runtime, values)),
  },
  "review code submit": {
    options: {"patchset":STRING,"message":STRING,"reviewer":STRING,"remote":STRING},
    positional: ["TASK_ID"],
    validate: (values) => { requireOption(values, "patchset"); requireOption(values, "message"); },
    invoke: (runtime, root, values, [reference]) => runtime.cliReviewCodeSubmit(root, reference,
      values.patchset, values.message, {
        reviewer: values.reviewer, remoteName: values.remote,
      }),
  },
  "review code template": {
    options: {"style":STRING},
    positional: [],
    validate: (values) => validateChoice(values.style, "--style", ["inline", "numbered"]),
    invoke: (runtime, root, values) => runtime.cliReviewCodeTemplate(root, { style: values.style }),
  },
  "attest put": {
    options: {"tests":STRING,"lint":STRING,"security":STRING,"license":STRING,"author-mode":STRING,"model":STRING,"remote":STRING},
    positional: ["PATCHSET_ID"],
    invoke: (runtime, root, values, [reference]) => runtime.cliAttestPut(root, {
      patchsetId: reference,
      tests: values.tests, lint: values.lint, security: values.security, license: values.license,
      authorMode: values["author-mode"], model: values.model, remoteName: values.remote,
    }),
  },
  "attest show": {
    options: {"remote":STRING},
    positional: ["PATCHSET_ID"],
    invoke: (runtime, root, values, [reference]) => runtime.cliAttestShow(root, reference, {
      remoteName: values.remote,
    }),
  },
  "policy eval": {
    options: {"remote":STRING},
    positional: ["PATCHSET_ID"],
    invoke: (runtime, root, values, [reference]) => runtime.cliPolicyEval(root, reference, {
      remoteName: values.remote,
    }),
  },
  "policy show": {
    options: {"remote":STRING},
    positional: ["PATCHSET_ID"],
    invoke: (runtime, root, values, [reference]) => runtime.cliPolicyShow(root, reference, {
      remoteName: values.remote,
    }),
  },
  "policy waive": {
    options: {"rule":STRING,"reason":STRING,"expires-at":STRING,"remote":STRING},
    positional: ["PATCHSET_ID"],
    validate: (values) => { requireOption(values, "rule"); requireOption(values, "reason"); },
    invoke: (runtime, root, values, [reference]) => runtime.cliPolicyWaive(root,
      reference, values.rule, values.reason, {
        expiresAt: values["expires-at"], remoteName: values.remote,
      }),
  },
  "tag create": {
    resultCommand: "tag.create",
    options: { snapshot: STRING, message: STRING }, positional: ["NAME"],
    validate: (values) => requireOption(values, "message"),
    invoke: (runtime, root, values, [name]) => runtime.cliTagCreate(root, { name, commit_id: values.snapshot, message: values.message }),
  },
  "tag list": {
    resultCommand: "tag.list",
    options: {}, positional: [],
    invoke: (runtime, root) => runtime.cliTagList(root, {}),
  },
  "tag show": {
    resultCommand: "tag.show",
    options: {}, positional: ["NAME"],
    invoke: (runtime, root, _values, [name]) => runtime.cliTagShow(root, { name }),
  },
  "tag delete": {
    resultCommand: "tag.delete",
    options: {}, positional: ["NAME"],
    invoke: (runtime, root, _values, [name]) => runtime.cliTagDelete(root, { name }),
  },
  "stash save": {
    resultCommand: "stash.save",
    options: { message: STRING, "keep-workspace": BOOLEAN }, positional: [],
    invoke: (runtime, root, values) => runtime.cliStashSave(root, { message: values.message, keep_workspace: values["keep-workspace"] }),
  },
  "stash list": {
    resultCommand: "stash.list",
    options: {}, positional: [],
    invoke: (runtime, root) => runtime.cliStashList(root, {}),
  },
  "stash show": {
    resultCommand: "stash.show",
    options: {}, positional: ["STASH_ID"],
    invoke: (runtime, root, _values, [stash_id]) => runtime.cliStashShow(root, { stash_id }),
  },
  "stash apply": {
    resultCommand: "stash.apply",
    options: { force: BOOLEAN }, positional: ["STASH_ID"],
    invoke: (runtime, root, values, [stash_id]) => runtime.cliStashApply(root, { stash_id, force: values.force }),
  },
  "stash pop": {
    resultCommand: "stash.pop",
    options: { force: BOOLEAN }, positional: ["STASH_ID"],
    invoke: (runtime, root, values, [stash_id]) => runtime.cliStashPop(root, { stash_id, force: values.force }),
  },
  "stash drop": {
    resultCommand: "stash.drop",
    options: {}, positional: ["STASH_ID"],
    invoke: (runtime, root, _values, [stash_id]) => runtime.cliStashDrop(root, { stash_id }),
  },
  "snapshot list": {
    resultCommand: "commit.list",
    options: { all: BOOLEAN }, positional: [],
    invoke: (runtime, root, values) => runtime.cliCommitList(root, {
      all: values.all
    }),

  },
  "snapshot diff": {
    resultCommand: "commit.diff",
    options: { "max-bytes": STRING },
    positional: ["OLD_SNAPSHOT_OR_TAG", "NEW_SNAPSHOT_OR_TAG"],
    invoke: (runtime, root, values, [old_commit_id, new_commit_id]) => runtime.cliCommitDiff(root, {
      old_commit_id,
      new_commit_id,
      max_bytes: positiveNativeSize(values['max-bytes'], '--max-bytes')
    }),
  },
  "snapshot revert": {
    resultCommand: "commit.revert",
    options: { force: BOOLEAN, "dry-run": BOOLEAN }, positional: ["SNAPSHOT_OR_TAG"],
    invoke: (runtime, root, values, [commit_id]) => runtime.cliCommitRevert(root, {
      commit_id,
      force: values.force,
      dry_run: values['dry-run']
    }),
  },
  "snapshot replay": {
    resultCommand: "commit.replay",
    options: { onto: STRING, force: BOOLEAN, "dry-run": BOOLEAN }, positional: ["SNAPSHOT_OR_TAG"],
    invoke: (runtime, root, values, [commit_id]) => runtime.cliCommitReplay(root, {
      commit_id,
      onto_branch: values.onto,
      force: values.force,
      dry_run: values['dry-run']
    }),
  },
  "snapshot restore-lines": {
    resultCommand: "commit.restore-lines",
    options: { line: STRING, start: STRING, end: STRING, yes: BOOLEAN },
    positional: ["SNAPSHOT_ID", "PATH"],
    invoke: (runtime, root, values, [commit_id, path]) => runtime.cliCommitRestoreLines(root, {
      commit_id,
      path,
      line: positiveNativeSize(values.line, '--line'),
      start_line: positiveNativeSize(values.start, '--start'),
      end_line: positiveNativeSize(values.end, '--end'),
      apply: values.yes
    }),
  },
  "snapshot ancestry": {
    resultCommand: "commit.ancestry",
    options: {
      ancestors: BOOLEAN, descendants: BOOLEAN, "first-parent": BOOLEAN,
      "max-depth": STRING, limit: STRING, all: BOOLEAN,
    },
    positional: ["SNAPSHOT_OR_TAG"],
    invoke: (runtime, root, values, [commit_id]) => runtime.cliCommitAncestry(root, {
      commit_id,
      descendants: values.descendants,
      first_parent: values['first-parent'],
      max_depth: positiveNativeSize(values['max-depth'], '--max-depth'),
      limit: positiveNativeSize(values.limit, '--limit')
    }),
  },
  "snapshot is-ancestor": {
    resultCommand: "commit.is-ancestor",
    options: {}, positional: ["OLDER_SNAPSHOT_OR_TAG", "NEWER_SNAPSHOT_OR_TAG"],
    invoke: (runtime, root, _values, [older_commit_id, newer_commit_id]) => runtime.cliCommitIsAncestor(root, {
      older_commit_id,
      newer_commit_id
    }),

  },
  "snapshot merge-base": {
    resultCommand: "commit.merge-base",
    options: { all: BOOLEAN }, positional: ["LEFT_SNAPSHOT_OR_TAG", "RIGHT_SNAPSHOT_OR_TAG"],
    invoke: (runtime, root, values, [left_commit_id, right_commit_id]) => runtime.cliCommitMergeBase(root, {
      left_commit_id,
      right_commit_id,
      all: values.all
    }),

  },
  "snapshot show": {
    resultCommand: "commit.show",
    options: { files: BOOLEAN }, positional: ["SNAPSHOT_OR_TAG"],
    invoke: (runtime, root, values, [commit_id]) => runtime.cliCommitShow(root, {
      commit_id,
      files: values.files
    }),

  },
  "snapshot create": CAPTURE,
  "commit": CAPTURE,
  "current-source-cache run-cli": {"options":{},"positional":[],"variadic":true},
});

// Frozen scalar syntax belongs to the frontend; values never dispatch a Rust command.
const SCALAR_ARGUMENTS = Object.freeze({
  "binary-db upgrade-u64-seconds": {"repo-root":{"kind":"path","label":"--repo-root <REPO_ROOT>"},"generation-root":{"kind":"path","label":"--generation-root <GENERATION_ROOT>"}},
  "binary-db agent-pool50": {"repo-root":{"kind":"path","label":"--repo-root <REPO_ROOT>"},"generation-root":{"kind":"path","label":"--generation-root <GENERATION_ROOT>"}},
  "line cleanup": {"limit":{"kind":"usize","label":"--limit <LIMIT>"}},
  "git migrate": {"staging-root":{"kind":"path","label":"--staging-root <PATH>"}},
  "git restore": {"target":{"kind":"path","label":"--target <TARGET>"}},
  "git mirror": {"direction":{"kind":"choice","label":"--direction <DIRECTION>","choices":["inbound","outbound","bidirectional"]}},
  "blame": {"line":{"kind":"line","label":"--line <LINE>"},"start":{"kind":"line","label":"--start <START_LINE>"},"end":{"kind":"line","label":"--end <END_LINE>"},"patchset":{"kind":"patchset","label":"--patchset <PATCHSET_ID>"}},
  "remote recover-head": {"jobs":{"kind":"jobs","label":"--jobs <JOBS>"}},
  "current-source-cache contract": {"namespace-root":{"kind":"path","label":"--namespace-root <NAMESPACE_ROOT>"},"core-repo-root":{"kind":"path","label":"--core-repo-root <CORE_REPO_ROOT>"}},
  "current-source-cache mark-building": {"namespace-root":{"kind":"path","label":"--namespace-root <NAMESPACE_ROOT>"},"core-repo-root":{"kind":"path","label":"--core-repo-root <CORE_REPO_ROOT>"},"source-mtime-ns":{"kind":"u64","label":"--source-mtime-ns <SOURCE_MTIME_NS>"}},
  "current-source-cache activate": {"namespace-root":{"kind":"path","label":"--namespace-root <NAMESPACE_ROOT>"},"core-repo-root":{"kind":"path","label":"--core-repo-root <CORE_REPO_ROOT>"},"source-mtime-ns":{"kind":"u64","label":"--source-mtime-ns <SOURCE_MTIME_NS>"},"owner-pid":{"kind":"u32","label":"--owner-pid <OWNER_PID>"}},
  "current-source-cache release-lease": {"lease-path":{"kind":"path","label":"--lease-path <LEASE_PATH>"},"namespace-root":{"kind":"path","label":"--namespace-root <NAMESPACE_ROOT>"}},
  "current-source-cache prune": {"namespace-root":{"kind":"path","label":"--namespace-root <NAMESPACE_ROOT>"},"now":{"kind":"f64","label":"--now <NOW>"},"idle-ttl-seconds":{"kind":"u64","label":"--idle-ttl-seconds <IDLE_TTL_SECONDS>"},"build-stale-seconds":{"kind":"u64","label":"--build-stale-seconds <BUILD_STALE_SECONDS>"},"max-bytes":{"kind":"u64","label":"--max-bytes <MAX_BYTES>"}},
  "current-source-cache seed-canonical": {"namespace-root":{"kind":"path","label":"--namespace-root <NAMESPACE_ROOT>"},"core-repo-root":{"kind":"path","label":"--core-repo-root <CORE_REPO_ROOT>"},"repo-root":{"kind":"path","label":"--repo-root <REPO_ROOT>"},"canonical-repo-root":{"kind":"path","label":"--canonical-repo-root <CANONICAL_REPO_ROOT>"},"core-source-mtime-ns":{"kind":"u64","label":"--core-source-mtime-ns <CORE_SOURCE_MTIME_NS>"}},
  "current-source-cache extension-fresh": {"metadata-path":{"kind":"path","label":"--metadata-path <METADATA_PATH>"},"extension-path":{"kind":"path","label":"--extension-path <EXTENSION_PATH>"},"source-mtime-ns":{"kind":"u64","label":"--source-mtime-ns <SOURCE_MTIME_NS>"}},
  "current-source-cache binary-fresh": {"metadata-path":{"kind":"path","label":"--metadata-path <METADATA_PATH>"},"binary-path":{"kind":"path","label":"--binary-path <BINARY_PATH>"},"source-mtime-ns":{"kind":"u64","label":"--source-mtime-ns <SOURCE_MTIME_NS>"}},
  "current-source-cache core-fingerprint": {"#0":{"kind":"path","label":"<REPO_ROOT>"}},
  "current-source-cache server-fingerprint": {"#0":{"kind":"path","label":"<REPO_ROOT>"}},
  "current-source-cache core-mtime": {"#0":{"kind":"path","label":"<REPO_ROOT>"}},
  "current-source-cache server-mtime": {"#0":{"kind":"path","label":"<REPO_ROOT>"}},
  "release candidate create": {"channel":{"kind":"choice","label":"--channel <CHANNEL>","choices":["rc","stable"]},"public-source-root":{"kind":"path","label":"--public-source-root <DIR>"}},
  "release check": {"receipts":{"kind":"path","label":"--receipts <DIR>"},"public-source-root":{"kind":"path","label":"--public-source-root <DIR>"}},
  "release build": {"receipts":{"kind":"path","label":"--receipts <DIR>"},"public-source-root":{"kind":"path","label":"--public-source-root <DIR>"},"native-matrix-dir":{"kind":"path","label":"--native-matrix-dir <DIR>"},"native-command-dir":{"kind":"path","label":"--native-command-dir <DIR>"}},
  "release native-source": {"source-dir":{"kind":"path","label":"--source-dir <DIR>"},"rustc-path":{"kind":"path","label":"--rustc-path <PATH>"}},
  "release native-bundle": {"native-matrix-dir":{"kind":"path","label":"--native-matrix-dir <DIR>"}},
  "release package": {"channel":{"kind":"choice","label":"--channel <CHANNEL>","choices":["homebrew","apt","winget","pypi","npm"]},"public-source-root":{"kind":"path","label":"--public-source-root <DIR>"}},
  "release show": {"public-source-root":{"kind":"path","label":"--public-source-root <DIR>"}},
  "release promote": {"channel":{"kind":"choice","label":"--channel <CHANNEL>","choices":["rc","stable"]},"public-source-root":{"kind":"path","label":"--public-source-root <DIR>"}},
  "repo jobs": {"worker-job-index":{"kind":"u32","label":"--worker-job-index <INDEX>"},"state":{"kind":"choice","label":"--state <STATE>","choices":["queued","running","succeeded","failed"]},"limit":{"kind":"jobLimit","label":"--limit <COUNT>"}},
  "config set": {"agent-teams":{"kind":"choice","label":"--agent-teams <AGENT_TEAMS>","choices":["enabled","disabled"]},"plan-style":{"kind":"choice","label":"--plan-style <PLAN_STYLE>","choices":["concise","detailed"]},"sprint":{"kind":"choice","label":"--sprint <SPRINT>","choices":["on","off"]},"default-author-mode":{"kind":"choice","label":"--default-author-mode <DEFAULT_AUTHOR_MODE>","choices":["human_only","human_with_ai_assist","ai_with_human_review","ai_only_experimental"]},"task-review":{"kind":"choice","label":"--task-review <TASK_REVIEW>","choices":["required","automatic"]},"task-worktree-main-seed-ram-max-bytes":{"kind":"i64","label":"--task-worktree-main-seed-ram-max-bytes <TASK_WORKTREE_MAIN_SEED_RAM_MAX_BYTES>"}},
  "config unset": {"#0":{"kind":"choice","label":"<KEY>","choices":["plan-language","plan-style","default-author-mode","default-model","task-review","task-worktree-alias-root","task-worktree-main-seed-ram-max-bytes","id-namespace-prefix","user-name","user-email","post-finish-hooks"]}},
  "team session ensure": {"agent":{"kind":"u32","label":"--agent <AGENT>"},"role":{"kind":"u32","label":"--role <ROLE>"}},
  "plan sync": {"#0":{"kind":"path","label":"<TARGET>"}},
  "task start": {"edit-root":{"kind":"path","label":"--edit-root <ABSOLUTE_PATH>"}},
  "task quick": {"edit-root":{"kind":"path","label":"--edit-root <ABSOLUTE_PATH>"}},
  "snapshot create": {"#0":{"kind":"authoring","label":"<TASK_ID>"}},
  "snapshot diff": {"max-bytes":{"kind":"positive","label":"--max-bytes <BYTES>"}},
  "snapshot restore-lines": {"line":{"kind":"line","label":"--line <LINE>"},"start":{"kind":"line","label":"--start <START_LINE>"},"end":{"kind":"line","label":"--end <END_LINE>"}},
  "snapshot ancestry": {"max-depth":{"kind":"positive","label":"--max-depth <DEPTH>"},"limit":{"kind":"positive","label":"--limit <COUNT>"}},
  "commit": {"#0":{"kind":"authoring","label":"<TASK_ID>"}},
  "patchset publish": {"#0":{"kind":"work","label":"<TASK_ID>"},"author-mode":{"kind":"choice","label":"--author-mode <MODE>","choices":["human_only","human_with_ai_assist","ai_with_human_review","ai_only_experimental"]}},
  "patchset list": {"#0":{"kind":"work","label":"<TASK_ID>"}},
  "patchset show": {"#0":{"kind":"patchset","label":"<PATCHSET_ID>"}},
  "patchset select": {"#0":{"kind":"patchset","label":"<PATCHSET_ID>"}},
  "patchset ci-status": {"#0":{"kind":"patchset","label":"<PATCHSET_ID>"}},
  "patchset rerun-ci": {"#0":{"kind":"patchset","label":"<PATCHSET_ID>"}},
  "review team request": {"patchset":{"kind":"patchset","label":"--patchset <PATCHSET_ID>"}},
  "review team approve": {"patchset":{"kind":"patchset","label":"--patchset <PATCHSET_ID>"}},
  "review team request-changes": {"patchset":{"kind":"patchset","label":"--patchset <PATCHSET_ID>"}},
  "review team comment": {"patchset":{"kind":"patchset","label":"--patchset <PATCHSET_ID>"}},
  "review team defer": {"patchset":{"kind":"patchset","label":"--patchset <PATCHSET_ID>"}},
  "review task approve": {"patchset":{"kind":"review","label":"--patchset <PATCHSET_ID>"}},
  "review task request-changes": {"patchset":{"kind":"review","label":"--patchset <PATCHSET_ID>"}},
  "review task comment": {"patchset":{"kind":"review","label":"--patchset <PATCHSET_ID>"}},
  "review task defer": {"patchset":{"kind":"review","label":"--patchset <PATCHSET_ID>"}},
  "review code submit": {"patchset":{"kind":"patchset","label":"--patchset <PATCHSET_ID>"}},
  "review code template": {"style":{"kind":"choice","label":"--style <STYLE>","choices":["inline","numbered"]}},
  "attest put": {"#0":{"kind":"patchset","label":"<PATCHSET_ID>"}},
  "attest show": {"#0":{"kind":"patchset","label":"<PATCHSET_ID>"}},
  "policy eval": {"#0":{"kind":"patchset","label":"<PATCHSET_ID>"}},
  "policy show": {"#0":{"kind":"patchset","label":"<PATCHSET_ID>"}},
  "policy waive": {"#0":{"kind":"patchset","label":"<PATCHSET_ID>"}},
  "worktree cleanup": {"limit":{"kind":"usize","label":"--limit <COUNT>"}},
  "workflow reconcile": {"limit":{"kind":"usize","label":"--limit <LIMIT>"}},
  "workflow ready": {"author-mode":{"kind":"choice","label":"--author-mode <AUTHOR_MODE>","choices":["human_only","human_with_ai_assist","ai_with_human_review","ai_only_experimental"]},"expected-identity":{"kind":"path","label":"--expected-identity <PATH>"}},
  "workflow finish": {"expected-identity":{"kind":"path","label":"--expected-identity <PATH>"}},
});

// Required arguments and relationships from the same frozen frontend grammar.
const COMMAND_SYNTAX = Object.freeze({
  "init": {"args":[{"key":"policy-profile","label":"--policy-profile <POLICY_PROFILE>"},{"key":"repair-existing","label":"--repair-existing"}],"groups":[{"key":"@InitArgs","members":["policy-profile","repair-existing"]}]},
  "binary-db upgrade-u64-seconds": {"args":[{"key":"repo-root","label":"--repo-root <REPO_ROOT>"},{"key":"generation-root","label":"--generation-root <GENERATION_ROOT>","required":true},{"key":"source-time-width","label":"--source-time-width <SOURCE_TIME_WIDTH>","required":true},{"key":"activate","label":"--activate"}],"groups":[{"key":"@BinaryDbUpgradeU64SecondsArgs","members":["repo-root","generation-root","source-time-width","activate"]}]},
  "binary-db agent-pool50": {"args":[{"key":"repo-root","label":"--repo-root <REPO_ROOT>"},{"key":"generation-root","label":"--generation-root <GENERATION_ROOT>","required":true},{"key":"activate","label":"--activate"}],"groups":[{"key":"@BinaryDbAgentPool50Args","members":["repo-root","generation-root","activate"]}]},
  "line list": {"args":[{"key":"all","label":"--all","conflicts":["archived"]},{"key":"archived","label":"--archived","conflicts":["all"]},{"key":"remote","label":"--remote <REMOTE>"}],"groups":[{"key":"@LineListArgs","members":["all","archived","remote"]}]},
  "line create": {"args":[{"key":"#0","label":"<NAME>","required":true},{"key":"from-snapshot","label":"--from-commit <FROM_COMMIT>"},{"key":"switch","label":"--switch"}],"groups":[{"key":"@LineCreateArgs","members":["#0","from-snapshot","switch"]}]},
  "line switch": {"args":[{"key":"#0","label":"<NAME>","required":true},{"key":"restore","label":"--restore"},{"key":"force","label":"--force","requires":["restore"]}],"groups":[{"key":"@LineSwitchArgs","members":["#0","restore","force"]}]},
  "line show": {"args":[{"key":"#0","label":"[NAME]"},{"key":"remote","label":"--remote <REMOTE>"}],"groups":[{"key":"@LineShowArgs","members":["#0","remote"]}]},
  "line archive": {"args":[{"key":"#0","label":"<NAME>","required":true},{"key":"remote","label":"--remote <REMOTE>"}],"groups":[{"key":"@LineArchiveArgs","members":["#0","remote"]}]},
  "line rename": {"args":[{"key":"#0","label":"<OLD>","required":true},{"key":"#1","label":"<NEW>","required":true},{"key":"remote","label":"--remote <REMOTE>"}],"groups":[{"key":"@LineRenameArgs","members":["#0","#1","remote"]}]},
  "line delete": {"args":[{"key":"#0","label":"<NAME>","required":true},{"key":"remote","label":"--remote <REMOTE>"},{"key":"yes","label":"--yes","required":true}],"groups":[{"key":"@LineDeleteArgs","members":["#0","remote","yes"]}]},
  "line merge": {"args":[{"key":"#0","label":"[SOURCE]","conflicts":["continue","abort"]},{"key":"message","label":"--message <MESSAGE>","conflicts":["abort"]},{"key":"continue","label":"--continue","conflicts":["#0","abort"]},{"key":"abort","label":"--abort","conflicts":["#0","message","continue"]}],"groups":[{"key":"@LineMergeArgs","members":["#0","message","continue","abort"]}]},
  "line cleanup": {"args":[{"key":"idle-for","label":"--idle-for <IDLE_FOR>"},{"key":"kind","label":"--kind <CLEANUP_KIND>"},{"key":"limit","label":"--limit <LIMIT>"},{"key":"include-protected","label":"--include-protected"},{"key":"all","label":"--all"},{"key":"yes","label":"--yes"}],"groups":[{"key":"@LineCleanupArgs","members":["idle-for","kind","limit","include-protected","all","yes"]}]},
  "git migrate": {"args":[{"key":"staging-root","label":"--staging-root <PATH>","required":true},{"key":"apply","label":"--apply"}],"groups":[{"key":"@GitMigrateArgs","members":["staging-root","apply"]}]},
  "git recover": {"args":[{"key":"apply","label":"--apply"}],"groups":[{"key":"@GitRecoverArgs","members":["apply"]}]},
  "git import": {"args":[{"key":"#0","label":"<SOURCE>","required":true},{"key":"all-branches-and-tags","label":"--all-branches-and-tags"},{"key":"dry-run","label":"--dry-run"}],"groups":[{"key":"@GitImportArgs","members":["#0","all-branches-and-tags","dry-run"]}]},
  "git export": {"args":[{"key":"#0","label":"<TARGET>","required":true},{"key":"generation","label":"--generation <GENERATION>"},{"key":"git-object","label":"--git-object <GIT_OBJECT>","requires":["generation"]},{"key":"dry-run","label":"--dry-run"}],"groups":[{"key":"@GitExportArgs","members":["#0","generation","git-object","dry-run"]}]},
  "git restore": {"args":[{"key":"generation","label":"--generation <GENERATION>","required":true},{"key":"git-object","label":"--git-object <GIT_OBJECT>","required":true},{"key":"target","label":"--target <TARGET>","required":true}],"groups":[{"key":"@GitRestoreArgs","members":["generation","git-object","target"]}]},
  "git mirror": {"args":[{"key":"#0","label":"<ENDPOINT>","required":true},{"key":"direction","label":"--direction <DIRECTION>","required":true},{"key":"dry-run","label":"--dry-run"}],"groups":[{"key":"@GitMirrorArgs","members":["#0","direction","dry-run"]}]},
  "blame": {"args":[{"key":"#0","label":"<PATH>","required":true},{"key":"line","label":"--line <LINE>","conflicts":["start","end"]},{"key":"start","label":"--start <START_LINE>","requires":["end"],"conflicts":["line"]},{"key":"end","label":"--end <END_LINE>","requires":["start"],"conflicts":["line"]},{"key":"snapshot","label":"--commit <COMMIT_ID>","conflicts":["patchset","plan-id","plan-ref"]},{"key":"via-parent","label":"--via-parent <VIA_PARENT_COMMIT_ID>","requires":["snapshot"]},{"key":"patchset","label":"--patchset <PATCHSET_ID>","conflicts":["snapshot","plan-id","plan-ref"]},{"key":"remote","label":"--remote <REMOTE_NAME>","requires":["patchset"]},{"key":"plan-id","label":"--plan-id <PLAN_ID>","conflicts":["plan-ref","snapshot","patchset"]},{"key":"plan-ref","label":"--plan-ref <PLAN_REF>","conflicts":["plan-id","snapshot","patchset"]}],"groups":[{"key":"@BlameArgs","members":["#0","line","start","end","snapshot","via-parent","patchset","remote","plan-id","plan-ref"]}]},
  "doctor memory-root": {"args":[],"groups":[{"key":"@DoctorMemoryRootArgs","members":[]}]},
  "doctor runtime-root": {"args":[],"groups":[{"key":"@DoctorRuntimeRootArgs","members":[]}]},
  "doctor plan-authority": {"args":[],"groups":[{"key":"@DoctorPlanAuthorityArgs","members":[]}]},
  "queue summary": {"args":[{"key":"remote","label":"--remote <REMOTE>"}],"groups":[{"key":"@QueueSummaryArgs","members":["remote"]}]},
  "remote add": {"args":[{"key":"#0","label":"<NAME>","required":true},{"key":"#1","label":"<URL>","required":true},{"key":"default","label":"--default"}],"groups":[{"key":"@RemoteAddArgs","members":["#0","#1","default"]}]},
  "remote list": {"args":[],"groups":[{"key":"@RemoteListArgs","members":[]}]},
  "remote recover-head": {"args":[{"key":"remote","label":"--remote <NAME>"},{"key":"jobs","label":"--jobs <JOBS>"},{"key":"apply","label":"--apply"}],"groups":[{"key":"@RemoteRecoverHeadArgs","members":["remote","jobs","apply"]}]},
  "current-source-cache contract": {"args":[{"key":"namespace-root","label":"--namespace-root <NAMESPACE_ROOT>","required":true},{"key":"core-repo-root","label":"--core-repo-root <CORE_REPO_ROOT>","required":true},{"key":"ext-suffix","label":"--ext-suffix <EXT_SUFFIX>","required":true},{"key":"rustflags","label":"--rustflags <RUSTFLAGS>"},{"key":"worker-id","label":"--worker-id <WORKER_ID>"},{"key":"core-source-fingerprint","label":"--core-source-fingerprint <CORE_SOURCE_FINGERPRINT>"},{"key":"server-source-fingerprint","label":"--server-source-fingerprint <SERVER_SOURCE_FINGERPRINT>"}],"groups":[{"key":"@CurrentSourceCacheContractArgs","members":[]},{"key":"@CurrentSourceCachePathArgs","members":["namespace-root","core-repo-root","ext-suffix","rustflags","worker-id","core-source-fingerprint","server-source-fingerprint"]}]},
  "current-source-cache mark-building": {"args":[{"key":"namespace-root","label":"--namespace-root <NAMESPACE_ROOT>","required":true},{"key":"core-repo-root","label":"--core-repo-root <CORE_REPO_ROOT>","required":true},{"key":"ext-suffix","label":"--ext-suffix <EXT_SUFFIX>","required":true},{"key":"rustflags","label":"--rustflags <RUSTFLAGS>"},{"key":"worker-id","label":"--worker-id <WORKER_ID>"},{"key":"core-source-fingerprint","label":"--core-source-fingerprint <CORE_SOURCE_FINGERPRINT>"},{"key":"server-source-fingerprint","label":"--server-source-fingerprint <SERVER_SOURCE_FINGERPRINT>"},{"key":"source-mtime-ns","label":"--source-mtime-ns <SOURCE_MTIME_NS>","required":true},{"key":"extra-json","label":"--extra-json <EXTRA_JSON>"}],"groups":[{"key":"@CurrentSourceCacheStateArgs","members":[]},{"key":"@CurrentSourceCachePathArgs","members":["namespace-root","core-repo-root","ext-suffix","rustflags","worker-id","core-source-fingerprint","server-source-fingerprint"]}]},
  "current-source-cache activate": {"args":[{"key":"namespace-root","label":"--namespace-root <NAMESPACE_ROOT>","required":true},{"key":"core-repo-root","label":"--core-repo-root <CORE_REPO_ROOT>","required":true},{"key":"ext-suffix","label":"--ext-suffix <EXT_SUFFIX>","required":true},{"key":"rustflags","label":"--rustflags <RUSTFLAGS>"},{"key":"worker-id","label":"--worker-id <WORKER_ID>"},{"key":"core-source-fingerprint","label":"--core-source-fingerprint <CORE_SOURCE_FINGERPRINT>"},{"key":"server-source-fingerprint","label":"--server-source-fingerprint <SERVER_SOURCE_FINGERPRINT>"},{"key":"source-mtime-ns","label":"--source-mtime-ns <SOURCE_MTIME_NS>","required":true},{"key":"extra-json","label":"--extra-json <EXTRA_JSON>"},{"key":"register-lease","label":"--register-lease"},{"key":"owner-pid","label":"--owner-pid <OWNER_PID>","requires":["register-lease"]}],"groups":[{"key":"@CurrentSourceCacheActivateArgs","members":[]},{"key":"@CurrentSourceCachePathArgs","members":["namespace-root","core-repo-root","ext-suffix","rustflags","worker-id","core-source-fingerprint","server-source-fingerprint"]}]},
  "current-source-cache release-lease": {"args":[{"key":"lease-path","label":"--lease-path <LEASE_PATH>","required":true},{"key":"namespace-root","label":"--namespace-root <NAMESPACE_ROOT>","required":true},{"key":"remove-unleased-ready","label":"--remove-unleased-ready"}],"groups":[{"key":"@CurrentSourceCacheReleaseLeaseArgs","members":["lease-path","namespace-root","remove-unleased-ready"]}]},
  "current-source-cache prune": {"args":[{"key":"namespace-root","label":"--namespace-root <NAMESPACE_ROOT>","required":true},{"key":"now","label":"--now <NOW>"},{"key":"idle-ttl-seconds","label":"--idle-ttl-seconds <IDLE_TTL_SECONDS>"},{"key":"build-stale-seconds","label":"--build-stale-seconds <BUILD_STALE_SECONDS>"},{"key":"max-bytes","label":"--max-bytes <MAX_BYTES>"},{"key":"remove-unleased-ready","label":"--remove-unleased-ready"}],"groups":[{"key":"@CurrentSourceCachePruneArgs","members":["namespace-root","now","idle-ttl-seconds","build-stale-seconds","max-bytes","remove-unleased-ready"]}]},
  "current-source-cache seed-canonical": {"args":[{"key":"namespace-root","label":"--namespace-root <NAMESPACE_ROOT>","required":true},{"key":"core-repo-root","label":"--core-repo-root <CORE_REPO_ROOT>","required":true},{"key":"ext-suffix","label":"--ext-suffix <EXT_SUFFIX>","required":true},{"key":"rustflags","label":"--rustflags <RUSTFLAGS>"},{"key":"worker-id","label":"--worker-id <WORKER_ID>"},{"key":"core-source-fingerprint","label":"--core-source-fingerprint <CORE_SOURCE_FINGERPRINT>"},{"key":"server-source-fingerprint","label":"--server-source-fingerprint <SERVER_SOURCE_FINGERPRINT>"},{"key":"repo-root","label":"--repo-root <REPO_ROOT>","required":true},{"key":"canonical-repo-root","label":"--canonical-repo-root <CANONICAL_REPO_ROOT>","required":true},{"key":"core-source-mtime-ns","label":"--core-source-mtime-ns <CORE_SOURCE_MTIME_NS>","required":true}],"groups":[{"key":"@CurrentSourceCacheSeedCanonicalArgs","members":[]},{"key":"@CurrentSourceCachePathArgs","members":["namespace-root","core-repo-root","ext-suffix","rustflags","worker-id","core-source-fingerprint","server-source-fingerprint"]}]},
  "current-source-cache extension-fresh": {"args":[{"key":"metadata-path","label":"--metadata-path <METADATA_PATH>","required":true},{"key":"extension-path","label":"--extension-path <EXTENSION_PATH>","required":true},{"key":"source-mtime-ns","label":"--source-mtime-ns <SOURCE_MTIME_NS>","required":true},{"key":"source-fingerprint","label":"--source-fingerprint <SOURCE_FINGERPRINT>","required":true}],"groups":[{"key":"@CurrentSourceExtensionFreshArgs","members":["metadata-path","extension-path","source-mtime-ns","source-fingerprint"]}]},
  "current-source-cache binary-fresh": {"args":[{"key":"metadata-path","label":"--metadata-path <METADATA_PATH>","required":true},{"key":"binary-path","label":"--binary-path <BINARY_PATH>","required":true},{"key":"metadata-fingerprint-key","label":"--metadata-fingerprint-key <METADATA_FINGERPRINT_KEY>","required":true},{"key":"metadata-source-mtime-key","label":"--metadata-source-mtime-key <METADATA_SOURCE_MTIME_KEY>","required":true},{"key":"metadata-mtime-key","label":"--metadata-mtime-key <METADATA_MTIME_KEY>","required":true},{"key":"metadata-sha-key","label":"--metadata-sha-key <METADATA_SHA_KEY>","required":true},{"key":"source-mtime-ns","label":"--source-mtime-ns <SOURCE_MTIME_NS>","required":true},{"key":"source-fingerprint","label":"--source-fingerprint <SOURCE_FINGERPRINT>","required":true}],"groups":[{"key":"@CurrentSourceBinaryFreshArgs","members":["metadata-path","binary-path","metadata-fingerprint-key","metadata-source-mtime-key","metadata-mtime-key","metadata-sha-key","source-mtime-ns","source-fingerprint"]}]},
  "current-source-cache core-fingerprint": {"args":[{"key":"#0","label":"<REPO_ROOT>","required":true}],"groups":[{"key":"@CurrentSourceFingerprintArgs","members":["#0"]}]},
  "current-source-cache server-fingerprint": {"args":[{"key":"#0","label":"<REPO_ROOT>","required":true}],"groups":[{"key":"@CurrentSourceFingerprintArgs","members":["#0"]}]},
  "current-source-cache core-mtime": {"args":[{"key":"#0","label":"<REPO_ROOT>","required":true}],"groups":[{"key":"@CurrentSourceFingerprintArgs","members":["#0"]}]},
  "current-source-cache server-mtime": {"args":[{"key":"#0","label":"<REPO_ROOT>","required":true}],"groups":[{"key":"@CurrentSourceFingerprintArgs","members":["#0"]}]},
  "release adapter check": {"args":[{"key":"version","label":"--version <VERSION>","required":true},{"key":"line","label":"--branch <BRANCH_NAME>"},{"key":"target","label":"--target <TARGET>"}],"groups":[{"key":"@ReleaseAdapterArgs","members":["version","line","target"]}]},
  "release adapter build": {"args":[{"key":"version","label":"--version <VERSION>","required":true},{"key":"line","label":"--branch <BRANCH_NAME>"},{"key":"target","label":"--target <TARGET>"}],"groups":[{"key":"@ReleaseAdapterArgs","members":["version","line","target"]}]},
  "release candidate create": {"args":[{"key":"version","label":"--version <VERSION>","required":true},{"key":"line","label":"--branch <BRANCH_NAME>"},{"key":"profile","label":"--profile <PROFILE>"},{"key":"channel","label":"--channel <CHANNEL>"},{"key":"public-source-root","label":"--public-source-root <DIR>","hidden":true}],"groups":[{"key":"@ReleaseCandidateCreateArgs","members":["version","line","profile","channel","public-source-root"]}]},
  "release check": {"args":[{"key":"#0","label":"<RELEASE_ID>","required":true},{"key":"receipts","label":"--receipts <DIR>"},{"key":"public-source-root","label":"--public-source-root <DIR>","hidden":true},{"key":"tests-command","label":"--tests-command <TESTS_COMMAND>"},{"key":"skip-tests-reason","label":"--skip-tests-reason <SKIP_TESTS_REASON>"}],"groups":[{"key":"@ReleaseCheckArgs","members":["#0","receipts","public-source-root","tests-command","skip-tests-reason"]}]},
  "release build": {"args":[{"key":"#0","label":"<RELEASE_ID>","required":true},{"key":"receipts","label":"--receipts <DIR>"},{"key":"public-source-root","label":"--public-source-root <DIR>","hidden":true},{"key":"native-matrix-dir","label":"--native-matrix-dir <DIR>"},{"key":"native-command-dir","label":"--native-command-dir <DIR>"}],"groups":[{"key":"@ReleaseBuildArgs","members":["#0","receipts","public-source-root","native-matrix-dir","native-command-dir"]}]},
  "release native-source": {"args":[{"key":"#0","label":"<RELEASE_ID>","required":true},{"key":"target","label":"--target <TARGET>","required":true},{"key":"source-dir","label":"--source-dir <DIR>","required":true},{"key":"runner","label":"--runner <RUNNER>","required":true},{"key":"runner-image","label":"--runner-image <RUNNER_IMAGE>","required":true},{"key":"rust-toolchain","label":"--rust-toolchain <RUST_TOOLCHAIN>","required":true},{"key":"rustc-path","label":"--rustc-path <PATH>","required":true}],"groups":[{"key":"@ReleaseNativeSourceArgs","members":["#0","target","source-dir","runner","runner-image","rust-toolchain","rustc-path"]}]},
  "release native-bundle": {"args":[{"key":"#0","label":"<RELEASE_ID>","required":true},{"key":"native-matrix-dir","label":"--native-matrix-dir <DIR>","required":true}],"groups":[{"key":"@ReleaseNativeBundleArgs","members":["#0","native-matrix-dir"]}]},
  "release package": {"args":[{"key":"#0","label":"<RELEASE_ID>","required":true},{"key":"channel","label":"--channel <CHANNEL>","required":true},{"key":"public-source-root","label":"--public-source-root <DIR>","hidden":true}],"groups":[{"key":"@ReleasePackageArgs","members":["#0","channel","public-source-root"]}]},
  "release formula": {"args":[{"key":"#0","label":"<RELEASE_ID>","required":true},{"key":"name","label":"--name <NAME>","required":true},{"key":"python-formula","label":"--python-formula <PYTHON_FORMULA>"}],"groups":[{"key":"@ReleaseFormulaArgs","members":["#0","name","python-formula"]}]},
  "release show": {"args":[{"key":"#0","label":"<RELEASE_ID>","required":true},{"key":"remote","label":"--remote <REMOTE>"},{"key":"public-source-root","label":"--public-source-root <DIR>","hidden":true}],"groups":[{"key":"@ReleaseShowArgs","members":["#0","remote","public-source-root"]}]},
  "release publish": {"args":[{"key":"#0","label":"<RELEASE_ID>","required":true},{"key":"remote","label":"--remote <REMOTE>"}],"groups":[{"key":"@ReleasePublishArgs","members":["#0","remote"]}]},
  "release promote": {"args":[{"key":"#0","label":"<RELEASE_ID>","required":true},{"key":"channel","label":"--channel <CHANNEL>","required":true},{"key":"public-source-root","label":"--public-source-root <DIR>","hidden":true}],"groups":[{"key":"@ReleasePromoteArgs","members":["#0","channel","public-source-root"]}]},
  "repo show": {"args":[{"key":"remote","label":"--remote <NAME>"}],"groups":[{"key":"@RemoteJsonArgs","members":["remote"]}]},
  "repo retire": {"args":[{"key":"remote","label":"--remote <NAME>"},{"key":"abort","label":"--abort"}],"groups":[{"key":"@RepoRetireArgs","members":["remote","abort"]}]},
  "repo restore": {"args":[{"key":"remote","label":"--remote <NAME>"}],"groups":[{"key":"@RemoteJsonArgs","members":["remote"]}]},
  "repo jobs": {"args":[{"key":"remote","label":"--remote <NAME>"},{"key":"worker-job-index","label":"--worker-job-index <INDEX>","conflicts":["state","limit"]},{"key":"state","label":"--state <STATE>","conflicts":["worker-job-index"]},{"key":"limit","label":"--limit <COUNT>","conflicts":["worker-job-index"]}],"groups":[{"key":"@RepoJobsArgs","members":["remote","worker-job-index","state","limit"]}]},
  "repo ci-capabilities": {"args":[{"key":"remote","label":"--remote <NAME>"}],"groups":[{"key":"@RemoteJsonArgs","members":["remote"]}]},
  "auth whoami": {"args":[{"key":"remote","label":"--remote <REMOTE>"},{"key":"repo","label":"--repo <REPO>"}],"groups":[{"key":"@AuthWhoamiArgs","members":["remote","repo"]}]},
  "auth grant": {"args":[{"key":"actor","label":"--actor <ACTOR>","required":true},{"key":"role","label":"--role <ROLE>"},{"key":"repo","label":"--repo <REPO>"},{"key":"remote","label":"--remote <REMOTE>"}],"groups":[{"key":"@AuthGrantArgs","members":["actor","role","repo","remote"]}]},
  "auth bindings": {"args":[{"key":"repo","label":"--repo <REPO>"},{"key":"remote","label":"--remote <REMOTE>"}],"groups":[{"key":"@AuthBindingsArgs","members":["repo","remote"]}]},
  "config show": {"args":[],"groups":[{"key":"@ConfigShowArgs","members":[]}]},
  "config set": {"args":[{"key":"agent-teams","label":"--agent-teams <AGENT_TEAMS>"},{"key":"plan-language","label":"--plan-language <PLAN_LANGUAGE>"},{"key":"plan-style","label":"--plan-style <PLAN_STYLE>"},{"key":"sprint","label":"--sprint <SPRINT>"},{"key":"default-author-mode","label":"--default-author-mode <DEFAULT_AUTHOR_MODE>"},{"key":"default-model","label":"--default-model <DEFAULT_MODEL>"},{"key":"task-review","label":"--task-review <TASK_REVIEW>"},{"key":"task-worktree-alias-root","label":"--task-worktree-alias-root <TASK_WORKTREE_ALIAS_ROOT>"},{"key":"task-worktree-main-seed-ram-max-bytes","label":"--task-worktree-main-seed-ram-max-bytes <TASK_WORKTREE_MAIN_SEED_RAM_MAX_BYTES>"},{"key":"id-namespace-prefix","label":"--id-namespace-prefix <ID_NAMESPACE_PREFIX>"},{"key":"user-name","label":"--user-name <USER_NAME>"},{"key":"user-email","label":"--user-email <USER_EMAIL>"},{"key":"post-finish-hooks","label":"--post-finish-hooks <JSON>"}],"groups":[{"key":"@ConfigSetArgs","members":["agent-teams","plan-language","plan-style","sprint","default-author-mode","default-model","task-review","task-worktree-alias-root","task-worktree-main-seed-ram-max-bytes","id-namespace-prefix","user-name","user-email","post-finish-hooks"]}]},
  "config unset": {"args":[{"key":"#0","label":"<KEY>","required":true}],"groups":[{"key":"@ConfigUnsetArgs","members":["#0"]}]},
  "team session acknowledge": {"args":[{"key":"activation","label":"--activation <ACTIVATION>","required":true}],"groups":[{"key":"@Acknowledge","members":["activation"]}]},
  "team session ensure": {"args":[{"key":"agent","label":"--agent <AGENT>","required":true},{"key":"role","label":"--role <ROLE>"}],"groups":[{"key":"@Ensure","members":["agent","role"]}]},
  "team contacts": {"args":[],"groups":[{"key":"@Contacts","members":[]}]},
  "external update": {"args":[{"key":"#0","label":"[NAME]","requires":["@target_selection"],"conflicts":["locked"]},{"key":"to","label":"--to <COMMIT>","requires":["#0"],"conflicts":["latest","locked"]},{"key":"latest","label":"--latest","requires":["#0"],"conflicts":["to","locked"]},{"key":"locked","label":"--locked","conflicts":["#0","to","latest"]},{"key":"validate","label":"--validate"},{"key":"no-recursive","label":"--no-recursive"}],"groups":[{"key":"@ExternalUpdateArgs","members":["#0","to","latest","locked","validate","no-recursive"]},{"key":"@target_selection","members":["to","latest"]}]},
  "external status": {"args":[],"groups":[{"key":"@ExternalStatusArgs","members":[]}]},
  "external doctor": {"args":[{"key":"fail-on-blocking","label":"--fail-on-blocking"}],"groups":[{"key":"@ExternalDoctorArgs","members":["fail-on-blocking"]}]},
  "external link": {"args":[{"key":"#0","label":"<NAME>","required":true},{"key":"#1","label":"<PATH>","required":true}],"groups":[{"key":"@ExternalLinkArgs","members":["#0","#1"]}]},
  "external unlink": {"args":[{"key":"#0","label":"<NAME>","required":true}],"groups":[{"key":"@ExternalUnlinkArgs","members":["#0"]}]},
  "status": {"args":[],"groups":[{"key":"@StatusArgs","members":[]}]},
  "diff": {"args":[{"key":"stat","label":"--stat","conflicts":["name-only"]},{"key":"name-only","label":"--name-only","conflicts":["stat"]},{"key":"#0","label":"[PATH]..."}],"groups":[{"key":"@DiffArgs","members":["stat","name-only","#0"]}]},
  "pull": {"args":[{"key":"remote","label":"--remote <REMOTE>"},{"key":"line","label":"--branch <BRANCH>"},{"key":"merge","label":"--merge","requires":["restore"]},{"key":"restore","label":"--restore"},{"key":"force","label":"--force","requires":["restore"],"conflicts":["merge"]}],"groups":[{"key":"@PullArgs","members":["remote","line","merge","restore","force"]}]},
  "push": {"args":[{"key":"remote","label":"--remote <REMOTE>"},{"key":"line","label":"--branch <BRANCH>"}],"groups":[{"key":"@PushArgs","members":["remote","line"]}]},
  "gc stats": {"args":[],"groups":[{"key":"@GcStatsArgs","members":[]}]},
  "gc validate": {"args":[],"groups":[{"key":"@GcValidateArgs","members":[]}]},
  "gc prune": {"args":[{"key":"apply","label":"--apply"}],"groups":[{"key":"@GcPruneArgs","members":["apply"]}]},
  "stash save": {"args":[{"key":"message","label":"--message <MESSAGE>"},{"key":"keep-workspace","label":"--keep-workspace"}],"groups":[{"key":"@StashSaveArgs","members":["message","keep-workspace"]}]},
  "stash list": {"args":[],"groups":[{"key":"@StashListArgs","members":[]}]},
  "stash show": {"args":[{"key":"#0","label":"<STASH_ID>","required":true}],"groups":[{"key":"@StashIdArgs","members":["#0"]}]},
  "stash apply": {"args":[{"key":"#0","label":"<STASH_ID>","required":true},{"key":"force","label":"--force"}],"groups":[{"key":"@StashRestoreArgs","members":["#0","force"]}]},
  "stash pop": {"args":[{"key":"#0","label":"<STASH_ID>","required":true},{"key":"force","label":"--force"}],"groups":[{"key":"@StashRestoreArgs","members":["#0","force"]}]},
  "stash drop": {"args":[{"key":"#0","label":"<STASH_ID>","required":true}],"groups":[{"key":"@StashIdArgs","members":["#0"]}]},
  "plan list": {"args":[{"key":"local","label":"--local","conflicts":["remote"]},{"key":"remote","label":"--remote <NAME>","conflicts":["local"]},{"key":"all","label":"--all","conflicts":[]}],"groups":[{"key":"@PlanListArgs","members":[]},{"key":"@QueryScopeArgs","members":["local","remote"]}]},
  "plan show": {"args":[{"key":"#0","label":"<PLAN>","required":true},{"key":"revision","label":"--revision <REVISION>"},{"key":"local","label":"--local","conflicts":["remote"]},{"key":"remote","label":"--remote <NAME>","conflicts":["local"]}],"groups":[{"key":"@ShowArgs","members":[]},{"key":"@QueryScopeArgs","members":["local","remote"]}]},
  "plan revisions": {"args":[{"key":"#0","label":"<PLAN>","required":true},{"key":"local","label":"--local","conflicts":["remote"]},{"key":"remote","label":"--remote <NAME>","conflicts":["local"]},{"key":"all","label":"--all","conflicts":[]}],"groups":[{"key":"@PlanIdArgs","members":[]},{"key":"@QueryScopeArgs","members":["local","remote"]}]},
  "plan items": {"args":[{"key":"#0","label":"<PLAN>","required":true},{"key":"revision","label":"--revision <REVISION>"},{"key":"local","label":"--local","conflicts":["remote"]},{"key":"remote","label":"--remote <NAME>","conflicts":["local"]}],"groups":[{"key":"@ShowArgs","members":[]},{"key":"@QueryScopeArgs","members":["local","remote"]}]},
  "plan candidates": {"args":[{"key":"local","label":"--local","conflicts":["remote"]},{"key":"remote","label":"--remote <NAME>","conflicts":["local"]},{"key":"all","label":"--all"},{"key":"contains","label":"--contains <TERMS>"}],"groups":[{"key":"@CandidatesArgs","members":["local","remote","all","contains"]}]},
  "plan inspect": {"args":[{"key":"#0","label":"<PLAN>","required":true},{"key":"revision","label":"--revision <REVISION>"},{"key":"local","label":"--local","conflicts":["remote"]},{"key":"remote","label":"--remote <NAME>","conflicts":["local"]}],"groups":[{"key":"@ShowArgs","members":[]},{"key":"@QueryScopeArgs","members":["local","remote"]}]},
  "plan sync": {"args":[{"key":"#0","label":"<TARGET>","required":true},{"key":"plan-ref","label":"--plan-ref <PLAN_REF>"},{"key":"prune","label":"--prune"},{"key":"local","label":"--local","conflicts":["remote"]},{"key":"remote","label":"--remote <NAME>","conflicts":["local"]},{"key":"reconcile","label":"--reconcile"}],"groups":[{"key":"@SyncArgs","members":["#0","plan-ref","prune","local","remote","reconcile"]}]},
  "task start": {"args":[{"key":"title","label":"--title <TITLE>","unless":["from"],"conflicts":["from"]},{"key":"intent","label":"--intent <INTENT>","required":true},{"key":"from","label":"--from <MARKDOWN_PATH#ITEM_REF>","conflicts":["title"]},{"key":"edit-root","label":"--edit-root <ABSOLUTE_PATH>"},{"key":"local","label":"--local","conflicts":["remote"]},{"key":"remote","label":"--remote <REMOTE>","conflicts":["local"]},{"key":"target-branch","label":"--target-branch <BRANCH>"}],"groups":[{"key":"@TaskStartArgs","members":["title","intent","from","edit-root","local","remote"]}]},
  "task quick": {"args":[{"key":"intent","label":"--intent <INTENT>","required":true},{"key":"title","label":"--title <TITLE>"},{"key":"edit-root","label":"--edit-root <ABSOLUTE_PATH>"},{"key":"local","label":"--local","conflicts":["remote"]},{"key":"remote","label":"--remote <REMOTE>","conflicts":["local"]},{"key":"target-branch","label":"--target-branch <BRANCH>"}],"groups":[{"key":"@TaskQuickArgs","members":["intent","title","edit-root","local","remote"]}]},
  "task list": {"args":[{"key":"local","label":"--local","conflicts":["remote"]},{"key":"remote","label":"--remote <REMOTE>","conflicts":["local"]},{"key":"all","label":"--all"}],"groups":[{"key":"@TaskListArgs","members":["local","remote","all"]}]},
  "task show": {"args":[{"key":"#0","label":"<TASK_ID>","required":true},{"key":"local","label":"--local","conflicts":["remote"]},{"key":"remote","label":"--remote <REMOTE>","conflicts":["local"]}],"groups":[{"key":"@TaskShowArgs","members":["#0","local","remote"]}]},
  "task audit": {"args":[{"key":"#0","label":"<TASK_ID>","required":true},{"key":"local","label":"--local","conflicts":["remote"]},{"key":"remote","label":"--remote <REMOTE>","conflicts":["local"]}],"groups":[{"key":"@TaskAuditArgs","members":["#0","local","remote"]}]},
  "task finish": {"args":[{"key":"#0","label":"<TASK_ID>","required":true},{"key":"message","label":"--message <MESSAGE>"},{"key":"sync-plan-markdown","label":"--sync-plan-markdown"},{"key":"local","label":"--local","conflicts":["remote"]},{"key":"remote","label":"--remote <REMOTE>","conflicts":["local"]}],"groups":[{"key":"@TaskFinishArgs","members":["#0","message","sync-plan-markdown","local","remote"]}]},
  "task abandon": {"args":[{"key":"#0","label":"<TASK_ID>","required":true},{"key":"local","label":"--local","conflicts":["remote"]},{"key":"remote","label":"--remote <REMOTE>","conflicts":["local"]}],"groups":[{"key":"@TaskAbandonArgs","members":["#0","local","remote"]}]},
  "change create": {"args":[{"key":"#0","label":"<TASK_ID>","required":true},{"key":"title","label":"--title <TITLE>","required":true},{"key":"base-line","label":"--base-branch <BRANCH>"},{"key":"fork-snapshot","label":"--fork-commit <COMMIT>"},{"key":"local","label":"--local","conflicts":["remote"]},{"key":"remote","label":"--remote <REMOTE>"}],"groups":[{"key":"@ChangeCreateArgs","members":["#0","title","base-line","fork-snapshot","local","remote"]}]},
  "change list": {"args":[{"key":"local","label":"--local","conflicts":["remote"]},{"key":"remote","label":"--remote <REMOTE>"},{"key":"all","label":"--all"}],"groups":[{"key":"@ChangeListArgs","members":["local","remote","all"]}]},
  "change show": {"args":[{"key":"#0","label":"<TASK_ID[/C-##]>","required":true},{"key":"local","label":"--local","conflicts":["remote"]},{"key":"remote","label":"--remote <REMOTE>"}],"groups":[{"key":"@ChangeShowArgs","members":["#0","local","remote"]}]},
  "change revert": {"args":[{"key":"#0","label":"<TASK_ID>","required":true},{"key":"force","label":"--force"},{"key":"dry-run","label":"--dry-run"},{"key":"local","label":"--local","conflicts":["remote"]},{"key":"remote","label":"--remote <REMOTE>"}],"groups":[{"key":"@ChangeRevertArgs","members":["#0","force","dry-run","local","remote"]}]},
  "change replay": {"args":[{"key":"#0","label":"<TASK_ID>","required":true},{"key":"onto","label":"--onto <BRANCH>","hidden":true},{"key":"force","label":"--force"},{"key":"dry-run","label":"--dry-run"},{"key":"local","label":"--local","conflicts":["remote"]},{"key":"remote","label":"--remote <REMOTE>"}],"groups":[{"key":"@ChangeReplayArgs","members":["#0","onto","force","dry-run","local","remote"]}]},
  "change close": {"args":[{"key":"#0","label":"<TASK_ID>","required":true},{"key":"local","label":"--local","conflicts":["remote"]},{"key":"remote","label":"--remote <REMOTE>"}],"groups":[{"key":"@ChangeCloseArgs","members":["#0","local","remote"]}]},
  "change publish": {"args":[{"key":"#0","label":"<TASK_ID>","required":true},{"key":"remote","label":"--remote <REMOTE>"}],"groups":[{"key":"@ChangePublishArgs","members":["#0","remote"]}]},
  "snapshot create": {"args":[{"key":"resume","label":"--resume <COMMIT_ID>","conflicts":["message"]},{"key":"#0","label":"<TASK_ID>","required":true},{"key":"message","label":"--message <MESSAGE>"}],"groups":[{"key":"@SnapshotCreateArgs","members":["resume","#0","message"]}]},
  "snapshot list": {"args":[{"key":"all","label":"--all"}],"groups":[{"key":"@SnapshotListArgs","members":["all"]}]},
  "snapshot show": {"args":[{"key":"#0","label":"<COMMIT_OR_TAG>","required":true},{"key":"files","label":"--files"}],"groups":[{"key":"@SnapshotShowArgs","members":["#0","files"]}]},
  "snapshot diff": {"args":[{"key":"#0","label":"<OLD_COMMIT_OR_TAG>","required":true},{"key":"#1","label":"<NEW_COMMIT_OR_TAG>","required":true},{"key":"max-bytes","label":"--max-bytes <BYTES>","requires":[]}],"groups":[{"key":"@SnapshotDiffArgs","members":["#0","#1","max-bytes"]}]},
  "snapshot restore-lines": {"args":[{"key":"#0","label":"<COMMIT_ID>","required":true},{"key":"#1","label":"<PATH>","required":true},{"key":"line","label":"--line <LINE>","conflicts":["start","end"]},{"key":"start","label":"--start <START_LINE>","requires":["end"],"conflicts":["line"]},{"key":"end","label":"--end <END_LINE>","requires":["start"],"conflicts":["line"]},{"key":"yes","label":"--yes"}],"groups":[{"key":"@SnapshotRestoreLinesArgs","members":["#0","#1","line","start","end","yes"]},{"key":"@line_selection","members":["line","start"],"required":true}]},
  "snapshot revert": {"args":[{"key":"#0","label":"<COMMIT_OR_TAG>","required":true},{"key":"force","label":"--force"},{"key":"dry-run","label":"--dry-run"}],"groups":[{"key":"@SnapshotRevertArgs","members":["#0","force","dry-run"]}]},
  "snapshot replay": {"args":[{"key":"#0","label":"<COMMIT_OR_TAG>","required":true},{"key":"onto","label":"--onto <BRANCH>","hidden":true},{"key":"force","label":"--force"},{"key":"dry-run","label":"--dry-run"}],"groups":[{"key":"@SnapshotReplayArgs","members":["#0","onto","force","dry-run"]}]},
  "snapshot ancestry": {"args":[{"key":"#0","label":"<COMMIT_OR_TAG>","required":true},{"key":"ancestors","label":"--ancestors","conflicts":["descendants"]},{"key":"descendants","label":"--descendants","conflicts":["ancestors"]},{"key":"first-parent","label":"--first-parent"},{"key":"max-depth","label":"--max-depth <DEPTH>"},{"key":"limit","label":"--limit <COUNT>"},{"key":"all","label":"--all"}],"groups":[{"key":"@SnapshotAncestryArgs","members":["#0","ancestors","descendants","first-parent","max-depth","limit","all"]}]},
  "snapshot is-ancestor": {"args":[{"key":"#0","label":"<OLDER_COMMIT_OR_TAG>","required":true},{"key":"#1","label":"<NEWER_COMMIT_OR_TAG>","required":true}],"groups":[{"key":"@SnapshotIsAncestorArgs","members":["#0","#1"]}]},
  "snapshot merge-base": {"args":[{"key":"#0","label":"<LEFT_COMMIT_OR_TAG>","required":true},{"key":"#1","label":"<RIGHT_COMMIT_OR_TAG>","required":true},{"key":"all","label":"--all"}],"groups":[{"key":"@SnapshotMergeBaseArgs","members":["#0","#1","all"]}]},
  "commit": {"args":[{"key":"resume","label":"--resume <COMMIT_ID>","conflicts":["message"]},{"key":"#0","label":"<TASK_ID>","required":true},{"key":"message","label":"--message <MESSAGE>"}],"groups":[{"key":"@SnapshotCreateArgs","members":["resume","#0","message"]}]},
  "tag create": {"args":[{"key":"#0","label":"<NAME>","required":true},{"key":"snapshot","label":"--commit <COMMIT_ID>"},{"key":"message","label":"--message <MESSAGE>","required":true}],"groups":[{"key":"@TagCreateArgs","members":["#0","snapshot","message"]}]},
  "tag list": {"args":[],"groups":[{"key":"@TagListArgs","members":[]}]},
  "tag show": {"args":[{"key":"#0","label":"<NAME>","required":true}],"groups":[{"key":"@TagShowArgs","members":["#0"]}]},
  "tag delete": {"args":[{"key":"#0","label":"<NAME>","required":true}],"groups":[{"key":"@TagDeleteArgs","members":["#0"]}]},
  "patchset publish": {"args":[{"key":"#0","label":"<TASK_ID>","required":true},{"key":"summary","label":"--summary <SUMMARY>","required":true},{"key":"author-mode","label":"--author-mode <MODE>"},{"key":"remote","label":"--remote <REMOTE>"}],"groups":[{"key":"@PatchsetPublishArgs","members":["#0","summary","author-mode","remote"]}]},
  "patchset list": {"args":[{"key":"#0","label":"<TASK_ID>","required":true},{"key":"remote","label":"--remote <REMOTE>"}],"groups":[{"key":"@PatchsetListArgs","members":["#0","remote"]}]},
  "patchset show": {"args":[{"key":"#0","label":"<PATCHSET_ID>","required":true},{"key":"remote","label":"--remote <REMOTE>"}],"groups":[{"key":"@PatchsetShowArgs","members":["#0","remote"]}]},
  "patchset select": {"args":[{"key":"#0","label":"<PATCHSET_ID>","required":true},{"key":"remote","label":"--remote <REMOTE>"}],"groups":[{"key":"@PatchsetSelectArgs","members":["#0","remote"]}]},
  "patchset ci-status": {"args":[{"key":"#0","label":"<PATCHSET_ID>","required":true},{"key":"remote","label":"--remote <REMOTE>"}],"groups":[{"key":"@PatchsetCiStatusArgs","members":["#0","remote"]}]},
  "patchset rerun-ci": {"args":[{"key":"#0","label":"<PATCHSET_ID>","required":true},{"key":"remote","label":"--remote <REMOTE>"}],"groups":[{"key":"@PatchsetRerunCiArgs","members":["#0","remote"]}]},
  "review show": {"args":[{"key":"#0","label":"<TASK_ID>","required":true},{"key":"remote","label":"--remote <REMOTE>"}],"groups":[{"key":"@ReviewShowArgs","members":["#0","remote"]}]},
  "review team request": {"args":[{"key":"#0","label":"<TASK_ID>","required":true},{"key":"group","label":"--group <REVIEWER_GROUPS>","required":true},{"key":"patchset","label":"--patchset <PATCHSET_ID>"},{"key":"note","label":"--note <NOTE>"},{"key":"remote","label":"--remote <REMOTE>"}],"groups":[{"key":"@ReviewRequestArgs","members":["#0","group","patchset","note","remote"]}]},
  "review team approve": {"args":[{"key":"#0","label":"<TASK_ID>","required":true},{"key":"reviewer","label":"--reviewer <REVIEWER>"},{"key":"patchset","label":"--patchset <PATCHSET_ID>"},{"key":"message","label":"--message <MESSAGE>"},{"key":"remote","label":"--remote <REMOTE>"}],"groups":[{"key":"@ReviewApproveArgs","members":["#0","reviewer","patchset","message","remote"]}]},
  "review team request-changes": {"args":[{"key":"#0","label":"<TASK_ID>","required":true},{"key":"reviewer","label":"--reviewer <REVIEWER>"},{"key":"patchset","label":"--patchset <PATCHSET_ID>"},{"key":"message","label":"--message <MESSAGE>"},{"key":"remote","label":"--remote <REMOTE>"}],"groups":[{"key":"@ReviewApproveArgs","members":["#0","reviewer","patchset","message","remote"]}]},
  "review team comment": {"args":[{"key":"#0","label":"<TASK_ID>","required":true},{"key":"reviewer","label":"--reviewer <REVIEWER>"},{"key":"patchset","label":"--patchset <PATCHSET_ID>"},{"key":"message","label":"--message <MESSAGE>"},{"key":"remote","label":"--remote <REMOTE>"}],"groups":[{"key":"@ReviewApproveArgs","members":["#0","reviewer","patchset","message","remote"]}]},
  "review team defer": {"args":[{"key":"#0","label":"<TASK_ID>","required":true},{"key":"reviewer","label":"--reviewer <REVIEWER>"},{"key":"patchset","label":"--patchset <PATCHSET_ID>"},{"key":"message","label":"--message <MESSAGE>"},{"key":"remote","label":"--remote <REMOTE>"}],"groups":[{"key":"@ReviewApproveArgs","members":["#0","reviewer","patchset","message","remote"]}]},
  "review task approve": {"args":[{"key":"#0","label":"<TASK_ID>","required":true},{"key":"patchset","label":"--patchset <PATCHSET_ID>","required":true},{"key":"message","label":"--message <MESSAGE>","required":true},{"key":"remote","label":"--remote <REMOTE>"}],"groups":[{"key":"@ReviewTaskApproveArgs","members":["#0","patchset","message","remote"]}]},
  "review task request-changes": {"args":[{"key":"#0","label":"<TASK_ID>","required":true},{"key":"patchset","label":"--patchset <PATCHSET_ID>"},{"key":"message","label":"--message <MESSAGE>"},{"key":"remote","label":"--remote <REMOTE>"}],"groups":[{"key":"@ReviewTaskRecordArgs","members":["#0","patchset","message","remote"]}]},
  "review task comment": {"args":[{"key":"#0","label":"<TASK_ID>","required":true},{"key":"patchset","label":"--patchset <PATCHSET_ID>"},{"key":"message","label":"--message <MESSAGE>"},{"key":"remote","label":"--remote <REMOTE>"}],"groups":[{"key":"@ReviewTaskRecordArgs","members":["#0","patchset","message","remote"]}]},
  "review task defer": {"args":[{"key":"#0","label":"<TASK_ID>","required":true},{"key":"patchset","label":"--patchset <PATCHSET_ID>"},{"key":"message","label":"--message <MESSAGE>"},{"key":"remote","label":"--remote <REMOTE>"}],"groups":[{"key":"@ReviewTaskRecordArgs","members":["#0","patchset","message","remote"]}]},
  "review code submit": {"args":[{"key":"reviewer","label":"--reviewer <REVIEWER>"},{"key":"#0","label":"<TASK_ID>","required":true},{"key":"patchset","label":"--patchset <PATCHSET_ID>","required":true},{"key":"message","label":"--message <MESSAGE>","required":true},{"key":"remote","label":"--remote <REMOTE>"}],"groups":[{"key":"@ReviewCodeSubmitArgs","members":["reviewer","#0","patchset","message","remote"]}]},
  "review code template": {"args":[{"key":"style","label":"--style <STYLE>"}],"groups":[{"key":"@ReviewCodeTemplateArgs","members":["style"]}]},
  "attest put": {"args":[{"key":"#0","label":"<PATCHSET_ID>","required":true},{"key":"tests","label":"--tests <TESTS>"},{"key":"lint","label":"--lint <LINT>"},{"key":"security","label":"--security <SECURITY>"},{"key":"license","label":"--license <LICENSE>"},{"key":"author-mode","label":"--author-mode <AUTHOR_MODE>"},{"key":"model","label":"--model <MODEL>"},{"key":"remote","label":"--remote <REMOTE>"}],"groups":[{"key":"@AttestPutArgs","members":["#0","tests","lint","security","license","author-mode","model","remote"]}]},
  "attest show": {"args":[{"key":"#0","label":"<PATCHSET_ID>","required":true},{"key":"remote","label":"--remote <REMOTE>"}],"groups":[{"key":"@AttestShowArgs","members":["#0","remote"]}]},
  "policy eval": {"args":[{"key":"#0","label":"<PATCHSET_ID>","required":true},{"key":"remote","label":"--remote <REMOTE>"}],"groups":[{"key":"@PolicyEvalArgs","members":["#0","remote"]}]},
  "policy show": {"args":[{"key":"#0","label":"<PATCHSET_ID>","required":true},{"key":"remote","label":"--remote <REMOTE>"}],"groups":[{"key":"@PolicyShowArgs","members":["#0","remote"]}]},
  "policy waive": {"args":[{"key":"#0","label":"<PATCHSET_ID>","required":true},{"key":"rule","label":"--rule <RULE_NAME>","required":true},{"key":"reason","label":"--reason <REASON>","required":true},{"key":"expires-at","label":"--expires-at <EXPIRES_AT>"},{"key":"remote","label":"--remote <REMOTE>"}],"groups":[{"key":"@PolicyWaiveArgs","members":["#0","rule","reason","expires-at","remote"]}]},
  "worktree status": {"args":[{"key":"#0","label":"[NAME]"},{"key":"snapshot","label":"--commit <COMMIT_ID>"},{"key":"line","label":"--branch <BRANCH_NAME>"},{"key":"verbose","label":"--verbose"}],"groups":[{"key":"@WorktreeStatusArgs","members":["#0","snapshot","line","verbose"]}]},
  "worktree restore": {"args":[{"key":"#0","label":"[NAME]"},{"key":"snapshot","label":"--commit <COMMIT_ID>"},{"key":"line","label":"--branch <BRANCH_NAME>"},{"key":"path","label":"--path <PATH>"},{"key":"force","label":"--force"},{"key":"dry-run","label":"--dry-run"}],"groups":[{"key":"@WorktreeRestoreArgs","members":["#0","snapshot","line","path","force","dry-run"]}]},
  "worktree show": {"args":[{"key":"#0","label":"[NAME]"}],"groups":[{"key":"@WorktreeShowArgs","members":["#0"]}]},
  "worktree path": {"args":[{"key":"#0","label":"[NAME]"},{"key":"shell","label":"--shell"}],"groups":[{"key":"@WorktreePathArgs","members":["#0","shell"]}]},
  "worktree doctor": {"args":[{"key":"refresh","label":"--refresh"}],"groups":[{"key":"@WorktreeDoctorArgs","members":["refresh"]}]},
  "worktree cleanup-candidates": {"args":[{"key":"older-than","label":"--older-than <DURATION>"},{"key":"policy","label":"--policy <POLICY>"},{"key":"allow-manual-only","label":"--allow-manual-only"},{"key":"include-protected","label":"--include-protected"}],"groups":[{"key":"@WorktreeCleanupCandidatesArgs","members":["older-than","policy","allow-manual-only","include-protected"]}]},
  "worktree cleanup": {"args":[{"key":"older-than","label":"--older-than <DURATION>"},{"key":"policy","label":"--policy <POLICY>"},{"key":"allow-manual-only","label":"--allow-manual-only"},{"key":"limit","label":"--limit <COUNT>"},{"key":"dry-run","label":"--dry-run"},{"key":"yes","label":"--yes"}],"groups":[{"key":"@WorktreeCleanupArgs","members":["older-than","policy","allow-manual-only","limit","dry-run","yes"]}]},
  "worktree prune-stale": {"args":[{"key":"dry-run","label":"--dry-run"},{"key":"yes","label":"--yes"}],"groups":[{"key":"@WorktreePruneStaleArgs","members":["dry-run","yes"]}]},
  "worktree list": {"args":[{"key":"refresh","label":"--refresh"}],"groups":[{"key":"@WorktreeListArgs","members":["refresh"]}]},
  "worktree sync": {"args":[{"key":"#0","label":"[NAME]"},{"key":"all","label":"--all"},{"key":"line","label":"--branch <BRANCH_NAME>"},{"key":"force","label":"--force"},{"key":"dry-run","label":"--dry-run"}],"groups":[{"key":"@WorktreeSyncArgs","members":["#0","all","line","force","dry-run"]}]},
  "worktree recreate": {"args":[{"key":"#0","label":"[NAME]"},{"key":"dry-run","label":"--dry-run"}],"groups":[{"key":"@WorktreeRecreateArgs","members":["#0","dry-run"]}]},
  "worktree recover-task": {"args":[{"key":"#0","label":"<TASK_ID>","required":true},{"key":"change","label":"--change <INTERNAL_WORK_REF>","hidden":true},{"key":"remote","label":"--remote <REMOTE>"},{"key":"dry-run","label":"--dry-run"}],"groups":[{"key":"@WorktreeRecoverTaskArgs","members":["#0","change","remote","dry-run"]}]},
  "worktree restore-owned-head": {"args":[{"key":"#0","label":"[NAME]"},{"key":"dry-run","label":"--dry-run"}],"groups":[{"key":"@WorktreeRestoreOwnedHeadArgs","members":["#0","dry-run"]}]},
  "worktree rebase": {"args":[{"key":"#0","label":"[NAME]"},{"key":"onto","label":"--onto <BRANCH_NAME>"},{"key":"continue","label":"--continue"},{"key":"abort","label":"--abort"},{"key":"dry-run","label":"--dry-run"}],"groups":[{"key":"@WorktreeRebaseArgs","members":["#0","onto","continue","abort","dry-run"]}]},
  "worktree remove": {"args":[{"key":"#0","label":"[NAME]..."},{"key":"all-stale","label":"--all-stale"},{"key":"delete-path","label":"--delete-path"},{"key":"force","label":"--force"},{"key":"dry-run","label":"--dry-run"},{"key":"yes","label":"--yes"}],"groups":[{"key":"@WorktreeRemoveArgs","members":["#0","all-stale","delete-path","force","dry-run","yes"]}]},
  "workflow guide": {"args":[{"key":"#0","label":"[TOPIC]"}],"groups":[{"key":"@WorkflowGuideArgs","members":["#0"]}]},
  "workflow reconcile": {"args":[{"key":"remote","label":"--remote <REMOTE>"},{"key":"task","label":"--task <TASK_ID>"},{"key":"dry-run","label":"--dry-run","conflicts":["apply"]},{"key":"apply","label":"--apply","conflicts":["dry-run"]},{"key":"safe-only","label":"--safe-only"},{"key":"scheduled","label":"--scheduled","requires":["apply"],"conflicts":["dry-run"]},{"key":"limit","label":"--limit <LIMIT>"}],"groups":[{"key":"@WorkflowReconcileArgs","members":["remote","task","dry-run","apply","safe-only","scheduled","limit"]}]},
  "workflow ready": {"args":[{"key":"#0","label":"<TASK_ID>","required":true},{"key":"apply","label":"--apply"},{"key":"snapshot-message","label":"--commit-message <COMMIT_MESSAGE>","requires":["apply"]},{"key":"summary","label":"--summary <SUMMARY>","requires":["apply"]},{"key":"tests","label":"--tests <TESTS>","requires":["apply"]},{"key":"lint","label":"--lint <LINT>","requires":["apply"]},{"key":"security","label":"--security <SECURITY>","requires":["apply"]},{"key":"license","label":"--license <LICENSE>","requires":["apply"]},{"key":"author-mode","label":"--author-mode <AUTHOR_MODE>","requires":["apply"]},{"key":"model","label":"--model <MODEL>","requires":["apply"]},{"key":"run-ci-once","label":"--run-ci-once","requires":["apply"]},{"key":"expected-identity","label":"--expected-identity <PATH>"},{"key":"remote","label":"--remote <REMOTE>"}],"groups":[{"key":"@WorkflowReadyArgs","members":["#0","apply","snapshot-message","summary","tests","lint","security","license","author-mode","model","run-ci-once","expected-identity","remote"]}]},
  "workflow finish": {"args":[{"key":"reviewer","label":"--reviewer <REVIEWER>","requires":["apply"]},{"key":"#0","label":"<TASK_ID>","required":true},{"key":"apply","label":"--apply"},{"key":"review-message","label":"--review-message <REVIEW_MESSAGE>","requires":["apply"]},{"key":"expected-identity","label":"--expected-identity <PATH>"},{"key":"remote","label":"--remote <REMOTE>"}],"groups":[{"key":"@WorkflowFinishArgs","members":["reviewer","#0","apply","review-message","expected-identity","remote"]}]},
  "current-source-cache run-cli": {"args":[],"groups":[]},
});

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

function taskRequest(values, quick) {
  if (values.intent === undefined) {
    throw new TerminalUsageError("required option --intent is missing");
  }
  if (!quick && values.title !== undefined && values.from !== undefined) {
    throw new TerminalUsageError("--title conflicts with --from");
  }
  if (!quick && values.title === undefined && values.from === undefined) {
    throw new TerminalUsageError("task start requires --title or --from");
  }
  const request = {
    ...cliTaskScope(values), intent: values.intent, title: values.title, edit_root: values["edit-root"],
  };
  if (values["target-branch"] !== undefined) request.target_branch = values["target-branch"];
  if (!quick) request.source = values.from;
  return request;
}

function planQuery(values) {
  return { ...scope(values), revision: values.revision };
}

function requireApply(values, names, command) {
  if (!values.apply) {
    const provided = names.find((name) => values[name] !== undefined);
    if (provided) throw new TerminalUsageError(`--${publicOptionName(command, provided)} requires --apply`);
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

function lineListOptions(values) {
  return { includeAll: values.all, archived: values.archived, remoteName: values.remote };
}

const SYNTAX_FOOTER = "\nFor more information, try '--help'.\n";

function usageText(name) {
  return terminalHelp(name, false).match(/^Usage: [^\n]+(?:\n {7}[^\n]+)*/m)[0]
    .replaceAll(`ait ${name}`, `ait ${publicCommandName(name)}`)
    .replaceAll("<SNAPSHOT_OR_TAG>", "<COMMIT_OR_TAG>")
    .replaceAll("<SNAPSHOT_ID>", "<COMMIT_ID>")
    .replaceAll(" [--json]", "").replaceAll(" [--full]", "");
}

function publicCommandName(name) {
  return name === "snapshot create" ? "commit" : name === "snapshot" ? "commit"
    : name.startsWith("snapshot ") ? `commit${name.slice(8)}` : name === "line" ? "branch"
    : name.startsWith("line ") ? `branch${name.slice(4)}` : name;
}

function publicOptionName(name, key) {
  return Object.entries(PUBLIC_OPTION_INPUTS[name] ?? {}).find(([_canonical, legacy]) => legacy === key)?.[0] ?? key;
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
  if (["external update", "task start", "task quick", "snapshot restore-lines"].includes(name)) return usage;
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
  return `Usage: ait ${publicCommandName(name)}${[...flags, ...positionals].map((item) => ` ${item}`).join("")}`;
}

function syntaxFailure(message, diagnostic, kind = "invalid_value", details = {}) {
  const error = new TerminalUsageError(message, { kind, message: diagnostic, ...details });
  error.terminalDiagnostic = diagnostic;
  throw error;
}

function booleanValueUsage(name, command, key, processed) {
  if (["external update", "task start", "task quick", "snapshot restore-lines"].includes(name)) return usageText(name);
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
      return name === "" && child === "line" ? [child, "branch"]
        : name === "worktree" && child === "path" ? [child, "open"] : [child];
    }), "help"];
}

function longFlagNames(name) {
  return COMMAND_SYNTAX[name]?.args.filter((arg) => !arg.key.startsWith("#")).map((arg) => publicOptionName(name, arg.key))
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
      usage = `Usage: ait${name ? ` ${publicCommandName(name)}` : ""} --${candidate} <COMMAND>`;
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
  const selected = candidate ? [...keys, PUBLIC_OPTION_INPUTS[name]?.[candidate] ?? candidate] : keys;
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

function publicInputArguments(args) {
  const result = [...args];
  if (result[0] === "commit" && result[1] === "help") return ["help", "commit", ...result.slice(2)];
  if (result[0] === "branch") result[0] = "line";
  if (result[0] === "commit" && COMMIT_HISTORY_COMMANDS.has(result[1])) result[0] = "snapshot";
  let name = "";
  let offset = 0;
  while (!COMMANDS[name] && offset < result.length) {
    name = name ? `${name} ${result[offset]}` : result[offset];
    offset++;
  }
  const command = COMMANDS[name];
  const aliases = PUBLIC_OPTION_INPUTS[name];
  if (!command || !aliases) return result;
  for (let index = offset; index < result.length; index++) {
    const token = result[index];
    if (token === "--") break;
    if (token.startsWith("--")) {
      const equal = token.indexOf("=");
      const option = token.slice(2, equal === -1 ? undefined : equal);
      const key = aliases[option] ?? option;
      if (aliases[option]) result[index] = `--${key}${equal === -1 ? "" : token.slice(equal)}`;
      if (equal === -1 && command.options[key]?.type === "string") index++;
    } else if (token.startsWith("-")) {
      for (let letter = 1; letter < token.length; letter++) {
        const option = Object.values(command.options).find((entry) => entry.short === token[letter]);
        if (option?.type === "string") { if (letter === token.length - 1) index++; break; }
      }
    }
  }
  return result;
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
  if (corrected[0] === "snapshot") {
    corrected[0] = "commit";
    if (corrected[1] === "create") corrected.splice(1, 1);
  }
  if (corrected[0] === "line") corrected[0] = "branch";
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
  args = publicInputArguments(args);
  if (args[0] === "worktree" && args[1] === "open") args = ["worktree", "path", ...args.slice(2)];
  if (["--version", "-V"].includes(args[0])) {
    return { kind: "version" };
  }
  if (args[0] === "branch") args = ["line", ...args.slice(1)];
  if (args.length === 0) {
    return { kind: "help", name: "", long: true };
  }
  let name = "";
  let offset = 0;
  while (!COMMANDS[name]) {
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
          syntaxFailure(message, `error: ${message}\n\nUsage: ait${path ? ` ${publicCommandName(path)}` : ""} help [COMMAND]...\n`,
            "unknown_command", { targetPath: prefix.path });
        }
        if (part === "help" && Object.hasOwn(loadCliMetadata().controls.help,
          cliCanonicalPath([...(path ? path.split(" ") : []), "help"]).join("."))) {
          terminalHelp = true;
          continue;
        }
        const child = path === "" && part === "branch" ? "line" : path === "worktree" && part === "open" ? "path" : part;
        const next = path === "commit" && COMMIT_HISTORY_COMMANDS.has(child)
          ? `snapshot ${child}` : path ? `${path} ${child}` : child;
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
