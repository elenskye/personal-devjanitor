# 做法

只写代码里看不出来的：为什么这么做、踩过的坑、改的时候不能破的规矩。每个模块做什么看它文件开头的注释。

## 进程

- **界面**普通权限。**助手**是同一个 exe 带 `--scan-helper <管道名>` 再起的提权进程，第一次用到时弹一次 UAC，App 开着期间一直复用。界面本身已是管理员时不起助手。
- 助手只做四件事：读 MFT；清一键清理里要管理员的项；跑我确认过两次的命令（SLIM 的 DISM 也走这条）；搬我确认过两次的程序文件夹。**它不信界面说的**：清理只收规则编号和相对路径，自己再对一遍是不是那条规则的地方、是不是链接、放了多久、安装包有没有程序登记；搬家自己再查一遍两头的位置。
- 一次一件；长的活每 0.2 秒报一次「还在」、能停；命令 15 分钟没输出自动停。
- 删的时候先打开、核对真实路径、再从那个句柄删：中途有人把文件夹换成联接，也删不到外面去。
- 管道只收本机、只一个实例，连上后互查进程号；格式在 `crates/core/src/scan/helper/`。
- 认下的风险：能往界面进程里注代码的恶意程序，也就能让助手干活。
- 发布版只开一个（两个会同时写库）；开发版不限，好和装着的一起跑。助手在启动 Tauri 之前就分出去了，不受它管。

## 扫描（`crates/core/src/scan/`）

- MFT 和普通遍历吐同样的「条目」，再连成一棵内存里的树；硬链接的大小只算在路径最小的那个名字上，两种读法因此能逐目录对。核对程序是 `examples/scancheck.rs`，Actions 每次跑。
- 系统压缩（WOF）的文件，目录项里报的大小不对，遍历时要另问一次；备用数据流遍历看不到。
- `$BadClus` 这类没标稀疏、大半是空洞的，按真分了的簇算。
- `scan.db` 是算出来的东西：版本不对或坏了就删了重扫，不写升级脚本。`app.db` 相反：改结构只加升级脚本，已有的不改。
- 受保护的规则只写在 `protect.rs`：碰到它、在它下面、包着它的都算。
- 扫完以后移走、删掉的记在旁边的表里（`binned` 等），节点行保持扫出来的样子；在资源管理器里清空回收站要重扫才看得到。
- 开 App 先列盘，再在后台读各盘的树，正在看的那块先读。
- 节点编号每次扫描都变，页面要跨扫描记东西就按路径记。

## 页面

- 整棵树留在 Rust，页面按需要问；树图画在 canvas 上，Rust 只给最大的 1.6 万块。
- 界面只传编号，路径由 Rust 从树或库里取，页面伪造不了路径（网页来源也一样，只传第几条）。回收时再带上屏幕上显示的路径，和编号对不上就拒绝：重扫后同一个编号可能是别的文件。
- `?mock` 是同一套接口的 JS 版（`src/api/mock/`），`&state=…`、`&nodes=1000000`、`&update=…` 直接打开某个状态。`pnpm shot` 截图，`pnpm perf` 量流畅度。

## 清理（`clean/`）

- 规则都在 `rules.rs` 一张表。能清的从扫描结果里找，不另走一遍磁盘；删之前每一项再查在用、受保护、隐私，碰到链接只删链接。
- **放多久才清**按盘上的修改和创建时间再看一遍（解压出来的文件带着老的修改时间）。一个文件夹里只要有文件开着、有程序在里面跑或停在里面，就整个留着：只删没锁的那些会把程序弄坏。
- 安装包先拷进 `Windows\Installer` 再登记，所以等 1 天；注册表有一处读不出来就一个都不列。`$WinREAgent` 是更新回退要用的，等 10 天。
- 清理和重扫不同时进行；清理带上列表来自哪次扫描，对不上就拒绝。自动重扫前先问助手在不在（`scan_quiet`），不突然弹 UAC。
- 在用：看进程的程序路径、命令行和当前目录（盘根、用户文件夹不算）。提权的、别的用户的进程读不到当前目录；PowerShell 的 `cd` 不改进程的当前目录，只认它启动时的那个，`cmd` 的认得到。
- 腾出多少按删掉的文件算。别的服务（比如传递优化）还开着的文件会先停在 `$Extend\$Deleted`，等它松手或重启才真正还给盘，所以剩余空间可能少涨一截。
- App 残留的「有人认」看注册表卸载项、服务、商店 App、开始菜单、在跑的进程、PATH；宁可少列。

