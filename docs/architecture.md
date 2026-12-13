# 做法

技术上怎么做、为什么。这是开工前的方案，每个 Phase 做完照实际改。

## 技术栈

和 Pomelo 一样：Tauri 2（Windows 上用系统自带的 WebView2）、React、TypeScript、Vite、Rust、SQLite；pnpm。只编 Windows x64。

## 进程

- **界面**：普通权限。一般的删除和 Agent 的普通命令从这里出去，碰不到要管理员的地方。
- **助手**：同一个 exe 带 `--scan-helper <管道名>` 再起一个进程，第一次用到时弹一次 UAC，App 开着期间一直复用。它只做三件事：读 MFT；清一键清理里要管理员的项；跑我在 Agent 卡片上确认过两次的那条命令（SLIM 的 DISM 也走这条路）。
  - 清理时只收规则的编号和里面的相对路径，自己再对一遍是不是那条规则的地方、是不是链接，不是就拒绝；放了多久、安装包有没有程序登记，也自己重新看盘和注册表，不信界面说的。
  - 清的时候打开、清完关掉备份和还原两项权限（管理员本来就有、默认关着），不然只有 SYSTEM 能进的文件夹列不出、删不掉。
  - 一次只做一件；长的活每 0.2 秒报一次「还在」，能停；命令 15 分钟没输出自动停。
  - 删的时候每一项先打开、核对它的真实路径、再从打开的那个句柄删：中途有人把文件夹换成目录联接，也删不到外面去。
  - 管道由界面建（只收本机、只一个实例），连上后两边互查对方的进程号；格式在 `crates/core/src/scan/helper.rs`。界面本身已经是管理员时不起助手，直接做。
  - 认下的风险：助手信起它的那个界面。能往界面进程里注代码的恶意程序，也就能让助手干活。
- 拒绝 UAC：退回普通遍历，页面上标出这次是慢的那种。
- **只开一个**：发布版用 Tauri 的 single-instance 插件，再开一次时新进程直接退出、把已开的窗口拉到前面（两个会同时写 `scan.db`、`app.db`）。开发版不加，好和装着的 App 一起跑。扫描助手在启动 Tauri 之前就分出去了，不受它管。

## 扫描

代码在 `crates/core/src/scan/`：两种读法都吐同样的「条目」（一个名字一条），再由 `tree` 连成树。

- **NTFS**：打开卷（`\\.\C:`），读 `$MFT` 的全部记录，自己解析：名字（取 Win32 名，不取 8.3 短名）、父目录、大小和占用空间（常驻、非常驻、压缩、稀疏）、时间、硬链接、重解析点、属性列表里挂出去的扩展记录。
- **别的文件系统、没有管理员权限、沙盒**：多线程普通遍历，Windows 上一次取一批目录项（`GetFileInformationByHandleEx`）。系统压缩（WOF，CompactOS）的文件目录项里报的大小不对，另问一次压缩后的大小。看不到备用数据流占的空间，打不开的文件夹记一个数。比读 MFT 慢几十倍。
- **大小**：占用空间 = 文件所有非常驻属性实际分了的簇（备用数据流、文件夹自己的索引都算）；压缩、稀疏按真占的算；常驻的小文件算 0。硬链接的每个名字都列出来，大小只算在路径最小的那个名字上（两种读法因此逐目录对得上）。`$BadClus` 这类虽然没标稀疏、但大半是空洞的，按真分了的簇算。
- **树**：内存里一个数组（几百万个节点用 `u32` 编号、名字放一整块字符串），自下而上合计，子项按占用从大到小。父目录找不到的挂在根下的 `$Orphans`。
- **准不准**：MFT 的合计和 `$Bitmap` 里用掉的簇对（应一字节不差）；和 Windows 报的「已用」会差一点（NTFS 自己预留的、扫的时候系统还在写）；同一块盘 MFT 读法和普通遍历逐目录对。核对程序是 `crates/core/examples/scancheck.rs`，Actions 上跑两遍：现做的小虚拟盘要求逐目录完全一样，真 C 盘有容差（99% 的文件夹一样、差的字节不过 1%）。
- **扫描结果**是算出来的东西，存 `scan.db`（每块盘只留最近一次，每个节点一行；移到回收站的另记一张表，载入时再去掉）：版本不对或坏了就删了重扫，不写升级脚本。
- **类别和受保护**（`scan/labels.rs`、`protect.rs`）：每棵树载入或扫完算一遍，自上而下带着「在哪」往下走（150 万个节点约 0.2 秒），不进库。受保护的规则只写在 `protect.rs` 一处：碰到它、在它下面、或者包着它的，都算受保护。
- **停止扫描**：普通遍历每个文件夹之间查一次；读 MFT 时给扫描助手发一个 cancel，助手留着给下次用（不用再弹 UAC）。
- **测试镜像**：Actions 上用 diskpart 现做一块 32 MB 的 NTFS 虚拟盘（`scripts/ci/ntfs-fixture.ps1`），放硬链接、压缩、稀疏、联接、备用数据流这些，导出成 `.djimg`（4 KB 一块，整块同一个字节的只存一个字节）。

