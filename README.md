# DevJanitor

只给我自己用的 Windows 电脑管家：几秒扫完整块盘，看清空间被什么占了，一键清掉能清的，拿不准的和 Agent（DeepSeek 或 Claude）聊着清。界面是 Peck 那套点阵终端的样子。

## 安装

Windows 10 / 11（64 位）。从 [Releases](https://github.com/elenskye/personal-devjanitor/releases/latest) 下 `DevJanitor_*_x64-setup.exe`，双击装上：

- 装到当前用户，不要管理员，也不用装别的。
- 没有代码签名：第一次装时 Windows 会弹蓝框「Windows 已保护你的电脑」，点「更多信息」→「仍要运行」。
- 之后 App 打开时自己查新版本，顶栏出 UPDATE 时到设置里点 INSTALL。
- 用 Agent 要在设置里填自己的 DeepSeek 或 Anthropic Key。

## 文档

| 文档 | 内容 |
|---|---|
| [交接](HANDOFF.md) | 现在到哪、没做完的、等你做的 |
| [开发路线](docs/roadmap.md) | 各版本的计划、以后做什么 |
| [需求](docs/requirements.md) | 功能做什么、定过的决定 |
| [做法](docs/architecture.md) | 技术上怎么做、怎么验证、正式版怎么出 |
| [验收](docs/testing.md) | 在 Windows 电脑上验什么、怎么出正式版 |
| [CLAUDE.md](CLAUDE.md) | 给 Agent 的规则 |
