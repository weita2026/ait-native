#[derive(Parser)]
#[command(name = "ait", version)]
#[command(about = "AIT native local repository and workflow tool.")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    #[command(about = "Create or reinitialize a local AIT repository.")]
    Init(InitArgs),
    #[command(hide = true)]
    BinaryDb {
        #[command(subcommand)]
        command: BinaryDbCommand,
    },
    #[command(
        name = "branch",
        alias = "line",
        about = "Manage named branches and their commit heads.",
        long_about = "Manage named branches and their commit heads. Selecting a branch leaves workspace files unchanged unless restoration is requested."
    )]
    Line {
        #[command(subcommand)]
        command: LineCommand,
    },
    #[command(about = "Import, export, or mirror history between Git and AIT.")]
    Git {
        #[command(subcommand)]
        command: GitCommand,
    },
    #[command(about = "Attribute selected lines without modifying workspace files.")]
    Blame(BlameArgs),
    #[command(
        about = "Inspect effective AIT configuration and host readiness without repairing it."
    )]
    Doctor {
        #[command(subcommand)]
        command: DoctorCommand,
    },
    #[command(about = "Summarize active Tasks, Changes, worktrees, and reviews.")]
    Queue {
        #[command(subcommand)]
        command: QueueCommand,
    },
    #[command(about = "Manage server endpoints and recover the canonical remote main head.")]
    Remote {
        #[command(subcommand)]
        command: RemoteCommand,
    },
    #[command(hide = true)]
    CurrentSourceCache {
        #[command(subcommand)]
        command: CurrentSourceCacheCommand,
    },
    #[command(about = "Build, inspect, and publish versioned release artifacts.")]
    Release {
        #[command(subcommand)]
        command: ReleaseCommand,
    },
    #[command(about = "Inspect and manage the configured Repository on its remote server.")]
    Repo {
        #[command(subcommand)]
        command: RepoCommand,
    },
    #[command(hide = true)]
    Auth {
        #[command(subcommand)]
        command: AuthCommand,
    },
    #[command(about = "Inspect effective configuration and change supported user settings.")]
    Config {
        #[command(subcommand)]
        command: ConfigCommand,
    },
    #[command(about = "Read current Agent Teams contacts and session health.")]
    Team {
        #[command(subcommand)]
        command: TeamCommand,
    },
    #[command(
        about = "Manage reproducible external Repository dependencies.",
        long_about = "Inspect, diagnose, resolve, pin, restore, and locally link external Repository dependencies declared by ait-external.toml. Resolution writes an exact ait-external.lock; generated content is placed at each repository-relative destination declared in the manifest."
    )]
    External {
        #[command(subcommand)]
        command: ExternalCommand,
    },
    #[command(
        about = "Inspect the current repository, branch, commit, workspace, and actionable local status.",
        long_about = "Inspect the current repository, branch, commit, workspace, bounded maintenance findings, and actionable repair state without changing repository data or runtime state."
    )]
    Status(StatusArgs),
    #[command(
        about = "Compare the current workspace with the current branch head.",
        long_about = "Compare the current workspace with the current branch head without changing repository data or workspace files. Positional PATH values select specific workspace-relative files or directory subtrees using lexical matching, not globs."
    )]
    Diff(DiffArgs),
    #[command(
        about = "Import one remote branch and safely update its local head.",
        long_about = "Import the selected remote branch's reachable commit chain and safely create or fast-forward its local branch. The configured default remote and current local branch are used when omitted. Workspace files remain unchanged unless --restore is supplied."
    )]
    Pull(PullArgs),
    #[command(
        about = "Upload one local branch and its commit history to a remote.",
        long_about = "Upload an already-recorded local branch head and its required commit history, then update the remote branch. Push does not capture workspace changes, create a commit, publish a Patchset, or finish a Task."
    )]
    Push(PushArgs),
    #[command(
        about = "Inspect and safely maintain local content storage.",
        long_about = "Inspect bounded local content statistics, run exact read-only validation, or preview safe orphan object-pack cleanup. Pruning is read-only unless gc prune is given --apply; it never removes tree packs, individual unreachable blobs, commits, branches, Tasks, workspace files, or remote content."
    )]
    Gc {
        #[command(subcommand)]
        command: GcCommand,
    },
    #[command(
        about = "Park and restore temporary local-only workspace commits.",
        long_about = "Park, inspect, restore, and drop temporary local-only workspace commits without advancing branch heads. A stash can be restored only while its source branch is current."
    )]
    Stash {
        #[command(subcommand)]
        command: StashCommand,
    },
    #[command(
        about = "Inspect and sync local or remote Plans.",
        long_about = "Inspect, select, and sync Plan revision history. Plans are saved locally by default. --remote explicitly selects a registered remote. Remote sync updates local Plan history before publishing; no Plan command creates a commit or advances a branch."
    )]
    Plan {
        #[command(subcommand)]
        command: PlanCommand,
    },
    #[command(about = "Start, inspect, check, finish, or abandon Tasks locally or on a remote.")]
    Task {
        #[command(subcommand)]
        command: TaskCommand,
    },
    #[command(
        hide = true,
        about = "Advanced: create, inspect, publish, or close Task-owned Changes."
    )]
    Change {
        #[command(subcommand)]
        command: ChangeCommand,
    },
    #[command(
        hide = true,
        about = "Compatibility input for commit operations; use ait commit.",
        long_about = "Compatibility input. Use `ait commit <TASK_ID>` to record work and `ait commit <operation>` to inspect or restore history."
    )]
    Snapshot {
        #[command(subcommand)]
        command: SnapshotCommand,
    },
    #[command(
        about = "Record work or inspect immutable commit history.",
        long_about = "Record work with `ait commit <TASK_ID> [-m MESSAGE]`, or inspect and compare existing commits. A Task can record multiple commits before finish. Restoration changes workspace files without recording a commit or moving a branch head."
    )]
    Commit(CommitArgs),
    #[command(
        about = "Create, inspect, and delete local commit Tags.",
        long_about = "Create, inspect, list, and delete local-only AIT Tags that name exact commits. An existing Tag binding cannot be retargeted, and deleting a Tag never deletes its commit."
    )]
    Tag {
        #[command(subcommand)]
        command: TagCommand,
    },
    #[command(
        about = "Publish and inspect remote Patchsets and their CI state.",
        long_about = "Publish the current local branch head as a remote Patchset, inspect or validate the exact current public TASK_ID/P-## Patchset reference, and read or manually rerun their remote CI. Published Patchsets exist only on remotes; --remote selects a configured remote."
    )]
    Patchset {
        #[command(subcommand)]
        command: PatchsetCommand,
    },
    #[command(
        about = "Inspect remote Review state and record team, human Task, or AI code-review evidence."
    )]
    Review {
        #[command(subcommand)]
        command: ReviewCommand,
    },
    #[command(about = "Record and inspect evidence for TASK_ID/P-## Patchsets.")]
    Attest {
        #[command(subcommand)]
        command: AttestCommand,
    },
    #[command(about = "Check, inspect, or waive TASK_ID/P-## Patchset requirements.")]
    Policy {
        #[command(subcommand)]
        command: PolicyCommand,
    },
    #[command(
        about = "Inspect, restore, recover, synchronize, rebase, and remove isolated worktrees.",
        long_about = "Inspect and maintain isolated worktrees that share repository .ait data while carrying their own checked-out files, current branch, and Task binding. Normal Task worktrees are created by task start. Cleanup, prune-stale, and remove require --yes when applied; use --dry-run to preview destructive removal."
    )]
    Worktree {
        #[command(subcommand)]
        command: WorktreeCommand,
    },
    #[command(about = "Prepare Tasks for review, finish ready work, and repair workflow state.")]
    Workflow {
        #[command(subcommand)]
        command: WorkflowCommand,
    },
}

#[derive(Subcommand)]
enum TeamCommand {
    #[command(about = "Prepare an existing team member session without starting work.")]
    Session {
        #[command(subcommand)]
        command: TeamSessionCommand,
    },

    #[command(
        about = "Read current local bindings and check native session availability without changing sessions."
    )]
    Contacts {
        #[arg(skip = true)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum TeamSessionCommand {
    #[command(
        about = "Acknowledge the current conversation's offered role and verify its activation metadata."
    )]
    Acknowledge {
        #[arg(long)]
        activation: String,
        #[arg(skip = true)]
        json: bool,
    },
    #[command(
        about = "Create, reuse or recover one Agent session; replacement requires proven absence and never starts work."
    )]
    Ensure {
        #[arg(long)]
        agent: u32,
        /// Numbered role MD index for an additional member or role change.
        #[arg(long)]
        role: Option<u32>,
        #[arg(skip = true)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum BinaryDbCommand {
    UpgradeU64Seconds(BinaryDbUpgradeU64SecondsArgs),
    #[command(hide = true)]
    AgentPool50(BinaryDbAgentPool50Args),
}

#[derive(Args, Clone)]
struct BinaryDbAgentPool50Args {
    #[arg(long = "repo-root", default_value = ".")]
    repo_root: PathBuf,
    #[arg(long = "generation-root")]
    generation_root: PathBuf,
    #[arg(long)]
    activate: bool,
}

#[derive(Args, Clone)]
struct BinaryDbUpgradeU64SecondsArgs {
    #[arg(long = "repo-root", default_value = ".")]
    repo_root: PathBuf,
    #[arg(long = "generation-root")]
    generation_root: PathBuf,
    #[arg(long = "source-time-width")]
    source_time_width: String,
    #[arg(long)]
    activate: bool,
}

#[derive(Args, Clone)]
struct InitArgs {
    #[arg(
        long = "policy-profile",
        default_value = "prototype",
        help = "Initial policy profile: prototype, team, or release."
    )]
    policy_profile: String,
    #[arg(
        long = "repair-existing",
        help = "Complete missing structure in an existing .ait directory; invalid existing data is never overwritten."
    )]
    repair_existing: bool,
}

#[derive(Subcommand)]
enum GcCommand {
    #[command(
        about = "Show a bounded local content-storage summary.",
        long_about = "Show bounded local blob, tree, and pack counts and storage metrics without exact retained-tree traversal or full inventory rows. Use gc validate for exact retained-commit reachability."
    )]
    Stats(GcStatsArgs),
    #[command(
        about = "Run exact read-only local content validation.",
        long_about = "Run exact read-only validation by traversing retained commit trees and blobs and checking local pack metadata without modifying repository or workspace state. The result is emitted before the command returns nonzero when needs_attention is true."
    )]
    Validate(GcValidateArgs),
    #[command(
        about = "Preview safe orphan object-pack cleanup; mutate only with --apply.",
        long_about = "Preview the exact fully orphaned object-pack cleanup plan by default. --apply recomputes, verifies, and revalidates that plan before changing local catalog metadata and deleting unreferenced object-pack archives. This command never prunes tree packs, individual unreachable blobs, commits, branches, Tasks, workspace files, or remote content."
    )]
    Prune(GcPruneArgs),
}

#[derive(Args, Clone)]
struct GcStatsArgs {
}

#[derive(Args, Clone)]
struct GcValidateArgs {
}

#[derive(Args, Clone)]
struct GcPruneArgs {
    #[arg(
        long,
        help = "Apply the recomputed and revalidated safe plan; without this option the command is read-only."
    )]
    apply: bool,
}

#[derive(Subcommand)]
enum LineCommand {
    #[command(about = "List active local branches or branches from a remote.")]
    List(LineListArgs),
    #[command(about = "Create a new local branch at a commit head.")]
    Create(LineCreateArgs),
    #[command(about = "Select a local branch, optionally restoring its files.")]
    Switch(LineSwitchArgs),
    #[command(about = "Show one local or remote branch and its current head.")]
    Show(LineShowArgs),
    #[command(about = "Archive a local or remote branch without deleting its commits.")]
    Archive(LineArchiveArgs),
    #[command(
        about = "Rename a branch while preserving its stable identity and reconciling bound pointers."
    )]
    Rename(LineRenameArgs),
    #[command(
        about = "Delete only a branch ref after binding and unique-history protection checks."
    )]
    Delete(LineDeleteArgs),
    #[command(
        about = "Merge one branch into the current branch with resumable conflict state and a two-parent commit."
    )]
    Merge(LineMergeArgs),
    #[command(
        about = "Preview idle temporary branches, or archive eligible candidates with --yes."
    )]
    Cleanup(LineCleanupArgs),
}

#[derive(Subcommand)]
enum GitCommand {
    #[command(
        about = "Stage and validate retained legacy Git/Tag evidence, then explicitly activate the conversion."
    )]
    Migrate(GitMigrateArgs),
    #[command(
        about = "Check Git indexes and incomplete trailing data; apply recovery only after validation."
    )]
    Recover(GitRecoverArgs),
    #[command(
        about = "Import Git commits, branches, and tags into AIT with a resumable immutable identity map."
    )]
    Import(GitImportArgs),
    #[command(
        about = "Export every headed AIT branch, every Tag, and ordered commit DAG history to Git without force-updating refs."
    )]
    Export(GitExportArgs),
    #[command(
        about = "Restore one exact imported Git commit, including its native Markdown revisions, into a new directory."
    )]
    Restore(GitRestoreArgs),
    #[command(
        about = "Reconcile a Git endpoint and AIT through checkpointed, divergence-safe ref-set transactions."
    )]
    Mirror(GitMirrorArgs),
}

#[derive(Args, Clone)]
struct GitMigrateArgs {
    #[arg(
        long,
        value_name = "PATH",
        help = "Persistent isolated generation used for conversion and recovery."
    )]
    staging_root: PathBuf,
    #[arg(
        long,
        help = "Activate the validated staged conversion; preserve the original data."
    )]
    apply: bool,
}

#[derive(Args, Clone)]
struct GitRecoverArgs {
    #[arg(
        long,
        help = "Apply recovery only after validation; otherwise report problems without changing stored data."
    )]
    apply: bool,
}

#[derive(Args, Clone)]
struct GitImportArgs {
    #[arg(
        value_name = "SOURCE",
        help = "Git source to import; accepts a local repository path or a Git remote URL."
    )]
    source: String,
    #[arg(
        long = "all-branches-and-tags",
        help = "Import every Git branch and tag instead of only the source HEAD branch."
    )]
    all_branches_and_tags: bool,
    #[arg(
        long,
        help = "Inspect and validate the immutable import plan without writing AIT data."
    )]
    dry_run: bool,
}

#[derive(Args, Clone)]
struct GitExportArgs {
    #[arg(
        value_name = "TARGET",
        help = "Local Git repository path to update, or a new path whose parent already exists."
    )]
    target: String,
    #[arg(long, help = "Select an exact imported Git generation.")]
    generation: Option<String>,
    #[arg(
        long,
        requires = "generation",
        help = "Export only this exact imported commit closure with detached HEAD."
    )]
    git_object: Option<String>,
    #[arg(
        long,
        help = "Inspect and validate the immutable export plan without writing the target or AIT data."
    )]
    dry_run: bool,
}

#[derive(Args, Clone)]
struct GitRestoreArgs {
    #[arg(long)]
    generation: String,
    #[arg(long)]
    git_object: String,
    #[arg(long, help = "New directory receiving the complete exact source tree.")]
    target: PathBuf,
}

