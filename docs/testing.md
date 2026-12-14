# Windows 本机验收

给在站主的 Windows 电脑上跑的 Agent（本机的 Claude Code）照着做：云端会话和 Actions 验不了的都在这里。规则照 `CLAUDE.md`：修 Bug 升最后一位；拿不准的问站主；做完一项勾一项，没过的写进 `HANDOFF.md`「没做完的」。

**还没有正式版**：第一个是 v1.0.4（站主 2026-12-13 定）；这份清单走完、站主点头，再按 `architecture.md`「正式版」出。

## 准备

- 工具：Git、Node 22 + pnpm（`corepack enable`）、Rust（MSVC 工具链）、Visual Studio Build Tools（C++）。WebView2 Windows 11 自带。
- 拉代码：`git clone https://github.com/elenskye/personal-devjanitor`，`pnpm install`。提交前照 `HANDOFF.md`「要留意」设好提交的作者。
- 三种跑法：

| 跑法 | 命令 | 碰不碰真盘 |
|---|---|---|
| 沙盒（开发版） | `pnpm tauri dev` | 不碰：扫、删、命令都在 `%LOCALAPPDATA%\com.elenskye.devjanitor\sandbox` 的假盘里 |
| 真的（发布版） | `pnpm tauri build`，装 `target\release\bundle\nsis\DevJanitor_*_x64-setup.exe` | 碰。先在沙盒里把功能过一遍 |
| 浏览器 | `pnpm dev`，开 `http://localhost:1420/?mock` | 不碰，没有 Rust |

