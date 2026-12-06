# AIT

[English](README.md) · **[简体中文](README_CN.md)** · [繁體中文](README_ZH.md)

**AIT 是为 agent 团队打造的 AI-native 版本控制**。从 coding agent 写代码到各行业的工单，agent 团队的每项交付都能验收、能追溯；在公开的单一 agent 编程实验中也更省 token。

[![最新稳定版本](https://img.shields.io/github/v/release/weita2026/ait-native?label=stable)](https://github.com/weita2026/ait-native/releases)
[![文档](https://img.shields.io/badge/docs-ait--native.dev-0ea5e9)](https://ait-native.dev/)
[![许可](https://img.shields.io/badge/license-Apache--2.0%20%2B%20AGPL--3.0--only-22c55e)](#license-map)

**[试用第一个 Task](https://ait-native.dev/zh-cn/local-quickstart/#first-task)** ·
[观看演示](https://ait-native.dev/zh-cn/demo/#in-action) ·
[1.2.1 手册](https://ait-native.dev/zh-cn/technical/1.2.1/) ·
[发布状态](https://ait-native.dev/zh-cn/proof/) ·
[获取帮助](https://github.com/weita2026/ait-native/discussions)

[简体中文入门](https://ait-native.dev/zh-cn/local-quickstart/#first-task) ·
[繁體中文入門](https://ait-native.dev/zh-tw/local-quickstart/#first-task)

当前稳定版：**[1.2.1](https://github.com/weita2026/ait-native/releases/tag/v1.2.1)**，于 2026-12-04 发布。免费本地工作流，直接搭配你现有的 AI agent 与本地或云端模型（**Codex、Claude、Gemini、OpenCode**）；AIT 不内置也不绑定任何模型或 coding agent。

---

## AIT 如何为你工作

**你不必自己操作命令行——连安装与配置都不用。** 直接让你的 AI agent 安装 AIT、初始化项目、切换模式并执行需求。配置完成后，AIT 会在 `AGENTS.md` 和 `CLAUDE.md` 自动生成工作流指引，让 agent 在独立工作区完成每一步，你只需专注意图、审查与确认。*（开发者与 CI 运维人员也可直接调用 `ait`、Python／Node SDK 或可选的服务器／执行器。）*

### 为三种 AI 协作场景设计

| | Coding-Agent 开发者与项目维护者 | Vibe Coding 用户 | 白领 Agent 团队 |
| --- | --- | --- | --- |
| **核心承诺** | **多 agent 并行开发免手动猜测集成：每项变更绑定需求、独立审查，并以 `ait blame` 直接追查回归。** | **Agent 做的每次修改都能先审查、可追溯、随时撤销。** | **Agent 的每项交付都有工单、负责人与可追溯来源。** |
| **解决痛点** | 大型更新掩盖意图、票单与交付脱节、多 agent 并行 Git 手动集成瓶颈、压缩后规格失焦、回归诊断耗时，以及 agent 猜测状态浪费 token。 | 看不清 agent 实际改了什么、分不清哪一版正常，以及改坏后无法干净撤销。 | 分不清谁对 agent 交付负责、对应哪张工单，以及哪一版通过审查。 |
| **运作方式** | 默认工单模式（`sprint on`）：每条 Markdown 工单绑定独立 Task 工作区、保存不可变版本、运行仓库检查与独立审查、将兼容并行成果对齐最新进度并应用审核过的版本。 | 在独立工作区启动 Task、保存版本，经确认后再应用。小幅快速调整可用基本交付模式（`sprint off`），较大改动切回工单模式（`sprint on`）保留验收条件。 | 每条文书或业务需求成为绑定 Task 的 Markdown 工单，由内置角色模板指派负责人准备、审查并以版本形式交付文档在仓库中。 |
| **你能得到什么** | 多 agent 并行下保证“审过的＝应用的”、跨压缩持久意图、行级 `ait blame` 回归定位、单一 agent 实测省 token、直连 PyO3／Node-API SDK、显式 Git 导入／导出与可选 `ait-server`/`ait-runner` CI。 | 应用前看清所有变更、不满意时随时**撤销**回之前的正常版本，以及从出错代码行直接追回原始需求。 | 交付前必经独立审查，并清楚记录工单、负责角色与批准版本。*（注：多 agent 团队消耗的 token 高于单一 agent；更省 token 仅适用于单一 agent 编程。）* |
| **当前范围与边界** | 独立工作区属于工作流边界，非操作系统沙箱；顺利对齐进度不证明语义正确；多 agent 短任务消耗 token 高于单一 agent。 | 通过 Codex、Claude、Gemini 或 OpenCode 运行的本地仓库工作流；目前没有浏览器界面。独立工作区属于工作流边界，非操作系统沙箱。 | 内置 8 个起始行业模板与 82 份角色模板（编号 `1–8`；`0` 保持默认软件流程，让 agent 启用即可）。模板仅准备角色席位，不授予 ERP／外部系统权限、无外部系统集成，且暂无公开非软件客户实绩；付款、法定签核、质量放行与正式上线仍由人负责。 |

> **八大起始行业模板：** 制造业、批发与零售业、软件与信息服务业、金融与保险业、专业与技术服务业、运输与仓储业、媒体与出版业、科学研究。*（角色模板 `4–81` 与行业文档目前为繁体中文；核心角色 `0–3` 为英文。）*

---

## `ait-native` 发布的产品组成

`ait-native` 是基于 Rust 构建的五组件套件，共用同一个本地核心引擎（`ait-core`）。日常使用完全离线、无需部署服务器；可选的服务器与执行器被动随附于原生包中，仅在团队手动启用远程审查或 CI 时运行。

| 组件 | 定位 | 提供能力 |
| --- | --- | --- |
| **`ait`** | 核心原生 Rust CLI 与本地引擎 | 离线版本控制与工单治理：Markdown 计划与工单绑定、每个 Task 的独立工作区、不可变版本、审查与交付把关、`ait blame` 追溯、紧凑本地 Binary DB 存储、显式 Git 导入／导出、自动生成 `AGENTS.md`/`CLAUDE.md`，以及内置 Agent Teams（默认 + 8 大行业／82 角色）。 |
| **`ait-python`**（PyPI：`ait-native`） | Python CLI 与直连 PyO3 SDK | 通过 `pip` 安装后即可运行 `ait` 或在 Python 同进程内直连 Rust 核心，不打包独立 CLI 或服务器。 |
| **`ait-node`**（npm：`@wa120/ait-native`） | Node.js/TS CLI 与直连 Node-API SDK | 通过 `npm` 安装后即可运行 `ait` 或通过原生 `.node` 扩展在进程内直连 Rust 核心，不打包独立 CLI 或服务器。 |
| **`ait-server`** | 可选自托管协作服务器 | 多机同步、远程审查／策略权威与 CI 任务队列；安装后绝不自动启动。 |
| **`ait-runner`** | 可选 CI 执行器 | 向 `ait-server` 领取排队中的验证任务、运行仓库自定义检查并回传结果。 |

```mermaid
flowchart LR
    User["用户与 AI Agents (Codex / Claude / Gemini / OpenCode)"]

    subgraph Local["本地入口（离线即可运行）"]
        CLI["ait (原生 Rust CLI)"]
        PY["ait-python (PyPI: ait-native)"]
        NODE["ait-node (npm: @wa120/ait-native)"]
    end

    CORE["ait-core (共用 Rust 核心引擎)"]
    REPO[("本地仓库 (.ait Binary DB / Packs / 独立工作区)")]
    GIT[("Git 仓库 (可选导入／导出)")]

    subgraph Remote["可选远程设施（需手动启动）"]
        SRV["ait-server (同步 / 审查 / 策略 / CI 队列)"]
        RUN["ait-runner (领取任务并运行检查)"]
    end

    User --> CLI
    User --> PY
    User --> NODE

    CLI -->|"原生编译直连"| CORE
    PY -->|"PyO3 进程内直连"| CORE
    NODE -->|"Node-API 进程内直连"| CORE

    CORE -->|"本地权威"| REPO
    CORE -.->|"显式互通"| GIT

    CORE -.->|"HTTP (可选同步与审查)"| SRV
    RUN -->|"HTTP (领取任务与回传结果)"| SRV
```

**尚未公开项目：** `aitk`（本地只读历史查看器，待六平台验证）、`ait-web` 浏览器版本（条件式规划，当前无浏览器协作）以及跨行业托管／订阅服务（仅属未来路线图）。详见[组件说明](https://ait-native.dev/zh-cn/components/)与[发布状态](https://ait-native.dev/zh-cn/proof/)。

---

## 三大核心价值

1. **可验收：审过的，就是交付的。**
   每条需求都绑定专属 Task 与独立工作区。独立审查指向精确保存的版本，交付时应用的也是同一个版本。主项目推进时，兼容变更会对齐最新进度并重新检查，实质冲突则明确停下等待解决；缺少检查或批准一律拒绝应用。
   - *1.2.1 验证案例（`LT-0003`）：* OpenCode 开发者按 Codex 审查者意见修改后，审查者批准 `CMT-64E7D06BD661`，本地交付应用的正是同一个版本。
   - *边界：* 顺利对齐进度或审查摘要不保证语义完全正确，最终验收仍由人负责。

2. **可追溯：每项变更都查得回当初的需求。**
   每个 Task 串联原始需求、版本、检查、审查与交付结果。日后出现回归时，`ait blame` 可从受影响代码行或文档段落追回引入它的版本与上下文。
   - *边界：* `ait blame` 仅提供只读来源追溯，不记录隐藏推理过程，也不会自动发现或修复代码。

3. **更省 token（单一 agent 编程实测）：让 agent 少猜、少重来。**
   每条 `ait` 命令均输出单个紧凑 JSON 结果，附带精确标识、工作区与下一步指引，显著减少 agent 摸索与重试，且在上下文压缩后能找回原任务。
   - *限定范围证据：* 在两轮已完成的 200-session GPT-5.6 Sol Max 游戏开发实验中，单一 agent 的 AIT 工作流相比 agent 管理的本地 Git 独立工作区，工作负载中位数减少约 **35–36%** 供应商报告 token（基准实验 `34.95%`；sprint-on 重复实验 `36.28%`）。
   - *边界：* 结果严格限于该模型、冻结测试样本与顺序单一 agent 编程任务，不构成普遍保证；**请勿预期多 agent 团队更省 token**（短任务中多 agent 用量高于单一 agent）。

---

## 实际演示

[![LT-0003：OpenCode 修改、Codex 审查与同一个本地应用版本](https://ait-native.dev/public/tour/1.2.1/zh-cn/ait-task-tour.gif)](https://ait-native.dev/zh-cn/demo/#in-action)

任务 `LT-0003` 剪辑回放：OpenCode 开发者按 Codex 审查意见修改，本地交付应用完全相同的批准版本。播放时长非性能基准。[观看附字幕与完整文字记录](https://ait-native.dev/zh-cn/demo/#in-action) · [查看并行工作与回归场景](https://ait-native.dev/zh-cn/demo/#demo-scene)。

---

## 快速开始（直接让 Agent 操作，免敲终端命令）

在 **Codex、Claude、Gemini 或 OpenCode** 中打开你的项目文件夹，让 agent 自动安装 AIT、初始化项目并切换合适模式。

### 1. 粘贴一段配置提示词给 Agent

- **Coding-agent 开发者与维护者（工单模式、多工作区并行与独立审查 — 默认）：**
  > 请帮我安装 `ait-native` 1.2.1（参考 https://ait-native.dev/zh-cn/local-quickstart/；如果是 Windows，在 WinGet 1.2.1 审核完成前请改用 GitHub Release v1.2.1、PyPI 或 npm），在这个项目运行 `ait init`，将我的名称设为 `"<你的名称>"`，保持工单模式（`sprint on`），并按生成的 `AGENTS.md` / `CLAUDE.md` 指引执行每条 Task。

- **Vibe Coding 用户（快速改动、先审后用、随时撤销，免正式工单）：**
  > 请帮我安装 `ait-native` 1.2.1（参考 https://ait-native.dev/zh-cn/local-quickstart/；如果是 Windows，在 WinGet 1.2.1 审核完成前请改用 GitHub Release v1.2.1、PyPI 或 npm），在这个项目运行 `ait init`，将我的名称设为 `"<你的名称>"`，并切换为基本交付模式（`sprint off`）。之后所有修改请按生成的 `AGENTS.md` / `CLAUDE.md` 指引执行。

- **白领／跨行业 Agent 团队（八大起始行业模板）：**
  > 请帮我安装 `ait-native` 1.2.1（参考 https://ait-native.dev/zh-cn/local-quickstart/），在这个项目运行 `ait init`，将我的名称设为 `"<你的名称>"`，并启用“`<你的行业>`”模板（编号 `1–8`）。之后请按生成的 `AGENTS.md` / `CLAUDE.md` 指引工作。

Agent 会自动安装 `ait`、初始化 `.ait`、配置模式并同步更新 `AGENTS.md` / `CLAUDE.md`，让你全程无需手动敲命令。

### 2. 用自然语言提需求、切模式、审查、追溯或撤销

- **日常交办**：像平常一样告诉 agent 想实现、重构、编辑或起草什么；它会自动在独立工作区作业、保存版本、跑项目检查，等你确认后再应用。
- **随时切换模式**：直接告诉 agent“*这个改动比较大，切回工单模式*”或“*先切到快速模式做小调整*”，agent 会自动调整配置并更新工作流指引。
- **随时审查、追溯或撤销**：让 agent 展示应用前的差异、用 `ait blame` 追查出错来源，或将不满意的更新**撤销**回之前的正常版本。
- **想先跑 5 分钟示例沙盒？** 下载 [第一个 Task 示例 ZIP](https://ait-native.dev/downloads/ait-first-task.zip)（[SHA-256](https://ait-native.dev/downloads/ait-first-task.sha256)），交给 agent 打开并按[互动入门指南](https://ait-native.dev/zh-cn/local-quickstart/#first-task)体验。

AIT 保持**仓库语言无关**：不检测编程语言、不猜测构建／测试／忽略规则（由仓库显式提供），并支持随时与 Git 双向导入／导出。

<details>
<summary>手动终端命令（供开发者、运维人员或 CI 脚本使用）</summary>

GitHub Releases、PyPI、npm、Homebrew、APT 与 GHCR OCI 均已提供 **1.2.1**（[WinGet 1.2.1 PR 497471](https://github.com/microsoft/winget-pkgs/pull/497471) 社区审核中）。完整渠道说明见[安装指南](https://ait-native.dev/zh-cn/local-quickstart/)与[发布状态](https://ait-native.dev/zh-cn/proof/)。

```sh
# 通过 Python (3.11+) 或 Node.js (20+) 安装（或使用 Homebrew / APT / GitHub Releases）
python -m pip install ait-native==1.2.1
# npm install --global @wa120/ait-native@1.2.1

# 验证与初始化
ait --version
cd your-project
ait init
ait config set --user-name "your-name"

# 可选模式切换
ait config set --sprint on           # 工单模式（默认）
ait config set --sprint off          # 基本交付（快速 vibe coding）
ait config set --industry <1..8>     # 跨行业 agent 团队模板（0 = 默认软件）
```

</details>

---

## 为什么光有独立工作区还不够？

| 你真正想确认的问题 | AIT 提供的保证 |
| --- | --- |
| 这次改动对应哪条需求与验收条件？ | 每个 Task 与 Markdown 需求及验收标准持久绑定，上下文压缩后也能找回。 |
| 多个 agent 并行时如何省去手动 Git 集成？ | 每个 Task 拥有独立工作区；兼容更新会对齐最新进度并重测，实质冲突则明确停下。 |
| 审核过的版本真的原封不动应用了吗？ | 审查、检查与交付都锁定同一个不可变版本；缺证据或批准一律拒绝。 |
| Agent 改坏东西怎么办？ | `ait blame` 直接从问题行追回需求与交付脉络，并可随时撤销回之前版本。 |
| 可以沿用 Git 和现有 agent 吗？ | 可以。AIT 与 Git 显式互通（导入／导出），直接搭配 Codex、Claude、Gemini 或 OpenCode。 |

---

## 与本地 Git 独立工作区的实测对比（单一 Agent 编程）

两轮分别发布的 200-session 实验以 **GPT-5.6 Sol Max** 在相同五组冻结游戏开发测试集上比较 AIT 与 agent 管理的本地 Git worktree（每轮 100 次全新 AIT 对比 100 次全新 Git，双方功能验收率均为 100/100）：

| 实验 | 模式 | 有效回合 | 工作负载中位数 token 节省（95% CI） | 工作负载中位数耗时节省 |
| --- | --- | ---: | ---: | ---: |
| 1.1.0 基准实验 | Sprint off | 100 AIT + 100 Git | **34.95%** (27.85%–39.77%) | **21.04%** |
| 自然检视重复实验 | Sprint on | 100 AIT + 100 Git | **36.28%** (28.26%–41.83%) | **15.22%** |

结果严格限于该指定模型、冻结测试集与顺序单一 agent 回合，不衡量多任务并行或多 agent 团队，也不保证每个仓库均有相同节省。

<details>
<summary>实验方法、排除说明与未完成的 Claude Fable 阶段记录</summary>

- **总量与排除：** 1.1.0 基准实验总计消耗 `46,300,272` AIT tokens 对比 `70,140,925` Git tokens（低 `33.99%`；执行 201 次、披露排除 1 次功能失败）。sprint-on 重复实验为 `45,432,262` 对比 `71,238,660`（低 `36.23%`；执行 203 次、披露排除 3 次）。上表工作负载中位数为主指标，总量为描述性参考。
- **非因果重复实验：** 两轮共用测试样本、任务矩阵、固定模型与对称只读检视规则，但提示词、受测二进制、随机种子与日期不同；视为收敛重复验证，不可合并样本，亦不将 `1.33` 个百分点差异归因于 sprint 模式。
- **证据链接：** [1.1.0 基准证据](https://github.com/weita2026/ait-native/tree/v1.1.0/ait-core/release/benchmarks/game-v1-g56s-max-complete200-fx27-20260826) · [Sprint-on 重复证据](https://github.com/weita2026/ait-native/tree/benchmark-sprint-on-20260829/ait-core/release/benchmarks/game-v1-g56s-max-sprint-on-natural-complete200-20260828)。
- **Claude Fable 未完成阶段记录（`claim_eligible=false`）：** 当前进度 `22/200` 回合（最新平衡视图 `20/200`，`GD-01`–`GD-05` 各 2 组配对，工作负载中位数 `20.32%`，bootstrap CI95 `6.57%`–`25.93%`，部分区间跨零）。仅为透明公开，不构成已完成实验或产品宣称。

</details>

---

## 技术参考、渠道明细、升级与源码构建

<details>
<summary>我为何打造 AIT（背后的六个痛点）</summary>

1. **AI agent 常产出看不出意图的大型更新。** 历史应围绕有意义的任务组织，而非随意存档点。
2. **工单应成为真实受治理的执行流程。** 需求、agent、成果、验证与交付属于同一个生命周期。
3. **传统 Git 工作流是为人类节奏设计的。** 在多 agent 时代重复手动暂存、提交与对齐操作会成为瓶颈。
4. **Markdown 应与实际执行相连。** 写在 Markdown 的清单与验收条件应直接绑定交付版本。
5. **追查回归不应翻找散落对话。** 串联需求、版本、审查与交付脉络，让 `ait blame` 成为立即诊断起点。
6. **Agent 接口应尽量消除猜测。** 稳定语法、紧凑结构化 JSON、明确工作区与下一步指引减少重试，同时保留人类最终决定权。

</details>

<details>
<summary>各安装渠道内容明细（1.2.1）</summary>

| 渠道 | 安装内容 |
| --- | --- |
| PyPI `ait-native` | Python `ait` CLI 与 PyO3 类型绑定（进程内直连 Rust）；不含独立原生 CLI、Server 或 Runner 可执行文件。 |
| npm `@wa120/ait-native` | JS/TS API、平台 Node-API 扩展（`native/ait_napi.node`）与 JS `ait` CLI（进程内直连 Rust）；不含独立原生 CLI、Server 或 Runner。 |
| Homebrew | 原生三合一包（`ait`、`ait-server`、`ait-runner`）；安装时不启动任何后台服务。 |
| APT | `ait-native` 拥有三个原生命令（`ait-runner` 包仅为纯依赖过渡别名）；封装服务仅限 server。 |
| WinGet | `1.2.0`（[PR 468379](https://github.com/microsoft/winget-pkgs/pull/468379)）已合并；`1.2.1`（[PR 497471](https://github.com/microsoft/winget-pkgs/pull/497471)）社区审核中，列出前请先用 GitHub Release Windows 压缩包。 |
| GHCR OCI | 独立的 `ait-server` 与 `ait-runner` 镜像，标记 `1.2.1` 与 `latest`。 |
| GitHub Release | 附带校验和（`SHA256SUMS`）的全平台原生压缩包与封装资产。 |

*历史例外：* 不可变的 `1.1.0` Homebrew、APT 与 WinGet 包仅含 `ait` + `ait-server`（APT 另行封装 `ait-runner`）；其后所有原生版本均采用三合一封装。

</details>

<details>
<summary>从 1.2.0 升级至 1.2.1 与 1.2.1 技术手册</summary>

- **公开命令词汇（`commit` 与 `branch`）：** 1.2.1 采用 `ait commit TASK_ID -m MESSAGE`、`ait commit list|show|diff|ancestry|revert`、`ait branch create NAME --from-commit ID` 与 `ait branch switch NAME [--restore]`。标识显示为 `CMT-` 加 12 位十六进制（旧 `SNP-` 仍可解析，`snapshot`/`line` 保留过渡别名）；无 Task ID 的独立存档已停用。
- **默认单个紧凑 JSON（`ait-cli-result/v2`）：** 所有命令默认输出紧凑 JSON，已移除 `--json`、`--full` 与 `--include-text`。
- **移除 `ait task quick`：** 新任务请用 `ait task start --from <card>#<ref> --intent "<intent>"`（或以 `--sprint off` 切换非工单模式）。
- **退役独立聊天组件与 SDK：** 1.2.0 起排除独立 `ait-agent`／`ait-agent-worker`，1.2.1 并从 Python／Node 包移除退役的独立 `ait-agent` SDK；Agent Teams 与核心绑定继续支持。
- **1.2.1 在线技术手册：** [技术总览](https://ait-native.dev/zh-cn/technical/1.2.1/) · [完整命令目录](https://ait-native.dev/zh-cn/technical/1.2.1/cli/reference/) · [原生命令与 Git 互通](https://ait-native.dev/zh-cn/technical/1.2.1/cli/reference/ait/) · [Agent Teams](https://ait-native.dev/zh-cn/technical/1.2.1/agent-teams/) · [Python](https://ait-native.dev/zh-cn/technical/1.2.1/integrations/python/) · [Node.js](https://ait-native.dev/zh-cn/technical/1.2.1/integrations/node/)。
- **1.2.1 PDF 手册：** [使用手册 PDF](https://ait-native.dev/zh-cn/technical/1.2.1/#user-manual-pdf) · [命令手册 PDF](https://ait-native.dev/zh-cn/technical/1.2.1/#command-manual-pdf) · [Agent Teams PDF](https://ait-native.dev/zh-cn/technical/1.2.1/#agent-teams-pdf)。

</details>

<details>
<summary>从源码构建</summary>

源码目标：**v1.2.1**（`ait-monorepo-source.json` 记录确切导出组件版本）。

```sh
# macOS / Linux
./build-release.sh
```

```powershell
# Windows PowerShell
.\build-release.ps1
```

在 `dist/source-build/` 产出本地原生可执行文件、直连 PyO3 Python wheel、JS/TS 包与本地 Node-API 扩展（属不可直接发布的本地产物；正式发行仅推广另行验证的产物）。

</details>

---

## 反馈与社区

[提问或分享工作流](https://github.com/weita2026/ait-native/discussions) · [报告问题](https://github.com/weita2026/ait-native/issues/new/choose)

欢迎分享你的第一个 Task 是否顺利完成、撤销与追溯是否符合预期，以及遇到的卡点。请只分享可公开的信息。

## License Map

根目录 [`LICENSE`](LICENSE) 明确界定：根目录发布控制、文档、`ait-core/**`、`ait-runner/**`、`ait-python/**` 与 `ait-node/**` 采用 Apache-2.0；唯一例外为 `ait-server/**`，采用 AGPL-3.0-only。各组件子树保留各自的 `LICENSE` 与 `NOTICE`，打包不改变任何组件许可。完整封装、源码、构建与许可契约见 [`docs/distribution.md`](docs/distribution.md)。