#[derive(Args, Clone)]
struct GitMirrorArgs {
    #[arg(
        value_name = "ENDPOINT",
        help = "Git source for inbound mode; local Git path for outbound or bidirectional mode."
    )]
    endpoint: String,
    #[arg(
        long,
        value_name = "DIRECTION",
        value_parser = ["inbound", "outbound", "bidirectional"],
        help = "Select the permitted change direction; one-way modes block opposite-side changes and all modes block divergence."
    )]
    direction: String,
    #[arg(
        long,
        help = "Classify and validate the complete branch and tag set without writing changes."
    )]
    dry_run: bool,
}

#[derive(Subcommand)]
enum QueueCommand {
    #[command(about = "Show active local work and the configured remote review inbox.")]
    Summary(QueueSummaryArgs),
}

#[derive(Subcommand)]
enum RemoteCommand {
    #[command(about = "Register a remote using the canonical Repository directory name.")]
    Add(RemoteAddArgs),
    #[command(about = "List configured remotes without contacting their servers.")]
    List(RemoteListArgs),
    #[command(
        name = "recover-head",
        about = "Preview or atomically rebuild the exact remote main head and its full commit ancestry."
    )]
    RecoverHead(RemoteRecoverHeadArgs),
}

#[derive(Subcommand)]
enum ExternalCommand {
    #[command(
        about = "Resolve and restore declared external Repositories.",
        long_about = "Resolve and restore declared external Repositories. With no NAME, preserve the manifest's exact pins while updating the complete dependency lock. NAME requires exactly one of --to or --latest. --locked is a separate target-free mode that reads an existing drift-free lockfile without changing the manifest or lockfile."
    )]
    Update(ExternalUpdateArgs),
    #[command(
        about = "Inspect external pins, links, lock drift, and restored content.",
        long_about = "Read the manifest, lockfile, local links, destination paths, and generated content without repairing or changing them. The report explains whether content is present, missing, linked, dirty, or outdated; lock drift is reported separately."
    )]
    Status(ExternalStatusArgs),
    #[command(
        about = "Evaluate external dependency release readiness without repairing it.",
        long_about = "Check the manifest, lockfile, restored content, local links, destination bindings, licenses, and applicable current-source readiness. The report is always emitted. By default findings are diagnostic only; --fail-on-blocking returns exit code 2 when release_ready is false."
    )]
    Doctor(ExternalDoctorArgs),
    #[command(
        about = "Use another local checkout for one declared direct external.",
        long_about = "Record a local development override in ait-external.links.toml. NAME must match exactly one direct ait-external.toml declaration. PATH must be an existing directory outside the current Repository; regular updates preserve the override, while locked restores and release checks reject active links."
    )]
    Link(ExternalLinkArgs),
    #[command(
        about = "Remove one local external override and restore locked content.",
        long_about = "Remove NAME from ait-external.links.toml. When ait-external.lock exists, restore the matching direct external and its recursive subtree before committing removal of the override. A failed restore leaves the logical link active."
    )]
    Unlink(ExternalUnlinkArgs),
}

#[derive(Args, Clone)]
#[command(
    override_usage = "ait external update [--validate] [--no-recursive]\n       ait external update <NAME> (--to <COMMIT> | --latest) [--validate] [--no-recursive]\n       ait external update --locked [--validate] [--no-recursive]",
    group(
        ArgGroup::new("target_selection")
            .multiple(false)
            .args(["snapshot", "latest"])
    )
)]
struct ExternalUpdateArgs {
    #[arg(
        requires = "target_selection",
        conflicts_with = "locked",
        help = "Unique direct external name; requires --to or --latest."
    )]
    name: Option<String>,
    #[arg(
        long = "to",
        value_name = "COMMIT",
        requires = "name",
        conflicts_with_all = ["latest", "locked"],
        help = "Pin NAME to this exact immutable commit before resolving and restoring its files."
    )]
    snapshot: Option<String>,
    #[arg(
        long,
        requires = "name",
        conflicts_with_all = ["snapshot", "locked"],
        help = "Resolve NAME's declared remote and branch head, then persist that exact commit pin."
    )]
    latest: bool,
    #[arg(
        long,
        conflicts_with_all = ["name", "snapshot", "latest"],
        help = "Restore external files from the existing drift-free ait-external.lock without resolving or changing pins; active local links are rejected."
    )]
    locked: bool,
    #[arg(
        long,
        help = "Prepare the selected files and run destination toolchain checks first; install them only when validation has no errors."
    )]
    validate: bool,
    #[arg(
        long = "no-recursive",
        help = "Restore direct external dependencies only; the resolved lockfile still records the complete dependency graph."
    )]
    no_recursive: bool,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct ExternalStatusArgs {
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct ExternalDoctorArgs {
    #[arg(
        long,
        help = "Return exit code 2 after emitting the report when release-blocking findings exist."
    )]
    fail_on_blocking: bool,
}

#[derive(Args, Clone)]
struct ExternalLinkArgs {
    #[arg(help = "Unique direct external name declared by ait-external.toml.")]
    name: String,
    #[arg(
        help = "Existing local checkout directory; relative paths resolve from the Repository root."
    )]
    path: String,
}

#[derive(Args, Clone)]
struct ExternalUnlinkArgs {
    #[arg(help = "Local external override name to remove.")]
    name: String,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Subcommand)]
enum CurrentSourceCacheCommand {
    #[command(name = "run-cli", hide = true)]
    RunCli(CurrentSourceRunCliArgs),
    Contract(CurrentSourceCacheContractArgs),
    #[command(name = "mark-building")]
    MarkBuilding(CurrentSourceCacheStateArgs),
    Activate(CurrentSourceCacheActivateArgs),
    #[command(name = "release-lease")]
    ReleaseLease(CurrentSourceCacheReleaseLeaseArgs),
    Prune(CurrentSourceCachePruneArgs),
    #[command(name = "seed-canonical")]
    SeedCanonical(CurrentSourceCacheSeedCanonicalArgs),
    #[command(name = "extension-fresh")]
    ExtensionFresh(CurrentSourceExtensionFreshArgs),
    #[command(name = "binary-fresh")]
    BinaryFresh(CurrentSourceBinaryFreshArgs),
    #[command(name = "core-fingerprint")]
    CoreFingerprint(CurrentSourceFingerprintArgs),
    #[command(name = "server-fingerprint")]
    ServerFingerprint(CurrentSourceFingerprintArgs),
    #[command(name = "core-mtime")]
    CoreMtime(CurrentSourceFingerprintArgs),
    #[command(name = "server-mtime")]
    ServerMtime(CurrentSourceFingerprintArgs),
}

#[derive(Subcommand)]
enum ReleaseCommand {
    #[command(hide = true)]
    Adapter {
        #[command(subcommand)]
        command: ReleaseAdapterCommand,
    },
    Candidate {
        #[command(subcommand)]
        command: ReleaseCandidateCommand,
    },
    Check(ReleaseCheckArgs),
    Build(ReleaseBuildArgs),
    #[command(name = "native-source")]
    NativeSource(ReleaseNativeSourceArgs),
    #[command(name = "native-bundle")]
    NativeBundle(ReleaseNativeBundleArgs),
    Package(ReleasePackageArgs),
    Formula(ReleaseFormulaArgs),
    Show(ReleaseShowArgs),
    Publish(ReleasePublishArgs),
    Promote(ReleasePromoteArgs),
}

#[derive(Subcommand)]
enum ReleaseAdapterCommand {
    Check(ReleaseAdapterArgs),
    Build(ReleaseAdapterArgs),
}

#[derive(Subcommand)]
enum ReleaseCandidateCommand {
    Create(ReleaseCandidateCreateArgs),
}

#[derive(Subcommand)]
enum RepoCommand {
    #[command(about = "Read Repository identity, lifecycle, storage validation, and sync state.")]
    Show(RemoteJsonArgs),
    #[command(
        about = "Drain, archive, verify, and purge a remote Repository, or abort that retirement.",
        long_about = "Without --abort, stop new work for the remote Repository, download and verify its complete archive, then delete its server data. An unrelated complete local archive blocks retirement and must be handled with `ait repo restore --remote <NAME>`; there is no archive replacement option. With --abort, reactivate the Repository and preserve any complete local archive."
    )]
    Retire(RepoRetireArgs),
    #[command(
        about = "Restore a complete local retirement archive as a new remote Repository.",
        long_about = "Verify the complete `.ait/remote/<remote>/` retirement archive, create a new remote Repository index, upload and save its data, then update the locally configured Repository index. The archive determines the restored identity; there is no name, index, or force override."
    )]
    Restore(RemoteJsonArgs),
    #[command(about = "Read one Worker Job or a bounded, optionally filtered Job inventory.")]
    Jobs(RepoJobsArgs),
    #[command(
        name = "ci-capabilities",
        about = "Inspect server, native runner, and remote-sync prerequisites for Patchset CI."
    )]
    CiCapabilities(RemoteJsonArgs),
}

#[derive(Subcommand)]
enum AuthCommand {
    Whoami(AuthWhoamiArgs),
    Grant(AuthGrantArgs),
    Bindings(AuthBindingsArgs),
}

#[derive(Subcommand)]
enum ConfigCommand {
    #[command(
        about = "Inspect effective repository configuration without modifying it.",
        long_about = "Read repository configuration plus the applicable worktree settings and report the effective values."
    )]
    Show(ConfigShowArgs),
    #[command(
        about = "Set supported user-owned repository defaults.",
        long_about = "Set one or more supported user-owned defaults, then refresh effective configuration and generated workflow guidance. Internal Repository indexes, derived local/remote settings, and Plan bindings cannot be set here. Use `ait config unset <KEY>` to remove an optional override."
    )]
    Set(Box<ConfigSetArgs>),
    #[command(
        about = "Remove one supported user setting.",
        long_about = "Delete exactly one optional user setting from repository configuration, then refresh effective configuration and generated workflow guidance. Fallbacks are: default-author-mode -> ai_with_human_review; default-model -> unset; task-review -> automatic; task-worktree-alias-root -> .ait-worktree-links; task-worktree-main-seed-ram-max-bytes -> no configured budget; id-namespace-prefix -> empty; user-name and user-email -> unset while actor detection remains available. Internal Repository indexes, sprint, derived local/remote settings, and Plan bindings cannot be unset."
    )]
    Unset(ConfigUnsetArgs),
}

#[derive(Subcommand)]
enum DoctorCommand {
    #[command(
        about = "Validate the configured memory-backed runtime root.",
        long_about = "Validate the existing memory-backed root recorded in task_worktree.memory_root, plus its typed capacity and derived Task runtime location. This diagnostic never mounts, provisions, repairs, or creates the root."
    )]
    MemoryRoot(DoctorMemoryRootArgs),
    #[command(
        about = "Inspect the effective server runtime-root placement.",
        long_about = "Inspect the server runtime root selected by AIT_RUNTIME_DATA (or legacy AIT_NATIVE_SERVER_DATA) and report whether commit scans protect it."
    )]
    RuntimeRoot(DoctorRuntimeRootArgs),
    #[command(
        about = "Inspect the fixed Rust-native Plan storage contract.",
        long_about = "Inspect the fixed Rust-native Plan storage contract and required exports."
    )]
    PlanAuthority(DoctorPlanAuthorityArgs),
}

#[derive(Args, Clone)]
struct LineListArgs {
    #[arg(long = "all", conflicts_with = "archived")]
    include_all: bool,
    #[arg(long, conflicts_with = "include_all")]
    archived: bool,
    #[arg(long)]
    remote: Option<String>,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct LineCreateArgs {
    name: String,
    #[arg(
        long = "from-commit",
        alias = "from-snapshot",
        value_name = "COMMIT",
        help = "Start the new branch at this commit instead of the current branch head."
    )]
    from_snapshot: Option<String>,
    #[arg(long, help = "Select the new branch without changing workspace files.")]
    switch: bool,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct LineSwitchArgs {
    name: String,
    #[arg(
        long,
        help = "Restore the selected branch head's files into the workspace."
    )]
    restore: bool,
    #[arg(
        long,
        requires = "restore",
        help = "Allow --restore to overwrite conflicting workspace changes."
    )]
    force: bool,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct LineShowArgs {
    name: Option<String>,
    #[arg(
        long,
        help = "Read the branch from the named remote instead of local state; read-only"
    )]
    remote: Option<String>,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct LineArchiveArgs {
    name: String,
    #[arg(long)]
    remote: Option<String>,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct LineRenameArgs {
    old: String,
    new: String,
    #[arg(long)]
    remote: Option<String>,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct LineDeleteArgs {
    name: String,
    #[arg(long)]
    remote: Option<String>,
    #[arg(long, required = true, action = ArgAction::SetTrue)]
    yes: bool,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct LineMergeArgs {
    #[arg(conflicts_with_all = ["continue_merge", "abort_merge"])]
    source: Option<String>,
    #[arg(long, conflicts_with = "abort_merge")]
    message: Option<String>,
    #[arg(long = "continue", conflicts_with_all = ["source", "abort_merge"])]
    continue_merge: bool,
    #[arg(long = "abort", conflicts_with_all = ["source", "message", "continue_merge"])]
    abort_merge: bool,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct LineCleanupArgs {
    #[arg(
        long = "idle-for",
        default_value = "7d",
        help = "Minimum time since the branch's last activity, such as 7d, 12h, or 30m."
    )]
    idle_for: String,
    #[arg(
        long = "kind",
        help = "Restrict cleanup to review_base, review, or wip branches."
    )]
    cleanup_kind: Option<String>,
    #[arg(
        long,
        help = "Select at most this positive number of oldest candidates."
    )]
    limit: Option<usize>,
    #[arg(
        long = "include-protected",
        help = "Include non-candidates and their protection reasons in the result."
    )]
    include_protected: bool,
    #[arg(
        long,
        help = "Show every selected row; protected rows still require --include-protected."
    )]
    all: bool,
    #[arg(
        long,
        help = "Archive the eligible candidates; omission is always a read-only preview."
    )]
    yes: bool,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct QueueSummaryArgs {
    #[arg(
        long,
        help = "Read the review inbox from this configured remote instead of the default remote."
    )]
    remote: Option<String>,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct RemoteAddArgs {
    #[arg(help = "Local name used to select this remote.")]
    name: String,
    #[arg(help = "Base URL of the AIT server.")]
    url: String,
    #[arg(
        long = "default",
        help = "Use this remote by default for both push and pull."
    )]
    default: bool,
}

#[derive(Args, Clone)]
struct RemoteListArgs {
}

#[derive(Args, Clone)]
struct RemoteRecoverHeadArgs {
    #[arg(
        long,
        value_name = "NAME",
        help = "Read from this remote; otherwise use the configured default remote."
    )]
    remote: Option<String>,
    #[arg(
        long,
        default_value_t = 8,
        value_parser = parse_remote_recovery_jobs,
        help = "Use this many parallel pack downloads (1 through 64)."
    )]
    jobs: usize,
    #[arg(
        long,
        help = "Activate the reconstructed generation; omission performs a read-only preview."
    )]
    apply: bool,
}

fn parse_remote_recovery_jobs(value: &str) -> Result<usize, String> {
    let jobs = value
        .parse::<usize>()
        .map_err(|_| "jobs must be an integer from 1 through 64".to_string())?;
    if !(1..=64).contains(&jobs) {
        return Err("jobs must be from 1 through 64".to_string());
    }
    Ok(jobs)
}

