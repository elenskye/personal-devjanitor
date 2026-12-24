// The mock's scan / item backend (loaded on first use, so it stays out of the main bundle). Drives are trees from
// ./drives; a scan is a timer that emits scan://progress and scan://done like the Rust side.
// URL switches (screenshots, tests): ?mock&state=first|scan|done|error|slow|drill|search &nodes=1000000 &speed=4
//   first  nothing scanned          scan   C: first scan stuck at ~38 % (MFT)
//   done   C: scanned (default)     error  C: scanned 3 days ago; a rescan failed at 61 % (helper gone)
//   slow   C: walk fallback (UAC refused) stuck at 93 %, two folders denied
//   drill / search  = done (the page opens the drilled / searched view itself, see pages/disk/demo.ts)
//   disk-clean      = done, the map in its CLEAN look (R1-Disk-Clean)
//   clean-done      = done; CLEAN runs the board's selection at once (R1-Clean-Done, see pages/clean/demo.ts)
//   clean-dupes     = done + a finished duplicate search (R1-Clean-Lists)
//   clean-nvidia    = done + NVIDIA's shader cache grown huge on C: (the item's note)
import type { Drive, ItemApi, Page, RecycleResult, Row, ScanApi, ScanEvent, ScanPlace, ScanProgress, ScanSummary, SearchQuery, Settings, SortKey } from '../types';
import { fail } from '../../lib/errors';
import { MiB } from '../../lib/size';
import { MOCK_DRIVES, mockSettings } from '../mock';
import { MockClean } from './clean';
import { buildC, buildD, buildE, DEFAULT_NODES, NVIDIA_GB } from './drives';
import type { FakeTree } from './tree';

type MockState = 'first' | 'scan' | 'done' | 'error' | 'slow' | 'drill' | 'search' | 'disk-clean' | 'clean-done' | 'clean-dupes' | 'clean-nvidia';
interface MockConfig { state: MockState; nodes: number; /** scan speed factor: 2 = twice as fast */ speed: number }
const STATES: readonly MockState[] = ['first', 'scan', 'done', 'error', 'slow', 'drill', 'search', 'disk-clean', 'clean-done', 'clean-dupes', 'clean-nvidia'];
const SCANNED: readonly MockState[] = ['done', 'drill', 'search', 'disk-clean', 'clean-done', 'clean-dupes', 'clean-nvidia'];

function configFrom(search: string): MockConfig {
  const p = new URLSearchParams(search);
  const s = p.get('state') as MockState;
  const nodes = Number(p.get('nodes'));
  const speed = Number(p.get('speed'));
  return { state: STATES.includes(s) ? s : 'done', nodes: nodes >= 1000 ? Math.min(nodes, 5_000_000) : DEFAULT_NODES, speed: speed > 0 ? speed : 1 };
}

const HELPER_LOG = 'devjanitor.exe --scan-helper C:\nexit 0xC0000005 · 00:01.5\npipe closed · C:\\Windows\\WinSxS';
const SLOW_DENIED = ['C:\\System Volume Information', 'C:\\Windows\\CSC'];

interface Running { driveId: string; timer: ReturnType<typeof setInterval> | null; source: 'mft' | 'walk' }

export class MockBackend implements ScanApi, ItemApi {
  private trees = new Map<string, FakeTree>();
  private stored = new Map<string, ScanSummary>();
  /** Per drive, the scan a rescan replaced (carry). */
  private replaced = new Map<string, { t: FakeTree; finishedAt: number }>();
  private listeners = new Set<(e: ScanEvent) => void>();
  private running: Running | null = null;
  private scripted = false;
  /** The volumes' used bytes: one-click cleaning deletes for good, so they drop. */
  private used = new Map<string, number>(MOCK_DRIVES.map((d) => [d.id, d.usedBytes]));
  /** Per drive: the settings the tree's clean / private marks were made with. */
  private synced = new Map<string, string>();
  readonly clean: MockClean;

