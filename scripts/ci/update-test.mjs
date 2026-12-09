// CI (Windows): an installed old build updates itself to the new one through the real UI.
//
//   node scripts/ci/update-test.mjs --old <old-setup.exe> --new <new-setup.exe> --new-version 1.0.0 [--summary <file>]
//
// The old build was made with scripts/ci/update-old.json-style overrides (see .github/workflows/ci.yml): endpoint
// http://127.0.0.1:8765/latest.json, the throwaway public key the new installer is signed with (<new>.sig), and
// dangerousInsecureTransportProtocol. Steps:
//   1. serve latest.json + the new installer on 127.0.0.1:8765
//   2. install the old build silently (NSIS /S, current user) and start it with WebView2's remote debugging on
//   3. over CDP: wait for the top bar's UPDATE mark (the app checked and downloaded by itself), click it, click INSTALL
//   4. the old app exits, the installer runs (/P /UPDATE /R), the registry's DisplayVersion becomes the new version,
//      the new app is running again; over CDP (when it inherited the debugging port) app_info says the new version
// No test hook in the app: this is the path the owner clicks.
import { execFileSync, spawn } from 'node:child_process';
import { appendFileSync, readFileSync, statSync } from 'node:fs';
import { createServer } from 'node:http';
import { basename } from 'node:path';
import { latestJson } from './latest-json.mjs';

const PORT = 8765;
const CDP_PORT = 9222;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const t0 = Date.now();
const log = (...a) => console.log(`[${((Date.now() - t0) / 1000).toFixed(1).padStart(6)}s]`, ...a);

function args(argv) {
  const out = {};
  for (let i = 0; i < argv.length; i += 2) out[argv[i].replace(/^--/, '')] = argv[i + 1];
  for (const k of ['old', 'new', 'new-version']) if (!out[k]) throw new Error(`--${k} is required`);
  return out;
}
const a = args(process.argv.slice(2));

async function until(what, ms, fn, every = 1000) {
  const end = Date.now() + ms;
  let last;
  for (;;) {
    try {
      const v = await fn();
      if (v) return v;
    } catch (e) {
      if (e.fatal) throw e;
      last = e;
    }
    if (Date.now() > end) throw new Error(`timed out after ${ms / 1000}s waiting for ${what}${last ? ` (last error: ${last.message})` : ''}`);
    await sleep(every);
  }
}

const ps = (script) => execFileSync('powershell', ['-NoProfile', '-NonInteractive', '-Command', script], { encoding: 'utf8' }).trim();

/** The installed DevJanitor from the per-user uninstall key: { version, dir } or null. */
function installed() {
  const out = ps(`Get-ChildItem HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall | ForEach-Object { Get-ItemProperty $_.PSPath } | Where-Object { $_.DisplayName -eq 'DevJanitor' } | Select-Object -First 1 DisplayVersion, InstallLocation | ConvertTo-Json -Compress`);
  if (!out) return null;
  const j = JSON.parse(out);
  return { version: j.DisplayVersion, dir: String(j.InstallLocation ?? '').replace(/^"|"$/g, '') };
}

function mainExe(dir) {
  const out = ps(`Get-ChildItem -LiteralPath '${dir}' -Filter *.exe | Where-Object { $_.Name -notmatch '^uninstall' } | Select-Object -ExpandProperty FullName`);
  const exes = out.split(/\r?\n/).filter(Boolean);
  if (exes.length !== 1) throw new Error(`expected one app exe in ${dir}, found: ${exes.join(', ') || 'none'}`);
  return exes[0];
}

const running = (exe) => ps(`@(Get-Process | Where-Object { $_.Path -eq '${exe}' }).Count`) !== '0';

/** What runs and listens, for a failed CDP connection. */
function diagnose() {
  try {
    log(ps(`Get-CimInstance Win32_Process | Where-Object { $_.Name -in 'devjanitor.exe','msedgewebview2.exe' } | ForEach-Object { "$($_.ProcessId) $($_.Name) $($_.SessionId) " + "$($_.CommandLine)".Substring(0, [Math]::Min(300, "$($_.CommandLine)".Length)) } | Out-String -Width 400`));
    log(ps(`Get-NetTCPConnection -State Listen | Where-Object { $_.LocalPort -ge 1024 } | ForEach-Object { "$($_.LocalAddress):$($_.LocalPort) $((Get-Process -Id $_.OwningProcess -ErrorAction SilentlyContinue).Name)" } | Out-String -Width 200; exit 0`));
  } catch (e) {
    log('diagnose failed', e.message);
  }
}

// ---------------------------------------------------------------- CDP (Node 22's global WebSocket)

async function cdpPage() {
  const list = await (await fetch(`http://127.0.0.1:${CDP_PORT}/json/list`)).json();
  return list.find((t) => t.type === 'page' && /tauri\.localhost|localhost/.test(t.url)) ?? null;
}