#[derive(Args, Clone)]
struct CurrentSourceCachePathArgs {
    #[arg(long = "namespace-root")]
    namespace_root: PathBuf,
    #[arg(long = "core-repo-root")]
    core_repo_root: PathBuf,
    #[arg(long = "ext-suffix")]
    ext_suffix: String,
    #[arg(long, default_value = "")]
    rustflags: String,
    #[arg(long = "worker-id", default_value = "shared")]
    worker_id: String,
    #[arg(long = "core-source-fingerprint")]
    core_source_fingerprint: Option<String>,
    #[arg(long = "server-source-fingerprint")]
    server_source_fingerprint: Option<String>,
}

#[derive(Args, Clone)]
struct CurrentSourceRunCliArgs {
    #[arg(long = "metadata-path")]
    metadata_path: PathBuf,
    #[arg(long = "core-repo-root")]
    core_repo_root: PathBuf,
    #[arg(required = true, trailing_var_arg = true, allow_hyphen_values = true)]
    command: Vec<OsString>,
}

#[derive(Args, Clone)]
struct CurrentSourceCacheContractArgs {
    #[command(flatten)]
    path: CurrentSourceCachePathArgs,
}

#[derive(Args, Clone)]
struct CurrentSourceCacheStateArgs {
    #[command(flatten)]
    path: CurrentSourceCachePathArgs,
    #[arg(long = "source-mtime-ns")]
    source_mtime_ns: u64,
    #[arg(long = "extra-json", default_value = "{}")]
    extra_json: String,
}

#[derive(Args, Clone)]
struct CurrentSourceCacheActivateArgs {
    #[command(flatten)]
    path: CurrentSourceCachePathArgs,
    #[arg(long = "source-mtime-ns")]
    source_mtime_ns: u64,
    #[arg(long = "extra-json", default_value = "{}")]
    extra_json: String,
    #[arg(long = "register-lease")]
    register_lease: bool,
    #[arg(long = "owner-pid", requires = "register_lease")]
    owner_pid: Option<u32>,
}

#[derive(Args, Clone)]
struct CurrentSourceCacheReleaseLeaseArgs {
    #[arg(long = "lease-path")]
    lease_path: PathBuf,
    #[arg(long = "namespace-root")]
    namespace_root: PathBuf,
    #[arg(long = "remove-unleased-ready")]
    remove_unleased_ready: bool,
}

#[derive(Args, Clone)]
struct CurrentSourceCachePruneArgs {
    #[arg(long = "namespace-root")]
    namespace_root: PathBuf,
    #[arg(long)]
    now: Option<f64>,
    #[arg(long = "idle-ttl-seconds", default_value_t = CURRENT_SOURCE_CACHE_IDLE_TTL_SECONDS)]
    idle_ttl_seconds: u64,
    #[arg(long = "build-stale-seconds", default_value_t = CURRENT_SOURCE_CACHE_BUILD_STALE_SECONDS)]
    build_stale_seconds: u64,
    #[arg(long = "max-bytes", default_value_t = CURRENT_SOURCE_CACHE_MAX_BYTES)]
    max_bytes: u64,
    #[arg(long = "remove-unleased-ready")]
    remove_unleased_ready: bool,
}

#[derive(Args, Clone)]
struct CurrentSourceCacheSeedCanonicalArgs {
    #[command(flatten)]
    path: CurrentSourceCachePathArgs,
    #[arg(long = "repo-root")]
    repo_root: PathBuf,
    #[arg(long = "canonical-repo-root")]
    canonical_repo_root: PathBuf,
    #[arg(long = "core-source-mtime-ns")]
    core_source_mtime_ns: u64,
}

#[derive(Args, Clone)]
struct CurrentSourceExtensionFreshArgs {
    #[arg(long = "metadata-path")]
    metadata_path: PathBuf,
    #[arg(long = "extension-path")]
    extension_path: PathBuf,
    #[arg(long = "source-mtime-ns")]
    source_mtime_ns: u64,
    #[arg(long = "source-fingerprint")]
    source_fingerprint: String,
}

#[derive(Args, Clone)]
struct CurrentSourceBinaryFreshArgs {
    #[arg(long = "metadata-path")]
    metadata_path: PathBuf,
    #[arg(long = "binary-path")]
    binary_path: PathBuf,
    #[arg(long = "metadata-fingerprint-key")]
    metadata_fingerprint_key: String,
    #[arg(long = "metadata-source-mtime-key")]
    metadata_source_mtime_key: String,
    #[arg(long = "metadata-mtime-key")]
    metadata_mtime_key: String,
    #[arg(long = "metadata-sha-key")]
    metadata_sha_key: String,
    #[arg(long = "source-mtime-ns")]
    source_mtime_ns: u64,
    #[arg(long = "source-fingerprint")]
    source_fingerprint: String,
}

#[derive(Args, Clone)]
struct CurrentSourceFingerprintArgs {
    repo_root: PathBuf,
}

#[derive(Args, Clone)]
struct ReleaseCandidateCreateArgs {
    #[arg(long)]
    version: String,
    #[arg(long = "branch", alias = "line", value_name = "BRANCH_NAME", default_value = "main")]
    line_name: String,
    #[arg(long)]
    profile: Option<String>,
    #[arg(long, value_parser = ["rc", "stable"])]
    channel: Option<String>,
    #[arg(
        long = "public-source-root",
        value_name = "DIR",
        hide = true,
        help = "Protected CI only: reconstruct the exact family candidate from an exported public Git source mapping"
    )]
    public_source_root: Option<PathBuf>,
}

#[derive(Args, Clone)]
struct ReleaseAdapterArgs {
    #[arg(long)]
    version: String,
    #[arg(long = "branch", alias = "line", value_name = "BRANCH_NAME", default_value = "main")]
    line_name: String,
    #[arg(
        long,
        help = "Internal CI selector: build only artifacts declared for this target"
    )]
    target: Option<String>,
}

#[derive(Args, Clone)]
struct ReleaseCheckArgs {
    release_id: String,
    #[arg(
        long = "receipts",
        value_name = "DIR",
        help = "Verify family component receipts and artifact bytes below DIR"
    )]
    receipts: Option<PathBuf>,
    #[arg(
        long = "public-source-root",
        value_name = "DIR",
        hide = true,
        help = "Protected CI only: retain the exported public Git source while verifying family receipts"
    )]
    public_source_root: Option<PathBuf>,
    #[arg(long = "tests-command")]
    tests_command: Option<String>,
    #[arg(long = "skip-tests-reason")]
    skip_tests_reason: Option<String>,
}

#[derive(Args, Clone)]
struct ReleaseBuildArgs {
    release_id: String,
    #[arg(
        long = "receipts",
        value_name = "DIR",
        help = "Freeze family artifacts verified from component receipts below DIR"
    )]
    receipts: Option<PathBuf>,
    #[arg(
        long = "public-source-root",
        value_name = "DIR",
        hide = true,
        help = "Protected CI only: retain the exported public Git source while freezing family artifacts"
    )]
    public_source_root: Option<PathBuf>,
    #[arg(
        long = "native-matrix-dir",
        value_name = "DIR",
        help = "Read target artifacts from DIR/<rust-target-triple>/release using ait-native-source.json descriptors."
    )]
    native_matrix_dir: Option<PathBuf>,
    #[arg(
        long = "native-command-dir",
        value_name = "DIR",
        help = "Read current-host release command artifacts from this explicit directory."
    )]
    native_command_dir: Option<PathBuf>,
}

#[derive(Args, Clone)]
struct ReleaseNativeSourceArgs {
    release_id: String,
    #[arg(long)]
    target: String,
    #[arg(long = "source-dir", value_name = "DIR")]
    source_dir: PathBuf,
    #[arg(long)]
    runner: String,
    #[arg(long = "runner-image")]
    runner_image: String,
    #[arg(long = "rust-toolchain")]
    rust_toolchain: String,
    #[arg(long = "rustc-path", value_name = "PATH")]
    rustc_path: PathBuf,
}

#[derive(Args, Clone)]
struct ReleaseNativeBundleArgs {
    release_id: String,
    #[arg(
        long = "native-matrix-dir",
        value_name = "DIR",
        help = "Build native bundles only from DIR/<rust-target-triple>/release using ait-native-source.json descriptors."
    )]
    native_matrix_dir: PathBuf,
}

#[derive(Args, Clone)]
struct ReleasePackageArgs {
    release_id: String,
    #[arg(
        long,
        value_parser = ["homebrew", "apt", "winget", "pypi", "npm"],
        help = "Assemble one declared channel from an immutable frozen family build"
    )]
    channel: String,
    #[arg(
        long = "public-source-root",
        value_name = "DIR",
        hide = true,
        help = "Protected CI only: retain the exported public Git source while assembling a frozen family channel"
    )]
    public_source_root: Option<PathBuf>,
}

#[derive(Args, Clone)]
struct ReleaseFormulaArgs {
    release_id: String,
    #[arg(long)]
    name: String,
    #[arg(
        long = "python-formula",
        default_value = ait_cli::release_surface::DEFAULT_HOMEBREW_PYTHON_FORMULA,
        help = "Homebrew Python dependency formula written into the generated formula."
    )]
    python_formula: String,
}

#[derive(Args, Clone)]
struct ReleaseShowArgs {
    release_id: String,
    #[arg(long)]
    remote: Option<String>,
    #[arg(
        long = "public-source-root",
        value_name = "DIR",
        hide = true,
        help = "Protected CI only: retain the exported public Git source while inspecting a family dossier"
    )]
    public_source_root: Option<PathBuf>,
}

#[derive(Args, Clone)]
struct ReleasePublishArgs {
    release_id: String,
    #[arg(long)]
    remote: Option<String>,
}

#[derive(Args, Clone)]
struct ReleasePromoteArgs {
    release_id: String,
    #[arg(long, value_parser = ["rc", "stable"])]
    channel: String,
    #[arg(
        long = "public-source-root",
        value_name = "DIR",
        hide = true,
        help = "Protected CI only: retain the exported public Git source while emitting the family promotion handoff"
    )]
    public_source_root: Option<PathBuf>,
}

#[derive(Args, Clone)]
struct RemoteJsonArgs {
    #[arg(
        long,
        value_name = "NAME",
        help = "Use this configured remote; omission uses the Repository default remote."
    )]
    remote: Option<String>,
}

#[derive(Args, Clone)]
struct RepoRetireArgs {
    #[arg(
        long,
        value_name = "NAME",
        help = "Mutate this configured remote; omission uses the Repository default remote."
    )]
    remote: Option<String>,
    #[arg(
        long,
        help = "Abort an in-progress retirement and reactivate the Repository while preserving any complete local archive."
    )]
    abort: bool,
}

#[derive(Args, Clone)]
struct RepoJobsArgs {
    #[arg(
        long,
        value_name = "NAME",
        help = "Read from this configured remote; omission uses the Repository default remote."
    )]
    remote: Option<String>,
    #[arg(
        long = "worker-job-index",
        value_name = "INDEX",
        conflicts_with_all = ["state", "limit"],
        help = "Read one specific Worker Job from the current Repository; cannot be combined with list filters."
    )]
    worker_job_index: Option<u32>,
    #[arg(
        long,
        value_name = "STATE",
        value_parser = ["queued", "running", "succeeded", "failed"],
        conflicts_with = "worker_job_index",
        help = "Return only queued, running, succeeded, or failed Jobs."
    )]
    state: Option<String>,
    #[arg(
        long,
        value_name = "COUNT",
        default_value_t = ait_core::server_operational::WORKER_JOB_LIST_LIMIT_DEFAULT,
        value_parser = parse_repo_jobs_limit,
        conflicts_with = "worker_job_index",
        help = "Return at most this many Jobs in list mode (1 through 1000; default 50)."
    )]
    limit: u32,
}

fn parse_repo_jobs_limit(value: &str) -> Result<u32, String> {
    let limit = value
        .parse::<u32>()
        .map_err(|_| "limit must be an integer from 1 through 1000".to_string())?;
    ait_core::server_operational::validate_worker_job_list_limit(limit).map_err(|_| {
        format!(
            "limit must be from {} through {}",
            ait_core::server_operational::WORKER_JOB_LIST_LIMIT_MIN,
            ait_core::server_operational::WORKER_JOB_LIST_LIMIT_MAX
        )
    })?;
    Ok(limit)
}

#[derive(Args, Clone)]
struct AuthWhoamiArgs {
    #[arg(long)]
    remote: Option<String>,
    #[arg(long)]
    repo: Option<String>,
}

#[derive(Args, Clone)]
struct AuthGrantArgs {
    #[arg(long)]
    actor: String,
    #[arg(long)]
    role: Vec<String>,
    #[arg(long)]
    repo: Option<String>,
    #[arg(long)]
    remote: Option<String>,
}

#[derive(Args, Clone)]
struct AuthBindingsArgs {
    #[arg(long)]
    repo: Option<String>,
    #[arg(long)]
    remote: Option<String>,
}

#[derive(Args, Clone)]
struct StatusArgs {
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct DiffArgs {
    #[arg(skip = true)]
    json: bool,
    #[arg(
        long,
        conflicts_with_all = ["name_only"],
        help = "Emit per-file text statistics."
    )]
    stat: bool,
    #[arg(
        long = "name-only",
        conflicts_with_all = ["stat"],
        help = "Emit only the ordered changed-path list."
    )]
    name_only: bool,
    #[arg(
        value_name = "PATH",
        help = "Limit the comparison to an exact workspace-relative file or directory subtree.",
        long_help = "Limit the comparison to an exact workspace-relative file or directory subtree. Repeat PATH to combine lexical filters; glob syntax is not supported."
    )]
    paths: Vec<String>,
}

#[derive(Args, Clone)]
struct PullArgs {
    #[arg(
        long,
        help = "Use this configured remote; defaults to the repository's default remote."
    )]
    remote: Option<String>,
    #[arg(
        long = "branch",
        alias = "line",
        value_name = "BRANCH",
        help = "Import this remote branch and safely create or fast-forward its local branch; defaults to the current local branch."
    )]
    line: Option<String>,
    #[arg(
        long,
        requires = "restore",
        help = "Merge a divergent imported remote head into the current local branch and restore the resulting files; requires --restore and a clean workspace."
    )]
    merge: bool,
    #[arg(
        long,
        help = "Restore the pulled branch's files into the workspace and select that branch; rejected when the local branch is ahead of the remote."
    )]
    restore: bool,
    #[arg(
        long,
        requires = "restore",
        conflicts_with = "merge",
        help = "Allow --restore to overwrite local workspace changes; requires --restore and cannot be used with --merge."
    )]
    force: bool,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct PushArgs {
    #[arg(
        long,
        help = "Upload to this configured remote instead of the repository default."
    )]
    remote: Option<String>,
    #[arg(
        long = "branch",
        alias = "line",
        value_name = "BRANCH",
        help = "Upload this local branch instead of the current branch."
    )]
    line: Option<String>,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct DoctorMemoryRootArgs {
}

#[derive(Args, Clone)]
struct DoctorRuntimeRootArgs {
}

#[derive(Args, Clone)]
struct DoctorPlanAuthorityArgs {
}

