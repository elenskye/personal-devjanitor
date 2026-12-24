// The mock's CLEAN side on the fake drives: the one-click items and lists of the design boards (design/src/r1/clean.mjs),
// in-use programs, a run that deletes from the tree with progress events, the BIG / INSTALLERS / SYSTEM lists and a
// duplicate search that takes ~2 s. Also says which nodes are cleanable (auto / ask) and private, for the tree's flags.
import type {
  CleanGroup, CleanItem, CleanProgress, CleanReport, CleanRule, DupeCopy, DupeGroup, DupeProgress, DupeResult, Leftover, ListApi, ListResult,
  ListRow, RecycleManyResult, ScanFailure, ScanSummary, Settings, SkipReason, SlimReport, SystemItem,
} from '../types';
import { fail } from '../../lib/errors';
import { DAY, MiB } from '../../lib/size';
import { CLEAN_GROUPS } from '../types';
import type { FakeTree } from './tree';


const r = (id: string, group: CleanGroup, name: string, admin = false): CleanRule => ({ id, group, name, admin });
export const RULES: readonly CleanRule[] = [
  r('node_modules', 'proj', 'node_modules'), r('venv', 'proj', '.venv'), r('pycache', 'proj', '__pycache__'), r('rust-target', 'proj', 'target'),
  r('build-output', 'proj', '构建产物'),
  r('npm', 'dl', 'npm'), r('pnpm', 'dl', 'pnpm'), r('yarn', 'dl', 'Yarn'), r('bun', 'dl', 'Bun'), r('pip', 'dl', 'pip'), r('uv', 'dl', 'uv'),
  r('poetry', 'dl', 'Poetry'), r('conda', 'dl', 'Conda'), r('cargo', 'dl', 'cargo'), r('nuget', 'dl', 'NuGet'), r('gradle', 'dl', 'Gradle'),
  r('maven', 'dl', 'Maven'), r('app-updater', 'dl', 'App 更新下载'), r('go', 'dl', 'Go'), r('playwright', 'dl', 'Playwright'), r('electron', 'dl', 'Electron'),
  r('edge', 'app', 'Edge'), r('chrome', 'app', 'Chrome'), r('firefox', 'app', 'Firefox'), r('vscode', 'app', 'VS Code'), r('cursor', 'app', 'Cursor'),
  r('jetbrains', 'app', 'JetBrains'), r('slack', 'app', 'Slack'), r('discord', 'app', 'Discord'),
  r('squirrel-old', 'app', '旧版本'), r('steam', 'app', 'Steam 网页缓存'), r('overwolf', 'app', 'Overwolf'), r('gpu-nvidia', 'app', 'NVIDIA 着色器缓存'),
  r('gpu-amd', 'app', 'AMD 着色器缓存'), r('gpu-intel', 'app', 'Intel 着色器缓存'), r('d3dscache', 'app', 'DirectX 着色器缓存'),
  r('steam-shaders', 'app', 'Steam 着色器缓存'), r('baidu-update', 'app', '百度网盘更新包'),
  r('dell-snapshots', 'app', 'Dell SupportAssist 快照', true), r('vendor-installers', 'app', '厂商安装包', true), r('overwolf-setup', 'app', 'Overwolf 安装包', true),
  r('user-temp', 'sys', '用户 Temp'), r('crash-dumps', 'sys', '崩溃转储'), r('wer', 'sys', '错误报告'), r('thumbnails', 'sys', '缩略图缓存'), r('recycle-bin', 'sys', '回收站'),
  r('windows-temp', 'sys', '系统 Temp', true), r('windows-update', 'sys', 'Windows 更新缓存', true), r('delivery-optimization', 'sys', '传递优化缓存', true),
  r('system-wer', 'sys', '系统错误报告', true), r('system-logs', 'sys', '系统日志', true), r('system-dumps', 'sys', '系统崩溃转储', true),
  r('installer-orphans', 'sys', '没人用的安装包', true), r('update-leftovers', 'sys', '更新残留', true),
];
/** Checked by default besides the download caches and the idle projects. */
const ON = new Set([
  'squirrel-old', 'steam', 'steam-shaders', 'overwolf', 'baidu-update', 'gpu-nvidia', 'gpu-amd', 'gpu-intel', 'd3dscache', 'user-temp', 'crash-dumps', 'wer',
  'windows-temp', 'windows-update', 'delivery-optimization', 'system-wer', 'system-logs', 'system-dumps', 'installer-orphans', 'update-leftovers',
]);
const RULE = new Map(RULES.map((x) => [x.id, x]));
/** Rust: clean::rules::note. */
const NVIDIA_HUGE = 10 * 1024 ** 3;
const NVIDIA_NOTE = '「着色器缓存大小」多半是无限制，清了还会涨回来。到 NVIDIA 控制面板 → 管理 3D 设置 → 着色器缓存大小，改成 10 GB';

