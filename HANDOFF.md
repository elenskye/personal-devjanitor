# 交接

每轮开发收尾时更新（规则见 `CLAUDE.md`「工作方式」）。不是日志，也不是计划：只写接手的人要知道的现状、没做完的、等站主做的、要留意的。

## 现在（2026-12-10）

- **v1.0.0 本机验收中**（第 1 轮做完）：照 [`docs/testing.md`](docs/testing.md) 验收、修，然后出 v1.0.0（站主定了验收完再出）。还没有正式版。验收里修的都还算 v1.0.0。
- 第 1 轮：站主 C 盘最大的一块是 NVIDIA 着色器缓存（`AppData\Local\NVIDIA\DXCache` 35 GB），一键清理原来不认。加了显卡着色器缓存（NVIDIA、AMD、Intel、D3DSCache，默认勾）和 Steam、Overwolf 的网页缓存；在真 C 盘上一键清了 8 项，腾出 35.6 GB（剩余 9.8 → 45.3 GB），被占用的 2 个文件跳过。testing.md 其余各节还没验。
- 本机环境：Git、Node 22、pnpm 10.28、Rust（装在 `E:\DevTools`，`RUSTUP_HOME` / `CARGO_HOME`）、VS 2022 Build Tools。
- 有的：外壳、沙盒（假 C:、D:、E:）、SQLite、扫描引擎、磁盘页、清理页、环境页、Agent、设置（含 ABOUT 和自动更新）、发版流程（做法见 `docs/architecture.md` 各节）。
- 自动更新：真的那种启动后查 GitHub Release、后台下好、顶栏 UPDATE、设置里 INSTALL / LATER。`tauri.conf.json` 里的公钥**还是空的**：这样编出来的版本不查更新（ABOUT 写「这一版没配自动更新」），发版流程也会拦下。
- Actions 每次推送：编、测、出安装包，再用一次性的密钥把「旧版 0.9.9 点 UPDATE → INSTALL 更新到这一版」整条走一遍（`scripts/ci/update-test.mjs`）；已经过了：查、下、装、重开约 20 秒。
- 数据目录换到 `%LOCALAPPDATA%\com.elenskye.devjanitor`（和 WebView2 的同一处）；程序装在 `%LOCALAPPDATA%\DevJanitor`，两处都受保护。之前在沙盒里留下的 `%LOCALAPPDATA%\DevJanitor\sandbox` 没人用了，可以删。
- 设计画布：[DevJanitor Explore](https://claude.ai/artifact/X7vigj3imVNc5GcXmdyFWg)，源在 `design/`；R1 加了「R1-Set-Update」（ABOUT 有新版本的样子和顶栏 UPDATE）。

## 没做完的

- 清理时文件被占用（Temp 里开着的 .tmp、游戏开着时的着色器缓存）报成红色 FAIL，其实是正常现象；考虑改成和 IN USE 一样的说法。
- NVIDIA 的 DXCache 能长到 35 GB，多半是 NVIDIA 控制面板里「着色器缓存大小」设成了「无限制」；App 现在只管清，不提醒。
- 只在 Windows 上才有、云端和 Actions 验不了的，都列在 `docs/testing.md`：真 C 盘的扫描（UAC、速度、准不准）、真删和回收站、在用检查、环境页的注册表 / WSL / nvm / exe 版本、凭据管理器、PowerShell 命令和 STOP、真 DeepSeek、安装和卸载、界面手感。
- 真模型偶尔把要管理员的命令（如关休眠）算进「直接腾出」；它说的数照 `tally` 写，但哪块算进去由它定。
- 在用检查只看进程的程序名和命令行，看不到进程的「当前目录」：在项目文件夹里开着的终端但没跑东西，不算在用。
- 移到回收站后「差额」会变大（盘的已用没重读），重扫就好。
- 重开 App 后第一次看一块盘要从 `scan.db` 读整棵树（大盘几秒）。

## 等你做的

1. 把这个仓库交给 Windows 本机的 Claude：让它读 `CLAUDE.md`，照 `docs/testing.md` 一节节验、修。
2. 验完要出 v1.0.0 时（本机 Claude 会给步骤，见 `testing.md` 第 8 节）：私钥文件存进你的密码管理器，并在 GitHub 网页仓库的 Settings → Secrets and variables → Actions 里新建 `TAURI_SIGNING_PRIVATE_KEY`。

## 要留意

- **Claude 桌面 App 里的 Agent 跑在 MSIX 容器里**：它直接跑安装包，App 会被装进 `%LOCALAPPDATA%\Packages\Claude_*\LocalCache\Local\DevJanitor`（被重定向），站主在外面打不开。要从容器外装：用 `explorer.exe` 打开 `E:\DevTools\install-devjanitor.cmd`（`Start-Process explorer.exe -ArgumentList <cmd>`），启动 App 也这样。看真实路径用 `\\localhost\C$\…`。
- 一键清理的 CONFIRM 只等 3 秒：用桌面控制点的时候，两下要在同一批里点。
- **云端会话跑在 Linux 上**，运行不了 Windows 程序：编译和 Windows 上的测试靠 GitHub Actions，界面只能在浏览器里用 `?mock` 看（`pnpm build && pnpm shot`，流畅度 `pnpm perf`；ABOUT 的各状态加 `&update=ready|downloading|error|…`）。本地编 Tauri 那个 crate 要的库见 `docs/architecture.md`「怎么验证」。
- **CI 连 App 的页面靠 WebView2 的远程调试**：只设环境变量 `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS` 不管用（wry 自己传启动参数），要在窗口配置的 `additionalBrowserArgs` 里加 `--remote-debugging-port`（只给测试用的旧版）。静默安装完安装器会自己把 App 开起来，要先关掉。
- **本地 `pnpm tauri build` 不出更新包**（不要私钥）；要 `.sig` 时照 CI 那样加 `--config '{"bundle":{"createUpdaterArtifacts":true}}'` 并设 `TAURI_SIGNING_PRIVATE_KEY`。
- **私钥丢了**，装着的版本就不认新版，只能手动重装一次；所以私钥一定存两处（Secrets 和你的密码管理器）。
- **普通遍历慢**（真 C 盘 8 分钟，MFT 10 秒）：只在没提权、不是 NTFS 时用。系统压缩（WOF）的文件要对每个 2 KB 以上的文件多问一次大小，这一项占了约五分之一。
- **Rust 1.100** 起 clippy 多了 `chunks_exact_to_as_chunks`：按定长切片用 `as_chunks::<N>()`。
- 小虚拟盘里的 WOF 压缩（`compact /exe`）在 Actions 上经常做不成，脚本里是尽量做；WOF 靠真 C 盘那遍核对。
- 画板截图（`design/tools/shot.mjs`）要 visual-atelier 的画布运行时：只读克隆到 `../elenskye/visual-atelier`，再设 `DC_RUNTIME=../elenskye/visual-atelier/bench/vendor/claude-design/dc-runtime.js`。生成画布前先在 `design/tools/` 里 `npm install`，不然零件板的 APCA 数会变空。
- **假 C 盘有三份**：`design/src/lib/data.mjs` 是源，`crates/core/src/sandbox/spec.rs`（沙盒）和 `src/api/mock/drives.ts`（浏览器 `?mock`）照着它，改一处三处一起改，Rust 那份再升 `SPEC_VERSION`。
- **模拟 Agent 有两份**：沙盒的 `crates/core/src/agent/mock.rs` 和浏览器 `?mock` 的 `src/api/mock/agent.ts`，都按问题里的关键词演，改场景两处一起改。
- **停更表**（`crates/core/src/env/eol.rs`）要跟着各语言的发布更新，不然新出的版本认不出停没停。
- 云端会话的提交钩子会提示提交「Unverified」、要求把作者改成 Claude：站主定了只用自己的署名，不改。
- **提交的作者**用的是站主别的仓库里那个身份（仓库级的 `git config`）；新克隆的仓库要先设好再提交。
- **Peck 云端那份 Design System 是旧的**（0.1.0）；复制 Peck 以 visual-atelier 仓库里 `schemes/peck/`（1.0.0）为准。
- Atelier 的规矩里「画布默认只在本地」管的是 Atelier 自己的画布；DevJanitor 的画布站主明确要发云端。