#[derive(Args, Clone)]
struct BlameArgs {
    path: String,
    #[arg(
        long,
        value_parser = parse_positive_line,
        conflicts_with_all = ["start_line", "end_line"],
        help = "Return blame for one line only."
    )]
    line: Option<usize>,
    #[arg(
        long = "start",
        value_parser = parse_positive_line,
        requires = "end_line",
        conflicts_with = "line",
        help = "Start line for a bounded blame range."
    )]
    start_line: Option<usize>,
    #[arg(
        long = "end",
        value_parser = parse_positive_line,
        requires = "start_line",
        conflicts_with = "line",
        help = "End line for a bounded blame range."
    )]
    end_line: Option<usize>,
    #[arg(
        long = "commit", alias = "snapshot", value_name = "COMMIT_ID",
        conflicts_with_all = ["patchset_id", "plan_id", "plan_ref"],
        help = "Blame against one explicit immutable commit."
    )]
    snapshot_id: Option<String>,
    #[arg(
        long = "via-parent",
        value_name = "VIA_PARENT_COMMIT_ID",
        requires = "snapshot_id",
        help = "For an explicit merge commit, follow this direct parent instead of the primary parent."
    )]
    via_parent_snapshot_id: Option<String>,
    #[arg(
        long = "patchset",
        value_parser = parse_exact_patchset_id,
        conflicts_with_all = ["snapshot_id", "plan_id", "plan_ref"],
        help = "Resolve one public TASK_ID/P-## Patchset reference to its revision commit before blaming."
    )]
    patchset_id: Option<String>,
    #[arg(
        long = "remote",
        requires = "patchset_id",
        help = "Remote to use when resolving --patchset."
    )]
    remote_name: Option<String>,
    #[arg(
        long = "plan-id",
        conflicts_with_all = ["plan_ref", "snapshot_id", "patchset_id"],
        help = "Select one current Markdown Plan when the same file path is tracked by multiple current Plans."
    )]
    plan_id: Option<String>,
    #[arg(
        long = "plan-ref",
        conflicts_with_all = ["plan_id", "snapshot_id", "patchset_id"],
        help = "Select one current Markdown Plan by file selector or reference."
    )]
    plan_ref: Option<String>,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct ConfigShowArgs {
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
enum ConfigToggleArg {
    On,
    Off,
}

impl ConfigToggleArg {
    fn as_str(self) -> &'static str {
        match self {
            Self::On => "on",
            Self::Off => "off",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
enum ConfigAuthorModeArg {
    #[value(name = "human_only")]
    HumanOnly,
    #[value(name = "human_with_ai_assist")]
    HumanWithAiAssist,
    #[value(name = "ai_with_human_review")]
    AiWithHumanReview,
    #[value(name = "ai_only_experimental")]
    AiOnlyExperimental,
}

impl ConfigAuthorModeArg {
    fn as_str(self) -> &'static str {
        match self {
            Self::HumanOnly => "human_only",
            Self::HumanWithAiAssist => "human_with_ai_assist",
            Self::AiWithHumanReview => "ai_with_human_review",
            Self::AiOnlyExperimental => "ai_only_experimental",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
enum ConfigTaskReviewArg {
    Required,
    Automatic,
}

impl ConfigTaskReviewArg {
    fn as_str(self) -> &'static str {
        match self {
            Self::Required => "required",
            Self::Automatic => "automatic",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
enum ConfigUnsetKeyArg {
    #[value(name = "plan-language")]
    PlanLanguage,
    #[value(name = "plan-style")]
    PlanStyle,
    #[value(name = "default-author-mode")]
    DefaultAuthorMode,
    #[value(name = "default-model")]
    DefaultModel,
    #[value(name = "task-review")]
    TaskReview,
    #[value(name = "task-worktree-alias-root")]
    TaskWorktreeAliasRoot,
    #[value(name = "task-worktree-main-seed-ram-max-bytes")]
    TaskWorktreeMainSeedRamMaxBytes,
    #[value(name = "id-namespace-prefix")]
    IdNamespacePrefix,
    #[value(name = "user-name")]
    UserName,
    #[value(name = "user-email")]
    UserEmail,
    #[value(name = "post-finish-hooks")]
    PostFinishHooks,
}

impl ConfigUnsetKeyArg {
    fn into_config_key(self) -> ConfigUnsetKey {
        match self {
            Self::PlanLanguage => ConfigUnsetKey::PlanLanguage,
            Self::PlanStyle => ConfigUnsetKey::PlanStyle,
            Self::DefaultAuthorMode => ConfigUnsetKey::DefaultAuthorMode,
            Self::DefaultModel => ConfigUnsetKey::DefaultModel,
            Self::TaskReview => ConfigUnsetKey::TaskReview,
            Self::TaskWorktreeAliasRoot => ConfigUnsetKey::TaskWorktreeAliasRoot,
            Self::TaskWorktreeMainSeedRamMaxBytes => {
                ConfigUnsetKey::TaskWorktreeMainSeedRamMaxBytes
            }
            Self::IdNamespacePrefix => ConfigUnsetKey::IdNamespacePrefix,
            Self::UserName => ConfigUnsetKey::UserName,
            Self::UserEmail => ConfigUnsetKey::UserEmail,
            Self::PostFinishHooks => ConfigUnsetKey::PostFinishHooks,
        }
    }
}

#[derive(Args, Clone)]
struct ConfigSetArgs {
    #[arg(long, value_parser=["enabled","disabled"])]
    agent_teams: Option<String>,
    #[arg(skip)]
    agent_team_size: Option<i64>,
    #[arg(
        long,
        help = "Set the Repository Plan/sprint prose language tag, such as zh-TW, en, ja-JP, or ko-KR. Generated agent contracts stay in English."
    )]
    plan_language: Option<String>,
    #[arg(
        long,
        value_parser = ["concise", "detailed"],
        help = "Set Plan/sprint prose style. Both styles retain goals, acceptance criteria, and verification."
    )]
    plan_style: Option<String>,
    #[arg(
        long = "sprint",
        value_enum,
        help = "Set sprint-style Plan/Task binding. On requires exact Plan item refs; off uses unbound Tasks."
    )]
    sprint: Option<ConfigToggleArg>,
    #[arg(
        long = "default-author-mode",
        value_enum,
        help = "Set the default provenance author mode."
    )]
    default_author_mode: Option<ConfigAuthorModeArg>,
    #[arg(
        long = "default-model",
        help = "Set a non-empty default provenance model name."
    )]
    default_model: Option<String>,
    #[arg(
        long = "task-review",
        value_enum,
        help = "Set Task outcome review policy. Required waits for human review; automatic records task_approve as the acting AI Reviewer."
    )]
    task_review: Option<ConfigTaskReviewArg>,
    #[arg(
        long = "task-worktree-alias-root",
        help = "Set a non-empty managed alias root for task worktrees. Relative paths resolve from the Repository root."
    )]
    task_worktree_alias_root: Option<String>,
    #[arg(
        long = "task-worktree-main-seed-ram-max-bytes",
        help = "Set a non-negative Repository-local RAM budget in bytes for main-seed-backed task worktree bootstrap."
    )]
    task_worktree_main_seed_ram_max_bytes: Option<i64>,
    #[arg(
        long = "id-namespace-prefix",
        help = "Set a non-empty ASCII-alphanumeric namespace prefix before workflow type codes such as T/C/P/PL/PR."
    )]
    id_namespace_prefix: Option<String>,
    #[arg(
        long = "user-name",
        help = "Set the non-empty human identity used by explicit and automatic Task review."
    )]
    user_name: Option<String>,
    #[arg(
        long = "user-email",
        help = "Set a non-empty local actor email for non-Task-review identity surfaces."
    )]
    user_email: Option<String>,
    #[arg(
        long = "post-finish-hooks",
        value_name = "JSON",
        help = "Set hooks.post_finish: a JSON array of {\"run\": [argv...], \"on_failure\": \"warn\"|\"fail\"} entries that run in the repository root after a successful local Task finish."
    )]
    post_finish_hooks: Option<String>,
}

#[derive(Args, Clone)]
struct ConfigUnsetArgs {
    #[arg(value_enum, help = "Supported optional user setting to remove.")]
    key: ConfigUnsetKeyArg,
}

#[derive(Subcommand)]
enum PlanCommand {
    #[command(
        about = "List local Plans or Plans from a remote.",
        long_about = "List Plans locally by default, or from --remote. The result includes each Plan's lifecycle state, including archived Plans. --all remains accepted and returns the same complete inventory. This command is read-only."
    )]
    List(PlanListArgs),
    #[command(
        about = "Show one Plan and its selected revision.",
        long_about = "Show one Plan locally by default, or from --remote. Without --revision, show the current head revision. Local selectors include PR-<ordinal>, artifact:<path>, title:<title>, and published-plan:<index>; remote selectors are the identifiers returned by remote plan list. This command is read-only."
    )]
    Show(ShowArgs),
    #[command(
        about = "List revision history for one Plan.",
        long_about = "List all revisions of one Plan newest first, using local data by default, or --remote. --all remains accepted and returns the same complete inventory. This command is read-only."
    )]
    Revisions(PlanIdArgs),
    #[command(
        about = "List checklist items from one Plan revision.",
        long_about = "List parsed checklist items from one local or remote Plan. Without --revision, inspect the current head. This command is read-only and does not change item or Task state."
    )]
    Items(ShowArgs),
    #[command(
        about = "Find active Plans that can supply Task candidates.",
        long_about = "Find active local or remote Plans, ordered for Task selection. By default only Plans with at least one taskable item are returned; --all also includes active Plans with zero taskable items. --contains applies case-insensitive OR matching across Plan titles, file paths and selectors, headings, and item text or refs. This command is read-only."
    )]
    Candidates(CandidatesArgs),
    #[command(
        about = "Inspect Task-readiness details for one Plan revision.",
        long_about = "Inspect summary counts and per-item Task-readiness blockers for one local or remote Plan. Without --revision, inspect the current head. This command is read-only."
    )]
    Inspect(ShowArgs),
    #[command(
        about = PLAN_SYNC_COMMAND_ABOUT,
        long_about = PLAN_SYNC_COMMAND_ABOUT
    )]
    Sync(SyncArgs),
}

#[derive(Subcommand)]
enum TaskCommand {
    #[command(
        about = "Start one Task and its worktree locally or on a remote; sprint mode uses one specific file-backed Plan item",
        override_usage = "ait task start --intent <INTENT> (--from <MARKDOWN_PATH#ITEM_REF> | --title <TITLE>) [--edit-root <ABSOLUTE_PATH>] [--local | --remote <REMOTE>]"
    )]
    Start(TaskStartArgs),
    #[command(
        about = "Start a Task from a generated minimal sprint card; sprint mode only",
        override_usage = "ait task quick --intent <INTENT> [--title <TITLE>] [--edit-root <ABSOLUTE_PATH>] [--local | --remote <REMOTE>]"
    )]
    Quick(TaskQuickArgs),
    #[command(about = "List open Tasks or complete Task history locally or on a remote")]
    List(TaskListArgs),
    #[command(about = "Show one local or remote Task")]
    Show(TaskShowArgs),
    #[command(about = "Check one local or remote Task against main without changing it")]
    Audit(TaskAuditArgs),
    #[command(
        about = TASK_FINISH_COMMAND_ABOUT
    )]
    Finish(TaskFinishArgs),
    #[command(
        about = "Abandon a Task, cancel its open Changes, and clean its eligible owned local worktree; retry incomplete local cleanup with the same command"
    )]
    Abandon(TaskAbandonArgs),
}

#[derive(Subcommand)]
enum ChangeCommand {
    #[command(about = "Create an additional Change for an existing Task.")]
    Create(ChangeCreateArgs),
    #[command(about = "List open Changes or complete Change history locally or on a remote.")]
    List(ChangeListArgs),
    #[command(about = "Inspect one Task-owned Change without changing it.")]
    Show(ChangeShowArgs),
    #[command(
        about = "Remove one Change's recorded delta from the current workspace.",
        long_about = "Remove one Change's recorded fork-to-revision delta from the current workspace. This does not create a commit, move the current branch head, close the Change, or change remote data."
    )]
    Revert(ChangeRevertArgs),
    #[command(
        about = "Apply one Change's recorded delta to the current workspace.",
        long_about = "Apply one Change's recorded fork-to-revision delta to the current branch workspace. This does not create a commit, move the branch head, finish the Change, or change remote data."
    )]
    Replay(ChangeReplayArgs),
    #[command(
        about = "Archive one Change without finishing it.",
        long_about = "Archive one local or remote Change without applying its code to the target branch. A successful close also attempts a bounded safe Plan repair for the owning Task."
    )]
    Close(ChangeCloseArgs),
    #[command(
        about = "Promote one local draft Change record to a remote.",
        long_about = "Promote one local draft Change record to the configured or named remote. This does not publish a Patchset, publish current workspace content, or finish the Change."
    )]
    Publish(ChangePublishArgs),
}

#[derive(Args)]
#[command(args_conflicts_with_subcommands = true, subcommand_negates_reqs = true)]
struct CommitArgs {
    #[command(subcommand)]
    command: Option<CommitHistoryCommand>,
    #[arg(required = true, value_name = "TASK_ID",
        value_parser = crate::primitives::parse_snapshot_authoring_reference,
        help = "Active Task or full Task/Change reference owning the current worktree.")]
    change_id: Option<String>,
    #[arg(
        short = 'm',
        long,
        value_name = "MESSAGE",
        help = "Record an optional commit message."
    )]
    message: Option<String>,
    #[arg(
        long = "resume",
        value_name = "COMMIT_ID",
        conflicts_with = "message",
        help = "Resume one exact remote capture already acknowledged by the server."
    )]
    resume_snapshot_id: Option<String>,
    #[arg(skip = true)]
    json: bool,
    #[arg(skip = true)]
    full: bool,
}

#[derive(Subcommand)]
enum CommitHistoryCommand {
    #[command(
        about = "List repository-wide local commit history.",
        long_about = "List local commits across every branch without modifying repository state. The default is a bounded recent view. --all returns complete history."
    )]
    List(SnapshotListArgs),
    #[command(
        about = "Inspect one immutable local commit.",
        long_about = "Inspect one commit resolved from an exact commit ID or local AIT Tag. The result includes the complete tree inventory and primary-parent change evidence. --files remains accepted and returns the same inventory."
    )]
    Show(SnapshotShowArgs),
    #[command(
        about = "Compare two immutable local commits.",
        long_about = "Compare two commits resolved from exact commit IDs or local AIT Tags. Report structural changes and bounded text diffs for eligible files. This command is read-only."
    )]
    Diff(SnapshotDiffArgs),
    #[command(
        name = "restore-lines",
        about = "Preview or apply an exact line range from one commit into the workspace.",
        long_about = "Read one exact immutable commit ID and preview replacement of the same existing regular workspace path at one positive 1-based line or inclusive range. Only --yes applies the selected lines; the command never creates a commit or moves a branch head."
    )]
    RestoreLines(SnapshotRestoreLinesArgs),
    #[command(
        about = "Remove the current head commit's recorded delta from the workspace.",
        long_about = "Remove one branch commit's primary-parent-to-revision delta from the current workspace. The requested commit must be the current branch head. This does not create a commit, move the current branch head, or mutate remote state."
    )]
    Revert(SnapshotRevertArgs),
    #[command(
        about = "Apply one commit's recorded delta to the current branch workspace.",
        long_about = "Apply one non-root branch commit's primary-parent-to-revision delta to the current branch workspace. This does not create a commit, move the current branch head, or mutate remote state."
    )]
    Replay(SnapshotReplayArgs),
    #[command(
        about = "Query bounded commit ancestors or descendants using metadata-only DAG traversal.",
        long_about = "Query deterministic topological commit ancestry resolved from an exact commit ID or local AIT Tag. Ancestors across all parents are the default; direction, first-parent traversal, depth, and result bounds are explicit. The query commit itself is excluded."
    )]
    Ancestry(SnapshotAncestryArgs),
    #[command(
        name = "is-ancestor",
        about = "Test DAG ancestry; exits 0 when true, 1 when false, and 2 on lookup or storage errors.",
        long_about = "Test whether one commit is reachable as an ancestor of another across the complete parent DAG. Each input accepts an exact commit ID or local AIT Tag. The command exits 0 when true, 1 when false, and 2 on lookup or storage errors."
    )]
    IsAncestor(SnapshotIsAncestorArgs),
    #[command(
        name = "merge-base",
        about = "Find the deterministic best common commit ancestor.",
        long_about = "Find the best common ancestor of two commits resolved from exact commit IDs or local AIT Tags. The default emits one deterministic best base; --all emits every equally best base. The command exits 0 when a base exists, 1 when none exists, and 2 on lookup or storage errors."
    )]
    MergeBase(SnapshotMergeBaseArgs),
}

