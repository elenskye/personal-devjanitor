# 交接

每轮开发收尾时更新（规则见 `CLAUDE.md`「工作方式」）。不是日志，也不是计划：只写接手的人要知道的现状、没做完的、等站主做的、要留意的。

## 现在（2026-12-15）

- **v1.0.4 是第一个正式版**（2026-12-15，[Release](https://github.com/elenskye/personal-devjanitor/releases/tag/v1.0.4)）：带签名的安装包、`.sig`、`latest.json` 都在，发版流程里拿仓库的公钥验过签名。站主电脑上装的就是 Release 上的这个（2026-12-15 换上，数据都在；换之前的 `app.db` 备份在 `E:\DevTools\release-v1.0.4\data-backup`）。
- 安装包没有代码签名（站主定的）：第一次装弹 SmartScreen 蓝框，README 和 Release 说明里写了怎么点过去。
- 真机上验过搬家（都是自己造的测试文件夹，真 DeepSeek 出的卡片）：6001 个文件搬到 D:、搬回 C:，搬前搬后整体哈希一样；有程序开着时拦下并写出是谁；AppData 的留联接、老路径照样读写；`Program Files` 的用管理员搬、权限原样；搬到一半强行结束 App，重开点 RETRY 接上。
- 本机环境：Git、Node 22、pnpm 10.28、Rust（装在 `E:\DevTools`，`RUSTUP_HOME` / `CARGO_HOME`）、VS 2022 Build Tools。
- 有的：外壳、沙盒（假 C:、D:、E:）、SQLite、扫描引擎、磁盘页、清理页、APPS 页、环境页、Agent、搬家、设置（含 ABOUT 和自动更新）、发版流程（做法见 `docs/architecture.md` 各节）。
- 自动更新：真的那种启动后查 GitHub Release、后台下好、顶栏 UPDATE、设置里 INSTALL / LATER。公钥已进 `tauri.conf.json`，私钥在 Secrets 和站主本机 `%USERPROFILE%\.tauri\devjanitor.key`。
- Actions 每次推送：编、测、出安装包，再用一次性的密钥把「旧版 0.9.9 点 UPDATE → INSTALL 更新到这一版」整条走一遍（`scripts/ci/update-test.mjs`）；已经过了：查、下、装、重开约 20 秒。
- 数据目录换到 `%LOCALAPPDATA%\com.elenskye.devjanitor`（和 WebView2 的同一处）；程序装在 `%LOCALAPPDATA%\DevJanitor`，两处都受保护。之前在沙盒里留下的 `%LOCALAPPDATA%\DevJanitor\sandbox` 没人用了，可以删。
- 设计画布：[DevJanitor Explore](https://claude.ai/artifact/X7vigj3imVNc5GcXmdyFWg)，源在 `design/`；R1 加了「R1-Set-Update」（ABOUT 有新版本的样子和顶栏 UPDATE）。

## 没做完的

- v1.0.4 没在真机上验的：搬「下载」「图片」这类 Windows 的文件夹（会动站主真的文件夹）；搬到一半点 STOP；CLEAR 真清一次（会清掉站主的对话，只看过确认那一步）。后两样在自动测试里过了；改 Windows「位置」的那一步自动测试里是假的，从没真跑过，第一次建议拿「保存的游戏」这种不要紧的试。
- 搬程序时先核对再换过去，核对的时候老路径暂时是空的；大文件夹（几十 GB）这一段可能有几分钟，所以要先退出程序。
- v1.0.3 没在真机上验的（都会真卸东西，留给站主）：真的桌面程序（要 UAC 的、卸载程序会再开一个自己的）、商店 App、Steam 游戏；HKLM 里的坏记录（本机的 XMod，CLEAR 时弹 UAC）。
- APPS 的上次打开：Office 这类用自己的编号记的认不出，写「—」。
- v1.0.2 没在真机上验的（都会动真数据或要点 UAC，留给站主）：真清一次 ADMIN 项（没人用的安装包约 2.4 GB、系统转储约 0.9 GB、Dell 快照约 3.5 GB）；SLIM 真跑一遍（DISM 的进度格式是按文档写的，读不出时只是不动、不影响结果）。
- 本机的 `$WinREAgent`（约 2.4 GB）2026-12-11 还动过，要到 12-21 左右才会列进「更新残留」。
- v1.0.1 没验的：真的 Anthropic Key（没有 Key，接口只按文档写、用编的回复测）；管理员命令跑到一半点 STOP。
- testing.md 没勾的：150% 缩放下的字体（这台是 125%）；普通遍历时点 STOP（这台遍历 5～6 秒，来不及点）；WSL、Docker、exFAT 的 U 盘、nvm / fnm / Volta / pyenv / scoop、OLD（这台都没有）；WindowsApps 列不出时的退路（这台列得出）；Key 的 CLEAR 和填错 Key（会动站主真的 Key，没做）；问我卡片（模型这轮没出）；CLEAN 几项和 Agent 规则重开后还在不在（Key、模型、深浅、隐私文件夹验过）。
- 符号链接没验（没权限建），目录联接验过。
- 桌面控制拖不动窗口（站主手拖可以），双击最大化可以。
- 命令跑完自动重扫后，磁盘页钻进去的文件夹和选中的会回到最上层（节点编号每次扫描都变），清理页的勾会留着。
- App 不记窗口最大化：每次开都是默认大小。
- NVIDIA 的 DXCache 能长到 35 GB，多半是 NVIDIA 控制面板里「着色器缓存大小」设成了「无限制」；App 现在只管清，不提醒。
- 在用检查只看进程的程序名和命令行，看不到进程的「当前目录」：在项目文件夹里开着的终端但没跑东西，不算在用。
- 移到回收站后「差额」会变大（盘的已用没重读），重扫就好。
- 重开 App 后第一次看一块盘要从 `scan.db` 读整棵树（大盘几秒）。

## 等你做的

1. 试用 v1.0.4：和 Agent 说「把某某文件夹搬到别的盘」，卡片上能换盘、搬完能 MOVE BACK；底条的 CLEAR 清空对话。
2. 私钥 `%USERPROFILE%\.tauri\devjanitor.key` 存进密码管理器（Secrets 里的取不出来），存好后本机那份可以删。
3. 发给朋友：把 Release 页的链接发过去，附一句「弹蓝框点更多信息 → 仍要运行」。国内下 GitHub 可能慢，慢就你下好了直接发 exe。
4. 删掉测试留下的：`E:\DevTools\release-v1.0.4`（Release 安装包和换版前的数据备份，用着没问题就删）、`F:\Moved`、`C:\dj-test`、`%LOCALAPPDATA%\DJ Move App`，`E:\DevTools` 里 `dj-` 开头的三个文件；回收站里的 `DJ Test App`、`DJ Broken App`。
5. 前几版的也试试：APPS 页里挑个不要的卸掉，XMod 是坏记录，点 CLEAR 去掉；清理页点一次 CLEAN（要管理员的项默认勾着，Dell 快照要清就自己勾上）；「系统占用」里点 SLIM。要用 Claude 就在设置里填 Anthropic Key（在 Claude Console 里建，按用量计费，和 claude.ai 的订阅分开）。

## 要留意

- **Claude 桌面 App 里的 Agent 跑在 MSIX 容器里**：它直接跑安装包，App 会被装进 `%LOCALAPPDATA%\Packages\Claude_*\LocalCache\Local\DevJanitor`（被重定向），站主在外面打不开。要从容器外装：用 `explorer.exe` 打开 `E:\DevTools\install-devjanitor.cmd`（`Start-Process explorer.exe -ArgumentList <cmd>`），启动 App 也这样。这个脚本装本机最新编出来的那个（没公钥、不查更新，装了就盖掉正式版）；App 开着时装不上（结果是 2）：先给标题是 DevJanitor 的那个窗口发关闭（`CloseMainWindow` 会发错窗口），装完再开起来。看真实路径用 `\\localhost\C$\…`。
- CONFIRM 只等 3 秒：用桌面控制点的时候，两下要在同一批里点。App 每次开的窗口位置会差一点，点之前先截图（点最大化会点成关闭）。
- 测搬家时，别让自己跑着的命令行里写着那个文件夹的路径：在用检查会当成有人正用着它。
- **别用 PowerShell 的 `Get-Content` / `Set-Content` 改源码**：5.1 按 ANSI 读写，中文会坏。用 Edit 工具，或 Python（`encoding="utf-8"`），带反斜杠的路径写成 raw 字符串、放进文件再跑。
- 容器里改注册表、写 `AppData` 也会被重定向；要动真的就写成 `.cmd` 用 `explorer.exe` 打开（主题切换还要广播 `WM_SETTINGCHANGE` 的 `ImmersiveColorSet`）。
- 验 Agent 的 RETRY 不用断网：用带 `HTTPS_PROXY=http://127.0.0.1:<没人听的端口>` 的 `.cmd` 启动 App，报错后在那个端口起一个转发，再点 RETRY。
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