async function cdpConnect(target) {
  const ws = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((res, rej) => { ws.onopen = res; ws.onerror = () => rej(new Error('CDP socket error')); });
  let id = 0;
  const waiting = new Map();
  ws.onmessage = (m) => {
    const msg = JSON.parse(m.data);
    if (msg.id && waiting.has(msg.id)) { waiting.get(msg.id)(msg); waiting.delete(msg.id); }
  };
  const call = (method, params) => new Promise((res) => { id += 1; waiting.set(id, res); ws.send(JSON.stringify({ id, method, params })); });
  /** Evaluates an expression in the page (promises awaited); returns its JSON value or throws the page's error. */
  const evaluate = async (expression) => {
    const r = await call('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true });
    if (r.result?.exceptionDetails) throw new Error(r.result.exceptionDetails.exception?.description ?? 'page error');
    return r.result?.result?.value;
  };
  return { evaluate, close: () => ws.close() };
}

const invoke = (cmd) => `window.__TAURI_INTERNALS__.invoke(${JSON.stringify(cmd)})`;

// ---------------------------------------------------------------- the test

const summary = [];
const note = (line) => { summary.push(line); log(line); };

const newName = basename(a.new);
const manifest = latestJson({
  version: a['new-version'],
  signature: readFileSync(`${a.new}.sig`, 'utf8'),
  url: `http://127.0.0.1:${PORT}/${encodeURIComponent(newName)}`,
  notes: 'CI update test',
});
const hits = [];
const server = createServer((req, res) => {
  hits.push(req.url);
  log('http', req.method, req.url);
  if (req.url === '/latest.json') {
    res.writeHead(200, { 'content-type': 'application/json' });
    res.end(JSON.stringify(manifest));
  } else if (req.url === `/${encodeURIComponent(newName)}`) {
    res.writeHead(200, { 'content-type': 'application/octet-stream', 'content-length': statSync(a.new).size });
    res.end(readFileSync(a.new));
  } else {
    res.writeHead(404).end();
  }
});
await new Promise((r) => server.listen(PORT, '127.0.0.1', r));

let ok = false;
let exe = null;
try {
  log('installing the old build', a.old);
  execFileSync(a.old, ['/S'], { stdio: 'inherit' });
  const before = await until('the old build in the registry', 60_000, () => installed());
  exe = mainExe(before.dir);
  note(`old build installed: ${before.version} at ${exe}`);
  if (before.version === a['new-version']) throw new Error('the old build already has the new version');
  // The installer starts the app when it is done; that instance owns WebView2's user data folder, and a second one
  // with the debugging port would join its browser process (and its flags). Stop it first.
  await sleep(3000);
  ps(`Get-Process | Where-Object { $_.Path -eq '${exe}' } | Stop-Process -Force -ErrorAction SilentlyContinue; exit 0`);
  await until('the installer-started app to exit', 30_000, () => !running(exe));
  // WebView2's own processes follow their host; the runner runs no other WebView2 app, so make sure.
  ps(`Stop-Process -Name msedgewebview2 -Force -ErrorAction SilentlyContinue; exit 0`); // some may already be gone
  await sleep(2000);

  const env = { ...process.env, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${CDP_PORT}` };
  spawn(exe, [], { env, detached: true, stdio: 'ignore' }).unref();
  const page = await until('the app window (CDP)', 90_000, cdpPage).catch((e) => { diagnose(); throw e; });
  const cdp = await cdpConnect(page);
  const info = await until('app_info', 30_000, () => cdp.evaluate(invoke('app_info')));
  note(`old app running: version ${info.version}, mode ${info.mode}`);

  let lastState = '';
  await until('the UPDATE mark (check + background download)', 180_000, async () => {
    const st = await cdp.evaluate(invoke('update_status'));
    const s = JSON.stringify(st.status);
    if (s !== lastState) { log('update_status', s); lastState = s; }
    if (st.status.state === 'error' || st.status.state === 'off') throw Object.assign(new Error(`updater says ${s}`), { fatal: true });
    return cdp.evaluate(`!!document.querySelector('[data-update="mark"]')`);
  });
  note('UPDATE mark shown');
  await cdp.evaluate(`document.querySelector('[data-update="mark"]').click()`);
  await until('INSTALL on SET', 10_000, () => cdp.evaluate(`!!document.querySelector('[data-update="install"]')`), 250);
  note('INSTALL clicked');
  await cdp.evaluate(`document.querySelector('[data-update="install"]').click(); true`).catch(() => {}); // the app may exit mid-call
  cdp.close();

  await until('the old app to exit', 60_000, () => !running(exe));
  note('old app exited');
  const after = await until(`DisplayVersion ${a['new-version']}`, 240_000, () => {
    const i = installed();
    return i && i.version === a['new-version'] ? i : null;
  }, 2000);
  exe = mainExe(after.dir);
  note(`installed version is now ${after.version}`);
  await until('the new app to start again (/R)', 90_000, () => running(exe), 2000);
  note('new app running again');

  // The installer relaunches the app; when the environment came along, the debugging port is there too.
  const again = await until('CDP on the relaunched app', 20_000, cdpPage).catch(() => null);
  if (again) {
    const c2 = await cdpConnect(again);
    const v = await until('app_info (new)', 30_000, () => c2.evaluate(invoke('app_info')));
    c2.close();
    if (v.version !== a['new-version']) throw new Error(`relaunched app reports ${v.version}`);
    note(`relaunched app reports version ${v.version}`);
  } else {
    note('relaunched app has no debugging port (started without our environment); checked by registry and process only');
  }
  if (!hits.includes('/latest.json') || !hits.some((h) => h.endsWith('.exe'))) throw new Error(`server hits: ${hits.join(', ')}`);
  ok = true;
} catch (e) {
  note(`FAILED: ${e.message}`);
} finally {
  if (exe) try { ps(`Get-Process | Where-Object { $_.Path -eq '${exe}' } | Stop-Process -Force`); } catch { /* gone */ }
  server.close();
  if (a.summary) {
    appendFileSync(a.summary, `### Update test (old → ${a['new-version']}): ${ok ? 'passed' : 'FAILED'}\n\n${summary.map((s) => `- ${s}`).join('\n')}\n\n`);
  }
}
process.exit(ok ? 0 : 1);