## 磁盘页

- 数据都在 Rust 的内存树里，页面按需要问（`scan_map`、`scan_children`、`scan_search`、`scan_types`，代码在 `scan/query.rs`），不把整棵树发给页面。
- **树图**画在 canvas 上：Rust 从大到小挑最多 1.6 万块（太小的合成一块「其余」），页面自己排版（squarified）和画，换文件夹或改窗口大小只重画。
- **文件树**只画看得见的那几十行，子项每次取 500 个；10 万个子项的文件夹也照样滚。
- 浏览器里 `?mock` 是同一套接口的 JS 版（`src/api/mock/`），假盘能加到 100 万个节点（`&nodes=1000000`），`&state=first|scan|done|error|slow|drill|search` 直接打开某个状态。`pnpm shot` 截图，`pnpm perf` 量流畅度。

## 清理

- 代码在 `crates/core/src/clean/`：`rules.rs` 是一键清理的规则表（一条规则一行：哪一类、在哪、要不要管理员、默认勾不勾、要放多久），`run.rs` 真删，`slim.rs` 组件库瘦身，`inuse.rs` 查在用，`lists.rs` 大文件、安装包、系统占用，`leftovers.rs` App 残留，`dupes.rs` 重复文件。
- 能清的东西都从扫描结果里找（大小就是扫出来的占用空间），不另外再走一遍磁盘；清完、移到回收站后从树上摘掉。
- **真删**：缓存文件夹删里面的东西、留文件夹本身；项目的依赖和构建产物删整个文件夹。碰到目录联接、符号链接只删链接，不往里走。删之前每一项再查一次在用、受保护、隐私。
- **要管理员的项**交给助手删（见「进程」）；删完还剩什么由助手报回来，树上只摘掉真没了的。拒绝 UAC 时这几项算跳过，同一次里不再问。
- **放多久才清**：规则上写 `Each(天)`（那个地方里的每一项分开算，整项删）或 `All(天)`（整个地方有一个新文件就不列）。扫描时按树上的修改时间挑，删之前在盘上再看一遍修改和创建时间（解压出来的文件会带着老的修改时间），刚动过的留着、报告里写明。文件夹里只要有一个文件开着、有程序从里面跑或停在里面，就整个留着（只删掉没锁的那些会把还在跑的程序弄坏）。安装包先拷进 `Windows\Installer` 再登记，所以也等 1 天；`$WinREAgent` 是更新要用来回退的，等 10 天。
- **没人用的安装包**：`Windows\Installer` 顶层的 `.msi` / `.msp`，文件名不在注册表 `Installer\UserData` 登记的 LocalPackage 里。注册表有一处读不出来就一个都不列（漏掉一个登记，就会把还要用的当成没人用的）。
- **SLIM**：`Dism /Online /Cleanup-Image /StartComponentCleanup`，从输出里抠百分比；腾出多少按盘的剩余空间前后相减。停了也没事，Windows 下次接着做。
- **跑完自动重扫**：命令卡片跑完由页面认出来（`AgentStore.onCommandEnd` → `DiskStore.refresh`），先问后端助手在不在（`scan_quiet`），在才扫，这样不会突然弹 UAC。清理和重扫不同时进行：清理时重扫排队，正在重扫的盘先不清；清理带上列表来自哪次扫描，对不上就拒绝。重扫后改过的勾按规则和路径带过去。
- **C: 和 OTHERS**：后端每块盘照旧各算各的，页面把其他盘的结果合成一张表，清的时候一块一块地清。
- **在用**：Windows 上列出所有进程，看程序名和命令行。App 缓存看那个 App 开没开，下载缓存看包管理器在不在跑，项目看有没有进程的路径或命令行在项目里。沙盒里是一张编好的进程表。
- **重复文件**：先按大小分组（不读盘），再比头尾各 64 KB，最后整个文件逐字节比；只在本机读，不发出去。
- **App 残留**：先收「装着的」：注册表卸载项（HKLM、WOW6432Node、HKCU）里的路径和名字、服务的程序路径、商店 App 的包名、开始菜单的快捷方式名、在跑的进程、PATH，缓存 30 秒。一个文件夹算有人认：路径在这些路径里面或上面；名字互相包含（短于 5 个字的不算）；或文件夹名里有一个 4 字以上、不是常见词的词对得上。别的一键清理规则（App 缓存类除外）认的、含 `Update.exe` 的（Squirrel 自己管）、受保护、隐私、30 天内动过的都不列。
- **隐私文件夹**：树上只显示文件夹本身（关着、算受保护），里面的不列、不搜、不清，名字不发给模型。

