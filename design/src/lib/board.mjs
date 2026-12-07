// Shell of one artboard (project/*.dc.html), the Claude Design canvas format.
// A board module only supplies css + body; Peck's stylesheets, fonts and the theme tweak live here.
// Fonts: Fusion Pixel 12 / Departure Mono are canvas uploads (ids in ../../cloud.json), Doto / IBM Plex Sans come from Google Fonts.
// CJK falls back to Microsoft YaHei UI (the app runs on Windows; Peck's own tokens name PingFang first).

export const esc = (s) => String(s).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');
const propsAttr = (props) => JSON.stringify(props).replace(/&/g, '&amp;').replace(/'/g, '&#39;');

const FONTS = `<link rel="preconnect" href="https://fonts.googleapis.com">
<link rel="preconnect" href="https://fonts.gstatic.com" crossorigin="">
<link rel="stylesheet" href="https://fonts.googleapis.com/css2?family=Doto:wght@900&amp;family=IBM+Plex+Sans:wght@400;600&amp;display=swap">`;

const FACE = `@font-face{font-family:"Fusion Pixel 12";src:url("/_blob/78d2bcada02f7cddb8089aaf7449aa53") format("woff2");font-weight:400;font-style:normal;font-display:swap}
@font-face{font-family:"Departure Mono";src:url("/_blob/010d2970b7b94a39456033e0215bd93f") format("woff2");font-weight:400;font-style:normal;font-display:swap}
body{margin:0}
.dj{--font-name:"Fusion Pixel 12","Microsoft YaHei UI","Microsoft YaHei","PingFang SC",sans-serif;--font-body:"IBM Plex Sans","Microsoft YaHei UI","Microsoft YaHei","PingFang SC",sans-serif;--font-code:"Departure Mono","Fusion Pixel 12","Microsoft YaHei UI","PingFang SC",monospace;box-sizing:border-box;position:relative;overflow:hidden}
.dj *,.dj *:before,.dj *:after{box-sizing:border-box}`;

/**
 * @param {object} o
 * @param {string} o.title   <title>, a few words
 * @param {number} o.w       frame width (px)
 * @param {number} o.h       frame height (px)
 * @param {string} [o.css]   board CSS (goes into <helmet><style>), every rule scoped under a board class
 * @param {string} o.body    markup inside the root; the root is <div class="pk pk-dots dj {rootClass}" data-theme=…>
 * @param {string} [o.rootClass]
 * @param {boolean} [o.dots] LED dot holes on the page ground (default true)
 * @param {'深色'|'浅色'} [o.theme] default theme
 * @param {object} [o.props] extra tweaks (data-props entries)
 * @param {string} [o.vals]  extra `key: expr,` lines for renderVals() (may read `this.props`)
 */
export function board({ title, w, h, css = '', body, rootClass = '', dots = true, theme = '深色', props = {}, vals = '' }) {
  const allProps = { theme: { editor: 'enum', options: ['深色', '浅色'], default: theme, section: '看' }, ...props, $preview: { width: w, height: h } };
  return `<!doctype html>
<html lang="zh-CN">
<head>
<meta charset="utf-8">
<title>${esc(title)}</title>
<script src="./support.js"></script>
<link rel="stylesheet" href="ds/peck/tokens.css">
<link rel="stylesheet" href="ds/peck/components/bundle.css">
</head>
<body>
<x-dc>
<helmet>
${FONTS}
<style>
${FACE}
${css.trim()}
</style>
</helmet>
<div class="pk${dots ? ' pk-dots' : ''} dj ${rootClass}" data-theme="{{theme}}" style="width:${w}px;height:${h}px">
${body.trim()}
</div>
</x-dc>
<script type="text/x-dc" data-dc-script data-props='${propsAttr(allProps)}'>
class Component extends DCLogic {
  renderVals() {
    return {
      theme: (this.props.theme ?? '${theme}') === '浅色' ? 'light' : 'dark',
${vals}    };
  }
}
</script>
</body>
</html>
`;
}
