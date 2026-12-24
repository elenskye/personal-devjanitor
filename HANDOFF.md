# 交接

每轮收尾时更新：只写接手的人要知道的现状、没做完的、等站主做的、要留意的。

## 现在

- 最新正式版 v1.0.5（[Releases](https://github.com/elenskye/personal-devjanitor/releases)），站主电脑上装的就是它。没有代码签名（站主定的）。
- 设计画布：[DevJanitor Explore](https://claude.ai/artifact/X7vigj3imVNc5GcXmdyFWg)，源在 `design/`。v1.0.5 的界面小改动没有回画到画布上。

## 没做完的

- 一键清理跑起来后没有 STOP 按钮（关 App 会停；底下已经能停，差一个按钮和命令）。
- 只有自动测试、没在真机上看过的：卸载队列的 NEXT / STOP、停掉 Agent 后它不再接着提议、英伟达缓存过大的提示、150% 缩放。

## 等你做的

1. 私钥 `%USERPROFILE%\.tauri\devjanitor.key` 存进密码管理器（Secrets 里的取不出来），存好后本机那份可以删。

## 要留意

**在 Claude 桌面 App 里干活**

- 它跑在 MSIX 容器里，写 `AppData`、改注册表都会被重定向。装和启动 DevJanitor 都要从容器外：`Start-Process explorer.exe -ArgumentList "E:\DevTools\install-devjanitor.cmd"`（装本机最新编出来的那个；App 开着时装不上，先关）。看真实路径用 `\\localhost\C$\…`。
- 桌面控制：窗口最大化后后台点击才稳；元素编号每次都变，按截图坐标点；CONFIRM 只等 3 秒，两下放在同一批里。CLEAN 左边那一栏后台有时点不了，要全屏控制。
- 用 PowerShell 5.1 的 `Get-Content` / `Set-Content` 改源码会把中文弄坏，用 Edit 或 Python（`encoding="utf-8"`）。
- 测搬家时，自己跑着的命令行里别写那个文件夹的路径：在用检查会当成有人正用着。
- 验断网和 RETRY：用带 `HTTPS_PROXY=http://127.0.0.1:<没人听的端口>` 的 `.cmd` 启动 App。

**本机环境**：Git、Node、pnpm；Rust 在 `E:\DevTools`（`RUSTUP_HOME` / `CARGO_HOME`）；VS 2022 Build Tools。没有 `gh`。

**云端会话**：提交钩子会提示把作者改成 Claude，不改（站主只用自己的署名）；新克隆的仓库先设好 `git config user.name` / `user.email` 再提交。
