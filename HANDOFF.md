# 交接

每轮开发收尾时更新（规则见 `CLAUDE.md`「工作方式」）。不是日志，也不是计划：只写接手的人要知道的现状、没做完的、等站主做的、要留意的。

## 现在（2026-12-08）

- **v1.0.0 Phase 2（骨架和流水线）做完**，下一步 Phase 3（扫描引擎）。没有正式版。
- 有的：Tauri 工程（无系统标题栏，顶栏画窗口按钮）、五页导航（Ctrl+1～5）、深浅跟随系统、`?mock`、假 C 盘和沙盒、SQLite（`app.db` 和设置）、认盘（真盘走 Win32）。
- 页面：DISK 只有首次打开的选盘（SCAN 灰着，Phase 3～4 接）；SET 只有 LOOK 和 ABOUT；CLEAN / ENV / AGENT 是一块写着「在 Phase N 做」的占位。顶栏的盘按钮只给扫过的盘，现在一个都没有（照 R1-Disk-First）。
- GitHub Actions：每次推 `main` 在 Windows 上编译、测试、出 NSIS 安装包（Actions 的 Artifacts 里叫 `DevJanitor-setup`，留 14 天）。
- 设计画布：[DevJanitor Explore](https://claude.ai/artifact/X7vigj3imVNc5GcXmdyFWg)，源在 `design/`（见 `design/README.md`）。

## 没做完的

- 安装包没在真 Windows 上装过、开过（窗口拖动、最大化、深浅跟随系统、WebView2 里的字体）。
- 图标没在真的 Windows 任务栏上看过（125%、150% 缩放时会不会糊）。

## 等你做的

1. 想先看一眼的话：Actions 最新一次运行里下 `DevJanitor-setup`，装上开开（装到当前用户，不要管理员权限；没签名，Windows 会提示「未知发布者」）。不看也不挡 Phase 3。
2. 做到那一步再问你、现在不用答：
   - Phase 5：系统类（`C:\Windows\Temp`、更新缓存）要管理员权限才删得掉，又在受保护的地方里，由谁删；点 CLEAN 前要不要再确认一次；多大算大文件、多久算很久没动。
   - Phase 7：移到回收站以后空间没真腾出来（清空才算），Agent 报数时怎么说；Agent 的说明里哪些固定、不让改；真 DeepSeek 测试要一把 Key（到时用安全的方式给，不贴在对话里、不进仓库）。
   - Phase 8：更新下好后点 LATER 是下次打开再问还是关 App 时自己装；自动更新的签名私钥要你放进 GitHub 仓库的 Secrets（到时给步骤）。

## 要留意

- **云端会话跑在 Linux 上**，运行不了 Windows 程序：编译和 Windows 上的测试靠 GitHub Actions，界面只能在浏览器里用 `?mock` 看（`pnpm build && pnpm shot`）。本地编 Tauri 那个 crate 要的库见 `docs/architecture.md`「怎么验证」。
- 画板截图（`design/tools/shot.mjs`）要 visual-atelier 的画布运行时：只读克隆到 `../elenskye/visual-atelier`。
- **提交的作者**用的是站主别的仓库里那个身份（仓库级的 `git config`）；新克隆的仓库要先设好再提交。
- **Peck 云端那份 Design System 是旧的**（0.1.0）；复制 Peck 以 visual-atelier 仓库里 `schemes/peck/`（1.0.0）为准。
- Atelier 的规矩里「画布默认只在本地」管的是 Atelier 自己的画布；DevJanitor 的画布站主明确要发云端。
