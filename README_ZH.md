# AIT

[English](README.md) · [简体中文](README_CN.md) · **[繁體中文](README_ZH.md)**

**AIT 是為 agent 團隊打造的 AI-native 版本控制**。從 coding agent 寫程式到各產業的工單，agent 團隊的每項交付都能驗收、能追溯；在公開的單一 agent 程式開發實驗中也更省 token。

[![最新穩定版本](https://img.shields.io/github/v/release/weita2026/ait-native?label=stable)](https://github.com/weita2026/ait-native/releases)
[![文件](https://img.shields.io/badge/docs-ait--native.dev-0ea5e9)](https://ait-native.dev/)
[![授權](https://img.shields.io/badge/license-Apache--2.0%20%2B%20AGPL--3.0--only-22c55e)](#license-map)

**[試跑第一個 Task](https://ait-native.dev/zh-tw/local-quickstart/#first-task)** ·
[觀看演示](https://ait-native.dev/zh-tw/demo/#in-action) ·
[1.2.1 手冊](https://ait-native.dev/zh-tw/technical/1.2.1/) ·
[發布狀態](https://ait-native.dev/zh-tw/proof/) ·
[取得協助](https://github.com/weita2026/ait-native/discussions)

[简体中文入门](https://ait-native.dev/zh-cn/local-quickstart/#first-task) ·
[繁體中文入門](https://ait-native.dev/zh-tw/local-quickstart/#first-task)

目前穩定版：**[1.2.1](https://github.com/weita2026/ait-native/releases/tag/v1.2.1)**，於 2026-12-04 發布。免費本機工作流，直接搭配你現有的 AI agent 與地端或雲端模型（**Codex、Claude、Gemini、OpenCode**）；AIT 不內建也不綁定任何模型或 coding agent。

---

## AIT 如何為你工作

**你不必自己操作指令列——連安裝與設定都不用。** 直接請你的 AI agent 安裝 AIT、初始化專案、切換模式並執行任務。設定完成後，AIT 會在 `AGENTS.md` 與 `CLAUDE.md` 自動產生工作流指引，讓 agent 在獨立工作區完成每一步，你只需掌握需求、審查與核准。*（開發者與 CI 維運人員也可直接呼叫 `ait`、Python／Node SDK 或選用的伺服器／執行器。）*

### 為三種 AI 協作情境設計

| | Coding-Agent 開發者與專案維護者 | Vibe Coding 用戶 | 白領 Agent 團隊 |
| --- | --- | --- | --- |
| **核心承諾** | **多 agent 並行開發免手動猜測整合：每項變更綁定需求、獨立審查，並以 `ait blame` 直接追查回歸。** | **Agent 做的每次修改都能先審查、可追溯、隨時復原。** | **Agent 的每項交付都有工單、負責人與可追溯來源。** |
| **解決痛點** | 大型更新掩蓋意圖、票單與交付脫節、多 agent 並行 Git 手動整合瓶頸、壓縮後規格失焦、回歸診斷耗時，以及 agent 猜測狀態浪費 token。 | 看不清 agent 實際改了什麼、分不清哪一版正常，以及改壞後無法乾淨復原。 | 分不清誰對 agent 交付負責、對應哪張工單，以及哪一版通過審查。 |
| **運作方式** | 預設工單模式（`sprint on`）：每筆 Markdown 工單綁定獨立 Task 工作區、保存不可變版本、執行專案檢查與獨立審查、將相容並行成果對齊最新進度並套用審核過的版本。 | 在獨立工作區啟動 Task、保存版本，經確認後才套用。小幅快速調整可用基本交付模式（`sprint off`），大型改動切回工單模式（`sprint on`）保留驗收標準。 | 每筆文書或業務需求成為綁定 Task 的 Markdown 工單，由內建角色模板指派負責人準備、審查並以版本形式交付文件於儲存庫中。 |
| **你能得到什麼** | 多 agent 並行下保證「審過的＝套用的」、跨壓縮持久意圖、行級 `ait blame` 回歸定位、單一 agent 實測省 token、直連 PyO3／Node-API SDK、明確 Git 匯入／匯出與選用 `ait-server`/`ait-runner` CI。 | 套用前看清所有變更、不滿意時隨時**復原**到先前正常版本，以及從出錯的程式行直接追回原始需求。 | 交付前必經獨立審查，並清楚記錄工單、負責角色與核准版本。*（註：多 agent 團隊耗用的 token 高於單一 agent；更省 token 僅適用於單一 agent 程式開發。）* |
| **目前範圍與邊界** | 獨立工作區屬工作流邊界，非作業系統沙箱；順利對齊進度不證明語意正確；多 agent 短任務耗用 token 高於單一 agent。 | 透過 Codex、Claude、Gemini 或 OpenCode 運作的本機儲存庫工作流；目前沒有瀏覽器介面。獨立工作區屬工作流邊界，非作業系統沙箱。 | 內建 8 個起始產業模板與 82 份角色模板（編號 `1–8`；`0` 維持預設軟體流程，請 agent 啟用即可）。模板僅準備角色席位，不授予 ERP／外部系統權限、無外部系統整合，且尚無公開非軟體客戶實績；付款、法定簽核、品質放行與正式上線仍由人負責。 |

> **八大起始產業模板：** 製造業、批發與零售業、軟體與資訊服務業、金融與保險業、專業與技術服務業、運輸與倉儲業、媒體與出版業、科學研究。*（角色模板 `4–81` 與產業文件目前為繁體中文；核心角色 `0–3` 為英文。）*

---

## `ait-native` 發布的產品組成

`ait-native` 是以 Rust 打造的五元件套件，共用同一個本機核心引擎（`ait-core`）。日常使用完全離線、免架設伺服器；選用的伺服器與執行器被動隨附於原生套件中，僅在團隊手動啟用遠端審查或 CI 時運作。

| 元件 | 定位 | 提供能力 |
| --- | --- | --- |
| **`ait`** | 核心原生 Rust CLI 與本機引擎 | 離線版本控制與工單治理：Markdown 計畫與工單綁定、每筆 Task 的獨立工作區、不可變版本、審查與交付把關、`ait blame` 追溯、精簡本機 Binary DB 儲存、明確 Git 匯入／匯出、自動產生 `AGENTS.md`/`CLAUDE.md`，以及內建 Agent Teams（預設 + 8 大產業／82 角色）。 |
| **`ait-python`**（PyPI：`ait-native`） | Python CLI 與直連 PyO3 SDK | 透過 `pip` 安裝後即可執行 `ait` 或在 Python 同一行程內直連 Rust 核心，不打包獨立 CLI 或伺服器。 |
| **`ait-node`**（npm：`@wa120/ait-native`） | Node.js/TS CLI 與直連 Node-API SDK | 透過 `npm` 安裝後即可執行 `ait` 或經由原生 `.node` 擴充在行程內直連 Rust 核心，不打包獨立 CLI 或伺服器。 |
| **`ait-server`** | 選用自架協作伺服器 | 多機同步、遠端審查／政策權威與 CI 任務佇列；安裝後絕不自動啟動。 |
| **`ait-runner`** | 選用 CI 執行器 | 向 `ait-server` 領取排隊中的驗證工作、執行專案自訂檢查並回報結果。 |

```mermaid
flowchart LR
    User["使用者與 AI Agents (Codex / Claude / Gemini / OpenCode)"]

    subgraph Local["本機入口（離線即可運作）"]
        CLI["ait (原生 Rust CLI)"]
        PY["ait-python (PyPI: ait-native)"]
        NODE["ait-node (npm: @wa120/ait-native)"]
    end

    CORE["ait-core (共用 Rust 核心引擎)"]
    REPO[("本機儲存庫 (.ait Binary DB / Packs / 獨立工作區)")]
    GIT[("Git 儲存庫 (選用匯入／匯出)")]

    subgraph Remote["選用遠端設施（需手動啟動）"]
        SRV["ait-server (同步 / 審查 / 政策 / CI 佇列)"]
        RUN["ait-runner (領取任務並執行檢查)"]
    end

    User --> CLI
    User --> PY
    User --> NODE

    CLI -->|"原生編譯直連"| CORE
    PY -->|"PyO3 行程內直連"| CORE
    NODE -->|"Node-API 行程內直連"| CORE

    CORE -->|"本機權威"| REPO
    CORE -.->|"明確互通"| GIT

    CORE -.->|"HTTP (選用同步與審查)"| SRV
    RUN -->|"HTTP (領取任務與回報結果)"| SRV
```

**尚未公開項目：** `aitk`（本機唯讀歷史檢視器，待六平台驗證）、`ait-web` 瀏覽器版本（條件式規劃，目前無瀏覽器協作）以及跨產業代管／訂閱服務（僅屬未來路線圖）。詳見[元件說明](https://ait-native.dev/zh-tw/components/)與[發布狀態](https://ait-native.dev/zh-tw/proof/)。

---

## 三大核心價值

1. **可驗收：審過的，就是交付的。**
   每筆需求都綁定專屬 Task 與獨立工作區。獨立審查指向精確保存的版本，交付時套用的也是同一個版本。當主專案持續推進時，相容變更會對齊最新進度並重新檢查，實質衝突則明確停下等待解決；缺少檢查或核准一律拒絕套用。
   - *1.2.1 驗證案例（`LT-0003`）：* OpenCode 開發者依 Codex 審查者意見修改後，審查者核准 `CMT-64E7D06BD661`，本機交付套用的正是同一個版本。
   - *邊界：* 順利對齊進度或審查摘要不保證語意完全正確，最終驗收仍由人負責。

2. **可追溯：每項變更都查得回當初的需求。**
   每個 Task 串聯原始需求、版本、檢查、審查與交付結果。日後發生異常時，`ait blame` 可從受影響的程式行或文件段落追回引入它的版本與上下文。
   - *邊界：* `ait blame` 僅提供唯讀來源追溯，不記錄隱藏推論過程，也不會自動偵錯或修復程式碼。

3. **更省 token（單一 agent 程式開發實測）：讓 agent 少猜、少重來。**
   每個 `ait` 指令皆輸出單一精簡 JSON 結果，附帶明確識別碼、工作區與下一步指示，大幅減少 agent 摸索與重試，且在上下文壓縮後能找回原任務。
   - *限定範圍證據：* 在兩輪已完成的 200-session GPT-5.6 Sol Max 遊戲開發實驗中，單一 agent 的 AIT 工作流相較 agent 管理的本機 Git 獨立工作區，工作負載中位數減少約 **35–36%** 供應商回報 token（基準實驗 `34.95%`；sprint-on 重複實驗 `36.28%`）。
   - *邊界：* 結果嚴格限於該模型、凍結測試樣本與循序單一 agent 程式任務，不構成普遍保證；**請勿預期多 agent 團隊更省 token**（短任務中多 agent 用量高於單一 agent）。

---

## 實際演示

[![LT-0003：OpenCode 修改、Codex 審查與同一筆本機套用版本](https://ait-native.dev/public/tour/1.2.1/zh-tw/ait-task-tour.gif)](https://ait-native.dev/zh-tw/demo/#in-action)

任務 `LT-0003` 剪輯重播：OpenCode 開發者依 Codex 審查意見修改，本機交付套用完全相同的核准版本。播放長度非效能基準。[觀看附字幕與完整文字紀錄](https://ait-native.dev/zh-tw/demo/#in-action) · [查看並行工作與回歸情境](https://ait-native.dev/zh-tw/demo/#demo-scene)。

---

## 快速開始（直接請 Agent 操作，免打終端指令）

在 **Codex、Claude、Gemini 或 OpenCode** 中開啟你的專案資料夾，請 agent 自動安裝 AIT、初始化專案並切換適合的模式。

### 1. 貼上一段設定指令給 Agent

- **Coding-agent 開發者與維護者（工單模式、多工作區並行與獨立審查 — 預設）：**
  > 請幫我安裝 `ait-native` 1.2.1（參考 https://ait-native.dev/zh-tw/local-quickstart/；若為 Windows，在 WinGet 1.2.1 審核完成前請改用 GitHub Release v1.2.1、PyPI 或 npm），在這個專案執行 `ait init`，將我的名稱設為 `"<你的名稱>"`，維持工單模式（`sprint on`），並依產生的 `AGENTS.md` / `CLAUDE.md` 指引執行每筆 Task。

- **Vibe Coding 用戶（快速改動、先審再套、隨時復原，免正式工單）：**
  > 請幫我安裝 `ait-native` 1.2.1（參考 https://ait-native.dev/zh-tw/local-quickstart/；若為 Windows，在 WinGet 1.2.1 審核完成前請改用 GitHub Release v1.2.1、PyPI 或 npm），在這個專案執行 `ait init`，將我的名稱設為 `"<你的名稱>"`，並切換為基本交付模式（`sprint off`）。之後所有修改請依產生的 `AGENTS.md` / `CLAUDE.md` 指引執行。

- **白領／跨產業 Agent 團隊（八大起始產業模板）：**
  > 請幫我安裝 `ait-native` 1.2.1（參考 https://ait-native.dev/zh-tw/local-quickstart/），在這個專案執行 `ait init`，將我的名稱設為 `"<你的名稱>"`，並啟用「`<你的產業>`」模板（編號 `1–8`）。之後請依產生的 `AGENTS.md` / `CLAUDE.md` 指引工作。

Agent 會自動安裝 `ait`、初始化 `.ait`、設定模式並同步更新 `AGENTS.md` / `CLAUDE.md`，讓你全程免碰終端機。

### 2. 用白話提需求、切模式、審查、追溯或復原

- **日常交辦**：像平常一樣告訴 agent 想實作、重構、編輯或起草什麼；它會自動在獨立工作區作業、保存版本、跑專案檢查，等你確認後再套用。
- **隨時切換模式**：直接告訴 agent「*這個改動比較大，切回工單模式*」或「*先切到快速模式做小調整*」，agent 會自動調整設定並更新工作流指引。
- **隨時審查、追溯或復原**：請 agent 展示套用前的差異、用 `ait blame` 追查出錯來源，或將不滿意的更新**復原**回先前正常版本。
- **想先跑 5 分鐘範例沙盒？** 下載 [第一個 Task 範例 ZIP](https://ait-native.dev/downloads/ait-first-task.zip)（[SHA-256](https://ait-native.dev/downloads/ait-first-task.sha256)），交給 agent 開啟並依[互動入門指南](https://ait-native.dev/zh-tw/local-quickstart/#first-task)體驗。

AIT 保持**儲存庫語言中立**：不偵測程式語言、不猜測建置／測試／忽略規則（由專案自行提供），並支援隨時與 Git 雙向匯入／匯出。

<details>
<summary>手動終端指令（供開發者、維運人員或 CI 腳本使用）</summary>

GitHub Releases、PyPI、npm、Homebrew、APT 與 GHCR OCI 均已提供 **1.2.1**（[WinGet 1.2.1 PR 497471](https://github.com/microsoft/winget-pkgs/pull/497471) 社群審核中）。完整通路說明見[安裝指南](https://ait-native.dev/zh-tw/local-quickstart/)與[發布狀態](https://ait-native.dev/zh-tw/proof/)。

```sh
# 透過 Python (3.11+) 或 Node.js (20+) 安裝（或使用 Homebrew / APT / GitHub Releases）
python -m pip install ait-native==1.2.1
# npm install --global @wa120/ait-native@1.2.1

# 驗證與初始化
ait --version
cd your-project
ait init
ait config set --user-name "your-name"

# 選用模式切換
ait config set --sprint on           # 工單模式（預設）
ait config set --sprint off          # 基本交付（快速 vibe coding）
ait config set --industry <1..8>     # 跨產業 agent 團隊模板（0 = 預設軟體）
```

</details>

---

## 為什麼光有獨立工作區還不夠？

| 你真正想確認的問題 | AIT 提供的保證 |
| --- | --- |
| 這次改動對應哪個需求與驗收條件？ | 每個 Task 與 Markdown 需求及驗收標準持久綁定，上下文壓縮後也能還原。 |
| 多個 agent 並行時如何省去手動 Git 整合？ | 每個 Task 擁有獨立工作區；相容更新會對齊最新進度並重測，實質衝突則明確停下。 |
| 審核過的版本真的有原封不動套用嗎？ | 審查、檢查與交付都鎖定同一個不可變版本；缺證據或核准一律拒絕。 |
| Agent 改壞東西怎麼辦？ | `ait blame` 直接從問題行追回需求與交付脈絡，並可隨時復原到先前版本。 |
| 可以沿用 Git 與現有 agent 嗎？ | 可以。AIT 與 Git 明確互通（匯入／匯出），直接搭配 Codex、Claude、Gemini 或 OpenCode。 |

---

## 與本機 Git 獨立工作區的實測比較（單一 Agent 程式開發）

兩輪分別發布的 200-session 實驗以 **GPT-5.6 Sol Max** 在相同五組凍結遊戲開發測試集上比較 AIT 與 agent 管理的本機 Git worktree（每輪 100 次全新 AIT 對比 100 次全新 Git，雙方功能驗收率均為 100/100）：

| 實驗 | 模式 | 有效回合 | 工作負載中位數 token 節省（95% CI） | 工作負載中位數耗時節省 |
| --- | --- | ---: | ---: | ---: |
| 1.1.0 基準實驗 | Sprint off | 100 AIT + 100 Git | **34.95%** (27.85%–39.77%) | **21.04%** |
| 自然檢視重複實驗 | Sprint on | 100 AIT + 100 Git | **36.28%** (28.26%–41.83%) | **15.22%** |

結果嚴格限於該指定模型、凍結測試集與循序單一 agent 回合，不衡量多工並行或多 agent 團隊，亦不保證每個儲存庫皆有相同節省。

<details>
<summary>實驗方法、排除說明與未完成的 Claude Fable 階段紀錄</summary>

- **總量與排除：** 1.1.0 基準實驗總計消耗 `46,300,272` AIT tokens 對比 `70,140,925` Git tokens（低 `33.99%`；執行 201 次、揭露排除 1 次功能失敗）。sprint-on 重複實驗為 `45,432,262` 對比 `71,238,660`（低 `36.23%`；執行 203 次、揭露排除 3 次）。上表工作負載中位數為主指標，總量為描述性參考。
- **非因果重複實驗：** 兩輪共用測試樣本、任務矩陣、固定模型與對稱唯讀檢視規則，但提示詞、受測二進位、隨機種子與日期不同；視為收斂重複驗證，不可合併樣本，亦不將 `1.33` 個百分點差異歸因於 sprint 模式。
- **證據連結：** [1.1.0 基準證據](https://github.com/weita2026/ait-native/tree/v1.1.0/ait-core/release/benchmarks/game-v1-g56s-max-complete200-fx27-20260826) · [Sprint-on 重複證據](https://github.com/weita2026/ait-native/tree/benchmark-sprint-on-20260829/ait-core/release/benchmarks/game-v1-g56s-max-sprint-on-natural-complete200-20260828)。
- **Claude Fable 未完成階段紀錄（`claim_eligible=false`）：** 目前進度 `22/200` 回合（最新平衡檢視 `20/200`，`GD-01`–`GD-05` 各 2 組配對，工作負載中位數 `20.32%`，bootstrap CI95 `6.57%`–`25.93%`，部分區間跨零）。僅為透明公開，不構成已完成實驗或產品宣稱。

</details>

---

## 技術參考、通路明細、升級與原始碼建置

<details>
<summary>我為何打造 AIT（背後的六個痛點）</summary>

1. **AI agent 常產出看不出意圖的大型更新。** 歷史應圍繞有意義的任務組織，而非隨意存檔點。
2. **工單應成為真實受治理的執行流程。** 需求、agent、成果、驗證與交付屬於同一個生命週期。
3. **傳統 Git 工作流是為人類節奏設計的。** 在多 agent 時代重複手動暫存、提交與對齊操作會成為瓶頸。
4. **Markdown 應與實際執行相連。** 寫在 Markdown 的清單與驗收條件應直接綁定交付版本。
5. **追查回歸不應翻找散落對話。** 串聯需求、版本、審查與交付脈絡，讓 `ait blame` 成為立即診斷起點。
6. **Agent 介面應盡量消除猜測。** 穩定語法、精簡結構化 JSON、明確工作區與下一步指引減少重試，同時保留人類最終決定權。

</details>

<details>
<summary>各安裝通路內容明細（1.2.1）</summary>

| 通路 | 安裝內容 |
| --- | --- |
| PyPI `ait-native` | Python `ait` CLI 與 PyO3 型別綁定（行程內直連 Rust）；不含獨立原生 CLI、Server 或 Runner 執行檔。 |
| npm `@wa120/ait-native` | JS/TS API、平台 Node-API 擴充（`native/ait_napi.node`）與 JS `ait` CLI（行程內直連 Rust）；不含獨立原生 CLI、Server 或 Runner。 |
| Homebrew | 原生三合一套件（`ait`、`ait-server`、`ait-runner`）；安裝時不啟動任何背景服務。 |
| APT | `ait-native` 擁有三個原生命令（`ait-runner` 套件僅為純相依過渡別名）；封裝服務僅限 server。 |
| WinGet | `1.2.0`（[PR 468379](https://github.com/microsoft/winget-pkgs/pull/468379)）已合併；`1.2.1`（[PR 497471](https://github.com/microsoft/winget-pkgs/pull/497471)）社群審核中，列出前請先用 GitHub Release Windows 封存檔。 |
| GHCR OCI | 獨立的 `ait-server` 與 `ait-runner` 映像，標記 `1.2.1` 與 `latest`。 |
| GitHub Release | 附帶校驗碼（`SHA256SUMS`）的全平台原生封存檔與封裝資產。 |

*歷史例外：* 不可變的 `1.1.0` Homebrew、APT 與 WinGet 套件僅含 `ait` + `ait-server`（APT 另行封裝 `ait-runner`）；其後所有原生版本皆採三合一封裝。

</details>

<details>
<summary>從 1.2.0 升級至 1.2.1 與 1.2.1 技術手冊</summary>

- **公開命令詞彙（`commit` 與 `branch`）：** 1.2.1 採用 `ait commit TASK_ID -m MESSAGE`、`ait commit list|show|diff|ancestry|revert`、`ait branch create NAME --from-commit ID` 與 `ait branch switch NAME [--restore]`。識別碼顯示為 `CMT-` 加 12 碼十六進位（舊 `SNP-` 仍可解析，`snapshot`/`line` 保留過渡別名）；無 Task ID 的獨立存檔已停用。
- **預設單一精簡 JSON（`ait-cli-result/v2`）：** 所有指令預設輸出精簡 JSON，已移除 `--json`、`--full` 與 `--include-text`。
- **移除 `ait task quick`：** 新任務請用 `ait task start --from <card>#<ref> --intent "<intent>"`（或以 `--sprint off` 切換非工單模式）。
- **退役獨立聊天元件與 SDK：** 1.2.0 起排除獨立 `ait-agent`／`ait-agent-worker`，1.2.1 並自 Python／Node 套件移除退役的獨立 `ait-agent` SDK；Agent Teams 與核心綁定持續支援。
- **1.2.1 線上技術手冊：** [技術總覽](https://ait-native.dev/zh-tw/technical/1.2.1/) · [完整命令目錄](https://ait-native.dev/zh-tw/technical/1.2.1/cli/reference/) · [原生命令與 Git 互通](https://ait-native.dev/zh-tw/technical/1.2.1/cli/reference/ait/) · [Agent Teams](https://ait-native.dev/zh-tw/technical/1.2.1/agent-teams/) · [Python](https://ait-native.dev/zh-tw/technical/1.2.1/integrations/python/) · [Node.js](https://ait-native.dev/zh-tw/technical/1.2.1/integrations/node/)。
- **1.2.1 PDF 手冊：** [使用手冊 PDF](https://ait-native.dev/zh-tw/technical/1.2.1/#user-manual-pdf) · [命令手冊 PDF](https://ait-native.dev/zh-tw/technical/1.2.1/#command-manual-pdf) · [Agent Teams PDF](https://ait-native.dev/zh-tw/technical/1.2.1/#agent-teams-pdf)。

</details>

<details>
<summary>從原始碼建置</summary>

原始碼目標：**v1.2.2**（`ait-monorepo-source.json` 記錄確切匯出元件版本）。

```sh
# macOS / Linux
./build-release.sh
```

```powershell
# Windows PowerShell
.\build-release.ps1
```

於 `dist/source-build/` 產出本機原生執行檔、直連 PyO3 Python wheel、JS/TS 套件與本機 Node-API 擴充（屬不可直接發布的本機產物；正式發行僅推廣另行驗證的產物）。

</details>

---

## 回饋與社群

[提問或分享工作流](https://github.com/weita2026/ait-native/discussions) · [回報問題](https://github.com/weita2026/ait-native/issues/new/choose)

歡迎分享你的第一個 Task 是否順利完成、復原與追溯是否符合預期，以及卡關處。請只分享可公開的資訊。

## License Map

根目錄 [`LICENSE`](LICENSE) 明確界定：根目錄發行控制、文件、`ait-core/**`、`ait-runner/**`、`ait-python/**` 與 `ait-node/**` 採用 Apache-2.0；唯一例外為 `ait-server/**`，採用 AGPL-3.0-only。各元件子樹保留各自的 `LICENSE` 與 `NOTICE`，打包不改變任何元件授權。完整封裝、原始碼、建置與授權契約見 [`docs/distribution.md`](docs/distribution.md)。