const ME = 'C:\\Users\\me', PJ = `${ME}\\Projects`, LOC = `${ME}\\AppData\\Local`;
interface Spec {
  rule: string; path: string; idle?: number;
  /** In use from the start (sticky) / found in use only when the run reaches it (cleared by one RECHECK). */
  use?: string; late?: string;
  /** Part of it stays: reason, detail and about how many bytes. */
  keep?: { reason: SkipReason; detail: string; bytes: number };
  /** Only these entries of the folder are the item. */
  only?: readonly string[];
}
/** The one-click items: C:'s (design R1-Clean, the same order), then the bins of the other drives. */
const SPECS: readonly Spec[] = [
  { rule: 'rust-target', path: `${PJ}\\notes-sync\\target`, idle: 74 },
  { rule: 'venv', path: `${PJ}\\ml-playground\\.venv`, idle: 41, late: 'python.exe' },
  { rule: 'node_modules', path: `${PJ}\\weather-cli\\node_modules`, idle: 0, use: 'node.exe' },
  { rule: 'build-output', path: `${PJ}\\weather-cli\\dist`, idle: 0 },
  { rule: 'node_modules', path: `${PJ}\\pomelo-site\\node_modules`, idle: 3 },
  { rule: 'build-output', path: `${PJ}\\pomelo-site\\.next`, idle: 3 },
  { rule: 'pnpm', path: `${LOC}\\pnpm\\store` },
  { rule: 'npm', path: `${LOC}\\npm-cache`, keep: { reason: 'failed', detail: '拒绝访问 · 3 个文件', bytes: 12 * MiB } },
  { rule: 'gradle', path: `${ME}\\.gradle\\caches` },
  { rule: 'cargo', path: `${ME}\\.cargo\\registry` },
  { rule: 'nuget', path: `${ME}\\.nuget` },
  { rule: 'pip', path: `${LOC}\\pip\\cache` },
  { rule: 'go', path: `${ME}\\go\\pkg\\mod` },
  { rule: 'bun', path: `${ME}\\.bun\\install\\cache` },
  { rule: 'chrome', path: `${LOC}\\Google\\Chrome\\User Data`, use: 'chrome.exe' },
  { rule: 'jetbrains', path: `${LOC}\\JetBrains` },
  { rule: 'edge', path: `${LOC}\\Microsoft\\Edge` },
  { rule: 'gpu-nvidia', path: `${LOC}\\NVIDIA` }, // only with ?mock&state=clean-nvidia
  { rule: 'dell-snapshots', path: 'C:\\ProgramData\\Dell\\SARemediation\\SystemRepair\\Snapshots' },
  { rule: 'user-temp', path: `${LOC}\\Temp`, keep: { reason: 'protected', detail: 'Temp\\DevJanitor', bytes: 38 * MiB } },
  { rule: 'recycle-bin', path: 'C:\\$Recycle.Bin' },
  { rule: 'windows-update', path: 'C:\\Windows\\SoftwareDistribution\\Download' },
  { rule: 'installer-orphans', path: 'C:\\Windows\\Installer', only: ['3f2a1c8.msi', '5b7d20e.msp'] },
  { rule: 'windows-temp', path: 'C:\\Windows\\Temp' },
  { rule: 'system-dumps', path: 'C:\\Windows\\LiveKernelReports' },
  { rule: 'recycle-bin', path: 'D:\\$RECYCLE.BIN' },
  { rule: 'recycle-bin', path: 'E:\\$RECYCLE.BIN' },
];

