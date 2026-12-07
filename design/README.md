# 设计画布

DevJanitor 的设计都在这里画，再发到云端画布 [DevJanitor Explore](https://claude.ai/artifact/X7vigj3imVNc5GcXmdyFWg)。先改这里的源，再发；云端只是发出去的一份。

格式和 visual-atelier 的画布一样（`project/canvas.json` + `*.dc.html`），页名也照它的规矩：探索页「EX<N>：主题」，定稿页「R<N>：主题」。

## 目录

| 位置 | 内容 |
|---|---|
| `src/pages.json` | 有哪几页、每页哪几张板、页上的便签 |
| `src/<页>/<板>.mjs` | 一张板的源：`export default { file, title, w, h, html }` |
| `src/lib/` | 共用的：`board.mjs` 画板外壳（挂 Peck、字体、深浅开关）、`data.mjs` 编出来的假 C 盘、`treemap.mjs` 矩形树图的排法、`dj.mjs` DevJanitor 自己加的颜色和树图、`shell.mjs` 窗口的骨架（顶栏、图例条、浮板、底条）、`icon.mjs` 图标的格子 |
| `project/` | 生成出来的，和云端画布上一模一样（进 Git，方便对） |
| `cloud.json` | 云端画布的地址、上传的字体的编号 |
| `tools/` | 本地看图：`shot.mjs` 截图并查报错、出框、字被裁 |
| `.shots/` | 截图，不进 Git |

Peck 的样式不在这里另放一份：画板用的 `ds/peck/…` 就是仓库里的 `src/vendor/peck/…`，发布时照这个对应关系传上去。

## 常用

```bash
node design/src/gen.mjs                              # 全部重新生成（连 canvas.json）
node design/src/gen.mjs --board ex1/treemap.mjs      # 只生成一张板
node design/tools/shot.mjs X1-Treemap.dc.html        # 截图到 design/.shots/，加 --light 看浅色，--scale 2 看清楚的；不写文件名就是全部
node design/tools/apca.mjs                           # 查自己加的颜色的对比度
```

截图要先在 `design/tools/` 里 `npm install`，并且本机有 visual-atelier（用它存的那份画布运行时；不在默认位置就设 `DC_RUNTIME`）。

## 规矩

- 演示内容都是编的：项目叫 weather-cli、notes-sync、pomelo-site，用户叫 me。不放真实的路径和名字。
- 板上已经在 `canvas.json` 里的位置不动（站主可能在画布上挪过）；发布前先读云端那份 `canvas.json`。
- 发布：用 Claude 的 Artifact 工具把 `project/` 里改过的文件传上去，`canvas.json` 最后传。
