// APCA contrast of DevJanitor's own colour pairs (Peck's own 36 pairs are checked in visual-atelier).
//   node design/tools/apca.mjs        prints Lc per pair; exits 1 if a pair is under its gate
// Gates follow Peck: names/body ≥ 90 is for the page text; labels on coloured blocks are "text on a block" ≥ 60,
// LED dots are graphics ≥ 45 against the map ground.
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { createRequire } from 'node:module';
const require = createRequire(import.meta.url);
const { APCAcontrast, sRGBtoY } = require('apca-w3');

const HERE = dirname(fileURLToPath(import.meta.url));
const src = readFileSync(join(HERE, '..', 'src', 'lib', 'dj.mjs'), 'utf8');
const peck = readFileSync(join(HERE, '..', '..', 'src', 'vendor', 'peck', 'tokens.css'), 'utf8');
const vars = (css, light) => {
  const out = {};
  // dark = the base rules (":root, [data-theme=dark] {", ".dj{"); light = the [data-theme="light"] overrides
  const re = light ? /\[data-theme="light"\]\s*\{([^}]*)\}/g : /(?:^|\n|\})\s*(?::root(?:,\s*\[data-theme="dark"\])?|\.dj)\s*\{([^}]*)\}/g;
  for (const m of css.matchAll(re)) for (const d of m[1].matchAll(/(--[\w-]+)\s*:\s*(#[0-9a-fA-F]{6})\b/g)) out[d[1]] = d[2];
  return out;
};
const rgb = (hex) => [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16));
const lc = (fg, bg) => Math.abs(APCAcontrast(sRGBtoY(rgb(fg)), sRGBtoY(rgb(bg))));

let bad = 0;
for (const theme of ['dark', 'light']) {
  const v = { ...vars(peck, false), ...vars(src, false), ...(theme === 'light' ? { ...vars(peck, true), ...vars(src, true) } : {}) };
  const pairs = [];
  for (const c of ['sys', 'app', 'dev', 'cache', 'media', 'doc', 'pack', 'other']) {
    pairs.push([`label on cat-${c}`, v['--dj-on-cat'], v[`--dj-cat-${c}`], 60]);
    pairs.push([`led-${c} on page`, v[`--dj-led-${c}`], v['--color-page'], 45]);
  }
  for (const k of ['auto', 'ask', 'none', 'lock']) pairs.push([`text on clean-${k}`, v['--color-text'], v[`--dj-clean-${k}`], 60]);
  console.log(`\n${theme}`);
  for (const [name, fg, bg, gate] of pairs) {
    if (!fg || !bg) { console.log(`  ??   ${name}: missing ${fg ? 'bg' : 'fg'}`); bad++; continue; }
    const L = lc(fg, bg);
    if (L < gate) bad++;
    console.log(`  ${L < gate ? 'LOW ' : 'ok  '} ${name.padEnd(22)} ${fg} on ${bg}  Lc ${L.toFixed(0)} (≥ ${gate})`);
  }
}
process.exit(bad ? 1 : 0);
