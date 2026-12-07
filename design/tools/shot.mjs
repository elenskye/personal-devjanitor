// Local look at the boards: serves design/project the way the cloud canvas does and screenshots each board.
//   node design/tools/shot.mjs [board.dc.html …] [--light] [--scale 2] [--out dir]
// Needs: `npm install` in design/tools (React, Babel, the two Google fonts), Playwright with Chromium, and the canvas
// runtime (not ours, not committed): DC_RUNTIME=<path to dc-runtime.js>, e.g. visual-atelier/bench/vendor/claude-design/dc-runtime.js
import http from 'node:http';
import { readFileSync, existsSync, mkdirSync, readdirSync } from 'node:fs';
import { dirname, join, extname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { createRequire } from 'node:module';

const HERE = dirname(fileURLToPath(import.meta.url));
const REPO = join(HERE, '..', '..');
const PROJECT = join(HERE, '..', 'project');
const require = createRequire(import.meta.url);
const { chromium } = require('playwright');

const args = process.argv.slice(2);
const flag = (n) => { const i = args.indexOf(n); return i < 0 ? null : args.splice(i, 2)[1]; };
const light = args.includes('--light') && args.splice(args.indexOf('--light'), 1);
const scale = Number(flag('--scale') ?? 1);
const out = flag('--out') ?? join(HERE, '..', '.shots');
const RUNTIME = process.env.DC_RUNTIME ?? join(REPO, '..', 'elenskye', 'visual-atelier', 'bench', 'vendor', 'claude-design', 'dc-runtime.js');
if (!existsSync(RUNTIME)) { console.error(`canvas runtime not found: ${RUNTIME} (set DC_RUNTIME)`); process.exit(1); }

const cloud = JSON.parse(readFileSync(join(HERE, '..', 'cloud.json'), 'utf8'));
const index = existsSync(join(PROJECT, 'canvas.json')) ? JSON.parse(readFileSync(join(PROJECT, 'canvas.json'), 'utf8')) : { boards: {} };
const TYPES = { '.html': 'text/html; charset=utf-8', '.css': 'text/css', '.js': 'text/javascript', '.json': 'application/json', '.woff2': 'font/woff2', '.svg': 'image/svg+xml', '.png': 'image/png' };
const NM = join(HERE, 'node_modules');
const CDN = {
  'react@18.3.1/umd/react.production.min.js': join(NM, 'react/umd/react.production.min.js'),
  'react-dom@18.3.1/umd/react-dom.production.min.js': join(NM, 'react-dom/umd/react-dom.production.min.js'),
  '@babel/standalone@7.29.0/babel.min.js': join(NM, '@babel/standalone/babel.min.js'),
};
const GFONTS = `@font-face{font-family:"Doto";font-weight:900;src:url("http://127.0.0.1:PORT/__font/doto/files/doto-latin-900-normal.woff2") format("woff2")}
@font-face{font-family:"IBM Plex Sans";font-weight:400;src:url("http://127.0.0.1:PORT/__font/ibm-plex-sans/files/ibm-plex-sans-latin-400-normal.woff2") format("woff2")}
@font-face{font-family:"IBM Plex Sans";font-weight:600;src:url("http://127.0.0.1:PORT/__font/ibm-plex-sans/files/ibm-plex-sans-latin-600-normal.woff2") format("woff2")}`;

const server = http.createServer((req, res) => {
  const url = decodeURIComponent(req.url.split('?')[0]);
  let file;
  if (url === '/support.js') file = RUNTIME;
  else if (url.startsWith('/ds/peck/')) file = join(REPO, 'src/vendor/peck', url.slice('/ds/peck/'.length));
  else if (url.startsWith('/_blob/')) file = cloud.blobs[url.slice(7)] && join(REPO, cloud.blobs[url.slice(7)]);
  else if (url.startsWith('/__font/')) file = join(NM, '@fontsource', url.slice(8));
  else file = join(PROJECT, url);
  if (!file || !existsSync(file)) { res.writeHead(404); res.end('not found'); return; }
  res.writeHead(200, { 'content-type': TYPES[extname(file)] ?? 'application/octet-stream', 'access-control-allow-origin': '*' });
  res.end(readFileSync(file));
});
await new Promise((r) => server.listen(0, '127.0.0.1', r));
const port = server.address().port;

const boards = args.length ? args : readdirSync(PROJECT).filter((f) => f.endsWith('.dc.html'));
mkdirSync(out, { recursive: true });
const browser = await chromium.launch();
let failed = 0;
for (const file of boards) {
  // frame size: the board's own $preview (canvas.json may not list a board that is still being drawn)
  const pv = /"\$preview":\{"width":(\d+),"height":(\d+)\}/.exec(readFileSync(join(PROJECT, file), 'utf8'));
  const b = pv ? { w: Number(pv[1]), h: Number(pv[2]) } : index.boards[file];
  if (!b) { console.error(`${file}: no $preview and not in canvas.json`); failed++; continue; }
  const page = await browser.newPage({ viewport: { width: b.w, height: b.h }, deviceScaleFactor: scale, reducedMotion: 'reduce' });
  const errors = [];
  page.on('pageerror', (e) => errors.push(String(e)));
  page.on('console', (m) => m.type() === 'error' && errors.push(m.text()));
  await page.route('https://cdn.jsdelivr.net/npm/**', (route) => {
    const f = CDN[route.request().url().split('/npm/')[1]];
    return f ? route.fulfill({ contentType: 'text/javascript', body: readFileSync(f) }) : route.abort();
  });
  await page.route('https://fonts.googleapis.com/**', (route) => route.fulfill({ contentType: 'text/css', body: GFONTS.replaceAll('PORT', port) }));
  await page.route('https://fonts.gstatic.com/**', (route) => route.abort());
  await page.goto(`http://127.0.0.1:${port}/${file}`);
  await page.waitForSelector('.dj', { timeout: 15000 }).catch(() => errors.push('root .dj never rendered'));
  if (light) await page.evaluate(() => document.querySelectorAll('[data-theme]').forEach((e) => e.setAttribute('data-theme', 'light')));
  await page.evaluate(() => document.fonts.ready);
  await page.waitForTimeout(300);
  // layout checks: content leaving the frame, text clipped by its own box (opt out with data-nolint)
  const issues = await page.evaluate(({ w, h }) => {
    const out = [];
    const root = document.querySelector('.dj');
    if (!root) return out;
    for (const el of root.querySelectorAll('*')) {
      if (el.closest('[data-nolint]') || el.closest('.dj-tm')) continue;
      const r = el.getBoundingClientRect();
      if (!r.width || !r.height) continue;
      const own = [...el.childNodes].some((n) => n.nodeType === 3 && n.textContent.trim());
      if (own && (r.right > w + 1 || r.bottom > h + 1)) out.push(`out of frame: <${el.tagName.toLowerCase()} class="${el.className}"> "${el.textContent.trim().slice(0, 30)}"`);
      if (own && el.scrollWidth > el.clientWidth + 1 && getComputedStyle(el).overflow !== 'visible' && getComputedStyle(el).textOverflow !== 'ellipsis') out.push(`text clipped: <${el.tagName.toLowerCase()} class="${el.className}"> "${el.textContent.trim().slice(0, 30)}"`);
    }
    return out.slice(0, 12);
  }, { w: b.w, h: b.h });
  const name = file.replace(/\.dc\.html$/, '') + (light ? '-light' : '') + '.png';
  await page.screenshot({ path: join(out, name), clip: { x: 0, y: 0, width: b.w, height: b.h } });
  const all = [...errors, ...issues];
  console.log(`${all.length ? 'FAIL' : 'ok  '} ${name}${all.length ? '\n     ' + all.join('\n     ') : ''}`);
  if (all.length) failed++;
  await page.close();
}
await browser.close();
server.close();
process.exit(failed ? 1 : 0);