## APPS

- 代码在 `crates/core/src/apps/`：`machine.rs` 读注册表卸载项（HKLM、WOW6432Node、HKCU）、商店 App 包（WinRT）、Steam 的清单和上次打开；`mod.rs` 合成一张表；`run.rs` 卸、清坏掉的记录；`residue.rs` 找剩下的；`sandbox.rs` 假的一套。只读地看一眼真机：`cargo run -p devjanitor-core --example appscheck`（加 `-- leftovers` 预演每个 App 卸完会剩什么）。
- **上次打开**：资源管理器记的 UserAssist（按程序路径对到 App），游戏用 Steam 的 LastPlayed。
- **等卸载完**：很多卸载程序会把自己拷到 Temp 再开一个、原来的马上退出，只等那一个进程不够。所以跟着它开出来的整串进程，同时看卸载项还在不在：记录没了就是卸完（窗口还开着的最多再等 30 秒）；进程都没了、记录还在就是没卸。交给别的程序卸的（Steam）没有进程可跟，等到记录消失或点 NEXT。
- **要管理员的**：不经过助手，用 `ShellExecuteEx` 照平时双击那样开，Windows 自己问；商店 App 走 WinRT，不用管理员。
- **剩下的文件夹**：名字先去掉版本号、位数、语言再比；认得准 = 卸载项写明的安装目录，或文件夹名和 App 名、注册表键名完全一样。还有别的 App 认领的、几家共用的（厂商文件夹）、系统的、隐私的都不列或不勾。移之前重新找一遍，只移还找得到的。
- **BROKEN**：卸载程序写了完整路径、那块盘在、文件确实没有才算；用 `msiexec` 或 Windows 文件夹里的程序卸的不算。清之前再核对一遍，`.reg` 备份写在数据目录的 `registry-backup`；HKLM 的由助手删那一个键。

## 环境

