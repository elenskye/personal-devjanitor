// Screenshots of the built app in ?mock, every page × dark/light, to compare with design/.shots/.
//   pnpm build && pnpm shot [page …] [--size 1440x900] [--out .shots/app] [--states done,drill]
// DISK is shot once per mock state (src/api/mock/backend.ts: first scan done error slow drill search disk-clean) → disk-<state>-<theme>.png;
// CLEAN once per view (one done nvidia dupes big packs sys: R1-Clean, -Done, the shader cache note, -Lists) → clean-<view>-<theme>.png;
// ENV once per view (done more none ask: R1-Env, -More, -None, R1-Env-Ask) → env-<view>-<theme>.png;
// AGENT once per view (conv cards nokey error: R1-Agent, -Cards, -NoKey, the failed turn) → agent-<view>-<theme>.png;
// SET twice (the page with its AGENT block, and the SKILL editor R1-Set-Skill) → set-<view>-<theme>.png.
// Serves dist/ itself (builds nothing), drives the globally installed Playwright (Chromium, deviceScaleFactor 1).
// The theme comes from the emulated system colour scheme (settings.theme is 'system' in a fresh mock).
// Fails (exit 1) on console errors, page errors or failed requests.
import { mkdirSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { launch, ROOT, serve } from './browser.mjs';

const PAGES = ['disk', 'clean', 'env', 'agent', 'set'];
const THEMES = ['dark', 'light'];
const STATES = ['first', 'scan', 'done', 'error', 'slow', 'drill', 'search', 'disk-clean'];
/** What must be on screen before a DISK state is shot. */
const READY = {
  first: '.dj-first-drv',
  scan: '.dj-scan .pk-state',
  error: '.dj-scan--err .dj-scan-log',
  slow: '.dj-scan--slow .dj-scan-denied .pk-row',
  done: '.dj-trow.is-on',
  drill: '.dj-crumb .is-here',
  search: '.dj-hit.is-on',
  'disk-clean': '.dj-legend--clean',
};
const DRAWN = new Set(['done', 'drill', 'search', 'error', 'disk-clean']); // states with a map: wait for the canvas paint
/** CLEAN's views: the mock state, the hash and what must be on screen. */
const CLEAN = {
  one: { state: 'done', hash: 'clean', ready: '.dj-cl-band .dj-cl-b.is-on' },
  done: { state: 'clean-done', hash: 'clean', ready: '.dj-cl-res .dj-cl-skip' },
  nvidia: { state: 'clean-nvidia', hash: 'clean', ready: '.dj-cl-note' },
  dupes: { state: 'clean-dupes', hash: 'clean/dupes', ready: '.dj-cl-dg .dj-cl-copy' },
  big: { state: 'done', hash: 'clean/big', ready: '.dj-cl-frow' },
  packs: { state: 'done', hash: 'clean/packs', ready: '.dj-cl-frow' },
  sys: { state: 'done', hash: 'clean/sys', ready: '.dj-cl-srow' },
};
/** ENV's views: done = R1-Env (Node 18 selected), more = R1-Env-More (scrolled, Ollama's models selected), none = R1-Env-None (C: not scanned). */
const ENV = {
  done: { url: '?mock&sel=v18.20.8#/env', ready: '.dj-env-v.is-on' },
  more: { url: '?mock&sel=.ollama%5Cmodels#/env', ready: '.dj-env-c.is-on', scroll: 420 },
  none: { url: '?mock&state=first#/env', ready: '.dj-env-hint' },
  ask: {
    url: '?mock&sel=.wdm#/env', ready: '.dj-ap .dj-ag-answer',
    act: async (page) => { await page.waitForSelector('.dj-env-u.is-on'); await page.click('button[aria-label="ASK .wdm"]'); await page.waitForSelector('.dj-ap [data-turn="done"]'); },
  },
};
/** AGENT's views: the mock switch (src/api/mock/agent.ts) and what must be on screen; `act` drives the page first. */
const AGENT = {
  conv: { url: '?mock&agent=done#/agent', ready: '.dj-ag-turn .dj-ag-big' },
  cards: { url: '?mock&agent=cards#/agent', ready: '.dj-ag-cardwrap .pk-ask' },
  nokey: { url: '?mock&agent=nokey#/agent', ready: '.dj-ak-card' },
  error: {
    url: '?mock&agent=error#/agent', ready: '.dj-ag-fail .pk-btn--danger',
    act: async (page) => { await page.fill('.dj-strip input', 'Docker 的虚拟磁盘能压缩吗'); await page.press('.dj-strip input', 'Enter'); },
  },
};
const SET = {
  main: { url: '?mock&state=done#/set', ready: '.dj-set-names' },
  skill: {
    url: '?mock&state=done#/set', ready: '.dj-sk-ta',
    act: async (page) => {
      await page.waitForSelector('.dj-set-names');
      await page.click('button:has-text("EDIT")');
      await page.waitForSelector('.dj-sk-ta');
      const t = await page.inputValue('.dj-sk-ta');
      await page.fill('.dj-sk-ta', t.replace('先问我还要不要', '问我还要不要').replace('中文，短句。', '中文，短句。\n先给结论，再给依据'));
    },
  },
};

const args = process.argv.slice(2);
const flag = (n, d) => { const i = args.indexOf(n); return i < 0 ? d : args.splice(i, 2)[1]; };
const [W, H] = flag('--size', '1440x900').split('x').map(Number);
const OUT = resolve(ROOT, flag('--out', join('.shots', 'app')));
const states = flag('--states', STATES.join(',')).split(',');
const pages = args.length ? args : PAGES;
for (const p of pages) if (!PAGES.includes(p)) { console.error(`unknown page: ${p} (one of ${PAGES.join(', ')})`); process.exit(2); }
for (const s of states) if (!STATES.includes(s)) { console.error(`unknown state: ${s} (one of ${STATES.join(', ')})`); process.exit(2); }

const { base, close } = await serve();
const chromium = await launch();
mkdirSync(OUT, { recursive: true });
const browser = await chromium.launch();
let failed = 0;
const shots = pages.flatMap((p) => p === 'disk' ? states.map((s) => ({ p, s, name: `disk-${s}`, url: `?mock&state=${s}#/disk`, ready: READY[s], drawn: DRAWN.has(s) }))
  : p === 'clean' ? Object.entries(CLEAN).map(([v, c]) => ({ p, s: v, name: `clean-${v}`, url: `?mock&state=${c.state}#/${c.hash}`, ready: c.ready, drawn: false }))
  : p === 'env' ? Object.entries(ENV).map(([v, c]) => ({ p, s: v, name: `env-${v}`, url: c.url, ready: c.ready, drawn: false, scroll: c.scroll, act: c.act }))
  : p === 'agent' ? Object.entries(AGENT).map(([v, c]) => ({ p, s: v, name: `agent-${v}`, url: c.url, ready: c.ready, drawn: false, act: c.act }))
  : p === 'set' ? Object.entries(SET).map(([v, c]) => ({ p, s: v, name: `set-${v}`, url: c.url, ready: c.ready, drawn: false, act: c.act }))
  : [{ p, s: null, name: p, url: `?mock#/${p}`, ready: null, drawn: false }]);
try {
  for (const theme of THEMES) {
    const ctx = await browser.newContext({ viewport: { width: W, height: H }, deviceScaleFactor: 1, colorScheme: theme, reducedMotion: 'reduce' });
    for (const { p, name, url, ready, drawn, scroll, act } of shots) {
      const page = await ctx.newPage();
      const errors = [];
      page.on('console', (m) => { if (m.type() === 'error') errors.push(`console: ${m.text()}`); });
      page.on('pageerror', (e) => errors.push(`pageerror: ${e.message}`));
      page.on('requestfailed', (r) => errors.push(`request failed: ${r.url()} ${r.failure()?.errorText ?? ''}`));
      await page.goto(`${base}/${url}`, { waitUntil: 'networkidle' });
      await page.waitForSelector(`.dj[data-theme="${theme}"] [role="tab"][aria-selected="true"]#dj-tab-${p}`);
      if (act) await act(page);
      if (ready) await page.waitForSelector(ready, { timeout: 20_000 });
      if (drawn) await page.waitForFunction(() => performance.getEntriesByName('dj-map-draw').length > 0, null, { timeout: 20_000 });
      if (scroll) await page.evaluate((y) => { document.querySelector('.dj-env-scroll').scrollTop = y; }, scroll);
      await page.evaluate(() => document.fonts.ready);
      await page.waitForTimeout(150);
      const file = join(OUT, `${name}-${theme}${W === 1440 && H === 900 ? '' : `-${W}x${H}`}.png`);
      await page.screenshot({ path: file });
      if (errors.length) { failed++; console.error(`✗ ${name} ${theme}\n  ${errors.join('\n  ')}`); }
      else console.log(`✓ ${file.startsWith(ROOT) ? file.slice(ROOT.length + 1) : file}`);
      await page.close();
    }
    await ctx.close();
  }
} finally {
  await browser.close();
  close();
}
process.exit(failed ? 1 : 0);
