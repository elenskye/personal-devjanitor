// DevJanitor's own parts on top of Peck (class prefix dj-): the treemap, the file-tree table, category colours.
// Peck's rules apply: flat fills, no radius / shadow / gradient, cyan only for "happening" and "the one primary action",
// status colours (ok / warn / bad) only for meaning. Category hues therefore stay out of cyan, green, amber and red.
import { treemap } from './treemap.mjs';
import { size, pct, count, rows as flatRows, USED } from './data.mjs';
import { esc } from './board.mjs';

/** Tokens + shared rules. Include once per board: css: DJ_CSS + own rules. */
export const DJ_CSS = `
.dj{--dj-cat-sys:#2A3566;--dj-cat-app:#3F3A8A;--dj-cat-dev:#5B3FA0;--dj-cat-cache:#6E5A3A;--dj-cat-media:#8A3F7A;--dj-cat-doc:#3A5F8F;--dj-cat-pack:#8A5540;--dj-cat-other:#1B2346;--dj-on-cat:#E8ECFF;
--dj-clean-auto:#1C6B47;--dj-clean-ask:#7A5722;--dj-clean-none:#172040;--dj-clean-lock:#0F1630;--dj-hatch:rgba(159,170,222,.20)}
.dj[data-theme="light"]{--dj-cat-sys:#AEB9DA;--dj-cat-app:#C6C2F7;--dj-cat-dev:#DDB8F5;--dj-cat-cache:#E4D9BE;--dj-cat-media:#F0C4E4;--dj-cat-doc:#BFD8F3;--dj-cat-pack:#EACBBC;--dj-cat-other:#E7EBF8;--dj-on-cat:#0B1030;
--dj-clean-auto:#BFE8D2;--dj-clean-ask:#F6DDB4;--dj-clean-none:#E7EBF8;--dj-clean-lock:#F5F7FD;--dj-hatch:rgba(78,86,122,.22)}
.dj-tm{position:relative;overflow:hidden;background:var(--color-panel-2)}
.dj-tm-b{position:absolute;overflow:hidden}
.dj-tm-g{background:var(--color-panel)}
.dj-tm-h{position:absolute;left:0;top:0;right:0;height:16px;padding:0 5px;display:flex;gap:8px;align-items:center;font:11px/16px var(--font-code);white-space:nowrap}
.dj-tm-h b{font-weight:400;color:var(--color-text);overflow:hidden;text-overflow:ellipsis}
.dj-tm-h i{font-style:normal;margin-left:auto;color:var(--color-text-3)}
.dj-tm-l{position:absolute;left:5px;top:3px;right:4px;font:11px/14px var(--font-code);color:var(--dj-on-cat);white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.dj-tm-l i{display:block;font-style:normal;opacity:.78}
.dj-tm--cat .dj-tm-leaf.dj-c-sys{background:var(--dj-cat-sys)}.dj-tm--cat .dj-tm-leaf.dj-c-app{background:var(--dj-cat-app)}.dj-tm--cat .dj-tm-leaf.dj-c-dev{background:var(--dj-cat-dev)}.dj-tm--cat .dj-tm-leaf.dj-c-cache{background:var(--dj-cat-cache)}
.dj-tm--cat .dj-tm-leaf.dj-c-media{background:var(--dj-cat-media)}.dj-tm--cat .dj-tm-leaf.dj-c-doc{background:var(--dj-cat-doc)}.dj-tm--cat .dj-tm-leaf.dj-c-pack{background:var(--dj-cat-pack)}.dj-tm--cat .dj-tm-leaf.dj-c-other{background:var(--dj-cat-other)}
.dj-tm--clean .dj-tm-leaf{background:var(--dj-clean-none)}
.dj-tm--clean .dj-tm-leaf.dj-k-auto{background:var(--dj-clean-auto)}.dj-tm--clean .dj-tm-leaf.dj-k-ask{background:var(--dj-clean-ask)}
.dj-tm--clean .dj-tm-leaf.dj-k-lock{background:repeating-linear-gradient(135deg,var(--dj-hatch) 0 1px,transparent 1px 4px),var(--dj-clean-lock)}
.dj-tm--clean .dj-tm-l{color:var(--color-text)}
.dj{--dj-led-sys:#8799F5;--dj-led-app:#A198FF;--dj-led-dev:#C08CFF;--dj-led-cache:#C9A86A;--dj-led-media:#E87CCB;--dj-led-doc:#6FB2F0;--dj-led-pack:#E8906E;--dj-led-other:#8E9BD0}
.dj[data-theme="light"]{--dj-led-sys:#3A4AA8;--dj-led-app:#5548D0;--dj-led-dev:#8A45D8;--dj-led-cache:#8A6A1E;--dj-led-media:#B8389A;--dj-led-doc:#2B6FB8;--dj-led-pack:#B0502A;--dj-led-other:#8C95B8}
.dj-tm--dots{background:var(--color-page)}
.dj-tm--dots .dj-tm-g{background:transparent}
.dj-tm--dots .dj-tm-leaf{background:radial-gradient(circle at 2px 2px,var(--led) 1.15px,transparent 1.6px) 0 0/4px 4px,var(--color-panel-2)}
.dj-tm--dots .dj-c-sys{--led:var(--dj-led-sys)}.dj-tm--dots .dj-c-app{--led:var(--dj-led-app)}.dj-tm--dots .dj-c-dev{--led:var(--dj-led-dev)}.dj-tm--dots .dj-c-cache{--led:var(--dj-led-cache)}
.dj-tm--dots .dj-c-media{--led:var(--dj-led-media)}.dj-tm--dots .dj-c-doc{--led:var(--dj-led-doc)}.dj-tm--dots .dj-c-pack{--led:var(--dj-led-pack)}.dj-tm--dots .dj-c-other{--led:var(--dj-led-other)}
.dj-tm--dots .dj-tm-l{left:4px;top:4px;right:auto;max-width:calc(100% - 8px);padding:0 4px;background:var(--color-panel);color:var(--color-text)}
.dj-tm--dots .dj-tm-h{background:var(--color-panel)}
.dj-tm .is-sel{outline:2px solid var(--color-cyan-block);outline-offset:-2px;box-shadow:var(--shadow-glow-block);z-index:2}
.dj-sw{display:inline-block;width:10px;height:10px;flex:none}
`;