- 代码在 `crates/core/src/env/`：`sys.rs` 是「系统的样子」（路径在盘上哪、链接、PATH、环境变量、WSL 发行版、今天几号；真的读注册表和进程环境，沙盒是编好的表），`lang.rs` 六门大语言、`apps.rs` 包管理器 / Visual Studio / Android / JetBrains / VS Code 一家 / Docker / WSL 各有专门的认法，其余的在 `table.rs` 一张表里（装在哪、数据在哪；只有数据的从 10 MB 起才列），`unknown.rs` 认不出来的大文件夹，`eol.rs` 停更表，`pe.rs` 读 exe 里的版本信息。
- **不跑任何程序**：版本从文件夹名、小文件（JDK 的 `release`、Go 的 `VERSION`、rustup 的 `settings.toml`、VS 的 `state.json`、`product-info.json` 这类，每个最多读 256 KB）和 exe 的版本资源来（只读文件头和资源段）。默认用哪个：PATH 上第一个（跟着链接、目录联接、scoop 的 shim、pyenv 的 shim 走，跳过 WindowsApps 的占位），没有就看工具自己的设置，再没有取最新的。
- **大小**用每块盘最近一次的扫描（占用空间）；一个版本里套着同一工具别的版本时减掉。没扫过的盘大小为空，页面写「—」。列不出来的文件夹（`WindowsApps` 没权限）从扫描树里取名字。
- 认不出来的：候选文件夹的大小减掉里面被认领的（环境页的、一键清理的、清单的、受保护的、隐私的），≥ 500 MB 才列。
- 每次打开环境页、扫完一块盘时重认一遍（假 C 盘上约 30 毫秒），不进库。
- **假 C 盘**照 `design/src/r1/env-data.mjs` 放了同样的文件夹，另外放了几个只有 Rust 这边有的小文件（版本文件、带版本资源的假 exe，算 0 字节，不动设计里的大小，见 `sandbox/spec.rs` 的 `literals`）；`env/tests.rs` 直接读 env-data.mjs 对答案。
- Actions 上 `crates/core/examples/envcheck.rs` 认那台 Windows 机器预装的：Node、Python、Java、.NET、Go、Visual Studio、Rust、Android SDK 都要认出版本和位置。
- 页面在 `src/pages/env/`：三栏，LANG 占前两栏，其余板块依次放到最矮的那栏（按行数估高度，和设计画布同一套算法）；舞台往下滚，顶上一行合计不动。

## 数据

- `app.db`（SQLite）：设置、Agent 的对话和卡片、Agent 加的清理规则。只有 Rust 读写；改结构只加升级脚本，已有的不改。
- 两家的 Key：Windows 凭据管理器。
- 数据目录：`%LOCALAPPDATA%\com.elenskye.devjanitor`（和 App 的 identifier、WebView2 的数据同一个文件夹，卸载时勾「删除应用数据」就全删）。程序装在 `%LOCALAPPDATA%\DevJanitor`；两处都算受保护的地方。

## 运行方式

- **真的**：装好的正式版。扫真磁盘、真的删、真的跑命令。
- **沙盒**：开发版、测试。扫临时目录里编出来的「假 C 盘」，删除、回收站、命令都在里面（命令不真跑，回编好的结果），模型也是模拟的。页面在浏览器里加 `?mock` 能不靠 Rust 整个跑起来。
- 界面只传条目的编号，路径由 Rust 从库里取，页面伪造不了路径。

## Agent

