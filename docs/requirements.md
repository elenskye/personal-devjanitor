# 需求

v1.0.0 要做成的样子。每页具体长什么样以设计画布和代码为准，这里只写做什么和定过的决定。

## 定位

- 一台 Windows 电脑、一个人用。Windows 10 / 11，x64。不做账号、云端、跨平台。
- 识别能力对标 WizTree：直接读 NTFS 的 MFT，整块 C 盘几秒扫完，大小和资源管理器、WizTree 对得上。界面不学它，用 Peck 的样子。
- Agent 学 Pomelo 的 DevJanitor：程序扫粗的一层，细的（一个文件夹里哪些留、哪些删）交给 Agent 去查、去提议。

## 页面

五页：磁盘、清理、环境、Agent、设置。

### 磁盘

- 选一块盘（或全部本地盘）扫描。NTFS 的盘读 MFT；别的文件系统、没给管理员权限时退回普通遍历（慢，能用）。
- 大小的算法：
  - 默认按「占用空间」（分配的大小），同时能看「大小」（文件长度）。压缩、稀疏的文件按真实占用算。
  - 硬链接只算一次（pnpm 的 store 就是一堆硬链接）。
  - 不跟着符号链接、目录联接往里走。
  - 系统文件（`pagefile.sys`、`hiberfil.sys`、MFT 自己、还原点）照实列出来，合计要和这块盘「已用」对得上，对不上的差额单列一行。
- 看的方式（和 WizTree 同样的信息）：
  - **文件树**：一层层展开，每行有大小、占比、文件数、修改时间，能排序。
  - **矩形树图**：整块盘一张图，点哪块定位到树里那一行，能钻进一个文件夹。照 Peck 的规矩画：平涂、像素台阶角，颜色只表示文件类别。
  - **文件类型**：按扩展名合计。
  - **搜索**：按名字、扩展名、大小、时间找。
- 对一行能做的：在资源管理器里显示、复制路径、移到回收站。

### 清理

**一键清理**：按类别列出能清的，勾了一起清：

| 大类 | 有什么 |
|---|---|
| 项目依赖和构建产物 | `node_modules`、Python 虚拟环境和 `__pycache__`、Rust 的 `target`、前端构建产物；只认项目里的（旁边有 `package.json`、`Cargo.toml` 这类标记） |
| 下载缓存 | npm、pnpm、Yarn、Bun、pip、uv、Poetry、Conda、cargo、NuGet、Gradle、Maven、Go、Playwright、Electron；Electron App 的更新下载（`AppData\Local\*-updater`） |
| App 缓存 | 浏览器（Edge、Chrome、Firefox……）、VS Code、Cursor、JetBrains、Slack、Discord、Steam、Overwolf 这些认得的；显卡着色器缓存（NVIDIA、AMD、Intel、DirectX 的 D3DSCache）；Squirrel 装的 App（`AppData\Local\<App>` 里有 `Update.exe`）的旧版本，只留最新的 `app-*` |
| 系统 | 用户 Temp、你自己的崩溃转储、缩略图缓存、回收站（清空）；要管理员的（系统 Temp、Windows Update 下载缓存、系统的崩溃转储和错误报告、传递优化缓存）只列大小，交给 Windows |

- 默认只勾下载缓存、显卡着色器缓存、App 旧版本和很久没动（默认 30 天，可改）的项目的依赖、构建产物。
- 正在用的不能清（开着的 App、在跑的开发服务器），点清理时再查一次。
- 一键清理是直接删（进回收站腾不出空间）。

**只列出来**，由你挑着移到回收站：

- 大文件（≥ 500 MB）、很久没动（90 天）的大文件。
- 重复文件（先比大小，再比头尾，最后比全文；用户文件夹和其他扫过的盘，≥ 1 MB）。
- 下载和桌面里的安装包和压缩包。
- App 残留：`AppData`（Local、Roaming、LocalLow）、`ProgramData`、两个 `Program Files` 里，认不出是哪个装着的程序的文件夹（≥ 20 MB、30 天没动）。认的依据：注册表的卸载项、服务、商店 App、开始菜单、在跑的进程、PATH。`Program Files` 里的只列大小。游戏存档也可能在这里，挑之前看清。

