// Screenshots of the built app in ?mock, every page × dark/light, to compare with design/.shots/.
//   pnpm build && pnpm shot [page …] [--size 1440x900] [--out .shots/app]
// Serves dist/ itself (builds nothing), drives the globally installed Playwright (Chromium, deviceScaleFactor 1).
// The theme comes from the emulated system colour scheme (settings.theme is 'system' in a fresh mock).
// Fails (exit 1) on console errors, page errors or failed requests.
import http from 'node:http';
import { createRequire } from 'node:module';
import { existsSync, mkdirSync, readFileSync, statSync } from 'node:fs';
import { dirname, extname, join, normalize } from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..');
const DIST = join(ROOT, 'dist');
const PAGES = ['disk', 'clean', 'env', 'agent', 'set'];
const THEMES = ['dark', 'light'];

const args = process.argv.slice(2);
const flag = (n, d) => { const i = args.indexOf(n); return i < 0 ? d : args.splice(i, 2)[1]; };
const [W, H] = flag('--size', '1440x900').split('x').map(Number);
const OUT = join(ROOT, flag('--out', join('.shots', 'app')));
const pages = args.length ? args : PAGES;
for (const p of pages) if (!PAGES.includes(p)) { console.error(`unknown page: ${p} (one of ${PAGES.join(', ')})`); process.exit(2); }
if (!existsSync(join(DIST, 'index.html'))) { console.error('dist/ is missing: run `pnpm build` first'); process.exit(2); }

const require = createRequire(import.meta.url);
let chromium;
try { ({ chromium } = require('playwright')); } catch {
  // createRequire resolves from this file; fall back to the global install (npm root -g).
  const { execSync } = await import('node:child_process');
  ({ chromium } = createRequire(join(execSync('npm root -g').toString().trim(), 'noop.js'))('playwright'));
}

const TYPES = { '.html': 'text/html; charset=utf-8', '.css': 'text/css', '.js': 'text/javascript', '.woff2': 'font/woff2', '.svg': 'image/svg+xml', '.png': 'image/png', '.ico': 'image/x-icon', '.json': 'application/json' };
const server = http.createServer((req, res) => {
  const url = decodeURIComponent(new URL(req.url, 'http://x').pathname);
  let file = normalize(join(DIST, url));
  if (!file.startsWith(DIST) || !existsSync(file) || statSync(file).isDirectory()) file = join(DIST, 'index.html');
  res.writeHead(200, { 'content-type': TYPES[extname(file)] ?? 'application/octet-stream' });
  res.end(readFileSync(file));
});
await new Promise((r) => server.listen(0, '127.0.0.1', r));
const base = `http://127.0.0.1:${server.address().port}`;

mkdirSync(OUT, { recursive: true });
const browser = await chromium.launch();
let failed = 0;
try {
  for (const theme of THEMES) {
    const ctx = await browser.newContext({ viewport: { width: W, height: H }, deviceScaleFactor: 1, colorScheme: theme, reducedMotion: 'reduce' });
    for (const p of pages) {
      const page = await ctx.newPage();
      const errors = [];
      page.on('console', (m) => { if (m.type() === 'error') errors.push(`console: ${m.text()}`); });
      page.on('pageerror', (e) => errors.push(`pageerror: ${e.message}`));
      page.on('requestfailed', (r) => errors.push(`request failed: ${r.url()} ${r.failure()?.errorText ?? ''}`));
      await page.goto(`${base}/?mock#/${p}`, { waitUntil: 'networkidle' });
      await page.waitForSelector(`.dj[data-theme="${theme}"] [role="tab"][aria-selected="true"]#dj-tab-${p}`);
      if (p === 'disk') await page.waitForSelector('.dj-first-drv');
      await page.evaluate(() => document.fonts.ready);
      const file = join(OUT, `${p}-${theme}${W === 1440 && H === 900 ? '' : `-${W}x${H}`}.png`);
      await page.screenshot({ path: file });
      if (errors.length) { failed++; console.error(`✗ ${p} ${theme}\n  ${errors.join('\n  ')}`); }
      else console.log(`✓ ${file.slice(ROOT.length + 1)}`);
      await page.close();
    }
    await ctx.close();
  }
} finally {
  await browser.close();
  server.close();
}
process.exit(failed ? 1 : 0);