  constructor(readonly cfg: MockConfig) {
    this.clean = new MockClean({
      scanned: (id) => this.scanned(id), isScanned: (id) => this.stored.has(id), settings: () => mockSettings(), speed: () => this.cfg.speed,
      freeOf: (id) => this.drive(id).totalBytes - this.usedOf(id), changed: (id, deleted) => this.changed(id, deleted),
    });
    const s = cfg.state;
    if (s === 'clean-nvidia') this.used.set('C:', this.usedOf('C:') + NVIDIA_GB * 1024 * MiB);
    if (SCANNED.includes(s)) this.store('C:', 2400, Date.now() - 12 * 60_000);
    if (s === 'error') this.store('C:', 2600, Date.now() - 3 * 864e5 - 2 * 3600e3);
    if (s === 'clean-dupes') this.clean.presetDupes(['C:']);
  }

  drives(): Drive[] { return MOCK_DRIVES.map((d) => ({ ...d, usedBytes: this.usedOf(d.id) })); }
  private usedOf(id: string) { return this.used.get(id) ?? this.drive(id).usedBytes; }
  /** After a clean run / recycle: the volume shrinks by what was deleted for good; a fresh summary of the same scan. */
  changed(id: string, deleted: number): ScanSummary {
    this.used.set(id, Math.max(0, this.usedOf(id) - deleted));
    const old = this.stored.get(id)!;
    const s = this.summarize(id, old.tookMs, old.finishedAt, old.source, old.fallback, old.denied);
    this.stored.set(id, s);
    return s;
  }
  /** Re-marks the tree (cleanable, private) when the settings that decide it changed. */
  private sync(id: string, t: FakeTree, s: Settings = mockSettings()) {
    const key = JSON.stringify([s.privacy, s.skipRules, s.idleDays, s.bigMinBytes]);
    if (this.synced.get(id) === key) return;
    this.synced.set(id, key);
    const m = this.clean.marks(id, t, s);
    t.classify(m.auto, m.ask, m.priv);
  }

  private drive(id: string): Drive {
    const d = MOCK_DRIVES.find((x) => x.id === id);
    if (!d) throw fail('io', `no drive ${id}`);
    return d;
  }
  tree(id: string): FakeTree {
    let t = this.trees.get(id);
    if (!t) {
      const n = this.cfg.nodes;
      t = id === 'C:' ? buildC(n, this.cfg.state === 'clean-nvidia') : id === 'D:' ? buildD(n) : buildE();
      this.trees.set(id, t);
    }
    return t;
  }
  private summarize(id: string, tookMs: number, finishedAt: number, source: 'mft' | 'walk', fallback: string | null = null, denied: string[] = []): ScanSummary {
    const d = this.drive(id), t = this.tree(id);
    return {
      driveId: id, source, tookMs, finishedAt, nodes: t.live, files: t.files[0], dirs: t.dirs[0], allocBytes: t.alloc[0], volumeUsed: this.usedOf(d.id),
      reservedBytes: source === 'mft' ? 64 * MiB : null, gapBytes: Math.max(0, this.usedOf(d.id) - t.alloc[0]), fallback, deniedCount: denied.length, denied,
    };
  }
  private store(id: string, tookMs: number, finishedAt: number) {
    const d = this.drive(id);
    const s = this.summarize(id, tookMs, finishedAt, d.fast ? 'mft' : 'walk');
    this.stored.set(id, s);
    return s;
  }
  /** The tree of a scanned drive; rejects like the Rust side when there is none. */
  scanned(id: string): FakeTree {
    if (!this.stored.has(id)) throw fail('notScanned', `${id} has no scan`);
    const t = this.tree(id);
    this.sync(id, t);
    return t;
  }
  private live(id: string, node: number): FakeTree {
    const t = this.scanned(id);
    if (!t.exists(node)) throw fail('gone', `node ${node} is gone`);
    return t;
  }
  private emit(e: ScanEvent) { for (const l of [...this.listeners]) l(e); }