**只显示大小、不出按钮**：`pagefile.sys`、`hiberfil.sys`、WinSxS、还原点、`Windows.old`、WSL 和 Docker 的虚拟磁盘、`Windows\Installer` 里没有程序再用的安装包、Dell SupportAssist 的系统快照、`公用文档\Downloaded Installations`（厂商工具下的安装包）。这些要用系统自己的命令处理，交给 Agent 出命令卡片。

### 环境

只看不改。列出装了的开发环境和工具：版本、位置、占多大、谁装的、默认用哪个；每个工具的缓存和数据另算一段。只列装了的。

| 板块 | 有什么 |
|---|---|
| LANG 语言 | Node（安装包、nvm、fnm、Volta、scoop）、Python（python.org、pyenv、uv、Conda）、Rust、Java、.NET、Go、Bun、Deno、Ruby、PHP、Kotlin、Haskell、Julia、Perl、Zig、R、Erlang / Elixir、Dart / Flutter |
| PKG 包管理 | winget、scoop、Chocolatey、vcpkg、pipx、MSYS2 |
| BUILD 编辑器、IDE、SDK | Visual Studio 和 Build Tools、Windows SDK、Android SDK、JetBrains、VS Code、Cursor、Eclipse、Sublime、Unity、Unreal、Godot |
| VM 虚拟机和容器 | Docker Desktop、WSL 和各个发行版、Podman、VirtualBox、VMware、Hyper-V、Vagrant、Kubernetes（minikube、kind） |
| AI 工具和模型 | Ollama、LM Studio、Hugging Face 等模型下载、Claude Code、Codex、Gemini CLI、Copilot |
| DB 数据库 | MySQL、PostgreSQL、MongoDB、Redis、SQL Server、DBeaver |
| TOOLS 其他 | Git、GitHub CLI、各家云的命令行、Postman、TeX、Arduino / PlatformIO、CMake、LLVM |

- 版本、位置、默认用哪个都从盘上读（文件夹名、小的版本文件、exe 里的版本信息、PATH），不跑任何程序。
- 大小用扫描结果；那块盘还没扫过时照样列出，大小写「—」，提示先扫。
- OLD：官方已停止支持、又不是默认的那个。
- **认不出来的大文件夹**交给 Agent 去认：用户文件夹下点开头的文件夹、AppData 的 Local / Roaming / LocalLow 下面一层、C:\ 根下不是系统的文件夹，≥ 500 MB；环境页认得的、一键清理和清理页列表认得的、受保护的、隐私的不算。

### Agent

- 接 DeepSeek 的 API（v1.0.0 只做这一家）。Key 存在 Windows 凭据管理器里，不进数据库、日志和仓库。
- **Agent 只能提议，我点了才执行。**
  - 它自己能做的：看扫描结果、看一个文件夹、按条件找文件、跑清单里的只读命令（`dir`、`winget list`、`docker system df` 这类，不接管道和重定向）。
  - 要我点的三种卡片：移到回收站；跑一条会改东西的命令；给一键清理加一条规则。
  - 要管理员权限的命令只给我复制，不出「执行」。
  - 拿不准时它能发卡片问我。
- 发给 DeepSeek 的只有名字、路径、大小、时间。**文件内容不读、不发。**
- 发给 Agent 的说明（SKILL）我能在设置里改、能恢复默认。固定、改不了的（每次接在说明后面发，说明里写了相反的也不算）：工具和三种卡片、受保护的地方、隐私文件夹、只读命令清单、不读文件内容。
- 报能腾出多少时分开说：直接腾出的一个数，进回收站的另写，提醒清空后才腾出；移完的卡片上有 BIN 去回收站。
- 模型：`deepseek-flash`（默认）或 `deepseek-v4-pro`，开思考。一个对话，NEW 开新的，旧的不留。
- 会改东西的命令用 PowerShell 跑（普通权限），能停；沙盒里不真跑，回编好的结果。
- 在任何一页都能问：底条右边的输入行带上这一页选中的东西，Agent 的板浮在舞台上；AGENT 页是整页对话。

### 设置

DeepSeek 的 Key 和模型、哪些类别不进一键清理、「很久没动」的天数、隐私文件夹、Agent 加的规则、深色 / 浅色（默认跟随系统）、关于和更新。

