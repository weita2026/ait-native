# ait-native Distribution Contract [plan-ref: ait-native-distribution/root]

Authority: public product distribution contract for `ait-native`. Published
stable family identity and per-channel availability are tracked below and on
[Release Status](https://ait-native.dev/proof/); immutable earlier release
families (`1.0.0`–`1.2.0`) remain archived in their tagged GitHub Releases.

The public source export includes this distribution contract only and never
exports internal planning, governance, or release-SOP documents.

## Current Stable Release Identity

- **Product:** `ait-native`
- **Current stable version:** **1.2.1** (published `2026-12-04`; tag `v1.2.1`,
  family `REL-FAM-EAFEB12313896F90`, frozen public source commit
  `af275c842ffc2614cecb1cf64f8ff99c7e2ddea3`)
- **Public CLI contract:** public vocabulary uses `commit`, `branch`, and
  `finish` (`CMT-` display prefix; lockfiles and wire records retain `SNP-`).
  Every command prints one compact `ait-cli-result/v2` JSON document on stdout
  by default; `--json`, `--full`, and `--include-text` are removed and fail
  closed before execution.
- **Verified channel availability:**
  - GitHub Release (`latest` / `v1.2.1`): published (`SHA256SUMS` verified)
  - PyPI (`ait-native==1.2.1`): published (direct PyO3 Python CLI/binding only;
    no standalone native Server/Runner payloads)
  - npm (`@wa120/ait-native@1.2.1` + 6 platform packages, `latest` = `1.2.1`):
    published (direct Node-API JS/TS CLI/binding only; no bundled Server)
  - Homebrew (`ait-native` `v1.2.1`): published (`ait`, `ait-server`,
    `ait-runner`)
  - Signed apt (`stable`, `amd64`/`arm64`, `1.2.1`): published (`ait-native`
    owns `ait`, `ait-server`, `ait-runner`; `ait-runner` package is a
    dependency-only transition alias)
  - GHCR (`ghcr.io/weita2026/ait-server:1.2.1` and `ait-runner:1.2.1`, matching
    `:latest`): published
  - WinGet (`Weita.AitNative` `1.2.1`, PR `497471`): **pending community review**
    (use GitHub Release `v1.2.1` Windows archives or attached manifests until
    `winget search --id Weita.AitNative --exact` resolves `1.2.1`)

Live channel status is tracked on [Release Status](https://ait-native.dev/proof/).
Source completion or a merged PR alone does not establish channel availability;
every channel requires published readback.

## Release Family

One frozen release manifest binds every component, platform artifact, package
identity, source revision, license, checksum, signature, and clean-host receipt.
No component may drift to an independent semantic version while claiming
membership in a compatibility family.

### Internal authority and public source layout

AIT maintains five independent internal source authorities whose selected
commits/Snapshots feed component builds and receipts:

```text
ait-core     ait-server     ait-runner     ait-python     ait-node
```

Public GitHub source uses one repository (`weita2026/ait-native`), one release
commit, and one immutable family tag. The deterministic exported tree has fixed
paths:

```text
ait-native/
├── .gitattributes
├── .github/
│   ├── DISCUSSION_TEMPLATE/
│   ├── ISSUE_TEMPLATE/
│   ├── PULL_REQUEST_TEMPLATE.md
│   ├── release.yml
│   ├── social-preview.png
│   └── workflows/
├── CITATION.cff
├── CODE_OF_CONDUCT.md
├── CONTRIBUTING.md
├── LICENSE
├── LICENSES/
├── NOTICE
├── SECURITY.md
├── SUPPORT.md
├── ait-core/
├── ait-server/
├── ait-runner/
├── ait-python/
├── ait-node/
├── ait-release-family.json
├── ait-monorepo-source.json
├── build-release.mjs
├── build-release.sh
├── build-release.ps1
├── ci/
└── docs/distribution.md
```

- `ait-monorepo-source.json` maps each direct component subtree to its internal
  Snapshot, manifest hash, creation time, license, components, source-cache
  digest, pre-transform digest, and exported digest, plus the coordinator
  Snapshot identifying the v3 family candidate. `source_repository` and
  `source_snapshot` in receipts continue to name the five internal authorities.
- Root `ci/` contains only the reviewed release controls projected from the
  coordinator; they are never overlaid into `ait-core/`.
- The export contains no Git submodule, operational state, or task worktree. Its
  sole `.ait-external` source exception is Runner's declared immutable Core
  dependency at `ait-runner/.ait-external/ait-core`.
- Only two declared source rewrites are permitted:
  1. `runner-core-path/v1` rewrites `ait-runner/Cargo.toml` to
     `../ait-core/rust/crates/ait-core` only when source-byte and executable-mode
     equivalence holds; otherwise Runner retains `.ait-external/ait-core/rust/crates/ait-core`.
  2. The Python rewrite updates `ait-python/pyproject.toml` to
     `../ait-core/rust/crates/ait-py/Cargo.toml`.
  Any missing, repeated, already-transformed, or undeclared rewrite fails closed.
- Root `.gitattributes` is strictly `* -text` so validated bytes stay identical
  across Windows, macOS, and Linux even with `core.autocrlf=true`.

A clean tagged checkout validates and builds for the current host without an AIT
server:

```text
git clone --branch v1.2.1 https://github.com/weita2026/ait-native.git
cd ait-native
./build-release.sh
```

Windows uses `build-release.ps1`. Locally synthesized build outputs are marked
`publishable: false` and cannot replace protected receipts or be uploaded by
`ait release`. Security reports use private vulnerability reporting rather than
public issues or Discussions.

## Distribution Objective

Deliver the same admitted `ait-native` AI-native version control and multi-agent
governance experience across operating-system package managers and language
registries, with no channel presenting a separate implementation or stale
workflow contract.

### Repository-language neutrality

`ait` does not identify project types or programming languages. It applies the
same explicit command, repository, branch, commit, Task, Change, Plan, and
validation contracts across Python, Node.js, .NET, PHP, C, C++, Java,
mixed-language, and non-code / cross-industry repositories. Repositories declare
their own commands and CI policies; AIT never scans manifests or selects hidden
framework profiles.

### Shortest installed workflow

```text
cd <repository>
ait init
```

`ait init` writes or refreshes the generated AIT workflow block in `AGENTS.md`
(and `CLAUDE.md` when configured). Optional industry provisioning uses
`ait config set --industry <0..8>`. Agents then follow the generated effective
route: record Markdown via `ait plan sync`, bind governed work via sprint cards
and Task worktrees, execute repository-authored checks, record commits, and
finish through the declared local or remote closeout path without bypassing
Review, Policy, or CI.

Distribution serves three distinct roles:

- **OS bundles (Homebrew, apt, WinGet):** install admitted `ait`, `ait-server`,
  and `ait-runner` executables together.
- **Language registries (PyPI `ait-native`, npm `@wa120/ait-native`):** expose
  direct in-process PyO3 / Node-API bindings and language-native `ait` CLIs
  without bundling `ait-server` or `ait-runner`.
- **Direct artifacts (GitHub Release, OCI):** expose exact native archives and
  immutable container images for verification and deployment.

An installer or bundle envelope is never a separate product component: it ships
or depends only on admitted bytes from one frozen family and never downloads,
rebuilds, or reinterprets the native runtime at install time.

## Public Components

The public release family comprises five source components:

| Source repository | Public surface | License | Family role |
| --- | --- | --- | --- |
| `ait-core` | `ait` native executable; Rust domain crates for PyO3 and Node-API | Apache-2.0 | repository, workflow, Binary DB, and Agent Teams CLI/core |
| `ait-server` | `ait-server` native executable and OCI image | AGPL-3.0-only | remote protocol, Patchset CI coordination, and durable server authority |
| `ait-runner` | `ait-runner` native executable and OCI image | Apache-2.0 | remote native CI execution plane |
| `ait-python` | Python `ait` CLI and direct in-process PyO3 binding (`ait-native` on PyPI) | Apache-2.0 | direct Python integration without a separate PyPI project |
| `ait-node` | Portable JS/TS facade + 6 platform Node-API addon packages (`@wa120/ait-native` on npm) | Apache-2.0 | direct Node.js integration and in-process `ait` CLI without a separate `ait-node` product |

- **Retired chat components:** `ait-agent` and `ait-agent-worker` are excluded
  from public distribution starting in `1.2.0`, and `1.2.1` removes the retired
  standalone `ait-agent` SDK while preserving Agent Teams and core bindings.
- **`aitk` (pending):** `ait-core` builds the read-only `aitk` history-browser
  companion locally, but no public release family admits or packages `aitk` until
  a future family freezes its six-target executable bytes and installer receipts.
- **`ait-web` (demand-gated):** Personal and Community web products remain
  outside the published native family until AIT Observatory reaches a steady
  `200` unique website visitors per day alongside verified real-user
  measurement.

## License And Source Publication Gate

Bundling never relicenses components. Public source maintains this exact license
topology:

| Public path | License authority |
| --- | --- |
| Root controls and product documentation | Apache-2.0 |
| `ait-core/**`, `ait-runner/**`, `ait-python/**`, `ait-node/**` | Apache-2.0 |
| `ait-server/**` | AGPL-3.0-only |

- Root `LICENSE` states the Apache-2.0 default and sole `ait-server` exception;
  `LICENSES/Apache-2.0.txt` and `LICENSES/AGPL-3.0-only.txt` must be byte-equal
  to component authorities. Combined packages may declare
  `Apache-2.0 AND AGPL-3.0-only` only when containing both components.
- Every binary package installs full `LICENSE` and `NOTICE` bytes from each
  owning Snapshot. Rust `NOTICE` files carry the deterministic locked-dependency
  closure checked via `bash ci/generate_rust_notice.sh --check` (zero drift).
- Public tagged source is a mandatory prerequisite before any binary endpoint
  write (`binary_publication_allowed: false` until protected promotion proves
  all 5 exported subtrees, `ait-monorepo-source.json`, byte-equal public Git
  commit/tag, anonymous readback, locked dependencies, and clean-clone build).
- Channel metadata preserves license boundaries: Homebrew `all_of`, Debian
  per-component copyright stanzas, WinGet combined expression with exact-tag
  `LicenseUrl`, PyPI Metadata 2.4 `License-Expression` + `License-File`, and npm
  Apache-2.0 only (no AGPL server).

## Public Channel Roles

| Channel | Registry identity | Current stable role |
| --- | --- | --- |
| GitHub Release | `weita2026/ait-native` | Canonical native archives, manifests, and `SHA256SUMS` for all 6 targets |
| Homebrew | `ait-native` | Installs `ait`, `ait-server`, and `ait-runner` in one transaction |
| apt | `ait-native` (`ait-runner` transition alias) | `ait-native` owns all 3 executables; `ait-runner` is a dependency-only alias |
| WinGet | `Weita.AitNative` | Installs `ait.exe`, `ait-server.exe`, and `ait-runner.exe` |
| PyPI / pip | `ait-native` | Python `ait` CLI + adjacent PyO3 binding from `ait-python` only (no standalone Server/Runner) |
| npm | `@wa120/ait-native` | Portable JS/TS facade + 6 platform Node-API addon packages; in-process `ait` only |
| OCI (GHCR) | `ghcr.io/weita2026/ait-server`, `ait-runner` | Immutable separate Linux `amd64`/`arm64` images (UID/GID `65532`) |

PyPI must never publish a separate `ait-python` project, and npm must never
publish or document `ait-node` as a separate installable product. Historical
`1.0.x`/`1.1.0` two-command exceptions (`ait` + `ait-server` in Homebrew/apt/WinGet,
with `ait-runner` packaged separately in apt) remain archived in their immutable
GitHub Release tags.

<a id="bundled-server-contract"></a>

## Bundled Native Commands Contract

Homebrew, apt, and WinGet package `ait`, `ait-server`, and `ait-runner` as one
install, upgrade, and uninstall unit from three independent admitted component
receipts, with zero endpoint rebuilds.

- **Inactive by default:** install/upgrade hooks must never start `ait-server`
  or `ait-runner`, register or enable a persistent daemon/runner service, open a
  port, initialize server authority, run CI, or couple local CLI use to a
  running server.
- **No combined CLI:** component interfaces remain distinct:
  ```text
  ait-server --data <ABSOLUTE_SERVER_DATA> --listen <ADDRESS>
  ait-runner serve --server <SERVER> --worker-id <WORKER_ID> [OPTIONS]
  ```
- **Runner trust boundary:** repository registration never executes code. A
  runner claims work only after synchronized Snapshot content exists, the server
  admits a queued Worker Job, and the Snapshot provides an executable `ci/run`.
  Operators configure `--repository-index` filters and supervision explicitly.
- **Language CLIs (PyPI / npm):** call concrete Rust domain APIs in-process
  through PyO3 / Node-API; argv/command-string relay to Rust's CLI parser and
  subprocess invocation of an external `ait` binary are prohibited.

<a id="installed-server-lifecycle"></a>

### Installed server lifecycle

The installed `ait-server` executable owns its portable lifecycle:

```text
ait-server init
ait-server probe --defer-ci-admission
ait-server --init-if-missing --defer-ci-admission
```

Runtime-root precedence: `--data`, `AIT_NATIVE_SERVER_DATA`, `AIT_RUNTIME_DATA`,
then platform user default:

| Platform | Default user-mode server data |
| --- | --- |
| macOS | `$HOME/Library/Application Support/AIT/server-data` |
| Linux / Unix | `$XDG_STATE_HOME/ait/server-data`, else `$HOME/.local/state/ait/server-data` |
| Windows | `%LOCALAPPDATA%\AIT\server-data`, else `%USERPROFILE%\AppData\Local\AIT\server-data` |

`ait-server` binds `127.0.0.1:8088` by default. `--defer-ci-admission` defers
only the startup RAM-workspace probe; managed CI still fails closed until an
admitted memory-backed root is configured.

Explicit OS package controls (inactive until invoked by the operator; no runner
service is ever registered):

| Channel | Explicit activation / stop | Behavior |
| --- | --- | --- |
| Homebrew | `brew services start ait-native` / `stop` | Server-only service; no runner daemon |
| apt | `sudo systemctl enable --now ait-server` / `disable --now` | Shipped disabled `ait-server.service` (`DynamicUser`, `/var/lib/ait-native/server-data`); zero maintainer scripts |
| WinGet | Resolve `ait-server-control.ps1` beside installed `ait-server.exe`, run `start` / `status` / `stop` | User-session server controller only; verifies PID ownership; no Windows SCM service or runner daemon; launch files use `InvocationParameter: --help` |
| PyPI / npm | None | No bundled Server payload or service |

WinGet PowerShell controller lookup:

```powershell
$link = Get-Item (Get-Command ait-server.exe).Source
$serverPath = @($link.Target)[0]
if (-not $serverPath) { $serverPath = $link.FullName }
elseif (-not [System.IO.Path]::IsPathRooted($serverPath)) { $serverPath = Join-Path $link.DirectoryName $serverPath }
$ctl = Join-Path (Split-Path -Parent $serverPath) 'ait-server-control.ps1'
```

### OCI container deployment

Published Linux `amd64`/`arm64` images package frozen native binaries without
rebuilding (`UID/GID 65532`, digest-pinned Debian base, no default `CMD`):

```sh
docker network create ait-native
docker volume create ait-native-data
docker run --detach --name ait-server --network ait-native \
  --publish 127.0.0.1:8088:8088 --restart unless-stopped \
  --volume ait-native-data:/var/lib/ait \
  ghcr.io/weita2026/ait-server:1.2.1 \
  --listen 0.0.0.0:8088 --init-if-missing --defer-ci-admission
curl --fail http://127.0.0.1:8088/healthz
```

```sh
docker volume create ait-native-runner
docker run --detach --name ait-runner --network ait-native \
  --restart unless-stopped \
  --volume ait-native-runner:/var/lib/ait-runner \
  ghcr.io/weita2026/ait-runner:1.2.1 \
  serve --server http://ait-server:8088 --worker-id container-ci-host-01 \
  --source-root /var/lib/ait-runner/source \
  --attempt-root /var/lib/ait-runner/attempts
```

Signed APT repository setup:

```sh
curl -fsSL https://raw.githubusercontent.com/weita2026/apt-ait-native/main/ait-native-archive-keyring.gpg \
  | sudo tee /usr/share/keyrings/ait-native-archive-keyring.gpg >/dev/null
echo "deb [signed-by=/usr/share/keyrings/ait-native-archive-keyring.gpg] https://raw.githubusercontent.com/weita2026/apt-ait-native/main stable main" \
  | sudo tee /etc/apt/sources.list.d/ait-native.list
sudo apt update && sudo apt install ait-native
```

## Platform Matrix

Exact six-target cross-platform contract (Linux/musl, mobile, and other
architectures require explicit future qualification):

| Rust target | OS | Architecture |
| --- | --- | --- |
| `aarch64-apple-darwin` | macOS | arm64 |
| `x86_64-apple-darwin` | macOS | x86_64 |
| `aarch64-unknown-linux-gnu` | Linux / glibc | arm64 |
| `x86_64-unknown-linux-gnu` | Linux / glibc | x86_64 |
| `aarch64-pc-windows-msvc` | Windows | arm64 |
| `x86_64-pc-windows-msvc` | Windows | x86_64 |

- **Windows static CRT:** built with `-Ctarget-feature=+crt-static`; admission
  rejects any dynamic `VCRUNTIME140`, `MSVCP140`, or `CONCRT140` PE import and
  omits unsupported WinGet `Scope` fields.
- **npm addon packages:** exactly
  `@wa120/ait-native-{darwin,linux,win32}-{arm64,x64}` as exact-version optional
  dependencies of `@wa120/ait-native`. Linux addons declare `libc: ["glibc"]`
  (preventing musl admission); Darwin and Windows omit npm `libc` while keeping
  `"libc": null` in metadata/provenance. Addon packages contain no `bin`,
  scripts, or dependencies.
- **Channel completeness:** a channel must not publish a target if any declared
  component for that channel is absent.

## Compatibility Rules

- Every component reports its frozen family version (`1.2.1` for current stable)
  and retains independent component digests and license notices.
- Server/runner wire contracts are verified against exact paired artifacts.
- Python and Node frontends load adjacent package-owned bindings in-process,
  never inspect ambient `PATH`, never download runtimes, and never relay argv or
  spawn subprocess `ait` binaries.
- Installed executables never depend on a source checkout; bundled installation
  never activates a background server.
- Every artifact is built once, promoted without rebuild, and verified by
  SHA-256 readback from each public endpoint.

## Required Publication Evidence

Every component, package, and target requires:
1. source revision and locked dependencies;
2. artifact SHA-256 digest and signature/attestation;
3. version and capability output (`ait-cli-result/v2`);
4. clean install, origin proof, and first sprint-bound Task smoke;
5. for bundled channels: `ait-server --version`, provenance, default-inactive
   proof, and explicit start/stop smoke;
6. complete per-component `LICENSE`/`NOTICE` material inside combined packages;
7. coherent upgrade, reinstall, offline, and uninstall proof;
8. for npm: exact staged and registry-readback `os`/`cpu`/`libc` equality plus
   glibc-admitted / musl-omitted regression; and
9. exact frozen release-manifest membership.

## Operational Release Flow

The five-component v3 family manifest requires **31 product artifacts** (6 each
for Core, Server, Runner, Python + 7 for Node), **10 repository `LICENSE`/`NOTICE`
files**, and **2 family metadata entries** (**43 entries total**).

- RC format: `X.Y.Z-rc.N` / PEP 440 `X.Y.ZrcN` / tag `vX.Y.Z-rc.N` / channel `rc`.
- Stable format: `X.Y.Z` / tag `vX.Y.Z` / channel `stable`. Stable is always a
  separately admitted family build, never a relabeled RC tag.
- Complete release execution follows internal Gates A–H:
  parallel verifier pre-check + local-finish freeze in Gate A, six-target and
  qualification checks in Gates B–E, pre-tag formal `ait-server` CI & guarded
  remote finish before immutable tagging in Gate F, zero-rebuild promotion in
  Gate G, and channel/site/docs closeout in Gate H.

## Retired Section Anchors

<a id="120-release-contract"></a>
<a id="120-chat-integration-retirement"></a>
<a id="121-development-contract-and-publication-boundary"></a>
<a id="current-stable-120-release-identity-2026-11-02"></a>

Historical release records (`1.0.0`–`1.2.0` and earlier RCs) remain archived in
their immutable GitHub Releases.