  private progress(id: string, frac: number, source: 'mft' | 'walk', extra: Partial<ScanProgress> = {}): ScanProgress {
    const t = this.tree(id), d = this.drive(id);
    const at = source === 'walk' ? t.path(nearestDir(t, Math.min(t.n - 1, Math.floor(frac * t.n)))) : null;
    return { driveId: id, phase: 'read', entries: Math.round(frac * t.n), bytes: Math.round(frac * (d.usedBytes ?? t.alloc[0])), done: source === 'mft' ? Math.round(frac * t.n) : 0, total: source === 'mft' ? t.n : 0, at, ...extra };
  }

  /** The scripted situations start once the page listens (the page learns about a scan only from events). */
  private script() {
    if (this.scripted) return;
    this.scripted = true;
    const s = this.cfg.state;
    if (s !== 'scan' && s !== 'error' && s !== 'slow') return;
    setTimeout(() => {
      if (s === 'scan') {
        this.running = { driveId: 'C:', timer: null, source: 'mft' };
        this.emit({ kind: 'progress', data: this.progress('C:', 0.38, 'mft') });
      } else if (s === 'error') {
        this.emit({ kind: 'progress', data: this.progress('C:', 0.61, 'mft') });
        this.emit({ kind: 'error', data: { driveId: 'C:', code: 'helper', message: HELPER_LOG } });
      } else {
        this.running = { driveId: 'C:', timer: null, source: 'walk' };
        this.emit({ kind: 'progress', data: { ...this.progress('C:', 0.93, 'walk'), at: 'C:\\Windows\\System32', deniedCount: SLOW_DENIED.length, denied: SLOW_DENIED } });
      }
    }, 30);
  }

  // ---------------------------------------------------------------- ScanApi
  async list() { return [...this.stored.values()].map(({ driveId, source, finishedAt, tookMs, nodes }) => ({ driveId, source, finishedAt, tookMs, nodes })); }

  async start(driveId: string) {
    const d = this.drive(driveId);
    if (this.running) return { started: false };
    const source = d.fast ? 'mft' : 'walk';
    const t0 = performance.now();
    this.tree(driveId);
    const ms = (source === 'mft' ? 2500 : 9000) / this.cfg.speed;
    const run: Running = { driveId, timer: null, source };
    this.running = run;
    run.timer = setInterval(() => {
      const frac = Math.min(1, (performance.now() - t0) / ms);
      if (frac < 1) { this.emit({ kind: 'progress', data: this.progress(driveId, frac, source) }); return; }
      clearInterval(run.timer!);
      this.emit({ kind: 'progress', data: { ...this.progress(driveId, 1, source), phase: 'build' } });
      run.timer = setTimeout(() => {
        if (this.running !== run) return;
        this.running = null;
        const old = this.stored.get(driveId);
        if (old) this.renumber(driveId, old.finishedAt);
        const s = this.summarize(driveId, Math.round(performance.now() - t0), Date.now(), source);
        this.stored.set(driveId, s);
        this.emit({ kind: 'done', data: s });
      }, 250 / this.cfg.speed);
    }, 100);
    return { started: true };
  }

  async cancel() {
    const r = this.running;
    if (!r) return;
    if (r.timer) { clearInterval(r.timer); clearTimeout(r.timer); }
    this.running = null;
    setTimeout(() => this.emit({ kind: 'error', data: { driveId: r.driveId, code: 'cancelled', message: 'stopped by the user' } }), 0);
  }

  async quiet() { return true; }
  async summary(driveId: string) { return this.stored.get(driveId) ?? null; }

  /** A rescan reads the same things under other node ids. */
  private renumber(id: string, finishedAt: number) {
    const t = this.tree(id);
    this.replaced.set(id, { t, finishedAt });
    this.trees.set(id, t.renumbered());
    this.synced.delete(id);
  }
  async carry(driveId: string, finishedAt: number, at: ScanPlace): Promise<ScanPlace | null> {
    const old = this.replaced.get(driveId);
    return old?.finishedAt === finishedAt ? carryPlace(old.t, this.scanned(driveId), at) : null;
  }

