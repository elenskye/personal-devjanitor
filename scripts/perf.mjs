// DISK performance on a big fake drive (?mock&nodes=N, default 1 M), in the built app (Chromium, 1440×900).
//   pnpm build && pnpm perf [--nodes 1000000] [--json out.json]
// Measures (budgets from the Phase 4 brief):
//   first map  — navigation → end of the first dj-map-draw (≤ 1.5 s; the mock's tree build is reported apart: the real
//                backend has its tree in memory after a scan); split into fetch (scan.map) · layout · draw
//   redraw     — layout + draw after a drill and after a window resize (≤ 50 ms)
//   scroll     — the 100 k-file camera-roll folder open in the tree, scrolled for 3 s: frames/s, worst frame,
//                long tasks over 50 ms (≥ 55 fps, none)
//   search     — dj-search for the R1-Disk-Search query and for a name pattern over the whole drive
// Numbers vary with the machine; this box is a CI-class Linux container without a GPU.
import { writeFileSync } from 'node:fs';
import { launch, serve } from './browser.mjs';

const args = process.argv.slice(2);
const flag = (n, d) => { const i = args.indexOf(n); return i < 0 ? d : args[i + 1]; };
const NODES = Number(flag('--nodes', 1_000_000));
const JSON_OUT = flag('--json', null);

const { base, close } = await serve();
const chromium = await launch();
const browser = await chromium.launch();
const out = { nodes: NODES };
try {
  const ctx = await browser.newContext({ viewport: { width: 1440, height: 900 }, colorScheme: 'dark', deviceScaleFactor: 1 });
  const page = await ctx.newPage();
  const errors = [];
  page.on('pageerror', (e) => errors.push(String(e)));
  page.on('console', (m) => { if (m.type() === 'error') errors.push(m.text()); });
  await page.addInitScript(() => {
    window.__long = [];
    new PerformanceObserver((l) => { for (const e of l.getEntries()) window.__long.push({ start: e.startTime, dur: e.duration }); }).observe({ type: 'longtask', buffered: true });
  });

  const measures = (name) => page.evaluate((n) => performance.getEntriesByName(n).map((e) => ({ start: e.startTime, dur: e.duration })), name);
  const count = async (name) => (await measures(name)).length;
  const waitMore = (name, n) => page.waitForFunction(([a, b]) => performance.getEntriesByName(a).length > b, [name, n], { timeout: 60_000 });
  const last = async (name) => (await measures(name)).at(-1);

  // ---- first map
  await page.goto(`${base}/?mock&nodes=${NODES}#disk`);
  await waitMore('dj-map-draw', 0);
  const [fetch] = await measures('dj-map-fetch'), [layout] = await measures('dj-map-layout'), [draw] = await measures('dj-map-draw');
  out.firstMap = {
    totalMs: Math.round(draw.start + draw.dur),
    mockTreeBuildMs: Math.round(fetch.start), // until the map was asked for: page boot + the fake drive's build
    fetchMs: Math.round(fetch.dur), layoutMs: Math.round(layout.dur), drawMs: Math.round(draw.dur),
    uiMs: Math.round(fetch.dur + layout.dur + draw.dur),
  };

  // ---- redraw: drill into Users (tree row → Enter), then back up, then resize
  const redraw = async (act) => {
    const nl = await count('dj-map-layout'), nd = await count('dj-map-draw'), nf = await count('dj-map-fetch');
    await act();
    await waitMore('dj-map-draw', nd);
    const f = (await count('dj-map-fetch')) > nf ? await last('dj-map-fetch') : null;
    const l = (await count('dj-map-layout')) > nl ? await last('dj-map-layout') : null;
    const d = await last('dj-map-draw');
    return { fetchMs: f && Math.round(f.dur), layoutMs: l && Math.round(l.dur), drawMs: Math.round(d.dur), redrawMs: Math.round((l?.dur ?? 0) + d.dur) };
  };
  const row = (name) => page.locator('.dj-trow', { has: page.locator(`.pk-row-name > span:text-is("${name}")`) }).first();
  out.drill = await redraw(async () => { await row('Users').click(); await page.keyboard.press('Enter'); });
  out.up = await redraw(() => page.keyboard.press('Backspace'));
  out.resize = await redraw(() => page.setViewportSize({ width: 1280, height: 800 }));
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.waitForTimeout(300);

  // ---- scroll the camera roll (100 k files at ≥ 150 k nodes)
  for (const n of ['Users', 'me', 'Pictures', 'camera-roll']) {
    const r = row(n);
    await r.waitFor();
    if ((await r.getAttribute('aria-expanded')) === 'false') await r.locator('i').first().click(); // the triangle
    await page.waitForTimeout(n === 'camera-roll' ? 600 : 150);
  }
  out.scroll = await page.evaluate(async () => {
    const el = document.querySelector('.dj-tscroll');
    const longBefore = window.__long.length;
    const frames = [];
    const t0 = performance.now();
    let prev = t0;
    const max = el.scrollHeight - el.clientHeight;
    await new Promise((done) => {
      const step = (t) => {
        frames.push(t - prev); prev = t;
        el.scrollTop = Math.min(max, el.scrollTop + 240); // ~10 rows a frame, like a fast wheel
        if (t - t0 < 3000) requestAnimationFrame(step); else done();
      };
      requestAnimationFrame(step);
    });
    const long = window.__long.slice(longBefore);
    const span = (performance.now() - t0) / 1000;
    const sorted = [...frames].sort((a, b) => a - b);
    return {
      rows: Math.round(el.scrollHeight / 23), scrolledRows: Math.round(el.scrollTop / 23),
      fps: Math.round(frames.length / span), worstFrameMs: Math.round(sorted.at(-1)), p95FrameMs: Math.round(sorted[Math.floor(sorted.length * 0.95)]),
      longTasks: long.length, longestTaskMs: Math.round(Math.max(0, ...long.map((l) => l.dur))),
      blankRows: document.querySelectorAll('.dj-trow.is-wait').length,
    };
  });

  // ---- search (whole drive): the design's query, then a name pattern
  const search = async (text) => {
    const n = await count('dj-search');
    await page.keyboard.press('Control+f');
    const field = page.locator('.dj-q input');
    await field.fill(text);
    await field.press('Enter');
    await waitMore('dj-search', n);
    const m = await last('dj-search');
    await page.waitForTimeout(100);
    const hits = await page.locator('.dj-hits').first().textContent().catch(() => null);
    await page.keyboard.press('Escape');
    return { query: text, ms: Math.round(m.dur), hits: hits?.trim() };
  };
  out.search = [await search('.vhdx .iso >1GB >180d'), await search('IMG_2024*')];

  out.errors = errors;
} finally {
  await browser.close();
  close();
}