const SYS: readonly { kind: SystemItem['kind']; name: string; path: string; ask: boolean }[] = [
  { kind: 'docker', name: 'Docker 虚拟磁盘', path: `${LOC}\\Docker\\wsl\\data\\ext4.vhdx`, ask: true },
  { kind: 'pagefile', name: 'pagefile.sys', path: 'C:\\pagefile.sys', ask: false },
  { kind: 'hiberfil', name: 'hiberfil.sys', path: 'C:\\hiberfil.sys', ask: true },
  { kind: 'winsxs', name: 'WinSxS', path: 'C:\\Windows\\WinSxS', ask: true },
  { kind: 'restore', name: '还原点', path: 'C:\\System Volume Information', ask: true },
  { kind: 'wsl', name: 'WSL 虚拟磁盘', path: `${LOC}\\Packages\\Ubuntu\\ext4.vhdx`, ask: true },
  { kind: 'swapfile', name: 'swapfile.sys', path: 'C:\\swapfile.sys', ask: false },
  { kind: 'windowsOld', name: 'Windows.old', path: 'C:\\Windows.old', ask: true },
];
const PACK_EXT = new Set(['.exe', '.msi', '.msix', '.appx', '.zip', '.7z', '.rar', '.tar', '.gz', '.tgz', '.iso', '.cab']);
const DUPE_MIN = MiB;

/** What the clean side needs of the scan backend. */
interface CleanHost {
  scanned(driveId: string): FakeTree;
  isScanned(driveId: string): boolean;
  settings(): Settings;
  speed(): number;
  freeOf(driveId: string): number;
  /** Bytes deleted for good (the volume's used bytes drop) / moved to the Recycle Bin (they don't); returns the new summary. */
  changed(driveId: string, deletedBytes: number): ScanSummary;
}

type DupesEvent = Parameters<Parameters<ListApi['onDupes']>[0]>[0];
const sleep = (ms: number) => new Promise((res) => setTimeout(res, ms));
const extOf = (name: string) => { const d = name.lastIndexOf('.'); return d > 0 ? name.slice(d).toLowerCase() : ''; };

export class MockClean {
  private inUse = new Map<string, string>();
  private late = new Set<string>(); // late in-use already hit once
  private progressCbs = new Set<(p: CleanProgress) => void>();
  private dupeCbs = new Set<(e: DupesEvent) => void>();
  private dupes: { timer: ReturnType<typeof setInterval> | null } | null = null;
  private lastDupes: DupeResult | null = null;
  private running = false;
  private slimCbs = new Set<(p: { percent: number }) => void>();
  private slimming: { stop: boolean } | null = null;

  constructor(private host: CleanHost) {
    for (const s of SPECS) if (s.use) this.inUse.set(s.path, s.use);
  }

  // ---------------------------------------------------------------- what the tree marks
  /** Node ids: one-click items (auto), listed for you (ask), privacy folders. */
  marks(driveId: string, t: FakeTree, s: Settings): { auto: number[]; ask: number[]; priv: number[] } {
    const priv = s.privacy.map((p) => (p.slice(0, 2).toUpperCase() === driveId.toUpperCase() ? t.lookup(p) : -1)).filter((i) => i >= 0);
    t.classify([], [], priv); // privacy first: the lists below leave private nodes out
    const auto = this.found(driveId, t, s).flatMap((f) => f.targets);
    const ask = [
      ...this.bigIds(driveId, t, s).filter((i) => !t.isLock(i)),
      ...this.packIds(driveId, t),
      ...this.sysFound(driveId, t).filter((x) => x.ask && x.id >= 0).map((x) => x.id),
    ];
    return { auto, ask, priv };
  }