- 也可以直接装 Actions 最新一次运行里的 `DevJanitor-setup`。
- 真的那种会真删东西：验删除时只删自己建的测试文件夹（如 `C:\dj-test\`），别拿真项目试。

## 1 安装和外壳

- [x] 装：不要管理员，提示「未知发布者」（没签名，正常）；装到 `%LOCALAPPDATA%\DevJanitor`，开始菜单有图标。
- [x] 数据在 `%LOCALAPPDATA%\com.elenskye.devjanitor`（`app.db`、`scan.db`、WebView2 的 `EBWebView`），程序文件夹里没有数据。
- [x] 窗口：没有系统标题栏；拖顶栏空白处移窗口，双击最大化；最小化、最大化 / 还原、关闭；贴边分屏。
- [x] 深色 / 浅色跟着系统切；设置里改了重开还在。
- [ ] 字体：中文微软雅黑，点阵字和等宽字不缺字、不糊（125%、150% 缩放都看）。
- [x] 卸载：勾「删除应用数据」后两个文件夹都没了；不勾则 `com.elenskye.devjanitor` 留着。

## 2 扫描

- [x] 第一次扫 C:：弹一次 UAC，弹窗挂在 App 窗口上；之后再扫不弹（App 开着期间）。
- [x] 速度：整块 C: 读 MFT 几秒到十几秒，记下文件数和用时（Actions 那台约 10 秒）。
- [x] 准不准：和 WizTree（或资源管理器的属性）比 C: 的合计和几个大文件夹（`Windows`、`Users\<你>`、`Program Files`、某个 `node_modules`）；差额一行的数说得通。
- [x] 拒绝 UAC：退回普通遍历，页面上标出是慢的那种，能扫完。
- [ ] STOP：MFT 读的时候点停，能停；再扫不弹 UAC。普通遍历也能停。
- [x] 别的盘：D:、U 盘（exFAT 走普通遍历）。
- [x] 重开 App：不用重扫，读 `scan.db`（大盘几秒）。

## 3 磁盘页

- [x] 树图：点一块定位到树里那行；钻进文件夹、退回；TYPE / CLEAN 两种上色；改窗口大小不卡。
- [x] 文件树：展开、排序；子项很多的文件夹（如 `WinSxS`）滚得动。
- [x] 搜索：按名字、扩展名、大小、时间。
- [x] 一行：SHOW（资源管理器里选中它）、COPY PATH、RECYCLE（原地再点确认，进真回收站）；受保护的没有 RECYCLE。
- [x] 回收站装不下的大文件：Windows 自己问要不要永久删除；取消后东西还在。
- [x] 目录联接、符号链接：不往里走，大小不重复算。

## 4 清理和 APPS

- [x] 一键清理四大类都认得出你电脑上有的（项目依赖、下载缓存、App 缓存、系统）；默认勾哪些见 `requirements.md`「清理」。
- [x] 在用：开着 Chrome / VS Code 时它们的缓存标 IN USE · 程序名；在项目里跑着 `pnpm dev` 时那个项目标在用；关掉后 RECHECK 能清。
- [x] 真删：缓存文件夹删里面、留文件夹；项目的 `node_modules` 整个删；删完空间真的回来了（看盘的剩余）。
- [x] 删的时候碰到目录联接（如 pnpm 的 `node_modules`）：只删链接，不往里删。
- [ ] 要管理员的项：清的时候弹一次 UAC（这次开 App 问过就不弹），清完列表里没了；内核转储、没人用的安装包真的删掉，装着的程序照样能修复、卸载。
- [ ] 刚建的临时文件（1 天内）不被清掉；留着的在结果里写「刚动过」。
- [ ] SLIM：确认 → 进度 → 写腾出多少，WinSxS 的大小跟着变；跑到一半 STOP 能停。
- [x] 命令卡片跑完，磁盘页和清理页的大小自己更新，不多弹 UAC。
- [ ] 顶栏 C: 和 OTHERS：OTHERS 把其他盘合在一起，一次清完；没扫过的盘在左边有 SCAN。
- [x] APPS：列表对得上（组件在最下面折着），大小、上次打开说得通。
- [ ] 卸一个不要的桌面程序、一个商店 App、一个 Steam 游戏：自己的窗口照样出来，卸完列表里没了，剩下的文件夹认得对，勾的进了回收站。
- [ ] 打开卸载窗口又取消：写「没卸」，App 还在；NEXT、STOP 管用；排两个时第一个完了才开第二个。
- [ ] BROKEN 的点 CLEAR：UAC 后列表里没了，`registry-backup` 里有 `.reg`，双击能装回去。
- [x] 清空回收站。
- [x] 三张列表：大文件、重复文件（用户文件夹 + 别的盘）、下载和桌面里的安装包；挑几项一次回收。
- [x] 隐私文件夹：设置里加一个，树上只显示文件夹本身（关着、锁），清理和列表里都没有它。
- [x] 不进一键清理的类别、很久没动的天数、大文件的两个数：改了马上生效。

## 5 环境

- [x] 你装了的语言、工具都列出来，版本、位置、默认用哪个对（和终端里 `node -v`、`where node` 这些比，但 App 自己不跑程序）。
- [x] PATH 和变量从注册表读的；nvm / fnm / Volta、pyenv、scoop 的 shim 跟得上。
- [ ] WSL 的各个发行版和虚拟磁盘大小；Docker Desktop 的虚拟磁盘。
- [x] exe 里的版本信息（Visual Studio、JetBrains、VS Code 这类）。
- [ ] `WindowsApps` 列不出时从扫描里取名字。
- [ ] OLD 标得对；没扫过的盘大小写「—」。
- [x] 认不出来的大文件夹那一节：列出来的确实认不出，ASK 能交给 Agent。

## 6 Agent（真模型）

- [ ] 设置里填 Key：进凭据管理器（「Windows 凭据」里有 `DevJanitor/DeepSeek`、`DevJanitor/Anthropic`），`app.db` 里没有；CLEAR 后凭据没了。
- [ ] 三个 Claude 模型都问一遍「C 盘能腾出多少」：步骤、流式、卡片都正常。
- [x] 两个 DeepSeek 模型都问一遍「C 盘能腾出多少」：步骤、思考、流式都正常；报的数分开「直接腾出」和「进回收站」。
- [x] 只读命令（`dir`、`winget list`、`docker system df`）真跑出结果；带管道、重定向的被拦。
- [x] 回收站卡片：点了真进回收站；隐私、受保护、在用的逐项重查；移完有 BIN，点了打开回收站。
- [x] 命令卡片：普通权限的 PowerShell 命令真跑、输出回来；跑一个长的（如 `ping -n 100 127.0.0.1`）点 STOP 能停（整棵进程树）。
- [x] 管理员命令卡片：标红「管理员」，RUN 后要再点 CONFIRM 才跑（双击 RUN 也不会直接跑）；输出回到卡片上。
- [ ] 管理员命令跑到一半点 STOP 能停。
- [x] 问「C 盘还能清掉什么」：能做的直接出卡片，不问要不要出。
- [x] 规则卡片：加了在一键清理里归「Agent 加的」，能撤销。
- [x] 搬家卡片：自己建一个测试文件夹（如 `C:\dj-test\搬家`）叫它搬，点 MOVE；新的在 `<盘>:\Moved`、老的没了、两块盘自己重扫；MOVE BACK 搬得回来；换盘、有程序开着里面的文件（写出是谁、原来的没动）都试；搬到一半结束 App，重开点 RETRY 接得上。
- [x] 搬一个 App 的数据（AppData 里的）：老位置是联接，从老路径照样读写；搬回来联接没了。
- [ ] 搬「下载」或「图片」：资源管理器左边点开就是新位置，老位置没了；搬回来也对。
- [ ] 搬到一半点 STOP：原来的没动，目标盘上没剩东西。
- [x] 搬 `Program Files` 里一个自己放的测试程序：标红「管理员」，CONFIRM 后弹 UAC（这次开 App 问过就不弹），从老路径还能打开；搬回来。
- [ ] CLEAR：AGENT 页和浮动面板都有，再点一次才清；有搬走没搬回的会提醒；正在搬时不让清；重开 App 还是空的。
- [ ] 问我卡片；别的页底栏带选中的东西问，浮动面板出答复；ENV 的 ASK。
- [x] 隐私文件夹的名字不出现在发给模型的内容里（看对话里的步骤）。
- [x] SKILL 改了生效、能还原。
- [ ] 断网、Key 错：报错说得清，能 RETRY。

## 7 设置

- [ ] 每一项改了重开都还在：Key、模型、深浅、CLEAN 几项、隐私文件夹、Agent 加的规则。
- [x] ABOUT：版本号对，真的那种写 `Windows x64`；没配公钥的版本写「这一版没配自动更新」。

## 8 正式版和自动更新

做法和为什么见 `architecture.md`「正式版」。前面各节过了、站主点头再做。

1. [ ] 生成密钥：`pnpm tauri signer generate -w %USERPROFILE%\.tauri\devjanitor.key`，问密码时直接回车两次（不设密码，发版流程不传密码）。私钥文件给站主存进密码管理器；**丢了以后的更新旧版不认**。
2. [ ] 站主在 GitHub 网页：仓库 Settings → Secrets and variables → Actions → New repository secret，名字 `TAURI_SIGNING_PRIVATE_KEY`，值是私钥文件的全部内容。
3. [ ] 公钥（`.key.pub` 文件的全部内容）填进 `src-tauri/tauri.conf.json` 的 `plugins.updater.pubkey`，提交推上去，等 CI 绿。
4. [ ] `node scripts/ci/release-check.mjs v1.0.4` 通过；打带说明的 tag 推上去：`git tag -a v1.0.4 -m "<更新说明>"`、`git push origin v1.0.4`。
5. [ ] Actions 的 Release 跑完，Release 页上有 `DevJanitor_1.0.4_x64-setup.exe`、`.sig`、`latest.json`。
6. [ ] 卸掉开发时装的，装 Release 上的 1.0.4；ABOUT 写「已是最新」。
7. [ ] 之后第一次出新版时：开着的旧版几秒后顶栏出 UPDATE；LATER 后标不见、重开又出现；INSTALL 后 App 关掉、装好、自己重开，ABOUT 写新版本号，数据都在。

## 已知的、不算问题的

见 `HANDOFF.md`「没做完的」里不在本清单的几条（在用检查看不到进程的当前目录、回收后「差额」变大要重扫、重开后第一次看一块盘要读整棵树）。
