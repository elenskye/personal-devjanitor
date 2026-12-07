# 交接

每轮开发收尾时更新（规则见 `CLAUDE.md`「工作方式」）。不是日志，也不是计划：只写接手的人要知道的现状、没做完的、等站主做的、要留意的。

## 现在（2026-12-07）

- **在做 v1.0.0 Phase 1（设计）**，第一轮的样张画完了，等站主挑。还没有 App 的代码。
- 设计画布：[DevJanitor Explore](https://claude.ai/artifact/X7vigj3imVNc5GcXmdyFWg)，源在 `design/`（见 `design/README.md`）。现在只有一页「EX1：主界面方向、树图画法、图标」，五张板：
  - 主界面三个方向：A 整盘一张图、B 工作台、C 问出来的盘
  - 树图怎么上色：T1 按类别、T2 按能不能清、T3 点阵
  - App 图标：I1 扫帚、I2 缺角的方块、I3 小机器人、I4 Peck 家的鸟
- Peck 1.0.0 已经复制进 `src/vendor/peck/`，DevJanitor 自己加的零件（树图、类别色）在 `design/src/lib/dj.mjs`，还是草稿。
- 没有正式版。

## 没做完的

- Phase 1 第二轮：站主挑定以后，把全部页面画出来（磁盘、清理、环境、Agent 和三种卡片、设置，各种状态，深浅两套），写 `docs/design.md`。
- 五张板只在本地截图里逐张看过（深浅各一遍），云端画布上的样子还没人看过。
- 方向 A 没画搜索；浅色下 T1 的系统、程序、开发三个颜色靠得近，定稿时要拉开。

## 等你做的

1. **在画布上挑三样**：主界面骨架（A / B / C，或者说怎么拼）、树图上色（T1 / T2 / T3）、图标（I1～I4）。要改的直接在板上评论或回对话。
2. 以后才用得上、现在不急：
   - Phase 7：真 DeepSeek 测试要一把 Key（到时用安全的方式给，不贴在对话里、不进仓库）。
   - Phase 8：自动更新的签名私钥要你放进 GitHub 仓库的 Secrets（到时给步骤）。

## 要留意

- **云端会话跑在 Linux 上**，运行不了 Windows 程序：编译和 Windows 上的测试靠 GitHub Actions，界面只能在浏览器里用 `?mock` 看。真窗口、真 C 盘、UAC 留到站主本机验收（`docs/architecture.md`「怎么验证」）。
- **提交的作者**用的是站主别的仓库里那个身份（仓库级的 `git config`）；新克隆的仓库要先设好再提交。
- **Peck 云端那份 Design System 是旧的**（0.1.0）；复制 Peck 以 visual-atelier 仓库里 `schemes/peck/`（1.0.0）为准。
- Atelier 的规矩里「画布默认只在本地」管的是 Atelier 自己的画布；DevJanitor 的画布站主明确要发云端。