- 代码在 `crates/core/src/agent/`：`provider`（模型的接口、DeepSeek）、`claude`（Anthropic）、`mock`（模拟模型）、`run`（一问的循环）、`tools`、`cards`、`syntax`（查命令写法）、`readonly`、`store`、`key`。
- DeepSeek 的接口是 OpenAI 那一套：流式（SSE）+ 工具调用，模型 `deepseek-flash`（默认）或 `deepseek-v4-pro`，都开思考。照 Pomelo `provider.rs` 踩过的坑做：开思考又带工具时每条回复的思考内容要原样传回去；偶尔把工具调用写成文字的要认出来。
- Claude 走 Anthropic 的 Messages API（只连 `api.anthropic.com`，没有官方 Rust SDK，自己发请求）：流式，开思考，中等力度，开提示词缓存。同一问里的回复原样传回去（思考块不能改）。Opus、Sonnet 开了 Anthropic 自带的备用模型：被安全检查拦下时由它那边换一个模型接着答；Haiku 没有这个。
- **该出卡片就出**：规矩里写明别问「要不要出卡片」；回答里还是只问不出（或说出了其实没出）时，程序自动退回去让它补；还是说出了却没出，再退一次，仍然没有就在回答末尾写明没出成。
- **命令先查写法**：存成卡片前用 PowerShell 自己的解析器查一遍（只解析，不跑）：引号没关、带空格的路径没加引号、没有的参数、这台电脑没有的命令都退回给模型改。查不了（超时）就放行。
- **命令的报错**：PowerShell 原样吐出来的是 XML，一个错十行；包一层改成一错一行，前 20 条之后每 500 条留一条，卡片和模型才看得见原因。
- **删文件夹用 `rd /s /q`**，不用 `Remove-Item -Force`：后者删之前要先改文件属性，碰到系统文件的副本（如 Dell 快照，管理员只有读取权）每个都报「访问被拒绝」。
- 发给模型的说明 = SKILL（`skill.md`，设置里能改、能还原）+ 程序定的规矩（`run.rs` 里，排在 SKILL 后面，冲突时以它为准）+ 现在的情况（几块盘、扫没扫、今天几号）。
- 一问最多转 12 轮工具。工具分三种：只读的（看扫描结果、看文件夹、找文件、看环境、看一键清理、跑只读命令）直接执行，显示成一步；`tally` 记「能腾出多少」，直接腾出的和进回收站的由 Rust 分开加；会改东西的只存成卡片，Rust 先校验（路径在不在、受不受保护、是不是隐私文件夹、要不要管理员、一键清理是不是已经管了），我点了才执行，结果再告诉模型。
- 只读命令：先拦掉管道、重定向、变量这些字符，再按「程序 + 子命令 + 选项」的清单放行（`readonly.rs`）。
- 卡片怎么执行：移到回收站的逐项重查（隐私、受保护、在用）再移；命令用 PowerShell、不弹窗，能停（整棵进程树），60 秒没输出自动停，输出留最后 8 KB；命令起的别的程序（如卸载程序）也等它跑完，到点还没完就让它自己接着跑；要管理员的点 RUN 后再点 CONFIRM，由助手跑（见「进程」），CONFIRM 出来的头 0.6 秒不收点击，免得双击直接跑了；规则存进 `app.db`，在一键清理里归「Agent 加的」，能撤销。沙盒里命令不真跑，回编好的结果。
- Key 存在 Windows 凭据管理器（`DevJanitor/DeepSeek`、`DevJanitor/Anthropic`），选的模型是哪家就用哪家的，不进 `app.db`、日志、事件和报错。对话、卡片、规则、改过的 SKILL 存 `app.db`。
- 沙盒用模拟模型（照画布的对话演）；设 `DEVJANITOR_MODEL=live` 时沙盒也接真模型。开发时真跑一遍：`DEVJANITOR_KEY=… cargo run -p devjanitor-core --example agentcheck [模型]`，在假盘上问一句、自动批准回收站卡片（这个变量只有这个开发工具读；云端会话里 Key 由网络代理带上，变量随便填）。
- 页面：AGENT 页是整段对话；别的页从底栏问，问题带上这页选中的东西，答复出在右上角的浮动面板里。
- 工具的说明有快照测试（`crates/core/tests/snapshots/agent_tools.json`），有意改了才用 `UPDATE_SNAPSHOTS=1` 重写。

## 视觉

- 从 visual-atelier 的 `schemes/peck/`（1.0.0）**复制**进 `src/vendor/peck/`：`tokens.css`、`bundle.css`、两个字体文件和它们的 OFL 许可。不手改；Peck 以后更新了再复制一次。Doto 和 IBM Plex Sans 也是 OFL，打进 App（App 不联网取字体）。
- Peck 里没有的（矩形树图、文件树表格、文件类别的颜色、App 图标）是 DevJanitor 自己的，类名用 `dj-` 开头，照 Peck 的规矩做：像素台阶角、不要圆角和阴影、青色只给「在发生」和「主要的那一下」、对比度过 APCA。
- **窗口的骨架**（方向 A，2026-12-07 定）：1440 × 900 起，顶栏 44（标记、盘、五页、重扫、窗口的三个按钮；没有系统标题栏，顶栏空白处拖窗口）、舞台、底条 52（左边是这一页选中的东西和能对它做的事，右边永远是问 Agent 的输入行）。没有常驻的侧栏：文件树和 Agent 是浮在舞台上的板，四周留一圈底色，能收起。磁盘页的舞台是整张树图加一条 30 高的图例条（兼作 TYPE / CLEAN 的开关）。
- **自己加的颜色**：8 个文件类别色（躲开青、绿、琥珀、红）、4 个「能不能清」的颜色（绿 = 一键能清，琥珀 = 要你定，斜纹 = 受保护）。只涂在文件上，文件夹是面板色。写代码时从 `design/src/lib/dj.mjs` 搬，对比度用 `design/tools/apca.mjs` 查。
- **图标**：I2「缺角的方块」。每个尺寸都是手画格子的整数倍，格子在 `design/src/lib/icon.mjs`，哪个尺寸用哪张、底板和颜色在 `design/src/r1/icon.mjs`；`.ico` 由它生成，不另画。
- 每一页长什么样以画布「R1：全部页面」为准，零件在其中「零件」那张板上。
- 设计画布的源在 `design/`，格式和 Atelier 的画布一样（`canvas.json` + `*.dc.html`），用 Claude 的 Artifact 工具发到云端；先改本仓库的源，再发。