  async children(driveId: string, nodeId: number, sort: SortKey, desc: boolean, offset: number, limit: number): Promise<Page<Row>> {
    return this.live(driveId, nodeId).children(nodeId, sort, desc, offset, limit);
  }
  async node(driveId: string, nodeId: number) { return this.live(driveId, nodeId).node(nodeId); }
  async map(driveId: string, nodeId: number, maxBlocks: number) { return this.live(driveId, nodeId).map(nodeId, maxBlocks); }
  async types(driveId: string, nodeId: number, cat: Parameters<ScanApi['types']>[2], limit: number) { return this.live(driveId, nodeId).types(nodeId, cat, limit); }
  async search(driveId: string, nodeId: number, query: SearchQuery, limit: number) { return this.live(driveId, nodeId).search(nodeId, query, limit); }

  async onEvent(cb: (e: ScanEvent) => void) {
    this.listeners.add(cb);
    this.script();
    return () => { this.listeners.delete(cb); };
  }

  // ---------------------------------------------------------------- ItemApi
  async show(driveId: string, nodeId: number) { this.live(driveId, nodeId); }

  async recycle(driveId: string, nodeId: number, path: string): Promise<RecycleResult> {
    const t = this.live(driveId, nodeId);
    if (t.path(nodeId) !== path) throw fail('refused', `${path} is not in this scan any more`);
    if (nodeId === 0 || t.isLock(nodeId)) throw fail('protected', `${t.path(nodeId)} is protected`);
    if (t.isPrivate(nodeId)) throw fail('protected', `${t.path(nodeId)} is a privacy folder`);
    const { bytes } = t.recycle(nodeId);
    return { removedBytes: bytes, summary: this.changed(driveId, 0) };
  }
  /** Moved to another drive (a move card): its bytes leave this one. */
  async leave(driveId: string, nodeId: number): Promise<void> {
    this.changed(driveId, this.live(driveId, nodeId).remove(nodeId).bytes);
  }
  recycleMany(items: { driveId: string; nodeId: number; path: string }[]) { return this.clean.recycleMany(items); }
  /** No Windows folder picker in a browser: the SET page asks for the path inline in mock mode. */
  async pickFolder(): Promise<string | null> { return null; }
}

/** `at` (ids of `old`) in ids of `t`, by path (Rust: scan::carry). */
function carryPlace(old: FakeTree, t: FakeTree, at: ScanPlace): ScanPlace {
  const walk = (id: number): [number, boolean] => {
    let to = 0;
    for (const k of old.chain(id).slice(1)) {
      const low = old.names[k].toLowerCase();
      const next = t.isPrivate(to) ? undefined : Array.from(t.kidsOf(to)).find((c) => t.names[c].toLowerCase() === low);
      if (next === undefined) return [to, false];
      to = next;
    }
    return [to, true];
  };
  const same = (id: number) => { const [to, all] = walk(id); return all ? to : null; };
  const isOpen = (id: number) => id === 0 || (t.isDir(id) && !t.isPrivate(id));
  let root = walk(at.root)[0];
  while (!isOpen(root)) root = t.parent[root];
  return { root, sel: at.sel === null ? null : same(at.sel), expanded: at.expanded.map(same).filter((id): id is number => id !== null && isOpen(id)) };
}

/** The folder a walk would be listing when it reaches node `i`. */
function nearestDir(t: FakeTree, i: number) { let k = i; while (k > 0 && !t.isDir(k)) k = t.parent[k]; return k; }

let instance: MockBackend | null = null;
export const mockBackend = () => (instance ??= new MockBackend(configFrom(typeof location === 'undefined' ? '' : location.search)));
/** Tests: start over with another situation. */
export const resetMockBackend = (cfg?: Partial<MockConfig>) => { instance = new MockBackend({ ...configFrom(''), ...cfg }); return instance; };