/**
 * Treemap markup in one of the looks.
 * @param {object} node
 * @param {number} w
 * @param {number} h
 * @param {object} [o]
 * @param {'cat'|'clean'|'dots'} [o.look='cat']  colour by file category, by what can be cleaned, or category as LED dots
 * @param {string[]} [o.selected]         paths drawn selected
 * @param {number} [o.maxDepth] [o.gap] [o.grid] [o.head] [o.pad]  see treemap()
 * @param {string} [o.extraClass]
 */
export function tm(node, w, h, o = {}) {
  const { look = 'cat', selected = [], extraClass = '', ...rest } = o;
  const inner = treemap(node, w, h, {
    ...rest,
    cls: (n, box, depth) => `${n.children || n.grains ? '' : 'dj-tm-leaf '}dj-c-${n.cat}${n.clean ? ' dj-k-' + n.clean : ''}${selected.includes(n.path) ? ' is-sel' : ''}${(n.grains && (box.w < 14 || box.h < 14)) || (n.children && (box.w < 14 || box.h < 14)) ? ' dj-tm-leaf' : ''}`,
    label: (n, box, framed, hasHead) => {
      if (n.anon) return '';
      if (framed) return hasHead ? `<div class="dj-tm-h"><b>${esc(n.name)}</b><i>${size(n.size)}</i></div>` : '';
      if (box.w < 58 || box.h < 20) return '';
      return `<div class="dj-tm-l">${esc(n.name)}${box.h >= 36 ? `<i>${size(n.size)}</i>` : ''}</div>`;
    },
  });
  return `<div class="dj-tm dj-tm--${look} ${extraClass}" style="width:${w}px;height:${h}px">${inner}</div>`;
}

/** Rows of the file tree for a board to render its own way: [{ name, path, depth, open, hasKids, kind, size, pct, files, modified, cat, clean, share }]. */
export function treeRows(expanded = []) {
  return flatRows(expanded).map(({ node: n, depth, open, hasKids }) => ({
    name: n.name, path: n.path, depth, open, hasKids, kind: n.kind, size: size(n.size), pct: pct(n.size), files: count(n.files), modified: n.modified, cat: n.cat, clean: n.clean, share: n.size / USED,
  }));
}