## 怎么验证

| 在哪 | 验什么 |
|---|---|
| 云端会话（Linux） | Rust 的单元测试（MFT 解析用编出来的 NTFS 镜像、规则、卡片、只读命令、Agent 用模拟模型）；界面在浏览器里 `?mock`，无头浏览器截图对设计 |
| GitHub Actions（Windows 机器，有管理员权限） | 每次推送：编译、全部测试、出安装包；真读那台机器 C 盘的 MFT，和普通遍历、卷的已用空间对；在临时目录里真删、真进回收站 |
| 站主的 Windows 电脑 | v1.0.0 收尾时用本地的 Agent 照 `testing.md` 验收：真 C 盘的速度和准确性、UAC、界面手感、真模型、出正式版 |

云端会话里：Tauri 那个 crate 要先装 GTK / WebKit 的开发库（`libwebkit2gtk-4.1-dev`、`libgtk-3-dev`）才编得过；只在 Windows 上编的代码用 `x86_64-pc-windows-gnu` 目标（装 `gcc-mingw-w64-x86-64`）跑 `cargo clippy -p devjanitor-core` 先查一遍。Rust 的格式照根目录的 `rustfmt.toml`（一行 120）。

云端会话跑不了 Windows 程序，所以 Phase 中间「界面在真窗口里什么样」只能看浏览器里的；这一条留到站主本机验收。

## 正式版

- **打 tag `vX.Y.Z`**（带说明的 tag，说明就是更新说明）→ `.github/workflows/release.yml`：先 `scripts/ci/release-check.mjs` 查 tag、三处版本号、公钥、Secrets 里的私钥，再测、编、用私钥签安装包，生成 `latest.json`（`scripts/ci/latest-json.mjs`），发 GitHub Release（安装包、`.sig`、`latest.json`）。
- **App 里的更新**（`src-tauri/src/update.rs`，Tauri 的 updater 插件）：真的那种启动几秒后查 `releases/latest/download/latest.json`；有新版本就在后台下好、用公钥验过，顶栏出 UPDATE 标，设置 ABOUT 里 INSTALL / LATER。INSTALL 跑安装包（`/P /UPDATE /R`：只有进度条、装完自己重开），App 先像关窗口一样收尾再退出；扫描、清理、Agent 在跑时不让装。LATER 只到这次关 App 为止。沙盒不查；公钥是空的版本也不查（ABOUT 写「这一版没配自动更新」）。
- **签名密钥**：不设密码。公钥在 `src-tauri/tauri.conf.json` 的 `plugins.updater.pubkey`，私钥在 GitHub Secrets 的 `TAURI_SIGNING_PRIVATE_KEY`（站主放，步骤见 `testing.md`「正式版和自动更新」）。私钥丢了，装着的版本就不认新版，只能手动重装一次。
- **Actions 里验更新**（每次推送，`scripts/ci/update-test.mjs`）：这一次运行现生成一对一次性的密钥，给正常的安装包另签一个 `.sig`；再编一个「旧版」0.9.9（信这把公钥、去 `http://127.0.0.1:8765` 查更新），装上、开起来，经 WebView2 的远程调试等顶栏出 UPDATE、点它、点 INSTALL，然后看旧的退出、注册表里的版本变成新的、新的自己开起来。App 里没有为测试留的后门，走的就是站主点的那条路。
- 安装包和更新都装到当前用户（`%LOCALAPPDATA%\DevJanitor`），不要管理员；数据在 `%LOCALAPPDATA%\com.elenskye.devjanitor`（见「数据」）。
- `package.json`、`Cargo.toml` 的 `[workspace.package]`、`src-tauri/tauri.conf.json` 三处版本号一起改。