  /** The specs found on this drive's tree, minus skipped rules and private places. */
  private found(driveId: string, t: FakeTree, s: Settings) {
    const skip = new Set(s.skipRules);
    return SPECS.filter((x) => x.path.startsWith(driveId)).flatMap((spec) => {
      const id = t.lookup(spec.path);
      return id >= 0 && !skip.has(spec.rule) && !t.isPrivate(id) ? [{ spec, id, targets: targetsOf(t, spec, id) }] : [];
    });
  }
  private sysFound(driveId: string, t: FakeTree) {
    return SYS.filter((x) => x.path.startsWith(driveId) || x.kind === 'restore')
      .map((x) => ({ ...x, path: x.kind === 'restore' ? `${driveId}\\System Volume Information` : x.path }))
      .map((x) => ({ ...x, id: t.lookup(x.path) }))
      .filter((x) => x.id >= 0 || (x.kind === 'windowsOld' && driveId === 'C:'));
  }
  private bigIds(driveId: string, t: FakeTree, s: Settings) {
    const sys = new Set([...this.sysFound(driveId, t).map((x) => x.id), ...this.found(driveId, t, s).flatMap((f) => f.targets)]);
    const out: number[] = [];
    t.each(0, (i) => { if (!t.isDir(i) && !t.isPrivate(i) && t.alloc[i] >= s.bigMinBytes && !sys.has(i)) out.push(i); });
    return out;
  }
  private packIds(driveId: string, t: FakeTree) {
    if (driveId !== 'C:') return [];
    const out: number[] = [];
    for (const root of [`${ME}\\Downloads`, `${ME}\\Desktop`].map((p) => t.lookup(p)).filter((i) => i >= 0)) {
      t.each(root, (i) => { if (!t.isDir(i) && !t.isPrivate(i) && t.alloc[i] > 0 && PACK_EXT.has(extOf(t.names[i]))) out.push(i); });
    }
    return out;
  }

  // ---------------------------------------------------------------- CleanApi
  async rules() { return RULES.map((x) => ({ ...x })); }

  async items(driveId: string): Promise<CleanItem[]> {
    const t = this.host.scanned(driveId), s = this.host.settings();
    const items = this.found(driveId, t, s).map(({ spec, id, targets }): CleanItem => {
      const rule = RULE.get(spec.rule)!, proj = rule.group === 'proj';
      const path = t.path(id), parts = path.split('\\');
      const use = this.inUse.get(spec.path) ?? null;
      const bytes = targets.reduce((a, x) => a + t.alloc[x], 0);
      return {
        id: `${rule.id}:${id}`, rule: rule.id, group: rule.group, name: proj ? parts[parts.length - 2] : rule.name, item: proj ? parts[parts.length - 1] : null,
        driveId, nodeId: id, path, bytes, idleDays: proj ? spec.idle ?? null : null,
        defaultOn: rule.group === 'dl' || ON.has(rule.id) || (proj && (spec.idle ?? 0) >= s.idleDays), inUse: use, admin: rule.admin,
        note: rule.id === 'gpu-nvidia' && bytes >= NVIDIA_HUGE ? NVIDIA_NOTE : null,
      };
    }).filter((i) => i.bytes > 0);
    return items.sort((a, b) => CLEAN_GROUPS.indexOf(a.group) - CLEAN_GROUPS.indexOf(b.group));
  }

  private specOf(driveId: string, id: string): Spec | null {
    const [rule, node] = id.split(':');
    const t = this.host.isScanned(driveId) ? this.host.scanned(driveId) : null;
    if (!t) return null;
    const n = Number(node);
    return SPECS.find((s) => s.rule === rule && s.path.startsWith(driveId) && t.exists(n) && t.lookup(s.path) === n) ?? null;
  }

  async check(driveId: string, ids: string[]) {
    return ids.map((id) => {
      const spec = this.specOf(driveId, id);
      return { id, inUse: spec ? this.inUse.get(spec.path) ?? null : null };
    });
  }