const ok = (v, max) => (v <= max ? 'ok' : 'OVER');
const f = out.firstMap;
console.log(`nodes ${out.nodes.toLocaleString('en')}`);
console.log(`first map   ${f.totalMs} ms from navigation (${ok(f.totalMs, 1500)} ≤1500) · mock tree build ${f.mockTreeBuildMs} ms · UI: fetch ${f.fetchMs} + layout ${f.layoutMs} + draw ${f.drawMs} = ${f.uiMs} ms`);
for (const k of ['drill', 'up', 'resize']) {
  const r = out[k];
  console.log(`${k.padEnd(11)} layout ${r.layoutMs ?? '–'} + draw ${r.drawMs} = ${r.redrawMs} ms (${ok(r.redrawMs, 50)} ≤50)${r.fetchMs != null ? ` · fetch ${r.fetchMs} ms` : ''}`);
}
const s = out.scroll;
console.log(`scroll      ${s.rows.toLocaleString('en')} rows · ${s.fps} fps (${s.fps >= 55 ? 'ok' : 'UNDER'} ≥55) · worst frame ${s.worstFrameMs} ms · p95 ${s.p95FrameMs} ms · long tasks ${s.longTasks} (longest ${s.longestTaskMs} ms)`);
for (const q of out.search) console.log(`search      ${JSON.stringify(q.query)} ${q.ms} ms · ${q.hits}`);
if (out.errors.length) console.log(`errors:\n  ${out.errors.join('\n  ')}`);
if (JSON_OUT) writeFileSync(JSON_OUT, JSON.stringify(out, null, 2));
process.exit(out.errors.length ? 1 : 0);
