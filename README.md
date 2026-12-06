# AIT

**[English](README.md)** · [简体中文](README_CN.md) · [繁體中文](README_ZH.md)

**AIT is AI-native version control for agent teams.** From coding agents to work orders across industries, every agent delivery is verifiable and traceable. In public single-agent coding benchmarks, it also used fewer tokens.

[![Latest stable release](https://img.shields.io/github/v/release/weita2026/ait-native?label=stable)](https://github.com/weita2026/ait-native/releases)
[![Documentation](https://img.shields.io/badge/docs-ait--native.dev-0ea5e9)](https://ait-native.dev/)
[![License](https://img.shields.io/badge/license-Apache--2.0%20%2B%20AGPL--3.0--only-22c55e)](#license-map)

**[Try your first Task](https://ait-native.dev/local-quickstart/#first-task)** ·
[Watch the demo](https://ait-native.dev/demo/#in-action) ·
[1.2.1 manuals](https://ait-native.dev/technical/1.2.1/) ·
[Release status](https://ait-native.dev/proof/) ·
[Get help](https://github.com/weita2026/ait-native/discussions)

[简体中文入门](https://ait-native.dev/zh-cn/local-quickstart/#first-task) ·
[繁體中文入門](https://ait-native.dev/zh-tw/local-quickstart/#first-task)

Current stable: **[1.2.1](https://github.com/weita2026/ait-native/releases/tag/v1.2.1)**, published 2026-12-04. Free local repository workflow. Works with your own agents and local or cloud models (**Codex, Claude, Gemini, and OpenCode**); AIT bundles neither models nor coding agents.

---

## How AIT Works for You

**You do not have to operate a CLI—not even for setup.** Tell your AI agent to install AIT, initialize your project, switch modes, and handle your requests. After setup, AIT generates live workflow instructions in `AGENTS.md` and `CLAUDE.md` so your agent runs every step automatically in a separate workspace while you stay in charge of intent, review, and approval. *(Developers and CI operators can also call `ait`, Python/Node SDKs, or optional server/runner infrastructure directly.)*

### Built for Three Ways People Work with AI Agents

| | Coding-Agent Developers & Maintainers | Vibe Coding Users | White-Collar Agent Teams |
| --- | --- | --- | --- |
| **Core promise** | **Ship parallel coding-agent work with zero integration guesswork: every change stays bound to intent, independently reviewed, and traceable via `ait blame`.** | **Every change your agent makes can be reviewed first, traced, and undone.** | **Every agent deliverable has a work order, an owner, and a traceable source.** |
| **Pain solved** | Giant agent updates hiding intent, disconnected tickets, manual multi-agent Git integration bottlenecks, specs lost after chat compaction, slow regression triage, and agents wasting tokens guessing state. | Not seeing what the agent actually changed, not knowing which version last worked, and not being able to cleanly undo a broken edit. | Not knowing who is responsible for an agent deliverable, which work order it answers, or which version passed review. |
| **How it works** | Defaults to work-order mode (`sprint on`): binds each Markdown sprint card item to an isolated Task workspace, saves immutable versions, runs repository checks and independent review, brings compatible parallel work up to date, and applies the reviewed version. | Starts a Task in a separate workspace, saves versions, and applies only after review. Use basic delivery (`sprint off`) for quick tweaks, or switch to work-order mode (`sprint on`) for larger changes needing acceptance criteria. | Each clerical or document request becomes a Markdown work order bound to a Task. Bundled role templates assign owners to prepare, review, and deliver versioned documents in your repository. |
| **What you get** | Proven reviewed-equals-applied delivery across parallel agents, durable intent across compaction, line-level `ait blame` regression triage, measured single-agent token savings, direct PyO3/Node-API SDKs, explicit Git import/export, and optional `ait-server`/`ait-runner` CI. | Review exact changes before applying, **undo** a bad update back to an earlier working version, and trace any broken line back to the request that created it. | Independent review before delivery plus a clear record of which work order, role, and version was approved. *(Note: agent teams use more tokens than a single agent; token savings apply to single-agent coding only.)* |
| **Current scope & limits** | Separate workspaces are a workflow boundary, not an OS sandbox; clean updates do not prove semantic correctness; multi-agent short tasks use more tokens than single-agent sessions. | Local repository workflow through Codex, Claude, Gemini, or OpenCode. No browser interface today. Separate workspaces are a workflow boundary, not an OS sandbox. | Ships 8 starting industry templates and 82 role templates (IDs `1–8`; `0` keeps the default software flow—your agent activates the one you pick). Templates prepare role seats only—no ERP/external permissions, no live integrations, and no published non-software customer outcomes yet. Payments, legal sign-off, quality approval, and production release stay with people. |

> **Eight starting industry templates:** manufacturing, wholesale and retail, software and information services, finance and insurance, professional and technical services, transport and warehousing, media and publishing, and scientific research. *(Role templates `4–81` and industry docs are currently in Traditional Chinese; core roles `0–3` are in English.)*

---

## What `ait-native` Ships

`ait-native` is a Rust-native suite of five released components sharing one local engine (`ait-core`). Daily work runs offline on your machine with zero server setup; optional server and runner components are included passively for teams that opt into remote review or CI.

| Component | What it is | What you get |
| --- | --- | --- |
| **`ait`** | Core native Rust CLI & local engine | Offline version control and work-order governance: Markdown plans and work orders, separate workspaces per Task, immutable versions, review and delivery checks, `ait blame` tracing, compact local Binary DB storage, explicit Git import/export, auto-generated `AGENTS.md`/`CLAUDE.md`, and built-in Agent Teams (default + 8 industries / 82 roles). |
| **`ait-python`** (`PyPI: ait-native`) | Python CLI & direct PyO3 SDK | Install with `pip` to run `ait` or call the Rust core directly in-process from Python—no bundled server or external CLI subprocess. |
| **`ait-node`** (`npm: @wa120/ait-native`) | Node.js/TS CLI & direct Node-API SDK | Install with `npm` to run `ait` or call the Rust core directly in-process via native addons—no bundled server or external CLI subprocess. |
| **`ait-server`** | Optional self-hosted server | Multi-machine sync, shared review/policy authority, and CI job queue. Never starts automatically on install. |
| **`ait-runner`** | Optional CI execution runner | Leases queued jobs from `ait-server`, runs repository-defined checks, and reports verified results back to `ait-server`. |

```mermaid
flowchart LR
    User["People & AI Agents (Codex / Claude / Gemini / OpenCode)"]

    subgraph Local["Local Surfaces (Offline-Capable)"]
        CLI["ait (Native Rust CLI)"]
        PY["ait-python (PyPI: ait-native)"]
        NODE["ait-node (npm: @wa120/ait-native)"]
    end

    CORE["ait-core (Shared Rust Engine)"]
    REPO[("Local Repo (.ait Binary DB / Packs / Workspaces)")]
    GIT[("Git Repo (Explicit Import / Export)")]

    subgraph Remote["Optional Remote Infrastructure (Manual Start)"]
        SRV["ait-server (Sync / Review / Policy / CI Queue)"]
        RUN["ait-runner (Leases Jobs & Runs Checks)"]
    end

    User --> CLI
    User --> PY
    User --> NODE

    CLI -->|"native link"| CORE
    PY -->|"in-process PyO3"| CORE
    NODE -->|"in-process Node-API"| CORE

    CORE -->|"local authority"| REPO
    CORE -.->|"explicit interop"| GIT

    CORE -.->|"HTTP (optional sync & review)"| SRV
    RUN -->|"HTTP (lease job & report result)"| SRV
```

**Not yet public:** `aitk` (local read-only history viewer, awaiting six-platform proofs), `ait-web` browser editions (conditionally planned; no browser collaboration today), and any hosted/subscription cross-industry agent-team service (future roadmap only). See [Components](https://ait-native.dev/components/) and [Release Status](https://ait-native.dev/proof/).

---

## Three Core Values

1. **Verifiable — what passed review is what gets applied.**
   Each request stays bound to its Task and separate workspace. Independent review targets an exact saved version, and delivery applies that same version. When the main project moves ahead, compatible work is brought up to date and re-checked; real conflicts stop clearly for resolution. Missing checks or approval fail closed.
   - *Verified 1.2.1 example (`LT-0003`):* an OpenCode developer revised a change after feedback from a Codex reviewer; the reviewer approved `CMT-64E7D06BD661`, and local delivery applied that exact version.
   - *Boundary:* a clean update or review summary does not guarantee semantic correctness; humans keep final approval.

2. **Traceable — every change leads back to its request.**
   Every Task links the original request, saved versions, checks, reviews, and delivery outcome. When something breaks later, `ait blame` traces the affected line or document section back to the version and delivery context that introduced it.
   - *Boundary:* `ait blame` is read-only provenance—it does not record hidden model reasoning, auto-detect regressions, or repair code on its own.

3. **Fewer tokens — measured in single-agent coding benchmarks.**
   Because every `ait` command emits one compact JSON result with exact IDs, explicit workspaces, and clear next actions, agents spend fewer turns guessing workflow state and can recover their Task after context compaction.
   - *Scoped evidence:* across two completed 200-session GPT-5.6 Sol Max game-development campaigns, single-agent AIT used **~35–36% fewer provider-reported tokens** (workload median) than agent-managed local Git workspaces (`34.95%` baseline; `36.28%` sprint-on replication).
   - *Boundary:* scoped strictly to those frozen fixtures, named model, and sequential single-agent coding sessions—not a universal guarantee. **Do not expect fewer tokens from multi-agent teams** (short multi-agent runs use more tokens than a single agent).

---

## See It in Action

[![LT-0003: OpenCode revision, Codex review, and the same locally applied version](https://ait-native.dev/public/tour/1.2.1/en/ait-task-tour.gif)](https://ait-native.dev/demo/#in-action)

Edited replay of Task `LT-0003`: an OpenCode developer revises work after Codex review, and local delivery applies the exact approved version. Playback duration is not a performance benchmark. [Watch with captions and full transcript](https://ait-native.dev/demo/#in-action) · [Explore parallel-work and regression scenarios](https://ait-native.dev/demo/#demo-scene).

---

## Quick Start (Ask Your Agent—No Terminal Commands Needed)

Open your project folder in **Codex, Claude, Gemini, or OpenCode**, and ask your agent to install AIT, initialize the project, and choose the right mode for you.

### 1. Paste One Setup Prompt to Your Agent

- **Coding-agent developers & maintainers (work orders, parallel workspaces, independent review — default):**
  > Install `ait-native` 1.2.1 on this machine (check https://ait-native.dev/local-quickstart/; on Windows use GitHub Release v1.2.1, PyPI, or npm while WinGet 1.2.1 is pending review), run `ait init` in this project, set my user name to `"<your-name>"`, and keep work-order mode (`sprint on`). Follow the generated `AGENTS.md` / `CLAUDE.md` instructions for every Task.

- **Vibe coding users (quick changes, review & undo, no formal work order):**
  > Install `ait-native` 1.2.1 on this machine (check https://ait-native.dev/local-quickstart/; on Windows use GitHub Release v1.2.1, PyPI, or npm while WinGet 1.2.1 is pending review), run `ait init` in this project, set my user name to `"<your-name>"`, and switch to basic delivery mode (`sprint off`). Follow the generated `AGENTS.md` / `CLAUDE.md` instructions for all changes.

- **White-collar / cross-industry agent teams (8 starting industries):**
  > Install `ait-native` 1.2.1 on this machine (see https://ait-native.dev/local-quickstart/), run `ait init` in this project, set my user name to `"<your-name>"`, and enable the `<your industry>` template (IDs `1–8`). Follow the generated `AGENTS.md` / `CLAUDE.md` instructions.

Your agent installs `ait`, initializes the local `.ait` repository, configures your mode automatically, and regenerates `AGENTS.md` / `CLAUDE.md` so every future turn stays on the right workflow without you touching a CLI.

### 2. Describe Your Request—and Switch Modes, Review, Trace, or Undo in Plain Language

- **Give normal requests:** tell your agent what to build, refactor, edit, or draft. It automatically works in a separate workspace, saves versions, runs your project's checks, and asks for your approval before applying.
- **Switch modes anytime:** tell your agent *"switch to work-order mode for this larger change"* or *"switch to quick mode for small tweaks"*—it updates AIT config and `AGENTS.md` / `CLAUDE.md` automatically.
- **Review, trace, or undo anytime:** ask your agent to show what changed before applying, trace which request introduced a broken line (`ait blame`), or **undo** an unwanted update back to an earlier working version.
- **Want a 5-minute guided sandbox first?** Download the [first-task example ZIP](https://ait-native.dev/downloads/ait-first-task.zip) ([SHA-256](https://ait-native.dev/downloads/ait-first-task.sha256)), open it in your agent, and follow the [interactive first-Task guide](https://ait-native.dev/local-quickstart/#first-task).

Your repository stays language-neutral: AIT never detects project languages or guesses build, test, or ignore rules—your repository supplies them explicitly, and you can import from or export to Git at any time.

<details>
<summary>Manual terminal commands (for developers, operators, or CI scripts)</summary>

GitHub Releases, PyPI, npm, Homebrew, APT, and GHCR OCI serve **1.2.1** ([WinGet 1.2.1 PR 497471](https://github.com/microsoft/winget-pkgs/pull/497471) is pending review). Full channel instructions live in the [Quickstart](https://ait-native.dev/local-quickstart/) and [Release Status](https://ait-native.dev/proof/).

```sh
# Install via Python (3.11+) or Node.js (20+) — or use Homebrew / APT / GitHub Releases
python -m pip install ait-native==1.2.1
# npm install --global @wa120/ait-native@1.2.1

# Verify and initialize
ait --version
cd your-project
ait init
ait config set --user-name "your-name"

# Optional mode switches
ait config set --sprint on           # work-order mode (default)
ait config set --sprint off          # basic delivery (quick vibe coding)
ait config set --industry <1..8>     # cross-industry agent-team template (0 = default software)
```

</details>

---

## Why AIT Beyond Separate Workspaces?

| Question you need to answer | What AIT gives you |
| --- | --- |
| Which request and acceptance criteria belong to this change? | Every Task stays bound to its Markdown request and acceptance criteria—even after chat context compaction. |
| How do multiple agents integrate cleanly without manual Git choreography? | Each Task owns an isolated workspace; compatible updates are brought up to date and re-checked, while real conflicts halt cleanly. |
| Did the approved version actually get applied? | Review, checks, and delivery target one exact immutable version; missing evidence or approval fails closed. |
| What if my agent broke something? | `ait blame` traces lines back to the request and delivery context, and you can undo to a prior working version. |
| Can I keep using Git and my current agents? | Yes. AIT works alongside Git (explicit import/export) and your existing Codex, Claude, Gemini, or OpenCode setup. |

---

## Measured Against Local Git Workspaces (Single-Agent Coding)

Two separately published 200-session campaigns compared AIT against agent-managed local Git worktrees using **GPT-5.6 Sol Max** across the same five frozen game-development fixtures (100 fresh AIT sessions vs 100 fresh Git sessions each, 100/100 functional acceptance in every treatment):

| Campaign | Mode | Effective sessions | Workload-median token saving (95% CI) | Workload-median elapsed saving |
| --- | --- | ---: | ---: | ---: |
| Released 1.1.0 baseline | Sprint off | 100 AIT + 100 Git | **34.95%** (27.85%–39.77%) | **21.04%** |
| Natural-inspection replication | Sprint on | 100 AIT + 100 Git | **36.28%** (28.26%–41.83%) | **15.22%** |

These results are scoped strictly to the named model, frozen fixtures, and sequential single-agent sessions. They do not measure parallel throughput or multi-agent teams and do not guarantee savings on every repository.

<details>
<summary>Benchmark methodology, exclusions, and incomplete Claude Fable checkpoint</summary>

- **Totals & exclusions:** The 1.1.0 baseline used `46,300,272` AIT tokens vs `70,140,925` Git tokens (`33.99%` lower; 201 executed sessions, 1 disclosed functional exclusion). The sprint-on replication used `45,432,262` vs `71,238,660` (`36.23%` lower; 203 executed sessions, 3 disclosed exclusions). Workload-median figures above are the primary metrics; pooled totals are descriptive.
- **Non-causal repeats:** The two campaigns share fixture bytes, workload matrix, model pin, and symmetric read-only inspection rules, while differing in prompts, subject binary, seed, and date. Treat them as convergent replications—never pool observations or attribute the `1.33` percentage-point delta causally to sprint mode.
- **Evidence links:** [Released baseline evidence](https://github.com/weita2026/ait-native/tree/v1.1.0/ait-core/release/benchmarks/game-v1-g56s-max-complete200-fx27-20260826) · [Sprint-on replication evidence](https://github.com/weita2026/ait-native/tree/benchmark-sprint-on-20260829/ait-core/release/benchmarks/game-v1-g56s-max-sprint-on-natural-complete200-20260828).
- **Claude Fable incomplete checkpoint (`claim_eligible=false`):** Recorded progress is `22/200` sessions (latest balanced view `20/200`, 2 pairs per workload across `GD-01`–`GD-05`, workload-median `20.32%`, bootstrap CI95 `6.57%`–`25.93%` with per-workload CIs crossing zero). Published for transparency only—not a completed campaign or product claim.

</details>

---

## Technical Reference, Channels, Migration & Source Builds

<details>
<summary>Why I Built AIT (the six problems behind AIT)</summary>

1. **AI agents often produce one giant update that hides intent.** History should organize around meaningful Tasks, not random save points.
2. **A work order should become real governed execution.** The request, agent, work, verification, and delivery belong to one lifecycle.
3. **Traditional Git workflows were built around human pacing.** Repeating manual staging, committing, and updating choreography across multiple agents becomes a bottleneck.
4. **Markdown should stay connected to execution.** Checklists and acceptance criteria written in Markdown should bind directly to the delivered versions.
5. **Regression triage should not require digging through old chats.** Linking request, version, review, and delivery context makes `ait blame` an immediate starting point.
6. **Agent-facing interfaces should minimize guesswork.** Stable syntax, compact structured JSON results, explicit workspaces, and clear next actions reduce retries while humans keep final authority.

</details>

<details>
<summary>Install routes and package contents (1.2.1)</summary>

| Route | Installed surface |
| --- | --- |
| PyPI `ait-native` | Python `ait` CLI and typed PyO3 bindings calling Rust in-process; no standalone native CLI, Server, or Runner binary. |
| npm `@wa120/ait-native` | JS/TS API, platform Node-API addon (`native/ait_napi.node`), and JS `ait` CLI calling Rust in-process; no standalone native CLI, Server, or Runner binary. |
| Homebrew | Native three-command bundle (`ait`, `ait-server`, `ait-runner`); zero background processes started on install. |
| APT | `ait-native` owns `ait`, `ait-server`, and `ait-runner` (`ait-runner` package is a dependency-only transition alias); packaged service is server-only. |
| WinGet | `1.2.0` ([PR 468379](https://github.com/microsoft/winget-pkgs/pull/468379)) merged; `1.2.1` ([PR 497471](https://github.com/microsoft/winget-pkgs/pull/497471)) pending community review. Use GitHub Release Windows archives until listed. |
| GHCR OCI | Separate `ait-server` and `ait-runner` images tagged `1.2.1` and `latest`. |
| GitHub Release | Checksum-bound (`SHA256SUMS`) native archives and package assets for all declared platforms. |

*Historical exception:* immutable `1.1.0` Homebrew, APT, and WinGet bundles contained `ait` + `ait-server` (with APT packaging `ait-runner` separately). All subsequent native families bundle all three commands.

</details>

<details>
<summary>Upgrading from 1.2.0 to 1.2.1 & 1.2.1 technical manuals</summary>

- **Public vocabulary (`commit` & `branch`):** 1.2.1 uses `ait commit TASK_ID -m MESSAGE`, `ait commit list|show|diff|ancestry|revert`, `ait branch create NAME --from-commit ID`, and `ait branch switch NAME [--restore]`. Commit IDs display `CMT-` + 12 hex digits (`SNP-` resolves to the same commit; `snapshot` and `line` remain transition aliases). Standalone checkpointing without a Task ID no longer works.
- **Compact JSON by default (`ait-cli-result/v2`):** every command emits one compact JSON document on stdout; `--json`, `--full`, and `--include-text` are removed.
- **Removed `ait task quick`:** start governed work with `ait task start --from <card>#<ref> --intent "<intent>"` (or configure `--sprint off` for non-card Tasks).
- **Retired standalone chat commands & SDK:** standalone `ait-agent` and `ait-agent-worker` were excluded in 1.2.0, and 1.2.1 removes the retired standalone `ait-agent` SDK (`AgentClient`, `AgentCapabilities`) from Python and Node packages. Agent Teams and core bindings remain supported.
- **1.2.1 HTML manuals:** [Technical Hub](https://ait-native.dev/technical/1.2.1/) · [Command Directory](https://ait-native.dev/technical/1.2.1/cli/reference/) · [Native CLI & Git Interop](https://ait-native.dev/technical/1.2.1/cli/reference/ait/) · [Agent Teams](https://ait-native.dev/technical/1.2.1/agent-teams/) · [Python](https://ait-native.dev/technical/1.2.1/integrations/python/) · [Node.js](https://ait-native.dev/technical/1.2.1/integrations/node/).
- **1.2.1 PDF editions:** [Usage Manual PDF](https://ait-native.dev/technical/1.2.1/#user-manual-pdf) · [Command Manual PDF](https://ait-native.dev/technical/1.2.1/#command-manual-pdf) · [Agent Teams PDF](https://ait-native.dev/technical/1.2.1/#agent-teams-pdf).

</details>

<details>
<summary>Build this source tree</summary>

Source tag: **v1.2.1** (`ait-monorepo-source.json` records exact exported component commits).

```sh
# macOS / Linux
./build-release.sh
```

```powershell
# Windows PowerShell
.\build-release.ps1
```

Produces local native commands, a direct PyO3 Python wheel, the portable JS/TS package, and the host's Node-API addon under `dist/source-build/` (non-publishable local outputs; official releases promote separately qualified artifacts). For Node.js, `import { NativeRuntime } from "@wa120/ait-native"` loads package-owned `native/ait_napi.node` in-process and does not locate or launch a child executable.

</details>

---

## Feedback & Community

[Ask a question or share a workflow](https://github.com/weita2026/ait-native/discussions) · [Report a bug](https://github.com/weita2026/ait-native/issues/new/choose)

Tell us whether your first Task succeeded, whether undo and blame worked as expected, and where you needed help. Share only information you can publish.

## License Map

The root [`LICENSE`](LICENSE) is explicit: root release controls, documentation, `ait-core/**`, `ait-runner/**`, `ait-python/**`, and `ait-node/**` are Apache-2.0. The sole component exception is `ait-server/**`, which is AGPL-3.0-only. Each component subtree keeps its exact `LICENSE` and `NOTICE`; bundling does not relicense either component. Detailed packaging, source, build, and license rules live in [`docs/distribution.md`](docs/distribution.md).
