# 交接

每轮开发收尾时更新（规则见 `CLAUDE.md`「工作方式」）。不是日志，也不是计划：只写接手的人要知道的现状、没做完的、等站主做的、要留意的。

## 现在（2026-12-08）

- **v1.0.0 Phase 3（扫描引擎）做完**，下一步 Phase 4（磁盘页）。没有正式版。
- 有的：Tauri 工程（无系统标题栏，顶栏画窗口按钮）、五页导航（Ctrl+1～5）、深浅跟随系统、`?mock`、假 C 盘和沙盒、SQLite（`app.db`、设置、`scan.db`）、认盘。
- 扫描（`crates/core/src/scan/`，做法见 `docs/architecture.md`「扫描」「进程」）：读 MFT、提权的扫描助手和命名管道、普通遍历、内存里的树、存 `scan.db`。Tauri 命令 `scan_start` / `scan_summary` / `scan_children` 和 `scan://progress|done|error` 事件已接好，**界面还没用**（Phase 4 接）。
- Actions 上真扫那台机器的 C 盘（2026-12-08）：约 144 万个条目（116 万文件、21 万文件夹），读 MFT 9.6 秒，普通遍历 488 秒（16 线程）；MFT 合计 123.54 GiB，和 `$Bitmap` 一字节不差；和普通遍历逐目录比 99.6% 的文件夹一样、差的字节 0.02%。现做的小虚拟盘上 23 个文件夹完全一样。
- 页面：DISK 只有首次打开的选盘（SCAN 灰着）；SET 只有 LOOK 和 ABOUT；CLEAN / ENV / AGENT 是「在 Phase N 做」的占位。顶栏的盘按钮只给扫过的盘。
- GitHub Actions：每次推 `main` 在 Windows 上编译、测试、两遍扫描核对、出 NSIS 安装包（Artifacts 里 `DevJanitor-setup`，留 14 天；`ntfs-fixture` 是那块小虚拟盘的镜像）。
- 设计画布：[DevJanitor Explore](https://claude.ai/artifact/X7vigj3imVNc5GcXmdyFWg)，源在 `design/`（见 `design/README.md`）。

## 没做完的

- 安装包没在真 Windows 上装过、开过（窗口拖动、最大化、深浅跟随系统、WebView2 里的字体）；图标没在真任务栏上看过。
- 扫描没在你的电脑上跑过：UAC 弹窗、速度、和资源管理器里看到的对不对，留到 v1.0.0 收尾验收。
- UAC 弹窗现在不挂在 App 窗口上（可能跑到后面），Phase 4 接界面时一起处理。
- 沙盒的 D:、E: 没有对应的假盘目录，扫它们会报错；沙盒里显示的大小是按真文件折算的，Phase 4 做页面时再定怎么显示。

## 等你做的

1. 想先看一眼的话：Actions 最新一次运行里下 `DevJanitor-setup`，装上开开（装到当前用户，不要管理员权限；没签名，Windows 会提示「未知发布者」）。不看也不挡 Phase 4。
2. 做到那一步再问你、现在不用答：
   - Phase 5：系统类（`C:\Windows\Temp`、更新缓存）要管理员权限才删得掉，又在受保护的地方里，由谁删；点 CLEAN 前要不要再确认一次；多大算大文件、多久算很久没动。
   - Phase 7：移到回收站以后空间没真腾出来（清空才算），Agent 报数时怎么说；Agent 的说明里哪些固定、不让改；真 DeepSeek 测试要一把 Key（到时用安全的方式给，不贴在对话里、不进仓库）。
   - Phase 8：更新下好后点 LATER 是下次打开再问还是关 App 时自己装；自动更新的签名私钥要你放进 GitHub 仓库的 Secrets（到时给步骤）。

## 要留意

- **云端会话跑在 Linux 上**，运行不了 Windows 程序：编译和 Windows 上的测试靠 GitHub Actions，界面只能在浏览器里用 `?mock` 看（`pnpm build && pnpm shot`）。本地编 Tauri 那个 crate 要的库见 `docs/architecture.md`「怎么验证」。
- **普通遍历慢**（真 C 盘 8 分钟，MFT 10 秒）：只在没提权、不是 NTFS 时用。系统压缩（WOF）的文件要对每个 2 KB 以上的文件多问一次大小，这一项占了约五分之一。
- **Rust 1.100** 起 clippy 多了 `chunks_exact_to_as_chunks`：按定长切片用 `as_chunks::<N>()`。
- 小虚拟盘里的 WOF 压缩（`compact /exe`）在 Actions 上经常做不成，脚本里是尽量做；WOF 靠真 C 盘那遍核对。
- 画板截图（`design/tools/shot.mjs`）要 visual-atelier 的画布运行时：只读克隆到 `../elenskye/visual-atelier`。
- **提交的作者**用的是站主别的仓库里那个身份（仓库级的 `git config`）；新克隆的仓库要先设好再提交。
- **Peck 云端那份 Design System 是旧的**（0.1.0）；复制 Peck 以 visual-atelier 仓库里 `schemes/peck/`（1.0.0）为准。
- Atelier 的规矩里「画布默认只在本地」管的是 Atelier 自己的画布；DevJanitor 的画布站主明确要发云端。