#[derive(Subcommand)]
enum SnapshotCommand {
    #[command(
        about = "Capture the managed workspace as a new commit.",
        long_about = "Capture the workspace for its active Task or exact Task/Change. Local Tasks persist locally and advance the current branch head. Remote Tasks persist content and exact Task/Change ownership at the pinned server, then advance the current branch head after verified readback. --resume completes an already acknowledged exact remote capture. Run task start first; repository-root commit creation is forbidden."
    )]
    Create(SnapshotCreateArgs),
    #[command(
        about = "List repository-wide local commit history.",
        long_about = "List local commits across every branch without modifying repository state. The default is a bounded recent view. --all returns complete history."
    )]
    List(SnapshotListArgs),
    #[command(
        about = "Inspect one immutable local commit.",
        long_about = "Inspect one commit resolved from an exact commit ID or local AIT Tag. The result includes the complete tree inventory and primary-parent change evidence. --files remains accepted and returns the same inventory."
    )]
    Show(SnapshotShowArgs),
    #[command(
        about = "Compare two immutable local commits.",
        long_about = "Compare two commits resolved from exact commit IDs or local AIT Tags. Report structural changes and bounded text diffs for eligible files. This command is read-only."
    )]
    Diff(SnapshotDiffArgs),
    #[command(
        name = "restore-lines",
        about = "Preview or apply an exact line range from one commit into the workspace.",
        long_about = "Read one exact immutable commit ID and preview replacement of the same existing regular workspace path at one positive 1-based line or inclusive range. Only --yes applies the selected lines; the command never creates a commit or moves a branch head."
    )]
    RestoreLines(SnapshotRestoreLinesArgs),
    #[command(
        about = "Remove the current head commit's recorded delta from the workspace.",
        long_about = "Remove one branch commit's primary-parent-to-revision delta from the current workspace. The requested commit must be the current branch head. This does not create a commit, move the current branch head, or mutate remote state."
    )]
    Revert(SnapshotRevertArgs),
    #[command(
        about = "Apply one commit's recorded delta to the current branch workspace.",
        long_about = "Apply one non-root branch commit's primary-parent-to-revision delta to the current branch workspace. This does not create a commit, move the current branch head, or mutate remote state."
    )]
    Replay(SnapshotReplayArgs),
    #[command(
        about = "Query bounded commit ancestors or descendants using metadata-only DAG traversal.",
        long_about = "Query deterministic topological commit ancestry resolved from an exact commit ID or local AIT Tag. Ancestors across all parents are the default; direction, first-parent traversal, depth, and result bounds are explicit. The query commit itself is excluded."
    )]
    Ancestry(SnapshotAncestryArgs),
    #[command(
        name = "is-ancestor",
        about = "Test DAG ancestry; exits 0 when true, 1 when false, and 2 on lookup or storage errors.",
        long_about = "Test whether one commit is reachable as an ancestor of another across the complete parent DAG. Each input accepts an exact commit ID or local AIT Tag. The command exits 0 when true, 1 when false, and 2 on lookup or storage errors."
    )]
    IsAncestor(SnapshotIsAncestorArgs),
    #[command(
        name = "merge-base",
        about = "Find the deterministic best common commit ancestor.",
        long_about = "Find the best common ancestor of two commits resolved from exact commit IDs or local AIT Tags. The default emits one deterministic best base; --all emits every equally best base. The command exits 0 when a base exists, 1 when none exists, and 2 on lookup or storage errors."
    )]
    MergeBase(SnapshotMergeBaseArgs),
}

#[derive(Subcommand)]
enum StashCommand {
    #[command(
        about = "Save modified workspace content as a temporary local-only stash.",
        long_about = "Save modified managed-workspace content as a temporary local-only stash commit without advancing the current branch head. By default, restore the current branch head into the workspace after saving; --keep-workspace leaves the saved files in place."
    )]
    Save(StashSaveArgs),
    #[command(about = "List active local-only stash metadata without changing the workspace.")]
    List(StashListArgs),
    #[command(
        about = "Inspect metadata for one active local-only stash.",
        long_about = "Inspect metadata for one active local-only stash without changing the workspace. This command reports the stash record and commit summary; it does not display a content diff."
    )]
    Show(StashIdArgs),
    #[command(
        about = "Restore a same-branch stash and retain its stash record.",
        long_about = "Replace the entire managed workspace with an active stash commit and retain its stash record, without moving the current branch head. The current branch must be the stash's source branch. This restores the complete workspace rather than applying a patch or three-way merge."
    )]
    Apply(StashRestoreArgs),
    #[command(
        about = "Restore a same-branch stash and then drop its stash record.",
        long_about = "Replace the entire managed workspace with an active stash commit and drop its stash record only after a successful restore, without moving the current branch head. The current branch must be the stash's source branch. This restores the complete workspace rather than applying a patch or three-way merge."
    )]
    Pop(StashRestoreArgs),
    #[command(about = "Drop an active stash record without changing workspace content.")]
    Drop(StashIdArgs),
}

#[derive(Subcommand)]
enum TagCommand {
    #[command(
        about = "Create a local Tag; existing names are rejected.",
        long_about = "Create one local AIT Tag for an exact existing commit. When --commit is omitted, the current branch head is used. An existing Tag name is always rejected and cannot be replaced or moved."
    )]
    Create(TagCreateArgs),
    #[command(about = "List all local Tags without changing repository state.")]
    List(TagListArgs),
    #[command(about = "Show one exact local Tag without changing repository state.")]
    Show(TagShowArgs),
    #[command(
        about = "Delete only one local Tag reference.",
        long_about = "Delete one exact local AIT Tag reference. The referenced commit, branch heads, and workspace content remain unchanged."
    )]
    Delete(TagDeleteArgs),
}

#[derive(Subcommand)]
enum PatchsetCommand {
    #[command(
        about = "Publish the current branch head as a new remote Patchset.",
        long_about = "Publish the current local branch head as the next Patchset for TASK_ID after validating the bound worktree and synchronizing its revision commit to the selected remote. --summary is required; --author-mode overrides the configured provenance mode for this publication only."
    )]
    Publish(PatchsetPublishArgs),
    #[command(
        about = "List the published Patchsets owned by one remote Task without modifying it."
    )]
    List(PatchsetListArgs),
    #[command(about = "Show one TASK_ID/P-## Patchset without modifying it.")]
    Show(PatchsetShowArgs),
    #[command(about = "Validate the exact live latest Task Patchset without selection writes.")]
    Select(PatchsetSelectArgs),
    #[command(
        name = "ci-status",
        about = "Read CI state for one TASK_ID/P-## Patchset.",
        long_about = "Read current CI readiness and the 10 most recent CI jobs for one public TASK_ID/P-## Patchset without changing remote data."
    )]
    CiStatus(PatchsetCiStatusArgs),
    #[command(
        name = "rerun-ci",
        about = "Queue a manual CI rerun for one TASK_ID/P-## Patchset.",
        long_about = "Queue CI for one public TASK_ID/P-## Patchset using the fixed trigger manual_rerun. Runner selection and execution profiles remain server policy and cannot be overridden here."
    )]
    RerunCi(PatchsetRerunCiArgs),
}

#[derive(Subcommand)]
enum ReviewCommand {
    #[command(about = "Show compact remote Review state for one Task.")]
    Show(ReviewShowArgs),
    #[command(about = "Manage team governance review; available when Agent Teams is enabled.")]
    Team {
        #[command(subcommand)]
        command: ReviewTeamCommand,
    },
    #[command(about = "Record human functional Task review using only configured user_name.")]
    Task {
        #[command(subcommand)]
        command: ReviewTaskCommand,
    },
    #[command(
        about = "Generate or submit structured AI code-review evidence attributed to the executing app."
    )]
    Code {
        #[command(subcommand)]
        command: ReviewCodeCommand,
    },
}

#[derive(Subcommand)]
enum ReviewTeamCommand {
    Request(ReviewRequestArgs),
    Approve(ReviewApproveArgs),
    RequestChanges(ReviewApproveArgs),
    Comment(ReviewApproveArgs),
    Defer(ReviewApproveArgs),
}

#[derive(Subcommand)]
enum ReviewTaskCommand {
    #[command(
        about = "Approve one specific Patchset after functional validation; task_review=required only."
    )]
    Approve(ReviewTaskApproveArgs),
    RequestChanges(ReviewTaskRecordArgs),
    Comment(ReviewTaskRecordArgs),
    Defer(ReviewTaskRecordArgs),
}

#[derive(Subcommand)]
enum ReviewCodeCommand {
    #[command(about = "Submit the implicit pass outcome for one exact, fully inspected Patchset.")]
    Submit(ReviewCodeSubmitArgs),
    #[command(about = "Print the required structured AI code-review summary template locally.")]
    Template(ReviewCodeTemplateArgs),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
enum ReviewCodeTemplateStyleArg {
    Inline,
    Numbered,
}

impl ReviewCodeTemplateStyleArg {
    fn as_str(self) -> &'static str {
        match self {
            Self::Inline => "inline",
            Self::Numbered => "numbered",
        }
    }
}

#[derive(Subcommand)]
enum AttestCommand {
    #[command(
        about = "Record test, lint, security, license, and authorship evidence for a remote Patchset."
    )]
    Put(AttestPutArgs),
    #[command(about = "Show recorded evidence for one remote Patchset.")]
    Show(AttestShowArgs),
}

#[derive(Subcommand)]
enum PolicyCommand {
    #[command(about = "Check the configured Policy for a selected remote Patchset.")]
    Eval(PolicyEvalArgs),
    #[command(about = "Show the recorded Policy result for a remote Patchset.")]
    Show(PolicyShowArgs),
    #[command(about = "Request a reasoned Policy waiver for a remote Patchset.")]
    Waive(PolicyWaiveArgs),
}

#[derive(Subcommand)]
enum WorktreeCommand {
    #[command(
        about = "Compare one checkout with a branch head or specific commit.",
        long_about = "Report modified, missing, and untracked paths in the selected checkout without restoring content or moving a branch head. NAME selects a registered worktree; when omitted, inspect the current checkout. --commit and --branch are mutually exclusive, and omission of both compares with the current branch head."
    )]
    Status(WorktreeStatusArgs),
    #[command(
        about = "Restore all or selected checkout content from a branch head or commit.",
        long_about = "Restore the selected registered worktree, or the current checkout when NAME is omitted. With no source option, restore the whole checkout from its current branch head. --commit and --branch are mutually exclusive. Every --path is an exact workspace-relative path and requires an explicit --commit or --branch; selected-path restore does not switch the current branch. Unsaved changes require --force, while --dry-run only reports the restore plan."
    )]
    Restore(WorktreeRestoreArgs),
    #[command(
        about = "Show one registered worktree and its refreshed live status.",
        long_about = "Show the registered and current branch, checked-out commit, Task binding, cleanup classification, and rebase or merge state for one worktree. NAME may be omitted only when the current checkout belongs to a registered worktree."
    )]
    Show(WorktreeShowArgs),
    #[command(
        visible_alias = "open",
        about = "Print one worktree path or a shell command that enters it.",
        long_about = "Print the managed alias path when available, otherwise the registered physical path. This command refreshes live status and records worktree use. --shell prints a command that changes directory and exports managed Cargo paths when enabled; the visible alias `open` has identical print-only behavior."
    )]
    Path(WorktreePathArgs),
    #[command(
        about = "Summarize registered worktree health and cleanup classification.",
        long_about = "Summarize current, clean, dirty, missing, detached, protected, and cleanup-candidate worktrees. The default uses metadata and cached status without a full content scan. --refresh verifies live content and may refresh derived runtime layout and status caches."
    )]
    Doctor(WorktreeDoctorArgs),
    #[command(
        name = "cleanup-candidates",
        about = "Inspect policy-selected cleanup candidates without removing them.",
        long_about = "Refresh and classify registered worktrees without removing paths or registrations. Filter by cleanup policy or idle age, opt clean manual-only worktrees into review, and optionally include protected rows with their exact reasons. Missing or detached registrations remain stale rather than cleanup candidates."
    )]
    CleanupCandidates(WorktreeCleanupCandidatesArgs),
    #[command(
        about = "Preview or remove policy-selected safe worktrees.",
        long_about = "Select safe cleanup candidates using the same policy rules as cleanup-candidates. --dry-run previews the exact ordered removal plan without requiring confirmation. Applied cleanup deletes selected worktree paths, managed aliases, registrations, and managed Task Cargo build caches and therefore requires --yes."
    )]
    Cleanup(WorktreeCleanupArgs),
    #[command(
        name = "prune-stale",
        about = "Preview or prune missing and detached worktree registrations.",
        long_about = "Select registrations whose path is missing or whose worktree runtime layout is detached. Pruning removes stale registration and alias state without deleting surviving checkout content. --dry-run previews the exact rows; applied pruning requires --yes."
    )]
    PruneStale(WorktreePruneStaleArgs),
    #[command(
        about = "List every registered worktree.",
        long_about = "List registered paths, current branches, cached workspace status, cleanup classification, and current-context identity. --refresh verifies live content and may refresh derived runtime layout and status caches."
    )]
    List(WorktreeListArgs),
    #[command(
        about = "Synchronize one or all worktrees to their selected branch heads.",
        long_about = "Restore a complete registered worktree to a branch head and update its checked-out commit, current branch, and runtime metadata. NAME selects one worktree; --all selects every available worktree and uses each one's current branch. --all cannot be combined with NAME or --branch. Unsaved changes require --force, and --dry-run previews without applying the restore."
    )]
    Sync(WorktreeSyncArgs),
    #[command(
        about = "Recreate a missing registered Task worktree.",
        long_about = "Recreate the recorded path and alias of a Task-bound worktree whose registered path is missing. Recovery selects the first locally available current-branch head, fork commit, or current remote Patchset revision. An existing or unbound worktree is rejected; --dry-run validates and reports the candidate without creating its files."
    )]
    Recreate(WorktreeRecreateArgs),
    #[command(
        name = "recover-task",
        about = "Recover a local authoring worktree for an existing remote Task and Change.",
        long_about = "Run from the main repository root to validate an existing remote Task and writable Change. Recover their Task worktree or verify an existing registered worktree and pin its capture server and repository. This command does not create a remote Task or Change. If a registration exists but its path is missing, use worktree recreate."
    )]
    RecoverTask(WorktreeRecoverTaskArgs),
    #[command(
        name = "restore-owned-head",
        about = "Restore the last contiguous commit head owned by a bound Task worktree.",
        long_about = "Inspect first-parent history after the registered fork and retain the last contiguous commit owned by the bound Task, Change, and worktree. Any first foreign commit and its descendants are dropped from the branch head. The worktree must be Task-bound, clean, and outside a conflicted rebase; --dry-run reports the ownership decision without changing content or the head."
    )]
    RestoreOwnedHead(WorktreeRestoreOwnedHeadArgs),
    #[command(
        about = "Replay a worktree's feature delta onto a target base branch.",
        long_about = "Rebase the current feature branch from its registered fork onto --onto or the recorded target base branch. Starting an applied rebase requires a clean worktree. --dry-run previews ancestry, writes, removals, and conflicts. A conflicted rebase must later use exactly one of --continue or --abort; neither continuation mode accepts --dry-run."
    )]
    Rebase(WorktreeRebaseArgs),
    #[command(
        about = "Preview or explicitly remove registered worktrees.",
        long_about = "Remove one or more named worktree registrations, managed aliases, and runtime identity files, leaving ordinary checkout content unless --delete-path is supplied. --all-stale performs the same stale-registration pruning as prune-stale and cannot be combined with names, --delete-path, or --force. --dry-run previews the exact plan; every applied removal requires --yes."
    )]
    Remove(WorktreeRemoveArgs),
}