## 安全

- **受保护的地方**（规则只写一份，一键清理、列表、三种卡片、Agent 加的规则都查）：`C:\Windows`、`Program Files`、`ProgramData` 里系统的部分、用户配置里的凭据和系统数据、DevJanitor 自己的数据。能看、名字能发给模型；一键清理永远不进；Agent 的卡片碰到它们标「受保护」、默认不勾、执行前再确认一次。
- **隐私文件夹**（我在设置里指定）：不进去看、不清理，名字也不发给模型。
- **界面和 Agent 都没有管理员权限**，只有读 MFT 的扫描助手有（见 `architecture.md`「进程」）。
- **开发和测试不碰真磁盘**：在一个编出来的「假 C 盘」里扫、删、跑命令（见 `architecture.md`「运行方式」）。

## v1.0.0 不做

- 备份（Pomelo 里移动硬盘 + 网盘那套）。
- 环形图。
- Agent 自动执行（哪怕是低风险的）。
- DeepSeek 以外的模型接口、联网搜索。
- 定时扫描、自动清理、清理记录。
- 代码签名（安装时 Windows 会提示「未知发布者」）、ARM64。

## 我的决定

| 日期 | 决定 |
|---|---|
| 2026-12-07 | 技术栈和 Pomelo 一样：Tauri 2 + React + TypeScript + Rust + SQLite |
| 2026-12-07 | v1.0.0 先在云端会话里用 GitHub Actions 做出大体，最后我在 Windows 电脑上用本地的 Claude Code 或别的 Agent 验收、运行、优化 |
| 2026-12-07 | 云端会话每轮做完由 Agent 直接推 `main` |
| 2026-12-07 | 正式版 = GitHub Release 上的安装包 + App 里自动更新 |
| 2026-12-07 | 管理员权限：界面普通权限，另起一个提权的扫描助手；拒绝提权时退回普通遍历 |
| 2026-12-07 | v1.0.0 的范围：磁盘、一键清理、大文件 / 重复文件 / 旧安装包、环境、Agent、设置；备份不做 |
| 2026-12-07 | 磁盘视图：矩形树图 + 文件树 |
| 2026-12-07 | Agent 只能提议，我点了才执行 |
| 2026-12-07 | 设计：Phase 1 先在云端画布上出 2～3 个方向让我挑，定了再画全、再写代码；画布的源放本仓库 `design/`，不动 Atelier |
| 2026-12-07 | 主界面用方向 A「整盘一张图」：树图铺满窗口，文件树和 Agent 是浮在图上的板，顶上一条、底下一条 |
| 2026-12-07 | 树图上色能切换：默认按类别，另一种按能不能清 |
| 2026-12-07 | App 图标用 I2「缺角的方块」 |
| 2026-12-07 | 设计批了：每一页照画布「R1：全部页面」做 |
| 2026-12-07 | 窗口不要 Windows 自带的标题栏：最小化、最大化、关闭画成 Peck 的按钮并进顶栏，顶栏空白处拖窗口 |
| 2026-12-07 | 安装包用 NSIS 的 exe，装到当前用户，安装和更新都不要管理员权限 |
| 2026-12-08 | 扫描结果：界面用内存里的一棵树；扫完整棵写进 `scan.db`（每个文件一行，每块盘只留最近一次），重开 App 不用重扫 |
| 2026-12-08 | MFT 解析的测试镜像由 Actions 的 Windows 机器现做（虚拟盘里放硬链接、压缩、稀疏、联接这些），一份小镜像提交进仓库给云端测 |
| 2026-12-08 | 扫描不加第三方 crate：MFT 自己解析，遍历用标准库线程 |
| 2026-12-08 | 树图的文件类别先看位置（Windows、Program Files、认得的缓存和开发目录）、再看扩展名，都不是算「其他」 |
| 2026-12-08 | 按扩展名合计放在图例条里：点一个类别，列出这一类的扩展名 |
| 2026-12-08 | 扫描中不画逐步长出来的图：有上一次的图就褪色显示，没有就整块「未扫」；扫完一次换图 |
| 2026-12-08 | 移到回收站：点 RECYCLE 后原地再点一次确认；回收站装不下时由 Windows 自己问要不要永久删除；受保护的地方不出 RECYCLE |
| 2026-12-08 | 一键清理四大类都要：项目依赖和构建产物、下载缓存、App 缓存（只清缓存子文件夹，书签、密码、登录、设置不碰）、系统 |
| 2026-12-08 | 要管理员才删得掉的系统项（系统 Temp、更新缓存、系统的崩溃转储、传递优化缓存）App 不删：只列大小，按钮打开 Windows 自己的「存储」页 |
| 2026-12-08 | 点 CLEAN 后原地再点一次确认 |
| 2026-12-08 | 大文件：≥ 500 MB，90 天没改过的标出来（两个数都能在设置里改） |
| 2026-12-08 | 重复文件：在你的用户文件夹（跳过 AppData 和项目的依赖、缓存）和其他扫过的盘里找，≥ 1 MB |
| 2026-12-08 | 安装包和压缩包：看「下载」和「桌面」 |
| 2026-12-08 | 设置页在 Phase 5 先做 CLEAN 这几项：隐私文件夹、很久没动的天数、大文件的两个数、哪些不进一键清理 |
| 2026-12-08 | 在用的只标出是谁在用（IN USE · 程序名），不替你结束进程；关掉后点 RECHECK |
| 2026-12-09 | 环境页认的范围照 Pomelo 那样宽（七个板块加认不出来的，见「环境」） |
| 2026-12-09 | 环境页的大小用扫描结果，没扫过的盘大小写「—」 |
| 2026-12-09 | 认不出来的大文件夹：用户文件夹那几处，≥ 500 MB |
| 2026-12-09 | OLD = 官方已停止支持、又不是默认的那个 |
| 2026-12-09 | Agent 报能腾出多少：直接腾出的和进回收站的分开说，提醒清空 |
| 2026-12-09 | SKILL 里固定的：工具和三种卡片、受保护的地方、隐私文件夹、只读命令清单、不读文件内容 |
| 2026-12-09 | 调 DeepSeek 加 reqwest（和 Pomelo 一样） |
| 2026-12-09 | Phase 7 在云端真跑 DeepSeek（Key 存在云端环境的网络密钥里，不进仓库），对着假盘验一遍；App 里的 Key 照旧只进凭据管理器 |
| 2026-12-09 | 自动更新：打开 App 时自己查，有新版本在后台下好，顶栏出 UPDATE 标；设置 ABOUT 里 INSTALL（装完自己重开）或 LATER（这次不提，下次打开再问） |
| 2026-12-09 | 更新的签名密钥在 Windows 本机生成：私钥放 GitHub Secrets，公钥进 `tauri.conf.json`；不经过云端会话 |
| 2026-12-11 | 清理页加「App 残留」列表：看 AppData 三处、ProgramData、两个 Program Files；≥ 20 MB、30 天没动才列；挑了进回收站；Program Files 里的受保护、只列大小；Agent 能读这张表 |
| 2026-12-11 | 一键清理加 Squirrel 装的 App 的旧版本、Electron App 的更新下载，都默认勾 |
| 2026-12-11 | 系统占用加三项、只列大小：没人用的 Windows\Installer 安装包、Dell SupportAssist 快照、公用文档里的「下载的安装文件」 |
| 2026-12-11 | 只开一个 App：加 Tauri 官方的 single-instance 插件，再开时把已开的窗口拉到前面 |
| 2026-12-09 | v1.0.0 等 Windows 本机验收完再出（打 tag 由站主或本机 Agent 做） |
| 2026-12-10 | 一键清理的 App 缓存加显卡着色器缓存（NVIDIA、AMD、Intel、D3DSCache，默认勾）和 Steam、Overwolf 的网页缓存（默认不勾）；本机验收里修的都还算 v1.0.0 |

Agent 自己定的（没问我，要改随时说）：只做 Windows 10 / 11 x64；界面中文，按钮和标签照 Peck 写英文大写；中文字体用系统的微软雅黑（Peck 在 Mac 上用的苹方 Windows 没有）；不做代码签名；文档照 Pomelo 那样分工；环境页认版本不跑程序（Windows 商店的 python.exe 占位一跑就开商店）。
