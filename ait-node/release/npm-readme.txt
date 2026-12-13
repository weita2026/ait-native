# ait-native

AIT turns an ordinary coding request into an isolated, sprint-bound repository
change with validation evidence and a recoverable closeout path. It is for
individual developers and maintainers who use coding agents and want the work
to remain reviewable without inventing a workflow for every repository.

AIT is repository-language-neutral. It does not detect or change behavior for
Python, Node.js, Rust, Java, or any other project type.

Official website: <https://ait-native.dev/>

## Install and initialize

```sh
npm install --global @wa120/ait-native@@AIT_NPM_VERSION@
ait init
```

Run `ait init` once inside the repository your coding agent will change. Then
ask for the outcome normally; for example, “Update the login flow, preserve
public behavior, and add the relevant tests.”

## What initialization provides

- Repository-local AIT authority and a generated `AGENTS.md` workflow router.
- Sprint-backed Task creation and a dedicated worktree for each code change.
- Commits, validation evidence, regression attribution through `ait blame`,
  and recoverable Task finish closeout.
- An inactive server boundary: local work does not require a running
  `ait-server`.

The generated `AGENTS.md` block is authoritative for the repository. Describe
the result to your coding agent normally; it reads that contract and follows
the configured local or reviewed closeout path.

For a reviewed remote flow, the author prepares the exact Patchset with
`ait workflow ready <task-id> --apply`; the reviewer records the decision
and finishes it with `ait workflow finish <task-id> --apply`.
Ordinary remote and package CI uses the Server's resident Worker without
implicitly starting a local Runner. Explicit `--run-ci-once` selects only the
original ready operation's Worker Job. Pending or failed CI blocks Finish.

## Node.js API

`@wa120/ait-native` also provides the direct in-process Node-API binding for
the Rust-owned AIT runtime. JavaScript and TypeScript load the package-owned
`native/ait_napi.node`; the package does not launch an `ait` executable.

```js
import { NativeRuntime } from "@wa120/ait-native";

const ait = new NativeRuntime();
console.log(ait.bindingInfo());
console.log(ait.taskWorkflowConfigShow("/path/to/repository"));
```

Core CLI services and supported Agent Teams contacts and session operations
use the same in-process binding.

## Package boundary

The package installs one `ait` JavaScript CLI backed by the same addon.
JavaScript parses terminal arguments and calls named N-API functions. It does
not forward arguments to Rust CLI parsing or dispatch. `ait-server`
is distributed separately and is not part of npm. Runtime code does not use
install hooks, downloads, project-language detection, or `child_process`
transport.

The source authority for the language CLI boundary is
`ait-core/docs/cli_result_contract_v1.md`. The staged CLI emits one compact
`ait-cli-result/v2` JSON result and a trailing newline on stdout, including
help, version and handled errors. Progress uses structured stderr events.
The native completion preserves the operation's outcome and process exit
independently. `--json`, `--full` and `--include-text` are removed options;
using them returns an actionable error before work begins. Commit text
diffs are included by default, with `--max-bytes` retaining its generation bound.
Published 1.2.0 artifacts retain their original output contract.

Task admission defaults to main. Use `--target-branch NAME` for an independent
local branch. The former `--target-line` spelling is rejected before mutation.
Direct remote admission accepts main. The native binding preserves the selected
target through later commits, finish and recovery.
Start sprint-bound work from the card's exact item ref:

```sh
ait task start --from docs/sprints/work.md#work/step --intent "Implement the planned step" --local
```

Normal `ait git export TARGET` exports every headed branch, every Tag and
their required commit history. The export-only `--all-branches-and-tags` and
`--all-lines-and-tags` options are removed. Explicit `--generation` and
`--git-object` selection and Git import retain their existing behavior.

The commit/branch vocabulary update is staged for a matching release. It does
not establish publication. In that version, use `ait commit <TASK_ID> -m MESSAGE`
to record work, `ait commit list|show|diff` for history, and
`ait branch create NAME --from-commit ID` for branches. A Task may record several
commits. Branch switch without --restore only selects; --restore also restores
workspace files. The migrated CLI shows CMT- followed by the original 12
hexadecimal digits. Both CMT- and SNP- inputs identify the same commit.
Persistent native records and historical evidence retain their original identities.
File line numbers and commit restore-lines keep their original meaning.

Use the canonical Commit and Branch commands and VCS options. The retired
snapshot/line commands and VCS option aliases are rejected before mutation;
file-line selectors such as blame --line remain available.
Published Snapshot/Line SDK compatibility APIs remain available. cliCommandInventory() lists the
named CLI methods and their request schemas. readCliCapture validates
recorded pre-envelope/v1/v2 results against explicit producer-operation context
and returns the same value. It never renames fields, IDs, wire evidence or user
text. A package version alone does not prove the native interface is present.

`cliTaskFinish` returns the canonical CLI completion and exact local receipt.
`taskWorkflowTaskFinish` uses public Finish fields; the published low-level
`taskWorkflowTaskLand` API retains its native result model. Finish helpers keep
their published Land aliases. Verify the exact receipt and `result_commit_id`
before treating an apply as successful, and retry closeout with the same Task.

The complete product, platform, source, and licensing contract is published
at <https://github.com/weita2026/ait-native/blob/main/docs/distribution.md>.