  async run(driveId: string, ids: string[]): Promise<CleanReport> {
    if (this.running) throw fail('io', 'a clean is already running');
    this.running = true;
    try {
      const t = this.host.scanned(driveId);
      const freeBefore = this.host.freeOf(driveId);
      const byId = new Map((await this.items(driveId)).map((i) => [i.id, i]));
      const report: Omit<CleanReport, 'freeBefore' | 'freeAfter' | 'summary'> = { freedBytes: 0, done: [], skipped: [] };
      const emit = (done: number, at: string | null) => { const p = { done, total: ids.length, freedBytes: report.freedBytes, at }; this.progressCbs.forEach((f) => f(p)); };
      emit(0, null);
      for (let k = 0; k < ids.length; k++) {
        await sleep(240 / this.host.speed());
        const id = ids[k], it = byId.get(id), spec = it ? this.specOf(driveId, id) : null;
        const skip = (reason: SkipReason, detail: string | null, bytes: number) => report.skipped.push({ id, reason, detail, bytes });
        if (!it || !spec || !t.exists(it.nodeId)) skip('gone', null, 0);
        else if (t.isPrivate(it.nodeId)) skip('private', null, it.bytes);
        else if (this.inUse.has(spec.path)) skip('inUse', this.inUse.get(spec.path)!, it.bytes);
        else if (spec.late && !this.late.has(spec.path)) {
          this.late.add(spec.path); // in use only while the run reached it; free again afterwards
          skip('inUse', spec.late, it.bytes);
        } else if (spec.keep) {
          const gone = prune(t, it.nodeId, spec.keep.bytes);
          report.freedBytes += gone;
          report.done.push({ id, bytes: gone });
          skip(spec.keep.reason, spec.keep.detail, t.alloc[it.nodeId]);
        } else {
          const bytes = it.rule === 'recycle-bin' ? t.emptyBin() : targetsOf(t, spec, it.nodeId).reduce((a, x) => a + t.remove(x).bytes, 0);
          report.freedBytes += bytes;
          report.done.push({ id, bytes });
        }
        emit(k + 1, it?.path ?? null);
      }
      const summary = this.host.changed(driveId, report.freedBytes);
      return { ...report, freeBefore, freeAfter: this.host.freeOf(driveId), summary };
    } finally {
      this.running = false;
    }
  }

  async onProgress(cb: (p: CleanProgress) => void) { this.progressCbs.add(cb); return () => { this.progressCbs.delete(cb); }; }

  /** SLIM: ~3 s, a third of WinSxS goes (stopped: as much of it as was done). */
  async slim(): Promise<SlimReport> {
    if (this.slimming) throw fail('busy', '已经在瘦身了');
    const run = this.slimming = { stop: false };
    const t0 = performance.now(), N = 20;
    let k = 0;
    try {
      for (; k < N && !run.stop; k++) {
        await sleep(150 / this.host.speed());
        this.slimCbs.forEach((f) => f({ percent: ((k + 1) / N) * 100 }));
      }
      const t = this.host.scanned('C:'), id = t.lookup('C:\\Windows\\WinSxS');
      this.host.changed('C:', id >= 0 && k ? prune(t, id, t.alloc[id] * (1 - k / N / 3)) : 0);
      return { stopped: run.stop, tookMs: Math.round(performance.now() - t0) };
    } finally {
      this.slimming = null;
    }
  }
  async slimStop() { if (this.slimming) this.slimming.stop = true; }
  async onSlim(cb: (p: { percent: number }) => void) { this.slimCbs.add(cb); return () => { this.slimCbs.delete(cb); }; }

  // ---------------------------------------------------------------- ListApi
  private listOf(driveId: string, t: FakeTree, ids: number[], limit: number): ListResult {
    const s = this.host.settings(), old = Date.now() - s.bigOldDays * DAY;
    const sorted = ids.slice().sort((a, b) => t.alloc[b] - t.alloc[a]);
    const rows = sorted.slice(0, limit).map((i): ListRow => ({ ...t.row(i), path: t.path(i), driveId, old: t.modified[i] > 0 && t.modified[i] < old }));
    return { total: ids.length, totalBytes: ids.reduce((a, i) => a + t.alloc[i], 0), rows };
  }
  async big(driveId: string, limit: number) { const t = this.host.scanned(driveId); return this.listOf(driveId, t, this.bigIds(driveId, t, this.host.settings()), limit); }
  async packs(driveId: string, limit: number) { const t = this.host.scanned(driveId); return this.listOf(driveId, t, this.packIds(driveId, t), limit); }
  async system(driveId: string): Promise<SystemItem[]> {
    const t = this.host.scanned(driveId);
    return this.sysFound(driveId, t).map((x) => ({ kind: x.kind, name: x.name, path: x.path, bytes: x.id >= 0 ? t.alloc[x.id] : 0, driveId, nodeId: x.id >= 0 ? x.id : null }));
  }