## APPS（`apps/`）

- 只读地看真机：`cargo run -p devjanitor-core --example appscheck`（`-- leftovers` 预演每个 App 卸完剩什么）。
- 很多卸载程序会把自己拷到 Temp 再开一个、原来的马上退出，所以跟着整串进程，同时看卸载项还在不在。Steam 这类没有进程可跟，等记录消失或点 NEXT。
- 卸载不经过助手，照平时双击那样开，由 Windows 自己问；商店 App 走 WinRT。
- 坏记录：卸载程序写了完整路径、那块盘在、文件确实没有才算；`msiexec` 卸的，要这次开 App 里真卸过、报了错、安装文件夹也没了（或报 1605：没装着）才算，服务忙（1601、1618）不算。
- 上次打开读资源管理器的 UserAssist，按编号记的（Office）逐个去开始菜单的 App 列表里查；整张列表读一遍要两秒，别那样做。

## 环境（`env/`）

- 不跑任何程序（商店的 python.exe 占位一跑就开商店）：版本从文件夹名、小文件和 exe 的版本资源来，默认用哪个看 PATH 上第一个（跟着链接和 shim 走）。
- `eol.rs` 停更表要跟着各语言的发布更新。
- `env/tests.rs` 直接读 `design/src/r1/env-data.mjs` 对答案。

## 运行方式

- **真的**：装好的正式版。**沙盒**：开发版和测试，扫、删、回收站、命令都在编出来的「假 C 盘」里，命令不真跑，模型也是模拟的（`DEVJANITOR_MODEL=live` 时接真模型）。
- **假 C 盘有三份**：`design/src/lib/data.mjs` 是源，`crates/core/src/sandbox/spec.rs` 和 `src/api/mock/drives.ts` 照着它；一处改三处一起改，Rust 那份再升 `SPEC_VERSION`。
- **模拟 Agent 有两份**：`crates/core/src/agent/mock.rs` 和 `src/api/mock/agent.ts`，改场景两处一起改。
- 数据在 `%LOCALAPPDATA%\com.elenskye.devjanitor`，程序在 `%LOCALAPPDATA%\DevJanitor`。

## Agent（`agent/`）

- 发给模型的 = SKILL（能改）+ 程序定的规矩（`prompt.rs`，排在后面，冲突时以它为准）+ 现在的情况。
- 自己发 HTTP，不用官方 Rust SDK：两家共用一套阻塞的底子。
- **同一问里的请求只往后加，不改前面的**：Claude 会查历史有没有被动过，思考块、搜索结果都原样传回。DeepSeek 开思考又带工具时，每条回复的思考内容也要原样传回；它偶尔把工具调用写成文字，要认出来。
- Claude 开了 Anthropic 自带的备用模型（Haiku 没有）：被安全检查拦下时由它那边换一个接着答。Opus 5.6 要求账户允许保留数据 30 天。
- 联网搜索：Claude 用 `web_search_20260318`（只许直接调用）；组织关了搜索时去掉这个工具再问一次。DeepSeek 用 `/v1/tools/search`、`/v1/tools/fetch`（`agent/web.rs`）。价钱：Claude 每千次 10 美元，DeepSeek 每千次 0.75 美元。
- 该出卡片却只问不出时，程序自动退回去让它补，最多两次。
- 命令存成卡片前用 PowerShell 的解析器查一遍写法；报错原样是 XML，包一层改成一错一行。
- 删文件夹用 `rd /s /q`，不用 `Remove-Item -Force`：后者先改属性，碰到系统文件的副本每个都报「访问被拒绝」。
- 只读命令不用你点就跑，写它的可能是网页里的话，所以只按清单放行（`readonly.rs`）：不许网络位置（`\\主机` 会把 Windows 登录信息递出去）、网址、`Env:` 这类 PowerShell 盘；跑的是拆开查过再拼回去的那一行，不是原文。
- 路径换个写法（联接、8.3 短名、结尾的点）就绕得过隐私和受保护的检查，所以要对一遍真实路径（`is_true_path`）。
- CONFIRM 出来的头 0.6 秒不收点击，免得双击直接跑了。
- 工具的说明有快照测试，有意改了才用 `UPDATE_SNAPSHOTS=1` 重写。
- 对着假盘真跑一遍：`DEVJANITOR_KEY=… cargo run -p devjanitor-core --example agentcheck [模型] [问题]`。