#[derive(Args, Clone)]
struct QueryScopeArgs {
    #[arg(long, conflicts_with = "remote", help = "Use local Plans by default")]
    local: bool,
    #[arg(
        long,
        conflicts_with = "local",
        value_name = "NAME",
        help = "Use Plans from the named remote explicitly"
    )]
    remote: Option<String>,
}

#[derive(Args, Clone)]
struct PlanListArgs {
    #[command(flatten)]
    scope: QueryScopeArgs,
    #[arg(
        long,
        help = "Include archived Plans in the report."
    )]
    all: bool,
}

#[derive(Args, Clone)]
struct PlanIdArgs {
    #[arg(
        value_name = "PLAN",
        help = "Plan selector; local canonical forms are PR-<ordinal>, artifact:<path>, title:<title>, or published-plan:<index>"
    )]
    plan_id: String,
    #[command(flatten)]
    scope: QueryScopeArgs,
    #[arg(
        long,
        help = "Include complete revision history in the report."
    )]
    all: bool,
}

#[derive(Args, Clone)]
struct ShowArgs {
    #[arg(
        value_name = "PLAN",
        help = "Plan selector; local canonical forms are PR-<ordinal>, artifact:<path>, title:<title>, or published-plan:<index>"
    )]
    plan_id: String,
    #[arg(
        long,
        value_name = "REVISION",
        help = "Select a non-head revision; local canonical forms are plan-revision:<index>, revision-number:<number>, or published-revision:<index>"
    )]
    revision: Option<String>,
    #[command(flatten)]
    scope: QueryScopeArgs,
}

#[derive(Args, Clone)]
struct CandidatesArgs {
    #[arg(long, conflicts_with = "remote", help = "Use local Plans by default")]
    local: bool,
    #[arg(
        long,
        conflicts_with = "local",
        value_name = "NAME",
        help = "Use Plans from the named remote explicitly"
    )]
    remote: Option<String>,
    #[arg(
        long = "all",
        help = "Also include active Plans with zero taskable items; archived Plans remain excluded"
    )]
    include_all: bool,
    #[arg(
        long,
        value_name = "TERMS",
        help = "Case-insensitive comma-delimited OR search across titles, paths, selectors, headings, item text, and item refs"
    )]
    contains: Option<String>,
}

#[derive(Args, Clone)]
struct SyncArgs {
    #[arg(
        value_name = "TARGET",
        help = "Repository-relative Markdown file or directory to sync into local Plan revision history"
    )]
    target: PathBuf,
    #[arg(
        long,
        value_name = "PLAN_REF",
        help = "Select one exact [plan-ref: ...] root when one Markdown target contains multiple Plan roots"
    )]
    plan_ref: Option<String>,
    #[arg(
        long,
        help = "Archive tracked Plan artifacts missing from the complete selected target inventory"
    )]
    prune: bool,
    #[arg(
        long,
        conflicts_with = "remote",
        help = "Sync local Plan history only, by default; never create a commit or advance a branch"
    )]
    local: bool,
    #[arg(
        long,
        conflicts_with = "local",
        value_name = "NAME",
        help = "Sync local Plan history, then automatically rebase and publish verified updated heads to the named remote explicitly"
    )]
    remote: Option<String>,
    #[arg(
        long,
        help = "Safely adopt verified divergent or mixed Plan identity before effective local reconciliation or remote publication"
    )]
    reconcile: bool,
}

#[derive(Subcommand)]
enum WorkflowCommand {
    #[command(about = "Show step-by-step guidance for common inventory and finish operations.")]
    Guide(WorkflowGuideArgs),
    #[command(
        about = "Inspect Task, Change, branch, worktree, closeout, and Plan bindings for repair; dry-run is the default and never changes Plan state."
    )]
    Reconcile(WorkflowReconcileArgs),
    #[command(
        about = "Check or prepare one Task for review and remote finish; preparation requires --apply."
    )]
    Ready(WorkflowReadyArgs),
    #[command(
        about = "Check or apply remote Review and Policy requirements for a Task's current candidate, then safely finish the ready work."
    )]
    Finish(WorkflowFinishArgs),
}

#[derive(Args, Clone)]
struct TaskStartArgs {
    #[arg(
        long,
        alias = "target-line",
        value_name = "BRANCH",
        help = "Bind the Task to this existing branch; defaults to main. Direct remote Tasks use main."
    )]
    target_branch: Option<String>,
    #[arg(
        long,
        help = "Unbound Task title; required and available only when sprint mode is off",
        required_unless_present = "source",
        conflicts_with = "source"
    )]
    title: Option<String>,
    #[arg(long, help = "Required Task intent in both manual and --from modes")]
    intent: String,
    #[arg(
        long = "from",
        value_name = "MARKDOWN_PATH#ITEM_REF",
        help = "Sprint-only exact file-backed Plan source; syncs, validates, binds, and derives the Task title deterministically",
        conflicts_with = "title"
    )]
    source: Option<String>,
    #[arg(
        long,
        value_name = "ABSOLUTE_PATH",
        help = "Use this safe absolute path as the Task worktree; omit it to keep automatic managed worktree allocation"
    )]
    edit_root: Option<PathBuf>,
    #[arg(
        long,
        conflicts_with = "remote",
        help = "Start the Task locally by default"
    )]
    local: bool,
    #[arg(
        long,
        conflicts_with = "local",
        help = "Start the Task on the named remote explicitly"
    )]
    remote: Option<String>,
    #[arg(skip = true)]
    json: bool,
    #[arg(skip = true)]
    full: bool,
}

#[derive(Args, Clone)]
struct TaskQuickArgs {
    #[arg(
        long,
        alias = "target-line",
        value_name = "BRANCH",
        help = "Bind the Task to this existing branch; defaults to main. Direct remote Tasks use main."
    )]
    target_branch: Option<String>,
    #[arg(
        long,
        help = "Required Task intent; it becomes the generated card summary and, without --title, the Task title"
    )]
    intent: String,
    #[arg(
        long,
        help = "Task title for the generated sprint card and Task; defaults to the intent"
    )]
    title: Option<String>,
    #[arg(
        long,
        value_name = "ABSOLUTE_PATH",
        help = "Use this safe absolute path as the Task worktree; omit it to keep automatic managed worktree allocation"
    )]
    edit_root: Option<PathBuf>,
    #[arg(
        long,
        conflicts_with = "remote",
        help = "Start the Task locally by default"
    )]
    local: bool,
    #[arg(
        long,
        conflicts_with = "local",
        help = "Start the Task on the named remote explicitly"
    )]
    remote: Option<String>,
    #[arg(skip = true)]
    json: bool,
    #[arg(skip = true)]
    full: bool,
}

#[derive(Args, Clone)]
struct TaskListArgs {
    #[arg(long, conflicts_with = "remote", help = "List local Tasks by default")]
    local: bool,
    #[arg(
        long,
        conflicts_with = "local",
        help = "List Tasks from the named remote explicitly"
    )]
    remote: Option<String>,
    #[arg(
        long,
        help = "Show complete Task history instead of the bounded open view"
    )]
    all: bool,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct TaskShowArgs {
    task_id: String,
    #[arg(
        long,
        conflicts_with = "remote",
        help = "Read the local Task by default"
    )]
    local: bool,
    #[arg(
        long,
        conflicts_with = "local",
        help = "Read the Task from the named remote explicitly"
    )]
    remote: Option<String>,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct TaskAuditArgs {
    task_id: String,
    #[arg(
        long,
        conflicts_with = "remote",
        help = "Check the local Task by default"
    )]
    local: bool,
    #[arg(
        long,
        conflicts_with = "local",
        help = "Check the Task on the named remote explicitly"
    )]
    remote: Option<String>,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct TaskFinishArgs {
    #[arg(
        value_name = "TASK_ID",
        help = "Task ID to finish onto main. Finish locally by default; --remote explicitly selects a remote."
    )]
    task_or_change_id: String,
    #[arg(
        long,
        value_name = "MESSAGE",
        help = "Create the final commit from dirty local work before finishing; clean local work reuses the current branch head. Remote finish rejects this option."
    )]
    message: Option<String>,
    #[arg(
        long = "sync-plan-markdown",
        help = "Before the final commit, run `ait plan sync <path> --local` for every drifted Plan-backed Markdown path reachable from this worktree and report them; unreachable drift is still refused. Local finish only."
    )]
    sync_plan_markdown: bool,
    #[arg(
        long,
        conflicts_with = "remote",
        help = "Force local draft finish by default"
    )]
    local: bool,
    #[arg(
        long,
        conflicts_with = "local",
        help = "Force closeout through the named remote's already-ready current Patchset explicitly"
    )]
    remote: Option<String>,
    #[arg(skip = true)]
    json: bool,
    #[arg(skip = true)]
    full: bool,
}

#[derive(Args, Clone)]
struct TaskAbandonArgs {
    #[arg(help = "Task ID, or @<absolute package identity file> with explicit --remote.")]
    task_id: String,
    #[arg(
        long,
        conflicts_with = "remote",
        help = "Abandon the local Task by default"
    )]
    local: bool,
    #[arg(
        long,
        conflicts_with = "local",
        help = "Abandon the Task on the named remote explicitly"
    )]
    remote: Option<String>,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct ChangeCreateArgs {
    #[arg(help = "Existing Task ID that will own the new Change.")]
    task_id: String,
    #[arg(long, help = "Required title for the new Change.")]
    title: String,
    #[arg(
        long = "base-branch",
        alias = "base-line",
        value_name = "BRANCH",
        help = "Base branch assertion; local revisions default to the current Task branch."
    )]
    base_line: Option<String>,
    #[arg(
        long = "fork-commit",
        alias = "fork-snapshot",
        value_name = "COMMIT",
        help = "Exact reviewed Task commit assertion; remote revisions use the current Task candidate revision. Record the revision before editing."
    )]
    fork_snapshot: Option<String>,
    #[arg(
        long,
        conflicts_with = "remote",
        help = "Create the Change locally even when Change commands default to a remote."
    )]
    local: bool,
    #[arg(
        long,
        value_name = "REMOTE",
        help = "Create the Change on the named remote even when Change commands default to local."
    )]
    remote: Option<String>,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct ChangeListArgs {
    #[arg(
        long,
        conflicts_with = "remote",
        help = "List local Changes even when Change commands default to a remote."
    )]
    local: bool,
    #[arg(
        long,
        value_name = "REMOTE",
        help = "List Changes from the named remote even when Change commands default to local."
    )]
    remote: Option<String>,
    #[arg(
        long,
        help = "Show complete Change history instead of the bounded open view."
    )]
    all: bool,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct ChangeShowArgs {
    #[arg(
        value_name = "TASK_ID[/C-##]",
        help = "Inspect the exact Change, including terminal revisions. A Task alone requires exactly one retained Change."
    )]
    change_id: String,
    #[arg(
        long,
        conflicts_with = "remote",
        help = "Read the local Change even when Change commands default to a remote."
    )]
    local: bool,
    #[arg(
        long,
        value_name = "REMOTE",
        help = "Read the Change from the named remote even when Change commands default to local."
    )]
    remote: Option<String>,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct ChangeRevertArgs {
    #[arg(
        value_name = "TASK_ID",
        help = "Task whose recorded delta will be removed from the workspace."
    )]
    change_id: String,
    #[arg(
        long,
        help = "Overwrite unsaved changes on paths selected by the Change delta."
    )]
    force: bool,
    #[arg(
        long = "dry-run",
        help = "Preview affected paths and overwrite risk without modifying the workspace."
    )]
    dry_run: bool,
    #[arg(
        long,
        conflicts_with = "remote",
        help = "Read the Change's local history even when Change commands default to a remote."
    )]
    local: bool,
    #[arg(
        long,
        value_name = "REMOTE",
        help = "Read the Change's history from the named remote; only local workspace files are changed."
    )]
    remote: Option<String>,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct ChangeReplayArgs {
    #[arg(
        value_name = "TASK_ID",
        help = "Task whose recorded delta will be applied to the workspace."
    )]
    change_id: String,
    #[arg(
        long,
        value_name = "BRANCH",
        hide = true,
        help = "Compatibility assertion for the current branch; omitted uses the current branch."
    )]
    onto: Option<String>,
    #[arg(
        long,
        help = "Overwrite unsaved changes on paths selected by the Change delta."
    )]
    force: bool,
    #[arg(
        long = "dry-run",
        help = "Preview affected paths and overwrite risk without modifying the workspace."
    )]
    dry_run: bool,
    #[arg(
        long,
        conflicts_with = "remote",
        help = "Read the Change's local history even when Change commands default to a remote."
    )]
    local: bool,
    #[arg(
        long,
        value_name = "REMOTE",
        help = "Read the Change's history from the named remote; only local workspace files are changed."
    )]
    remote: Option<String>,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct ChangeCloseArgs {
    #[arg(
        value_name = "TASK_ID",
        help = "Task whose applicable internal work record will be archived without applying it to the target branch."
    )]
    change_id: String,
    #[arg(
        long,
        conflicts_with = "remote",
        help = "Archive the local Change even when Change commands default to a remote."
    )]
    local: bool,
    #[arg(
        long,
        value_name = "REMOTE",
        help = "Archive the Change on the named remote even when Change commands default to local."
    )]
    remote: Option<String>,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct ChangePublishArgs {
    #[arg(
        value_name = "TASK_ID",
        help = "Local Task whose applicable draft work will be promoted."
    )]
    change_id: String,
    #[arg(
        long,
        value_name = "REMOTE",
        help = "Destination remote; omitted uses the repository default remote."
    )]
    remote: Option<String>,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct SnapshotCreateArgs {
    #[arg(
        long = "resume",
        value_name = "COMMIT_ID",
        conflicts_with = "message",
        help = "Resume one exact remote capture already acknowledged by the server; never backfill ownership."
    )]
    resume_snapshot_id: Option<String>,
    #[arg(
        value_name = "TASK_ID",
        value_parser = crate::primitives::parse_snapshot_authoring_reference,
        help = "Active Task or full Task/Change reference owning the current worktree."
    )]
    change_id: String,
    #[arg(
        short = 'm',
        long,
        value_name = "MESSAGE",
        help = "Record an optional human-readable commit message."
    )]
    message: Option<String>,
    #[arg(skip = true)]
    json: bool,
    #[arg(skip = true)]
    full: bool,
}

