# 交接

每轮开发收尾时更新（规则见 `CLAUDE.md`「工作方式」）。不是日志，也不是计划：只写接手的人要知道的现状、没做完的、等站主做的、要留意的。

## 现在（2026-12-07）

- **在做 v1.0.0 Phase 1（设计）**，两轮都画完了，等站主在画布上批。还没有 App 的代码。
- 设计画布：[DevJanitor Explore](https://claude.ai/artifact/X7vigj3imVNc5GcXmdyFWg)，源在 `design/`（见 `design/README.md`）。两页：
  - 「EX1：主界面方向、树图画法、图标」：第一轮的候选，站主挑了 A、T1 和 T2 能切换、I2。
  - 「R1：全部页面（方向 A）」：20 张板。磁盘 8 张（四种看法、四种状态）、清理 3、环境 2、设置 2、Agent 3（对话、没配 Key 和出错、三种卡片的每个状态）、图标定稿、零件。
- Peck 1.0.0 在 `src/vendor/peck/`；DevJanitor 自己加的在 `design/src/lib/`（做法见 `docs/architecture.md`「视觉」）。
- 没有正式版。

## 没做完的

- 25 张板都在本地截图里逐张看过（深浅各一遍，自动查了报错、出框、字被裁；自己加的颜色 40 组对比度全过）。**云端画布上的样子还没人看过**；图标没在真的 Windows 任务栏上看过（125%、150% 缩放时会不会糊）。
- 板上有些数是编的、和假 C 盘对不上（环境页的 Android SDK、pyenv、scoop，清理页的大文件和重复文件）；写代码时以真数据为准。

## 等你做的

1. **看画布的 R1 那一页，批或者说要改哪**。批了就开 Phase 2。页面右边两张灰便签写了我替你先定的和以后要问你的。
2. 做到那一步再问你、现在不用答：
   - Phase 5：系统类（`C:\Windows\Temp`、更新缓存）要管理员权限才删得掉，又在受保护的地方里，由谁删；点 CLEAN 前要不要再确认一次；多大算大文件、多久算很久没动。
   - Phase 7：移到回收站以后空间没真腾出来（清空才算），Agent 报数时怎么说；Agent 的说明里哪些固定、不让改；真 DeepSeek 测试要一把 Key（到时用安全的方式给，不贴在对话里、不进仓库）。
   - Phase 8：更新下好后点 LATER 是下次打开再问还是关 App 时自己装；自动更新的签名私钥要你放进 GitHub 仓库的 Secrets（到时给步骤）。

## 要留意

- **云端会话跑在 Linux 上**，运行不了 Windows 程序：编译和 Windows 上的测试靠 GitHub Actions，界面只能在浏览器里用 `?mock` 看。真窗口、真 C 盘、UAC 留到站主本机验收（`docs/architecture.md`「怎么验证」）。
- **提交的作者**用的是站主别的仓库里那个身份（仓库级的 `git config`）；新克隆的仓库要先设好再提交。
- **Peck 云端那份 Design System 是旧的**（0.1.0）；复制 Peck 以 visual-atelier 仓库里 `schemes/peck/`（1.0.0）为准。
- Atelier 的规矩里「画布默认只在本地」管的是 Atelier 自己的画布；DevJanitor 的画布站主明确要发云端。