  /** LEFTOVERS: the mock's Slack folder (uninstalled, its data left in Roaming). */
  async leftovers(driveId: string): Promise<Leftover[]> {
    if (driveId !== 'C:') return [];
    const t = this.host.scanned(driveId);
    const id = t.lookup(`${ME}\\AppData\\Roaming\\Slack`);
    if (id < 0 || t.isPrivate(id)) return [];
    const modified = Date.now() - 214 * DAY;
    return [{ name: 'Slack', path: t.path(id), bytes: t.alloc[id], modified, idleDays: 214, driveId, nodeId: id, protected: false }];
  }

  /** Same name and length = same content (the mock has no contents). Copies oldest first; groups by waste. */
  findDupes(driveIds: string[]): DupeResult {
    const by = new Map<string, DupeCopy[] & { bytes?: number; name?: string }>();
    for (const d of driveIds) {
      if (!this.host.isScanned(d)) continue;
      const t = this.host.scanned(d);
      const s = this.host.settings();
      const skip = new Set(d === 'C:' ? [t.lookup(`${ME}\\AppData`), ...this.found(d, t, s).map((f) => f.id)] : []);
      const root = d === 'C:' ? t.lookup(ME) : 0;
      if (root < 0) continue;
      const walk = (from: number) => t.each(from, (i) => {
        if (t.isDir(i) || t.alloc[i] < DUPE_MIN) return;
        for (let p = i; p >= 0; p = t.parent[p]) if (skip.has(p)) return;
        const key = `${t.names[i].toLowerCase()}|${t.len[i]}`;
        let g = by.get(key);
        if (!g) { g = Object.assign([], { bytes: t.alloc[i], name: t.names[i] }); by.set(key, g); }
        g.push({ driveId: d, nodeId: i, path: t.path(i), modified: t.modified[i], lock: t.isLock(i) });
      });
      walk(root);
    }
    const groups: DupeGroup[] = [...by.values()].filter((g) => g.length > 1)
      .map((g) => ({ name: g.name!, bytes: g.bytes!, copies: [...g].sort((a, b) => a.modified - b.modified) }))
      .sort((a, b) => b.bytes * (b.copies.length - 1) - a.bytes * (a.copies.length - 1));
    return { groups, wasteBytes: groups.reduce((a, g) => a + g.bytes * (g.copies.length - 1), 0), files: groups.reduce((a, g) => a + g.copies.length, 0) };
  }
  /** Tests / ?mock&state=clean-dupes: a finished search without the wait. */
  presetDupes(driveIds: string[]) { this.lastDupes = this.findDupes(driveIds); }

  async dupesStart(driveIds: string[]) {
    if (this.dupes) return { started: false };
    const run: { timer: ReturnType<typeof setInterval> | null } = { timer: null };
    this.dupes = run;
    const t0 = performance.now(), ms = 2000 / this.host.speed();
    const total = 640, bytes = 48 * 1024 ** 3;
    run.timer = setInterval(() => {
      const f = Math.min(1, (performance.now() - t0) / ms);
      if (f < 1) {
        const phase: DupeProgress['phase'] = f < 0.3 ? 'size' : f < 0.6 ? 'head' : 'full';
        const pf = phase === 'size' ? f / 0.3 : phase === 'head' ? (f - 0.3) / 0.3 : (f - 0.6) / 0.4;
        this.emitDupes({ kind: 'progress', data: { phase, done: Math.round(pf * total), total, bytes: Math.round(pf * bytes) } });
        return;
      }
      clearInterval(run.timer!);
      this.dupes = null;
      this.lastDupes = this.findDupes(driveIds);
      this.emitDupes({ kind: 'done', data: this.lastDupes });
    }, 100);
    return { started: true };
  }
  async dupesCancel() {
    const run = this.dupes;
    if (!run) return;
    if (run.timer) clearInterval(run.timer);
    this.dupes = null;
    const err: ScanFailure = { driveId: '', code: 'cancelled', message: 'stopped by the user' };
    setTimeout(() => this.emitDupes({ kind: 'error', data: err }), 0);
  }
  async dupesResult() { return (this.lastDupes &&= this.stillThere(this.lastDupes)); }
  async onDupes(cb: (e: DupesEvent) => void) { this.dupeCbs.add(cb); return () => { this.dupeCbs.delete(cb); }; }
  private emitDupes(e: DupesEvent) { this.dupeCbs.forEach((f) => f(e)); }