#[derive(Args, Clone)]
struct SnapshotListArgs {
    #[arg(
        long,
        help = "Show complete commit history instead of the bounded recent text or JSON view."
    )]
    all: bool,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct SnapshotShowArgs {
    #[arg(
        value_name = "COMMIT_OR_TAG",
        help = "Exact immutable commit ID or local AIT Tag to inspect."
    )]
    snapshot_id: String,
    #[arg(
        long,
        help = "Show the complete commit tree inventory in text output; JSON is always complete."
    )]
    files: bool,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct SnapshotDiffArgs {
    #[arg(
        value_name = "OLD_COMMIT_OR_TAG",
        help = "Exact commit ID or local AIT Tag for the old side."
    )]
    old_snapshot_id: String,
    #[arg(
        value_name = "NEW_COMMIT_OR_TAG",
        help = "Exact commit ID or local AIT Tag for the new side."
    )]
    new_snapshot_id: String,
    #[arg(
        long,
        value_name = "BYTES",
        default_value_t = DEFAULT_SNAPSHOT_DIFF_MAX_BYTES,
        value_parser = parse_positive_usize,
        help = "Maximum old or new file size allowed for text diff generation."
    )]
    max_bytes: usize,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
#[command(
    override_usage = "ait commit restore-lines <COMMIT_ID> <PATH> (--line <N> | --start <N> --end <N>) [--yes]",
    group(
        ArgGroup::new("line_selection")
            .required(true)
            .multiple(false)
            .args(["line", "start_line"])
    )
)]
struct SnapshotRestoreLinesArgs {
    #[arg(
        value_name = "COMMIT_ID",
        help = "Exact immutable commit ID to read line content from."
    )]
    snapshot_id: String,
    #[arg(help = "Existing regular workspace file to update.")]
    path: String,
    #[arg(
        long,
        value_parser = parse_positive_line,
        conflicts_with_all = ["start_line", "end_line"],
        help = "Select one 1-based workspace line."
    )]
    line: Option<usize>,
    #[arg(
        long = "start",
        value_parser = parse_positive_line,
        requires = "end_line",
        conflicts_with = "line",
        help = "Start of one inclusive 1-based line range."
    )]
    start_line: Option<usize>,
    #[arg(
        long = "end",
        value_parser = parse_positive_line,
        requires = "start_line",
        conflicts_with = "line",
        help = "End of one inclusive 1-based line range."
    )]
    end_line: Option<usize>,
    #[arg(
        long,
        help = "Apply the selected commit lines; omission is always a read-only preview."
    )]
    yes: bool,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct SnapshotRevertArgs {
    #[arg(
        value_name = "COMMIT_OR_TAG",
        help = "Current branch head commit, identified by exact ID or local AIT Tag."
    )]
    snapshot_id: String,
    #[arg(
        long,
        help = "Overwrite unsaved changes on paths selected by the commit delta."
    )]
    force: bool,
    #[arg(
        long = "dry-run",
        help = "Preview affected paths and overwrite risk without modifying the workspace."
    )]
    dry_run: bool,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct SnapshotReplayArgs {
    #[arg(
        value_name = "COMMIT_OR_TAG",
        help = "Non-root commit whose recorded delta will be applied to the workspace."
    )]
    snapshot_id: String,
    #[arg(
        long,
        value_name = "BRANCH",
        hide = true,
        help = "Compatibility assertion for the current branch; omitted uses the current branch."
    )]
    onto: Option<String>,
    #[arg(
        long,
        help = "Overwrite unsaved changes on paths selected by the commit delta."
    )]
    force: bool,
    #[arg(
        long = "dry-run",
        help = "Preview affected paths and overwrite risk without modifying the workspace."
    )]
    dry_run: bool,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct SnapshotAncestryArgs {
    #[arg(
        value_name = "COMMIT_OR_TAG",
        help = "Exact commit ID or local AIT Tag at the query boundary."
    )]
    snapshot_id: String,
    #[arg(
        long,
        conflicts_with = "descendants",
        help = "Traverse ancestors; this is the default direction."
    )]
    ancestors: bool,
    #[arg(
        long,
        conflicts_with = "ancestors",
        help = "Traverse descendants instead of ancestors."
    )]
    descendants: bool,
    #[arg(
        long = "first-parent",
        help = "Follow only ordinal-zero parent edges instead of all parents."
    )]
    first_parent: bool,
    #[arg(
        long = "max-depth",
        value_name = "DEPTH",
        default_value_t = DEFAULT_PUBLIC_SNAPSHOT_ANCESTRY_MAX_DEPTH,
        value_parser = parse_positive_usize,
        help = "Stop traversal after this positive edge depth."
    )]
    max_depth: usize,
    #[arg(
        long,
        value_name = "COUNT",
        default_value_t = DEFAULT_PUBLIC_SNAPSHOT_ANCESTRY_LIMIT,
        value_parser = parse_positive_usize,
        help = "Admit at most this positive number of results."
    )]
    limit: usize,
    #[arg(
        long,
        help = "Show every result allowed by --limit in text output instead of the nearest 20; JSON already includes all of them."
    )]
    all: bool,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct SnapshotIsAncestorArgs {
    #[arg(
        value_name = "OLDER_COMMIT_OR_TAG",
        help = "Candidate ancestor, identified by exact commit ID or local AIT Tag."
    )]
    older_snapshot_id: String,
    #[arg(
        value_name = "NEWER_COMMIT_OR_TAG",
        help = "Candidate descendant, identified by exact commit ID or local AIT Tag."
    )]
    newer_snapshot_id: String,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct SnapshotMergeBaseArgs {
    #[arg(
        value_name = "LEFT_COMMIT_OR_TAG",
        help = "Left commit, identified by exact ID or local AIT Tag."
    )]
    left_snapshot_id: String,
    #[arg(
        value_name = "RIGHT_COMMIT_OR_TAG",
        help = "Right commit, identified by exact ID or local AIT Tag."
    )]
    right_snapshot_id: String,
    #[arg(
        long,
        help = "Emit every equally best common ancestor in deterministic order."
    )]
    all: bool,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct StashSaveArgs {
    #[arg(
        long,
        help = "Record an optional human-readable message with the stash."
    )]
    message: Option<String>,
    #[arg(
        long = "keep-workspace",
        help = "Leave the saved files in the workspace; the branch head stays unchanged, so the workspace remains dirty relative to it."
    )]
    keep_workspace: bool,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct StashListArgs {
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct StashIdArgs {
    #[arg(value_name = "STASH_ID", help = "Exact active stash ID.")]
    stash_id: String,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct StashRestoreArgs {
    #[arg(
        value_name = "STASH_ID",
        help = "Exact active stash ID created on the current branch."
    )]
    stash_id: String,
    #[arg(
        long,
        help = "Overwrite unsaved managed-workspace changes; this does not permit restoring a stash from another branch."
    )]
    force: bool,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct TagCreateArgs {
    #[arg(
        value_name = "NAME",
        help = "New local Tag name; an existing name is rejected."
    )]
    name: String,
    #[arg(
        long = "commit",
        alias = "snapshot",
        value_name = "COMMIT_ID",
        help = "Exact existing local commit ID; defaults to the current branch head."
    )]
    snapshot: Option<String>,
    #[arg(
        long,
        value_name = "MESSAGE",
        help = "Required non-empty, single-line reason for creating the Tag."
    )]
    message: String,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct TagListArgs {
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct TagShowArgs {
    #[arg(value_name = "NAME", help = "Exact local Tag name to inspect.")]
    name: String,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct TagDeleteArgs {
    #[arg(value_name = "NAME", help = "Exact local Tag name to delete.")]
    name: String,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct PatchsetPublishArgs {
    #[arg(
        value_name = "TASK_ID",
        value_parser = parse_task_or_legacy_work_reference,
        help = "Task that will own the new remote Patchset."
    )]
    change: String,
    #[arg(
        long,
        value_name = "SUMMARY",
        help = "Required human-readable summary of this published revision."
    )]
    summary: String,
    #[arg(
        long = "author-mode",
        value_enum,
        value_name = "MODE",
        help = "Override provenance mode for this publication; otherwise use configured default_author_mode."
    )]
    author_mode: Option<ConfigAuthorModeArg>,
    #[arg(
        long,
        value_name = "REMOTE",
        help = "Configured remote name; defaults to the repository's default remote."
    )]
    remote: Option<String>,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct PatchsetListArgs {
    #[arg(
        value_name = "TASK_ID",
        value_parser = parse_task_or_legacy_work_reference,
        help = "Task whose published Patchsets will be listed."
    )]
    change: String,
    #[arg(
        long,
        value_name = "REMOTE",
        help = "Configured remote name; defaults to the repository's default remote."
    )]
    remote: Option<String>,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct PatchsetShowArgs {
    #[arg(
        value_name = "PATCHSET_ID",
        value_parser = parse_exact_patchset_id,
        help = "Public Patchset reference (TASK_ID/P-##) to show."
    )]
    patchset_id: String,
    #[arg(
        long,
        value_name = "REMOTE",
        help = "Configured remote name; defaults to the repository's default remote."
    )]
    remote: Option<String>,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct PatchsetSelectArgs {
    #[arg(
        value_name = "PATCHSET_ID",
        value_parser = parse_exact_patchset_id,
        help = "Exact live latest Task Patchset (TASK_ID/P-##) to validate without selection writes."
    )]
    patchset_id: String,
    #[arg(
        long,
        value_name = "REMOTE",
        help = "Configured remote name; defaults to the repository's default remote."
    )]
    remote: Option<String>,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct PatchsetCiStatusArgs {
    #[arg(
        value_name = "PATCHSET_ID",
        value_parser = parse_exact_patchset_id,
        help = "Public Patchset reference (TASK_ID/P-##) whose CI state will be read."
    )]
    patchset_id: String,
    #[arg(
        long,
        value_name = "REMOTE",
        help = "Configured remote name; defaults to the repository's default remote."
    )]
    remote: Option<String>,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct PatchsetRerunCiArgs {
    #[arg(
        value_name = "PATCHSET_ID",
        value_parser = parse_exact_patchset_id,
        help = "Public Patchset reference (TASK_ID/P-##) that will receive a manual CI rerun."
    )]
    patchset_id: String,
    #[arg(
        long,
        value_name = "REMOTE",
        help = "Configured remote name; defaults to the repository's default remote."
    )]
    remote: Option<String>,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct ReviewApproveArgs {
    #[arg(value_name = "TASK_ID", help = "Task receiving the review action.")]
    change_id: String,
    #[arg(long)]
    reviewer: Option<String>,
    #[arg(
        long = "patchset",
        value_name = "PATCHSET_ID",
        value_parser = parse_exact_patchset_id,
        help = "Public Patchset reference (TASK_ID/P-##) receiving the review action; defaults to the Task's current Patchset."
    )]
    patchset_id: Option<String>,
    #[arg(long)]
    message: Option<String>,
    #[arg(long)]
    remote: Option<String>,
}

#[derive(Args, Clone)]
struct ReviewRequestArgs {
    #[arg(value_name = "TASK_ID", help = "Task for which review is requested.")]
    change_id: String,
    #[arg(long = "group", required = true)]
    reviewer_groups: Vec<String>,
    #[arg(
        long = "patchset",
        value_name = "PATCHSET_ID",
        value_parser = parse_exact_patchset_id,
        help = "Public Patchset reference (TASK_ID/P-##) for which review is requested; defaults to the Task's current Patchset."
    )]
    patchset_id: Option<String>,
    #[arg(long)]
    note: Option<String>,
    #[arg(long)]
    remote: Option<String>,
}

#[derive(Args, Clone)]
struct ReviewCodeSubmitArgs {
    #[arg(
        long,
        help = "Acting AI Reviewer's own name; must match its native Agent binding when present."
    )]
    reviewer: Option<String>,
    #[arg(value_name = "TASK_ID", help = "Task that owns the reviewed Patchset.")]
    change_id: String,
    #[arg(
        long = "patchset",
        value_parser = parse_exact_patchset_id,
        required = true,
        help = "Public Patchset reference (TASK_ID/P-##) covered by the code review."
    )]
    patchset_id: String,
    #[arg(
        long,
        help = "Structured Reviewed files, Findings, Risks, Tests, and pass Recommendation summary for this specific Patchset."
    )]
    message: String,
    #[arg(
        long,
        help = "Configured remote name; defaults to the repository's default remote."
    )]
    remote: Option<String>,
}

#[derive(Args, Clone)]
struct ReviewTaskApproveArgs {
    #[arg(
        value_name = "TASK_ID",
        help = "Task that owns the validated Patchset."
    )]
    change_id: String,
    #[arg(
        long = "patchset",
        value_parser = parse_review_patchset_selector,
        required = true,
        help = "Public TASK_ID/P-## or @<absolute-path> to the exact package identity covered by functional validation."
    )]
    patchset_id: String,
    #[arg(
        long,
        help = "Non-empty functional-validation evidence from the configured user_name."
    )]
    message: String,
    #[arg(
        long,
        help = "Configured remote name; defaults to the repository's default remote."
    )]
    remote: Option<String>,
}

#[derive(Args, Clone)]
struct ReviewTaskRecordArgs {
    #[arg(value_name = "TASK_ID", help = "Task receiving the review action.")]
    change_id: String,
    #[arg(
        long = "patchset",
        value_name = "PATCHSET_ID",
        value_parser = parse_review_patchset_selector,
        help = "Public TASK_ID/P-## or @<absolute-path> to an exact package identity; defaults to the Task's current formal Patchset."
    )]
    patchset_id: Option<String>,
    #[arg(long)]
    message: Option<String>,
    #[arg(long)]
    remote: Option<String>,
}

#[derive(Args, Clone)]
struct ReviewCodeTemplateArgs {
    #[arg(
        long,
        value_enum,
        default_value = "numbered",
        help = "Template layout: inline or numbered."
    )]
    style: ReviewCodeTemplateStyleArg,
}

#[derive(Args, Clone)]
struct ReviewShowArgs {
    #[arg(
        value_name = "TASK_ID",
        help = "Task whose review state will be inspected."
    )]
    change_id: String,
    #[arg(
        long,
        help = "Configured remote name; defaults to the repository's default remote."
    )]
    remote: Option<String>,
}

#[derive(Args, Clone)]
struct AttestPutArgs {
    #[arg(
        value_name = "PATCHSET_ID",
        value_parser = parse_exact_patchset_id,
        help = "Public Patchset reference (TASK_ID/P-##) that receives evidence."
    )]
    patchset_id: String,
    #[arg(
        long,
        help = "Manual remote verification: unknown, pending, pass or fail. Does not supply CI results or disable required CI."
    )]
    tests: Option<String>,
    #[arg(
        long,
        help = "Explicit --lint is unsupported by the remote compact Attestation contract."
    )]
    lint: Option<String>,
    #[arg(
        long,
        help = "Explicit --security is unsupported by the remote compact Attestation contract."
    )]
    security: Option<String>,
    #[arg(
        long,
        help = "Explicit --license is unsupported by the remote compact Attestation contract."
    )]
    license: Option<String>,
    #[arg(long = "author-mode")]
    author_mode: Option<String>,
    #[arg(
        long,
        help = "Explicit --model is unsupported by the remote compact Attestation contract."
    )]
    model: Option<String>,
    #[arg(long)]
    remote: Option<String>,
}

