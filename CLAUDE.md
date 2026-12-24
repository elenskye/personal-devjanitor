# CLAUDE.md

DevJanitor（仓库 personal-devjanitor）：只给我一个人用的 Windows 电脑管家：看清磁盘被什么占了、清掉能清的、和 Agent 聊着清。Tauri 2 + React + TypeScript + Rust + SQLite。

## 开工前

1. **每次开发前先问我这次属于哪种程度**（见「版本」），定了版本号再动手。
2. 读 `HANDOFF.md` 和 `docs/requirements.md` 里要动的那几节；有 Phase 计划时读 `docs/roadmap.md`；动手前读 `docs/architecture.md` 对应的那节。

## 版本

- 版本号 `主.次.补`，从 1.0.0 起。小幅优化、修 Bug 升最后一位（1.0.0 → 1.0.1）；新功能、大幅优化升中间一位（1.0.0 → 1.1.0）；升第一位（→ 2.0.0）由我决定。
- 升中间一位、第一位的计划分 Phase（比如 1.2.0 Phase 1～5），写进 `docs/roadmap.md`；升最后一位的不分 Phase。
- **正式版**（怎么出见 `docs/architecture.md`「正式版」）：升最后一位的做完自动出；升中间一位、第一位的只在最后一轮收尾时自动出，中间的 Phase 我说要出才出（我也可能自己出）。

## 工作方式

- **重要决定先问我**：功能范围、页面结构、数据结构、新增依赖、任何拿不准的地方，都用提问功能（ASK）问，给推荐方案、写清后果，由我来定。定过的记进 `docs/requirements.md`「我的决定」，不再问。
- **子代理**：善用子代理。简单的活（找文件、照抄、跑检查）交给 Haiku，重活（调研、实现、审查）交给 Sonnet / Opus。
- **Git**：
  - 在 `main` 上做。每一轮开发你自己 commit（不用问，可以分几个）。
  - 提交信息 `vX.Y.Z: dev description`：全英文，一行，简约、概括，可以直接写 `fix some problems`、`minor improvement`。
  - 提交的作者是我（本仓库的 `git config user.name` / `user.email`，和我别的仓库一样）。**不准署名**：不加 `Co-Authored-By`、会话链接这类东西（`.claude/settings.json` 已关掉 Claude Code 默认加的）。
  - **push**：我的本机上由我来做；云端会话（容器是临时的，我没法从里面 push）每轮做完由你直接推 `main`（2026-12-07 我定）。
  - 每轮汇报列出这一轮的 commit：哈希前 7 位、提交信息、各改了什么。
  - 不 force push、不改写历史，我说的除外。
- **交接**：`HANDOFF.md` 每轮收尾都更新（做完的删掉）。它不是日志，也不是计划。
- **汇报**：中文、简洁：改了什么、你自己选的地方、怎么验证的、这一轮的 commit。

## 两个参考仓库（都只读）

- **Pomelo**（`elenskye/pomelo`）里的 DevJanitor 是这个 App 的样板：`src-tauri/src/youzi/assistants/janitor/`、`src/modules/youzi/assistants/Janitor*.tsx`、它的 `docs/requirements.md`「DevJanitor」。学它的做法（Agent 只能提议、受保护的地方、只读命令清单、假系统里开发），代码按 Windows 重写。不改 Pomelo。
- **visual-atelier**（`elenskye/visual-atelier`）里的 Peck Design System（`schemes/peck/`）是视觉的来源。**不改 Atelier 的代码和文档**；要用的文件复制进本仓库（见 `docs/architecture.md`「视觉」）。DevJanitor 自己的设计画布，源在本仓库 `design/`，发到云端画布（链接见 `HANDOFF.md`）。

## 文档规则

- 给我看的（`README.md`、`CLAUDE.md`、`AGENTS.md`、`HANDOFF.md`、`docs/`）：全中文、越短越好，只写现状、规则和决定，不写变更历史，也不写 Agent 看代码就知道的。代码、注释、脚本、提交信息按 Agent 效率最高的方式写。
- **一件事只写在一处**，别处要提只写「见某文档某节」：

| 文件 | 管什么 |
|---|---|
| `README.md` | 是什么、怎么装、怎么用 |
| `CLAUDE.md` | 给 Agent 的规则（本文件） |
| `HANDOFF.md` | 现在到哪、没做完的、等我做的、干活时要留意的（每轮更新） |
| `docs/roadmap.md` | Phase 计划、以后做什么、做完的版本 |
| `docs/requirements.md` | 功能做什么、我的决定 |
| `docs/architecture.md` | 为什么这么做、踩过的坑、怎么验证、正式版怎么出 |
| `docs/testing.md` | Windows 本机验收清单 |