  // ---------------------------------------------------------------- ItemApi (the many-at-once part)
  async recycleMany(items: { driveId: string; nodeId: number; path: string }[]): Promise<RecycleManyResult> {
    const out: RecycleManyResult = { removedBytes: 0, done: [], skipped: [] };
    const touched = new Set<string>();
    for (const { driveId, nodeId, path } of items) {
      const skip = (reason: SkipReason) => out.skipped.push({ driveId, nodeId, reason, detail: null });
      if (!this.host.isScanned(driveId)) { skip('gone'); continue; }
      const t = this.host.scanned(driveId);
      if (!t.exists(nodeId) || t.path(nodeId) !== path) skip('gone');
      else if (nodeId === 0 || t.isLock(nodeId)) skip('protected');
      else if (t.isPrivate(nodeId)) skip('private');
      else { out.removedBytes += t.recycle(nodeId).bytes; out.done.push({ driveId, nodeId }); touched.add(driveId); }
    }
    for (const d of touched) this.host.changed(d, 0); // the Recycle Bin still holds them: the volume's used bytes stay
    return out;
  }
  /** The dupes result without copies that are gone, in the ids of now; groups left with one copy drop out. */
  private stillThere(r: DupeResult): DupeResult {
    const now = (c: DupeCopy) => { const id = this.host.isScanned(c.driveId) ? this.host.scanned(c.driveId).lookup(c.path) : -1; return id >= 0 ? [{ ...c, nodeId: id }] : []; };
    const groups = r.groups.map((g) => ({ ...g, copies: g.copies.flatMap(now) })).filter((g) => g.copies.length > 1);
    return { groups, wasteBytes: groups.reduce((a, g) => a + g.bytes * (g.copies.length - 1), 0), files: groups.reduce((a, g) => a + g.copies.length, 0) };
  }
}

/** What cleaning an item deletes: its folder, or the entries of it the rule means. */
function targetsOf(t: FakeTree, spec: Spec, id: number): number[] {
  return spec.only ? spec.only.map((n) => t.lookup(`${spec.path}\\${n}`)).filter((i) => i >= 0) : [id];
}

/** Deletes everything below `root` but about `keepBytes` of files (the part that stays: protected, access denied). Returns the bytes gone. */
export function prune(t: FakeTree, root: number, keepBytes: number): number {
  const before = t.alloc[root];
  const files: number[] = [];
  t.each(root, (i) => { if (!t.isDir(i) && t.alloc[i] > 0) files.push(i); }, true);
  files.sort((a, b) => t.alloc[b] - t.alloc[a]);
  const keep = new Set<number>();
  let need = keepBytes;
  for (const f of files) if (t.alloc[f] <= need) { keep.add(f); need -= t.alloc[f]; }
  if (!keep.size && files.length) keep.add(files[files.length - 1]);
  const holds = (d: number) => { for (const k of keep) if (k >= d && k < t.end[d]) return true; return false; };
  const walk = (d: number) => {
    for (const k of Array.from(t.kidsOf(d))) {
      if (keep.has(k)) continue;
      if (t.isDir(k) && holds(k)) walk(k); else t.remove(k);
    }
  };
  walk(root);
  return before - t.alloc[root];
}
