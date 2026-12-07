# 交接

每轮开发收尾时更新（规则见 `CLAUDE.md`「工作方式」）。不是日志，也不是计划：只写接手的人要知道的现状、没做完的、等站主做的、要留意的。

## 现在（2026-12-07）

- **在做 v1.0.0，还没开工**：仓库初始化好了，只有文档和配置，没有代码。8 个 Phase 的计划在 `docs/roadmap.md`，等站主看过。
- 没有正式版。
- 设计画布还没建（Phase 1 建，链接到时写在这里）。

## 等你做的

1. **看 `docs/roadmap.md` 的 Phase 计划和 `docs/requirements.md`**，要改的说；没问题就说 Phase 1 开工。
2. 以后才用得上、现在不急：
   - Phase 7：真 DeepSeek 测试要一把 Key（到时用安全的方式给，不贴在对话里、不进仓库）。
   - Phase 8：自动更新的签名私钥要你放进 GitHub 仓库的 Secrets（到时给步骤）。

## 要留意

- **云端会话跑在 Linux 上**，运行不了 Windows 程序：编译和 Windows 上的测试靠 GitHub Actions，界面只能在浏览器里用 `?mock` 看。真窗口、真 C 盘、UAC 留到站主本机验收（`docs/architecture.md`「怎么验证」）。
- **提交的作者**用的是站主别的仓库里那个身份（仓库级的 `git config`）；新克隆的仓库要先设好再提交。
- **Peck 云端那份 Design System 是旧的**（0.1.0）；复制 Peck 以 visual-atelier 仓库里 `schemes/peck/`（1.0.0）为准。
- Atelier 的规矩里「画布默认只在本地」管的是 Atelier 自己的画布；DevJanitor 的画布站主明确要发云端。