#[derive(Args, Clone)]
struct AttestShowArgs {
    #[arg(
        value_name = "PATCHSET_ID",
        value_parser = parse_exact_patchset_id,
        help = "Public Patchset reference (TASK_ID/P-##) whose evidence will be shown."
    )]
    patchset_id: String,
    #[arg(long)]
    remote: Option<String>,
}

#[derive(Args, Clone)]
struct PolicyEvalArgs {
    #[arg(
        value_name = "PATCHSET_ID",
        value_parser = parse_exact_patchset_id,
        help = "Public Patchset reference (TASK_ID/P-##) whose Policy will be evaluated."
    )]
    patchset_id: String,
    #[arg(long)]
    remote: Option<String>,
}

#[derive(Args, Clone)]
struct PolicyShowArgs {
    #[arg(
        value_name = "PATCHSET_ID",
        value_parser = parse_exact_patchset_id,
        help = "Public Patchset reference (TASK_ID/P-##) whose Policy will be shown."
    )]
    patchset_id: String,
    #[arg(long)]
    remote: Option<String>,
}

#[derive(Args, Clone)]
struct PolicyWaiveArgs {
    #[arg(
        value_name = "PATCHSET_ID",
        value_parser = parse_exact_patchset_id,
        help = "Public Patchset reference (TASK_ID/P-##) that receives the waiver request."
    )]
    patchset_id: String,
    #[arg(long = "rule")]
    rule_name: String,
    #[arg(long)]
    reason: String,
    #[arg(long = "expires-at")]
    expires_at: Option<String>,
    #[arg(long)]
    remote: Option<String>,
}

#[derive(Args, Clone)]
struct WorktreeStatusArgs {
    #[arg(
        value_name = "NAME",
        help = "Registered worktree name; omit it to inspect the current checkout"
    )]
    name: Option<String>,
    #[arg(
        long = "commit",
        alias = "snapshot",
        value_name = "COMMIT_ID",
        help = "Compare with this exact local commit instead of a branch head"
    )]
    snapshot_id: Option<String>,
    #[arg(
        long = "branch",
        alias = "line",
        value_name = "BRANCH_NAME",
        help = "Compare with this local branch head instead of the current branch head"
    )]
    line_name: Option<String>,
    #[arg(long, help = "Show baseline and workspace-root detail in text output")]
    verbose: bool,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct WorktreeRestoreArgs {
    #[arg(
        value_name = "NAME",
        help = "Registered worktree name; omit it to restore the current checkout"
    )]
    name: Option<String>,
    #[arg(
        long = "commit",
        alias = "snapshot",
        value_name = "COMMIT_ID",
        help = "Restore from this exact local commit; mutually exclusive with --branch"
    )]
    snapshot_id: Option<String>,
    #[arg(
        long = "branch",
        alias = "line",
        value_name = "BRANCH_NAME",
        help = "Restore from this local branch head; a whole-checkout restore also switches the current branch"
    )]
    line_name: Option<String>,
    #[arg(
        long = "path",
        value_name = "PATH",
        help = "Restore one exact workspace-relative path; repeat for more paths and supply --commit or --branch"
    )]
    paths: Vec<String>,
    #[arg(long, help = "Overwrite unsaved changes in the selected files")]
    force: bool,
    #[arg(
        long = "dry-run",
        help = "Report writes, removals, and overwritten changes without restoring content"
    )]
    dry_run: bool,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct WorktreeShowArgs {
    #[arg(
        value_name = "NAME",
        help = "Registered worktree name; omit it to use the current runtime worktree binding"
    )]
    name: Option<String>,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct WorktreePathArgs {
    #[arg(
        value_name = "NAME",
        help = "Registered worktree name; omit it to use the current runtime worktree binding"
    )]
    name: Option<String>,
    #[arg(
        long = "shell",
        help = "Print a shell command that enters the worktree and exports managed Cargo paths"
    )]
    shell_output: bool,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct WorktreeDoctorArgs {
    #[arg(
        long,
        help = "Verify each worktree's live content and refresh derived runtime status before reporting"
    )]
    refresh: bool,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct WorktreeCleanupCandidatesArgs {
    #[arg(
        long = "older-than",
        value_name = "DURATION",
        default_value = "7d",
        help = "Idle threshold for after_idle policy, written as integer days, hours, or minutes (for example 7d, 12h, or 30m)"
    )]
    older_than: String,
    #[arg(
        long = "policy",
        value_name = "POLICY",
        help = "Filter by cleanup policy: manual_only, after_remote_land, after_task_complete, after_idle, or never"
    )]
    cleanup_policy: Option<String>,
    #[arg(
        long = "allow-manual-only",
        help = "Classify otherwise-safe clean manual_only worktrees as explicit cleanup candidates"
    )]
    allow_manual_only: bool,
    #[arg(
        long = "include-protected",
        help = "Include protected worktree rows and their reasons without making them removable"
    )]
    include_protected: bool,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct WorktreeCleanupArgs {
    #[arg(
        long = "older-than",
        value_name = "DURATION",
        default_value = "7d",
        help = "Idle threshold for after_idle policy, written as integer days, hours, or minutes (for example 7d, 12h, or 30m)"
    )]
    older_than: String,
    #[arg(
        long = "policy",
        value_name = "POLICY",
        help = "Filter by cleanup policy: manual_only, after_remote_land, after_task_complete, after_idle, or never"
    )]
    cleanup_policy: Option<String>,
    #[arg(
        long = "allow-manual-only",
        help = "Permit otherwise-safe clean manual_only worktrees to be selected for removal"
    )]
    allow_manual_only: bool,
    #[arg(
        long,
        value_name = "COUNT",
        help = "Remove at most this many ordered candidates"
    )]
    limit: Option<usize>,
    #[arg(
        long = "dry-run",
        help = "Preview the exact ordered removals without changing paths or registrations"
    )]
    dry_run: bool,
    #[arg(
        long,
        help = "Confirm and apply cleanup removal; required unless --dry-run is supplied"
    )]
    yes: bool,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct WorktreePruneStaleArgs {
    #[arg(
        long = "dry-run",
        help = "Preview missing and detached registrations without pruning them"
    )]
    dry_run: bool,
    #[arg(
        long,
        help = "Confirm and apply stale-registration pruning; required unless --dry-run is supplied"
    )]
    yes: bool,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct WorktreeListArgs {
    #[arg(skip = true)]
    json: bool,
    #[arg(
        long,
        help = "Verify live content and refresh derived runtime status for every worktree"
    )]
    refresh: bool,
}

#[derive(Args, Clone)]
struct WorktreeSyncArgs {
    #[arg(
        value_name = "NAME",
        help = "Registered worktree name; omit it to use the current runtime worktree binding"
    )]
    name: Option<String>,
    #[arg(
        long = "all",
        help = "Synchronize every live worktree to its own current branch; cannot be combined with NAME or --branch"
    )]
    all_worktrees: bool,
    #[arg(
        long = "branch",
        alias = "line",
        value_name = "BRANCH_NAME",
        help = "Synchronize one worktree to this branch head and make that branch current"
    )]
    line_name: Option<String>,
    #[arg(long, help = "Overwrite unsaved changes while synchronizing")]
    force: bool,
    #[arg(
        long = "dry-run",
        help = "Preview complete restore plans without synchronizing content or metadata"
    )]
    dry_run: bool,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct WorktreeRecreateArgs {
    #[arg(
        value_name = "NAME",
        help = "Missing registered Task worktree name; omit it to use the current runtime binding"
    )]
    name: Option<String>,
    #[arg(
        long = "dry-run",
        help = "Validate recovery candidates, path, and alias without recreating the worktree"
    )]
    dry_run: bool,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct WorktreeRecoverTaskArgs {
    #[arg(value_name = "TASK_ID", help = "Existing remote Task ID to recover")]
    task_id: String,
    #[arg(
        long,
        value_name = "INTERNAL_WORK_REF",
        hide = true,
        help = "Compatibility-only internal work reference"
    )]
    change: Option<String>,
    #[arg(
        long,
        value_name = "REMOTE",
        help = "Configured remote name; omit it to use the effective default remote"
    )]
    remote: Option<String>,
    #[arg(
        long = "dry-run",
        help = "Validate remote identity, local commits, and placement without creating a worktree"
    )]
    dry_run: bool,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct WorktreeRestoreOwnedHeadArgs {
    #[arg(
        value_name = "NAME",
        help = "Task-bound worktree name; omit it to use the current runtime worktree binding"
    )]
    name: Option<String>,
    #[arg(
        long = "dry-run",
        help = "Report the retained owned head and dropped foreign commits without restoring"
    )]
    dry_run: bool,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct WorktreeRebaseArgs {
    #[arg(
        value_name = "NAME",
        help = "Registered worktree name; omit it to use the current runtime worktree binding"
    )]
    name: Option<String>,
    #[arg(
        long = "onto",
        value_name = "BRANCH_NAME",
        help = "Target base branch for a new rebase; omit it to use recorded target metadata"
    )]
    onto_line: Option<String>,
    #[arg(
        long = "continue",
        help = "commit the resolved conflicted workspace and complete its rebase"
    )]
    continue_rebase: bool,
    #[arg(
        long = "abort",
        help = "Discard conflicted workspace resolution and restore the original head"
    )]
    abort_rebase: bool,
    #[arg(
        long = "dry-run",
        help = "Preview a new rebase plan; cannot be combined with --continue or --abort"
    )]
    dry_run: bool,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct WorktreeRemoveArgs {
    #[arg(
        value_name = "NAME",
        help = "One or more registered worktree names; mutually exclusive with --all-stale"
    )]
    names: Vec<String>,
    #[arg(
        long = "all-stale",
        help = "Prune every missing or detached registration; cannot be combined with names, --delete-path, or --force"
    )]
    all_stale: bool,
    #[arg(
        long = "delete-path",
        help = "Also delete each physical worktree path and managed Task Cargo build cache"
    )]
    delete_path: bool,
    #[arg(
        long,
        help = "Permit explicit removal of dirty worktrees; does not bypass other safety checks"
    )]
    force: bool,
    #[arg(
        long = "dry-run",
        help = "Preview exact removals without changing paths, aliases, or registrations"
    )]
    dry_run: bool,
    #[arg(
        long,
        help = "Confirm and apply worktree removal; required unless --dry-run is supplied"
    )]
    yes: bool,
    #[arg(skip = true)]
    json: bool,
}

#[derive(Args, Clone)]
struct WorkflowGuideArgs {
    topic: Option<String>,
}

#[derive(Args, Clone)]
struct WorkflowReconcileArgs {
    #[arg(long)]
    remote: Option<String>,
    #[arg(
        long,
        value_name = "TASK_ID",
        help = "Limit reconciliation to one exact Task."
    )]
    task: Option<String>,
    #[arg(long, conflicts_with = "apply")]
    dry_run: bool,
    #[arg(long, conflicts_with = "dry_run")]
    apply: bool,
    #[arg(long = "safe-only")]
    safe_only: bool,
    #[arg(
        long,
        requires = "apply",
        conflicts_with = "dry_run",
        help = "Run one bounded remote-worker reconciliation pass; implies --safe-only and requires a selected or default remote"
    )]
    scheduled: bool,
    #[arg(long, default_value_t = 100)]
    limit: usize,
}

#[derive(Args, Clone)]
struct WorkflowReadyArgs {
    #[arg(value_name = "TASK_ID", help = "Task to check or prepare for review.")]
    change_id: String,
    #[arg(long)]
    apply: bool,
    #[arg(
        long = "commit-message",
        alias = "snapshot-message",
        value_name = "COMMIT_MESSAGE",
        requires = "apply"
    )]
    snapshot_message: Option<String>,
    #[arg(long, requires = "apply")]
    summary: Option<String>,
    #[arg(
        long,
        requires = "apply",
        help = "Manual verification: unknown, pending, pass or fail; actual required CI is independent."
    )]
    tests: Option<String>,
    #[arg(
        long,
        requires = "apply",
        help = "Explicit --lint is unsupported by remote compact Attestations."
    )]
    lint: Option<String>,
    #[arg(
        long,
        requires = "apply",
        help = "Explicit --security is unsupported by remote compact Attestations."
    )]
    security: Option<String>,
    #[arg(
        long,
        requires = "apply",
        help = "Explicit --license is unsupported by remote compact Attestations."
    )]
    license: Option<String>,
    #[arg(long = "author-mode", requires = "apply")]
    author_mode: Option<ConfigAuthorModeArg>,
    #[arg(
        long,
        requires = "apply",
        help = "Explicit --model is unsupported by remote compact Attestations."
    )]
    model: Option<String>,
    #[arg(
        long = "run-ci-once",
        requires = "apply",
        help = "When Patchset CI is queued with no runner claiming it, run one dedicated `ait-runner serve --once` here and re-apply ready so the CI result is attested in this invocation"
    )]
    run_ci_once: bool,
    #[arg(skip = true)]
    json: bool,
    #[arg(
        long,
        value_name = "PATH",
        help = "Exact JSON identity of a formal Patchset or a package hash/Job, Repository and base/final commits."
    )]
    expected_identity: Option<PathBuf>,
    #[arg(long)]
    remote: Option<String>,
}

#[derive(Args, Clone)]
struct WorkflowFinishArgs {
    #[arg(
        long,
        requires = "apply",
        help = "Acting AI Reviewer's own name for code review and permitted automatic Task approval."
    )]
    reviewer: Option<String>,
    #[arg(
        value_name = "TASK_ID",
        help = "Task to inspect or finish through reviewer-owned remote closeout."
    )]
    change_id: String,
    #[arg(
        long,
        help = "Apply the safe next reviewer, policy, and atomic closeout actions instead of only showing state."
    )]
    apply: bool,
    #[arg(
        long = "review-message",
        requires = "apply",
        help = "Structured exact-Patchset AI review summary authored by the acting Reviewer."
    )]
    review_message: Option<String>,
    #[arg(skip = true)]
    json: bool,
    #[arg(
        long,
        value_name = "PATH",
        help = "JSON identity to validate through guarded atomic closeout; requires server support."
    )]
    expected_identity: Option<PathBuf>,
    #[arg(
        long,
        help = "Use the named remote instead of the configured default remote."
    )]
    remote: Option<String>,
}

fn parse_positive_line(value: &str) -> Result<usize, String> {
    let line = value
        .parse::<usize>()
        .map_err(|_| "line number must be a positive integer".to_string())?;
    if line == 0 {
        return Err("line number must be 1 or greater".to_string());
    }
    Ok(line)
}

fn parse_positive_usize(value: &str) -> Result<usize, String> {
    let number = value
        .parse::<usize>()
        .map_err(|_| "value must be a positive integer".to_string())?;
    if number == 0 {
        return Err("value must be 1 or greater".to_string());
    }
    Ok(number)
}

fn parse_review_patchset_selector(value: &str) -> Result<String, String> {
    crate::binding_review::validate_review_patchset_selector(value)
}

fn parse_exact_patchset_id(value: &str) -> Result<String, String> {
    crate::binding_review::validate_public_patchset_argument(value)
}

fn parse_task_or_legacy_work_reference(value: &str) -> Result<String, String> {
    let value = value.trim();
    if value.is_empty() || value.chars().all(|character| character.is_ascii_digit()) {
        return Err("Task ID must be non-empty and non-numeric".to_string());
    }
    Ok(value.to_string())
}
