# 交接

每轮开发收尾时更新（规则见 `CLAUDE.md`「工作方式」）。不是日志，也不是计划：只写接手的人要知道的现状、没做完的、等站主做的、要留意的。

## 现在（2026-12-09）

- **v1.0.0 Phase 6（环境）做完**，下一步 Phase 7（Agent）。没有正式版。
- 有的：外壳、沙盒（假 C:、D:、E:）、SQLite、扫描引擎、磁盘页、清理页（做法见 `docs/architecture.md`「磁盘页」「清理」）。
- 环境页：七个板块（LANG、PKG、BUILD、VM、AI、DB、TOOLS）加 UNKNOWN，每个工具的版本、位置、大小、谁装的、DEFAULT、OLD，缓存和数据另一段；没扫过的盘大小写「—」，SCAN 跳去扫；选中一行底条能 SHOW IN DISK、COPY PATH；ASK 按钮等 Phase 7。做法见 `docs/architecture.md`「环境」。
- 假 C 盘照环境页的演示放了各工具的文件夹（大小从视频、图片、文档这些里挪出来，C: 的已用不变），所以磁盘页、清理页的画板和数也跟着变了；一键清理多了 Bun 和 Go 的下载缓存两项。
- 设计画布：[DevJanitor Explore](https://claude.ai/artifact/X7vigj3imVNc5GcXmdyFWg)，源在 `design/`（见 `design/README.md`）。环境多了两张板：往下滚、C: 还没扫过。

## 没做完的

- 环境页只在 Windows 上才有、Actions 只验了一部分的：注册表里的 PATH 和变量、WSL 发行版、nvm 的目录联接、真 exe 的版本信息、`WindowsApps` 列不出时从扫描里取名字。Actions 认出了那台机器预装的 Node、Python、Java、.NET、Go、Visual Studio、Rust、Android SDK；其余留到收尾验收。
- 只在 Windows 上才有、这里没跑过的：真回收站和一次回收多项、清空回收站、在用检查（进程列表和命令行）、删除时碰到目录联接、选文件夹的对话框、打开 Windows 存储页、UAC 弹窗挂在 App 窗口上、读 MFT 时 STOP、在资源管理器里显示。回收、在用、联接各有一个 Actions 上的测试；其余留到 v1.0.0 收尾验收。
- 安装包没在真 Windows 上装过、开过；扫描没在你的电脑上跑过（UAC、速度、准不准），都留到收尾验收。
- 在用检查只看进程的程序名和命令行，看不到进程的「当前目录」：在项目文件夹里开着的终端但没跑东西，不算在用。
- 移到回收站后「差额」会变大（盘的已用没重读），重扫就好。
- 重开 App 后第一次看一块盘要从 `scan.db` 读整棵树（大盘几秒）。

## 等你做的

1. 想看一眼的话：Actions 最新一次运行里下 `DevJanitor-setup`，装上开开（装到当前用户，不要管理员；没签名，会提示「未知发布者」）。不看也不挡 Phase 7。
2. 做到那一步再问你、现在不用答：
   - Phase 7：移到回收站以后空间没真腾出来（清空才算），Agent 报数时怎么说；Agent 的说明里哪些固定、不让改；真 DeepSeek 测试要一把 Key（到时用安全的方式给，不贴在对话里、不进仓库）。
   - Phase 8：更新下好后点 LATER 是下次打开再问还是关 App 时自己装；自动更新的签名私钥要你放进 GitHub 仓库的 Secrets（到时给步骤）。

## 要留意

- **云端会话跑在 Linux 上**，运行不了 Windows 程序：编译和 Windows 上的测试靠 GitHub Actions，界面只能在浏览器里用 `?mock` 看（`pnpm build && pnpm shot`，流畅度 `pnpm perf`）。本地编 Tauri 那个 crate 要的库见 `docs/architecture.md`「怎么验证」。
- **普通遍历慢**（真 C 盘 8 分钟，MFT 10 秒）：只在没提权、不是 NTFS 时用。系统压缩（WOF）的文件要对每个 2 KB 以上的文件多问一次大小，这一项占了约五分之一。
- **Rust 1.100** 起 clippy 多了 `chunks_exact_to_as_chunks`：按定长切片用 `as_chunks::<N>()`。
- 小虚拟盘里的 WOF 压缩（`compact /exe`）在 Actions 上经常做不成，脚本里是尽量做；WOF 靠真 C 盘那遍核对。
- 画板截图（`design/tools/shot.mjs`）要 visual-atelier 的画布运行时：只读克隆到 `../elenskye/visual-atelier`，再设 `DC_RUNTIME=../elenskye/visual-atelier/bench/vendor/claude-design/dc-runtime.js`（默认位置现在没有这个文件）。
- **假 C 盘有三份**：`design/src/lib/data.mjs` 是源，`crates/core/src/sandbox/spec.rs`（沙盒）和 `src/api/mock/drives.ts`（浏览器 `?mock`）照着它，改一处三处一起改，Rust 那份再升 `SPEC_VERSION`。
- **停更表**（`crates/core/src/env/eol.rs`）要跟着各语言的发布更新，不然新出的版本认不出停没停。
- 云端会话的提交钩子会提示提交「Unverified」、要求把作者改成 Claude：站主定了只用自己的署名，不改。
- **提交的作者**用的是站主别的仓库里那个身份（仓库级的 `git config`）；新克隆的仓库要先设好再提交。
- **Peck 云端那份 Design System 是旧的**（0.1.0）；复制 Peck 以 visual-atelier 仓库里 `schemes/peck/`（1.0.0）为准。
- Atelier 的规矩里「画布默认只在本地」管的是 Atelier 自己的画布；DevJanitor 的画布站主明确要发云端。
