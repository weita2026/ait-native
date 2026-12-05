# AIT

[English](README.md) · **[简体中文](README_CN.md)** · [繁體中文](README_ZH.md)

**AIT 是为 agent 团队打造的 AI-native 版本控制**。从 coding agent 写代码到各行业的工单，agent 团队的每项交付都能验收、能追溯；在公开的单一 agent 编程实验中也更省 token。

对话结束后，维护者仍能从 main 上的一项变更，查到最初的需求，以及通过审查的 commit。

当前稳定版：**[1.2.1](https://github.com/weita2026/ait-native/releases/tag/v1.2.1)**，于 2026-12-04 发布。

1.2.1 的公开用语是 **commit** 和 **branch**，每个命令都输出一个紧凑 JSON 结果（`ait-cli-result/v2`）。
下方安装示例选用已发布的 1.2.1；WinGet 1.2.1 仍在等待社区审查。

**1.2.1 历史任务实例 `LT-0003`**

- **Codex 审查。** 审查者对修改提出意见。
- **OpenCode 修正。** 开发者在同一个 Task 里修改。
- **同一个 commit。** 通过审查的是 `CMT-64E7D06BD661`，本地完成任务时应用的也是它。

[![最新稳定版本](https://img.shields.io/github/v/release/weita2026/ait-native?label=stable)](https://github.com/weita2026/ait-native/releases)
[![文档](https://img.shields.io/badge/docs-ait--native.dev-0ea5e9)](https://ait-native.dev/)
[![许可](https://img.shields.io/badge/license-Apache--2.0%20%2B%20AGPL--3.0--only-22c55e)](#license-map)

**[试用第一个 Task](https://ait-native.dev/zh-cn/local-quickstart/#first-task)** ·
[观看演示](https://ait-native.dev/zh-cn/demo/#in-action) ·
[1.2.1 手册](https://ait-native.dev/zh-cn/technical/1.2.1/) ·
[获取帮助](https://github.com/weita2026/ait-native/discussions)

[简体中文入门](https://ait-native.dev/zh-cn/local-quickstart/#first-task) ·
[繁體中文入門](https://ait-native.dev/zh-tw/local-quickstart/#first-task)

## 1.2.1 发布内容

AIT 1.2.1 提供经过审查的安全与平台修复、共用的自主 rebase 指引、`commit` 与 `branch`
CLI 命令，以及默认输出的紧凑 `ait-cli-result/v2` JSON 结果。1.2.1 的 Web test 已延后。
以下工作流边界适用：

- **[新仓库默认启用 Agent Teams。](#agent-teams-如何运作)** 全新 `ait init` 默认启用团队；已有仓库的设置与
  session 绑定保持不变。团队设置、sprint 绑定与 Local/Remote 范围各自独立；
  可用对话仍需受支持的 agent host 准备。
- **固定远程审查内容，支持故障后继续执行。** 后续 Local finish 不会改变已封存的远程内容。
  Server 在正式接受前重启，重新准备时须取得新的 CI 与必要审查；
  已接受的 finish 重试则沿用原 acceptance。
- **Python 与 JavaScript CLI 直接调用 Rust。** 两种 `ait` 前端通过带类型的
  PyO3 或 Node-API 操作，在同一进程执行，不以子进程启动 Rust CLI。
- **聊天集成退役，源代码保留。** 从 1.2.0 起不再提供独立的 `ait-agent` 与
  `ait-agent-worker`，1.2.1 也已移除退役的独立 `ait-agent` SDK；Agent Teams
  与核心 Python/Node 绑定继续支持，源代码、许可与历史发行保留。

### commit 与 branch 命令

AIT 1.2.1 以 `commit` 与 `branch` 作为公开用语。请以实际返回的值替换
`TASK_ID` 与 `COMMIT_ID`；CLI 以 `CMT-` 加上原有的 12 位十六进制数字显示提交 ID。
`CMT-` 与 `SNP-` 都指向同一条提交。共享锁文件仍使用 `SNP-`。

```sh
ait commit TASK_ID -m "Keep snapshot and line literally"
ait commit show COMMIT_ID
ait branch create demo/snapshot-line --from-commit COMMIT_ID
ait branch switch demo/snapshot-line
ait branch switch main --restore
```

`branch switch` 选择分支。加上 `--restore` 即可还原文件。
AIT 1.2.1 为每个命令在 stdout 输出一份 `ait-cli-result/v2` JSON 结果。
执行时省略 `--json`、`--full` 和 `--include-text`，符合条件的文本差异会默认输出。
已有捕获保留生成时的契约。`snapshot`、`line` 等兼容输入保留至公告的 breaking release。

## Agent Teams 如何运作

你定义意图与验收标准。Product Manager 明确产品方向与可衡量的验收条件；
Project Manager 组织工作，指派 Developer 与独立的 Reviewer。
Developer 在各自的 Task worktree 中实现变更并执行相关检查。
Reviewer 检查实现与验证证据；需要修正时，将发现的问题退回负责的 Developer，
并负责必要的审查与 finish 步骤。仅准备 session 不代表已指派工作或开始实现。

新的团队候选版本以 `ai_only_experimental` 作为有效默认模式：
由独立 agent 审查代码，无须额外的人工代码审查批准步骤。
明确选择且有效的 author mode 优先。启用 Teams 不会改写保存的单人工作 author-mode 默认值；
已封存的候选版本保留原有模式。实际 CI、Task approval 与强制 Policy 仍然适用。

例如，两位 Developer 可以并行处理不同 Task，各自使用隔离的 worktree；
启用 sprint 绑定时，每个 Task 都绑定自己的需求与验收标准。
通过独立审查与适用检查后，AIT 会对照共享目标重新检查每个 Task，再依序应用。
兼容的变更可在完成必要验证后协调合入；实际冲突会阻止完成，
退回负责的 Developer 修正并重新审查。成功的 Task finish 会报告完成、
worktree 清理，以及有绑定时的 sprint 条目关闭。后续 Local finish 不会改变已封存的远程内容。

全新 `ait init` 启用 Teams 并生成仓库工作流说明。
重新初始化已有仓库会保留设置与 session 绑定。可用对话仍需受支持的 agent host。
Teams、sprint 绑定与 Local/Remote 范围是各自独立的选择；本地初始化不需要运行中的 Server。
准确命令与 session 准备前提请遵循生成的说明及已安装版本的指南。

[1.2.1 Agent Teams 指南](https://ait-native.dev/zh-cn/technical/1.2.1/agent-teams/)
说明当前契约。Teams 关闭时，执行者自行处理范围内必要的 rebase；
Teams 开启时，由 Developer rebase 并解决范围内冲突，Reviewer 在 finish 前验证整合。
一般目标前进无须通过 PM 中转；范围决策与未解决的阻碍仍依现有规则升级处理。

## 走完一个 AIT 任务

[![LT-0003：OpenCode 修改、Codex 审查与同一个本地应用 commit](https://ait-native.dev/public/tour/1.2.1/zh-cn/ait-task-tour.gif)](https://ait-native.dev/zh-cn/demo/#in-action)

这是上述 LT-0003 审查与本地完成记录的编辑后回放：通过审查与本地应用的是同一个 commit。
播放时间不是性能测量。历史上的 1.2.0 第一个 Task 教程保留其原有版本和范围。
[观看附字幕与完整文字记录的版本](https://ait-native.dev/zh-cn/demo/#in-action)。

若要了解多个 Task，请查看另外提供的
[并行工作与回归情境示意](https://ait-native.dev/zh-cn/demo/#demo-scene)，
或[以繁体中文标注的工作流说明图](https://ait-native.dev/public/tour/ait-workflow-zh-tw.png)。

## 试用第一个 Task

请从全新的示例文件夹开始。你需要自己的 coding agent，以及执行此小示例所需的 Node.js 22+；
Node.js 并非 AIT 对仓库的通用要求。

**1. 安装 AIT 1.2.1。**

从 [v1.2.1 发行](https://github.com/weita2026/ait-native/releases/tag/v1.2.1) 或[安装指南](https://ait-native.dev/zh-cn/local-quickstart/)
选择适用平台的原生软件包，然后检查安装版本：

```sh
ait --version
```

版本应报告 `1.2.1`。下方列出 Python 与 JavaScript 软件包安装方式。

其他软件包渠道请参阅[安装指南](https://ait-native.dev/zh-cn/local-quickstart/)。

**2. 准备示例。**

[下载示例 ZIP](https://ait-native.dev/downloads/ait-first-task.zip)
及[它的 SHA-256](https://ait-native.dev/downloads/ait-first-task.sha256)。
解压缩后，在解压得到的 `ait-first-task` 文件夹打开终端。
将 `your-name` 换成你希望记录于本地审查的名称。

```sh
node --test tests/baseline.test.mjs
ait init
ait config set --user-name "your-name"
```

三项基准测试应全部通过。Agent 启动第一个 Task 时，`ait task start` 会把
尚未修改的示例记录为初始 `Initialize Task base` commit。之后仅能在返回的 Task
worktree 内，使用该 Task ID 创建 commit。
若使用现有项目，请改依[已发布版本的快速入门](https://ait-native.dev/zh-cn/local-quickstart/)操作。

**3. 初始化完成后，从示例文件夹打开全新的 coding agent 对话。**

`ait init` 会在 `AGENTS.md` 与 `CLAUDE.md` 生成受管理的工作流区块。
支持对应仓库指引文件的工具，可在对话开始时加载。接着交办以下需求：

> 在 src/tasks.mjs 新增 openTasks(tasks)：
> 返回新的数组，包含 done 属性不等于 true 的任务，保留原有顺序、任务对象及输入数据。
> 保持 taskTitles 正常工作，加入针对性的测试。不要修改 checks/、移除现有测试或新增依赖包。
> 完成 Task 前，执行现有测试及 node checks/first-task.mjs。

Agent 根据生成的路由，在需要时记录 sprint 项目，在返回的 Task worktree 中实现修改并执行检查。
生成的区块提供已安装版本适用的确切命令与完成要求。

若工具不会自动加载仓库指引，请先设置其指引文件集成，或请它读取生成的文件后再试。
详见[快速上手排错](https://ait-native.dev/zh-cn/local-quickstart/#first-task)。

**4. 回到原始示例文件夹检查结果。**

```sh
node --test tests/*.test.mjs
node checks/first-task.mjs
```

功能检查会输出 `FIRST_TASK_ACCEPTED`。也请确认实际的 Task finish 结果：Task 已完成、
worktree 已清理，并在适用时关闭绑定的 sprint 项目。功能验收与工作流完成是两项分开的检查。
审阅修改后，再到自己的项目尝试一个小任务。

若结果显示 partial、pending 或 blocked，即使命令返回 0 或 Task 已完成，仍有未完成的必要步骤。
保留已成功的应用与原始身份，只恢复尚未完成的步骤，不重复应用。

## 你能得到什么

- **让需求与工作持续相连。** 明确的 Markdown sprint 项目及其 Plan 版本会绑定至 Task。
  上下文压缩后，生成的指示要求 agent 重新阅读该项目。
- **以项目当前的状态完成工作。** 独立 Task 各自拥有 worktree。AIT 会重新检查目标，
  由负责的执行者在必要时 rebase 并验证整合。实质冲突须先修复，才能成功 finish 并清理工作区。
- **出问题时找到相关上下文。** `ait blame` 将受影响的代码或 Plan 文字关联到已记录的版本与可用工作流历史。
  Agent 可据此诊断问题、做出范围明确的修正，并验证结果。

## 除了 worktree，为什么还需要 AIT？

Worktree 为任务提供独立文件。AIT 则以同一个 Task 生命周期管理需求、版本、适用检查与完成状态。
请和你现有的 agent、Git、issue tracker、CI 及脚本一起评估：

| 你需要回答的问题 | AIT 记录或协调的内容 |
| --- | --- |
| 这个修改对应哪个需求与验收条件？ | 绑定至 Task 的确切 Plan 项目与版本。 |
| 哪个结果通过检查？它能否整合至今天的目标？ | 版本身份、适用证据、目标检查与可恢复的完成状态。 |
| 后来出现的回归从哪里开始？ | 可通过 blame 取得的版本与工作流上下文。未知来源仍标示为未知。 |

实现与验证可以并行；应用至共享目标分支前，准入会重新验证并依序处理。
干净的 rebase 仍需要相关验证。Worktree 指示是工作流约束，并非操作系统沙箱；
blame 提供来源记录，不会自动诊断或修复问题。

试用[相同的工作流情境](https://ait-native.dev/zh-cn/demo/)，比较确认意图、审查、整合及调查问题所花的时间。

## 与 Git worktree 的测量比较

两轮分别公开的 200-session 实验，在相同的五个固定游戏开发测试项目上使用 GPT-5.6 Sol 的 max 推理设置。
每种工作负载各有 20 组通过准入的配对尝试。每轮有效结果包含 100 个全新 AIT session 与 100 个全新 Git session，
两组的功能验收结果均为 100/100。

| 实验 | 工作流 | 有效 session | 各工作负载 token 节省比例的中位数（95% CI） | 各工作负载耗时节省比例的中位数 |
| --- | --- | ---: | ---: | ---: |
| 已发布的 1.1.0 基准 | Sprint 禁用 | 100 AIT + 100 Git | **34.95%** (27.85%-39.77%) | **21.04%** |
| 自然查看重复实验 | Sprint 启用 | 100 AIT + 100 Git | **36.28%** (28.26%-41.83%) | **15.22%** |

这些模型供应商 token 的工作负载中位数结果，仅适用于指定模型与固定测试数据。
Session 是依序执行的，因此结果不衡量并行吞吐量，也不保证你的仓库会得到相同节省。

<details>
<summary>方法、排除项目与尚未完成的 Claude Fable 实验</summary>

已发布基准的 AIT 使用 46,300,272 tokens，Git 使用 70,140,925 tokens（减少 33.99%）；
证据历史包含 201 次执行，其中一笔功能结果被排除。
Sprint 启用的重复实验分别使用 45,432,262 与 71,238,660 tokens（减少 36.23%）；
证据历史包含 203 次执行，并披露三项排除记录。
表中的工作负载平衡指标是主要测量值；合并总量仅供描述。

两轮实验共享相同测试数据字节、工作负载矩阵、固定模型，以及对称的只读查看权限。
它们的工作流模式、提示词、受测 AIT 可执行文件、随机种子、日期及恢复历史不同。
这是结果方向相近的重复实验，不是合并观察值，也不是能推论 sprint 开关因果效果的 A/B 测试，
因此不能将 1.33 个百分点的差异归因于 sprint 模式。
结果范围仍限于这些固定测试数据与依序执行的全新 session，不能承诺适用所有工作负载，也未测量高并发执行。

[已发布基准的证据](https://github.com/weita2026/ait-native/tree/v1.1.0/ait-core/release/benchmarks/game-v1-g56s-max-complete200-fx27-20260826) ·
[Sprint 启用重复实验的证据](https://github.com/weita2026/ait-native/tree/benchmark-sprint-on-20260829/ait-core/release/benchmarks/game-v1-g56s-max-sprint-on-natural-complete200-20260828)

### Claude Fable 评测——未完成的检查点

这轮未完成、设置已固定的 200-session 评测，比较 AIT 的任务导向工作流与 agent 自行管理的本地 Git worktree，
两组使用相同的五种游戏开发工作负载。

**已记录进度：22 / 200 个 session**

该检查点观察到的 22 次执行全部有效且通过验收，没有切换至备用模型。
实验尚未完成，仍为 `claim_eligible=false`；这是保留的中期记录，不能视为已完成的 Claude/Fable 评测或新的成效宣称。

最新的平衡检查点为 20/200，每种工作负载各有两组完整 AIT/Git 配对：

| 工作负载 | 有效配对 | AIT token 节省比例 | Bootstrap CI95 |
| --- | ---: | ---: | ---: |
| GD-01 | 2 | 20.32% | 9.13% to 32.72% |
| GD-02 | 2 | -4.35% | -18.16% to 14.35% |
| GD-03 | 2 | 37.56% | 6.57% to 52.02% |
| GD-04 | 2 | 23.77% | 23.50% to 23.97% |
| GD-05 | 2 | 2.13% | -26.89% to 25.93% |

各工作负载 token 节省比例的中位数为 **20.32%**，整体 bootstrap CI95 为 **6.57% to 25.93%**。
此检查点的全部 20 次执行均有效且通过验收，没有统计排除，也没有切换至备用模型。
每种工作负载仅有两组配对，部分区间仍很宽或跨越零，因此公布这些中期数字是为了透明披露，并非产品成效宣称。

</details>

## 我为什么打造 AIT

<details>
<summary>促使我打造 AIT 的六个问题</summary>

1. **AI agent 经常产出一个巨大的 commit，却很难看出它代表什么工作。**

   Agent 可能修改数十个文件，再将所有内容塞进同一个 commit。
   Commit 看得出改了什么，却不清楚说明 agent 想完成哪件工作。
   我希望历史记录围绕有意义的任务组织，而非围绕 agent 刚好存下工作的时点。

2. **Sprint 卡应该对应到真正的工程工作。**

   我想要类似 Jira 的工作流：开一张 sprint 卡，就启动一个真正隔离的任务；
   完成任务，应代表问题确实获得解决。Ticket、agent、代码、验证与最终结果，应属于同一个生命周期。

3. **传统 Git 工作流是围绕人的行为设计的。**

   人通常先做一个小修改，再审查、暂存、commit、rebase，然后继续下一步。
   在 vibe coding 时代，agent 产出任务规模修改的速度更快。
   每次都替每个 agent 重复这些手动 Git 操作，开始成为工作阻力。

4. **Markdown 应该不只是仓库里的另一个文件。**

   Markdown 可能是人与 agent 最好的共同语言。Git 可以存储 Markdown，
   却不理解一个清单项目代表计划、任务或验收条件。
   我希望写在 Markdown 里的意图，能持续关联到实现它的代码。

5. **当 agent 弄坏东西时，我希望很快得到答案。**

   我不想为了理解一个回归，翻找旧对话、零散 commit 与互不相连的 ticket。
   AIT 将任务、版本、验证、agent 上下文与 Task finish 历史连在一起，
   让 `ait blame` 能从出错的代码行追溯至引入问题的工作。

6. **命令优先为 agent 设计。**

   CLI 的设计重点，不是让人反复输入时觉得顺手，而是让 agent 难以误解：
   稳定的命令、明确的状态、结构化结果、确切的工作区、清楚的失败消息，以及明确的下一步。
   人仍然决定意图、审阅结果，并承担后果。

</details>

## 搭配现有工具使用

AIT 不限定仓库使用哪种语言，也不尝试检测项目类型；构建、测试与忽略规则都来自你的仓库。
Coding agent 负责实现及选定的检查；AIT 管理任务生命周期，并执行适用的工作流条件。

`ait init` 建立本地 `.ait` 权威数据，并在 `AGENTS.md` 与 `CLAUDE.md` 生成受管理的工作流区块。
该生成的区块是有效命令的依据；本地仓库初始化不需要执行中的 `ait-server`。

**AIT 1.2.1 工作流：**命令与完成要求，请以已安装版本生成的指引为准。

Agent Teams、sprint 绑定与 Local/Remote 范围各自独立。
全新 `ait init` 默认启用 Agent Teams；已有仓库保留原设置，仍需受支持的 agent host 准备可用对话。
`ait team contacts` 提供绑定与原生可用性；`ait team session ensure` 准备已有成员，
不等于派发工作，也不提供桌面执行状态。准备 Reviewer 对话需要 server registration。

自动 session 准备与检查目前使用原生 Codex host。AIT 也会生成 `CLAUDE.md` 仓库指引。

<details>
<summary>历史会话检查</summary>

在 1.2.1 准备期间，一组隔离的 Codex/OpenCode 对话已完成指定范围的双向消息交换与 Local Task。
此证据仅涵盖该组对话与操作。

一组隔离的 Claude/OpenCode 对话使用同一个 Core 候选版本（`CMT-75997D091452`）完成一次原生双向消息交换。
原 Claude 对话也使用同一候选版本，分别通过已有绑定沿用与角色确认检查。角色确认返回 `instructions: null`。
首次启用仍待验证。

external-PM 回程尚未实现。一般的 live Claude host 编排与移动工作流仍未通过资格验证。
生成指引与未完成的 benchmark 不能证明 Claude host 已通过验证。

</details>

Agent Teams 与配置参考：
[Agent Teams 联系信息与 session](https://ait-native.dev/zh-cn/technical/1.2.1/agent-teams/) ·
[原生命令参考，包含 init 与 config](https://ait-native.dev/zh-cn/technical/1.2.1/cli/reference/ait/)。
这些是 1.2.1 参考文档；已有 [1.2.0 文档](https://ait-native.dev/zh-cn/development/1.2.0/)
保留已发布版本的范围。目前生成的 Claude 指引要求明确指定安全的 `--edit-root`，
AGENTS 指引则可使用返回的目录。请遵循实际安装版本的 harness 说明。

在 1.2.1 中，依生成指示执行 `ait task start`、`ait commit` 检查点、`ait plan sync` Markdown 沿革，
以及适用的 `ait task finish` 或 `ait workflow finish`。团队所需的独立审查与 finish 由指派的 Reviewer 负责。
Remote `ait workflow ready` 只读检查 readiness；加 `--apply` 才准备 candidate，后续 CI 与 guarded finish
保留实际返回的确切 identity。Server 在 formal acceptance 前重启后，可经明确的 ready apply
以相同 sealed 内容和 mode 重新准备新 Job、CI 及所需审查。已接受的 formal retry 复用原 acceptance。

- [1.2.1 使用与恢复手册](https://ait-native.dev/zh-cn/technical/1.2.1/)
- [完整命令目录](https://ait-native.dev/zh-cn/technical/1.2.1/cli/reference/)与[原生命令，包含 Git 互通](https://ait-native.dev/zh-cn/technical/1.2.1/cli/reference/ait/)
- [Python CLI/API](https://ait-native.dev/zh-cn/technical/1.2.1/integrations/python/)与[Node.js CLI/API](https://ait-native.dev/zh-cn/technical/1.2.1/integrations/node/)
- [组件](https://ait-native.dev/zh-cn/components/)与[发行状态](https://ait-native.dev/zh-cn/proof/)

源代码目标：**v1.2.1**。`ait-monorepo-source.json` 记录导出的组件 commit。
软件包渠道可用性请参阅[发行状态](https://ait-native.dev/zh-cn/proof/)。

<details>
<summary>已发布的 1.1.4 发行验证（2026-10-07）</summary>

核对日期 2026-10-07：稳定版 1.1.4 已通过 GitHub、PyPI、npm、Homebrew、APT 与 GHCR 发布，稳定别名也已回读。[WinGet 1.1.4 PR 448064](https://github.com/microsoft/winget-pkgs/pull/448064) 已合并，并通过新的公共源查询与 Windows x64 实际安装验证。[安装证据](https://github.com/weita2026/ait-native/actions/runs/37589427613)。[已核对的 1.1.4 发行归档](https://github.com/weita2026/ait-native/releases/tag/v1.1.4) 保留该历史发行。此时间点之后的变化请查看[发布状态](https://ait-native.dev/zh-cn/proof/)。

</details>

1.2.1 手册包括[使用](https://ait-native.dev/zh-cn/technical/1.2.1/#user-manual-pdf)、
[命令](https://ait-native.dev/zh-cn/technical/1.2.1/#command-manual-pdf)与
[Agent Teams](https://ait-native.dev/zh-cn/technical/1.2.1/#agent-teams-pdf) PDF。
归档的 1.1.1 技术手册、PDF 与录制演示
保留原版本及日期。当前版本的安装请使用[快速上手](https://ait-native.dev/zh-cn/local-quickstart/)
及已安装版本的指引。

## 各安装渠道提供什么

<details>
<summary>软件包内容与历史版本差异</summary>

已发布的 AIT 1.2.1 软件包内容：

| 渠道 | 声明内容 |
| --- | --- |
| PyPI `ait-native` | 调用带类型 PyO3 操作的 Python `ait` 前端；不含独立原生 CLI、Server 或 Runner。 |
| npm `@wa120/ait-native` | JavaScript/TypeScript API、Node-API 附加组件与 JavaScript `ait` 前端；不含独立原生 CLI、Server 或 Runner。 |
| Homebrew | 原生产品组合包含 `ait`、`ait-server` 与 `ait-runner`，安装时不启动任何后台进程。 |
| APT | `ait-native` 拥有全部三个原生命令；`ait-runner` 是仅声明依赖关系的过渡别名。软件包内的服务仍仅适用服务器。 |
| WinGet | WinGet 1.2.0（[PR 468379](https://github.com/microsoft/winget-pkgs/pull/468379)）已合并；[1.2.1 提交](https://github.com/microsoft/winget-pkgs/pull/497471) 正在等待社区审查。在 WinGet 公共目录列出 1.2.1 前，请使用 GitHub 的 Windows 归档。 |
| OCI | 分开提供 `ait-server` 与 `ait-runner` 镜像，版本标签为 `1.2.1` 与 `latest`。 |
| GitHub Release | 绑定校验码的原生压缩包，以及各声明渠道使用的软件包资产。 |

AIT 1.2.1 使用调用带类型 PyO3 与 Node-API 操作的 Python 和 JavaScript `ait` 前端，
在进程内执行 Core 操作。独立的原生 CLI、Server 与 Runner 可执行文件请使用原生发行渠道。

不可变的 1.1.0 Homebrew、apt 与 WinGet 产品软件包包含 `ait`／`ait-server` 组合，apt 另外提供 runner。
这项历史例外保持不变。现行渠道操作请参阅[安装指南](https://ait-native.dev/zh-cn/local-quickstart/)，
确切资产请查阅[发行页面](https://github.com/weita2026/ait-native/releases)。

</details>

## 安装 Python 或 JavaScript 软件包

选择其中一种软件包安装 `ait` 命令，再以 `ait --version` 确认版本：

Python 软件包需要 Python 3.11+；npm 软件包需要 Node.js 20+。

```sh
python -m pip install ait-native==1.2.1
npm install --global @wa120/ait-native@1.2.1
```

Python wheel 提供 Python `ait` 前端与 PyO3 绑定；npm 软件包提供 JavaScript `ait` 前端与
Node-API 附加组件。两者均不含独立的原生 CLI、Server 或 Runner 可执行文件。
这些命令固定安装 1.2.1。GitHub 最新发行、PyPI、npm `latest`、Homebrew 以及 Server、Runner
的 OCI `latest` 标签均已提供 1.2.1；WinGet 1.2.1 仍在等待社区审查。
各渠道当前可用性请查看[发布状态](https://ait-native.dev/zh-cn/proof/)。

## 迁移至 1.2.1

- **移除独立的 `ait-agent` SDK。** AIT 1.2.1 从 Node 和 Python 软件包移除已退役的独立 `ait-agent`
  SDK，包括 `AgentClient` 和 `AgentCapabilities`。通讯录、会话和交付请使用受支持的
  Agent Teams API，仓库操作请使用语言的直接绑定。
- **不再有 quick Task。** AIT 1.2.1 从原生 CLI 和两套 SDK 移除 `ait task quick`。
  新的受治理工作请执行 `ait task start --from <card>#<ref> --intent "<intent>"`。
  已有 Quick 记录可通过原有的 Task 与 Plan 命令查阅。
- **commit 与 branch。** 用 `ait commit TASK_ID -m MESSAGE` 记录工作，用
  `ait commit list|show|diff|ancestry` 查看；用 `ait branch create NAME --from-commit ID`
  与 `ait branch switch NAME`（需要同时改动工作区文件时加 `--restore`）管理分支。
  旧的 `snapshot` 与 `line` 名称仍保留为别名，但 1.2.0 不带 Task ID 的独立检查点写法已不可用：
  commit 需要 Task ID，并在该 Task 的 worktree 内创建。Commit ID 显示为 `CMT-` 加 12 位十六进制数字
  （相同数字的 `SNP-` 仍解析为同一个 commit）。
- **单一结果格式。** 每个命令都输出一个紧凑 JSON 结果（`ait-cli-result/v2`）。
  `--json`、`--full` 与 `--include-text` 已移除。

## 迁移至 1.2.0

已发布的 1.2.0 发行组合排除独立聊天命令
`ait-agent` 与 `ait-agent-worker`；Agent Teams 及核心 Python/Node
绑定保留。旧聊天绑定符号仍可导入，调用时返回明确的退役错误。保留设置、仓库数据及手动安装文件；
软件包升级依据对应渠道记录的文件所有权，不按 PATH 中的命令名称删除文件。

## 构建这份源代码

<details>
<summary>原生源码构建与语言绑定</summary>

在 macOS 或 Linux 的干净 checkout 中执行：

```sh
./build-release.sh
```

在 Windows PowerShell 中执行：

```powershell
.\build-release.ps1
```

构建会在 `dist/source-build/` 生成本地原生命令、直接 PyO3 Python wheel、
可移植的 JS/TS 软件包，以及当前主机适用的 Node-API addon。
这些源码构建产物及其凭据明确标示为不可发布；受保护的发行 CI 只会提升另外通过准入的家族产物。

在 Node.js，`import { NativeRuntime } from "@wa120/ait-native"`
会在当前进程加载软件包自有的 `native/ait_napi.node`。
npm 的 `ait` JavaScript 前端调用带类型的绑定操作，不会寻找或启动子可执行文件。

</details>

## 分享结果或获取帮助

[提问或分享工作流](https://github.com/weita2026/ait-native/discussions)，
或[报告问题](https://github.com/weita2026/ait-native/issues/new/choose)。
请告诉我们第一个 Task 是否完成、在哪里需要协助，以及是否能在另一个任务重复完成此工作流。
只分享你可以公开的信息；提供反馈不需要私有仓库。

<a id="license-map"></a>

## 许可对照

根目录的 [`LICENSE`](LICENSE) 已明确说明：根层发行控制、文档、`ait-core/**`、
`ait-runner/**`、`ait-python/**` 与 `ait-node/**` 采用 Apache-2.0。
唯一的组件例外为 `ait-server/**`，采用 AGPL-3.0-only。
各组件子树保留其确切的 `LICENSE` 与 `NOTICE`；捆绑发行不会变更任一组件的许可。

完整的软件包、源代码、构建与许可契约位于 [`docs/distribution.md`](docs/distribution.md)。