## 搬家（`relocate/`）

- 顺序：老的改名再改回来试一下（有文件开着就改不动）→ 复制到 `.dj-part` → 老的改名 `.dj-old` → 逐字节比（不看时间：映射写不一定改时间）→ 改成正式名字、落盘 → 建联接或改「位置」→ 老的改名 `.dj-del` 再删。删之前哪一步失败都退回原样。
- 三个后缀说明断在哪一步，RETRY 照着接；对不上、或剩下的是唯一的一份，就什么都不动，告诉你在哪。
- 复制不走系统缓存，核对读的就是盘上的。核对时老路径暂时是空的（几十 GB 要几分钟），所以搬程序前要先退出它。
- 权限从一开始就设好（新位置的默认更松）；管理员搬程序时目标盘的 `Moved` 收紧，不然普通程序能换掉它。
- 指着文件夹自己里面的联接改指新位置（pnpm 的 `node_modules` 靠它）；OneDrive 没下载的占位文件一碰到就不搬；硬链接会变成各自一份。

## 视觉

- `src/vendor/peck/` 从 visual-atelier 的 `schemes/peck/` 复制，不手改；它更新了再复制一次（云端那份 Design System 是旧的，别用）。
- DevJanitor 自己加的（树图、类别色、图标）类名用 `dj-` 开头，照 Peck 的规矩：像素台阶角、不要圆角和阴影、青色只给「在发生」和「主要的那一下」、对比度过 APCA（`design/tools/apca.mjs`）。
- 设计画布的源在 `design/`（怎么生成、怎么发见 `design/README.md`），图标由 `design/src/r1/icon.mjs` 生成。

## 怎么验证

| 在哪 | 验什么 |
|---|---|
| 本机或云端会话 | `pnpm check`；`cargo fmt --all -- --check`；`cargo clippy --workspace --all-targets -- -D warnings`；`cargo test --workspace`；界面用 `?mock` 截图 |
| GitHub Actions（Windows，有管理员） | 每次推送：上面这些；真读 C 盘的 MFT 和普通遍历对；真删、真进回收站；出安装包；用一次性密钥把「旧版点 UPDATE → INSTALL」整条走一遍 |
| 站主的 Windows 电脑 | 照 `testing.md` |

- 云端会话（Linux）跑不了 Windows 程序：编 Tauri 那个 crate 要 `libwebkit2gtk-4.1-dev`、`libgtk-3-dev`；只在 Windows 上编的代码用 `x86_64-pc-windows-gnu` 目标跑 clippy。
- CI 连 App 的页面靠 WebView2 的远程调试，要写在窗口配置的 `additionalBrowserArgs` 里，环境变量不管用。

## 正式版

1. 三处版本号一起改：`package.json`、`Cargo.toml` 的 `[workspace.package]`、`src-tauri/tauri.conf.json`。推 `main`，等 CI 绿。
2. `node scripts/ci/release-check.mjs vX.Y.Z` 通过后打带说明的 tag（说明就是更新说明）推上去：`git tag -a vX.Y.Z -m "…"`、`git push origin vX.Y.Z`。
3. `release.yml` 自己测、编、签名、拿仓库里的公钥验一遍，发 GitHub Release（安装包、`.sig`、`latest.json`）。装着的 App 从这里查更新。

- 签名密钥不设密码：公钥在 `tauri.conf.json`，私钥在 GitHub Secrets 的 `TAURI_SIGNING_PRIVATE_KEY` 和站主手里。**私钥丢了，装着的版本就不认新版**，只能手动重装一次。
- 本地 `pnpm tauri build` 出的装上就用，但不带 `.sig`。
- 沙盒、没配公钥的版本不查更新；扫描、清理、Agent 在跑时不让装。
