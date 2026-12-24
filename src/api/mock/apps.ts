// The mock's APPS: the same fake machine as crates/core/src/apps/sandbox.rs, over the mock's trees (a drive's sizes are there once it
// is scanned). "Uninstalling" takes the app's folder out of the tree; PyCharm's window is closed without uninstalling, PostgreSQL and
// Ollama leave things behind, Slack's uninstaller is gone, and Windows Installer fails on the paper planes (their folder is gone).
import type { AppKind, AppRow, AppsApi, AppsReport, AppStep, CmdError, Residue, ResidueReport } from '../types';
import type { MockBackend } from './backend';

const DAY = 864e5, MiB = 1024 ** 2;
const PF = 'C:\\Program Files\\', LOCAL = 'C:\\Users\\me\\AppData\\Local\\', ROAM = 'C:\\Users\\me\\AppData\\Roaming\\';
interface Left { path: string; sure?: boolean; saves?: boolean }
interface Fake { id: string; name: string; by: string; version: string; kind: AppKind; dir?: string; mb?: number; opened?: number; broken?: boolean; keeps?: boolean; refuses?: boolean; handed?: boolean; left?: Left[]; msi?: number }

const APPS: readonly Fake[] = [
  { id: 'm:Docker Desktop', name: 'Docker Desktop', by: 'Docker Inc.', version: '4.52.0', kind: 'desktop', dir: `${PF}Docker`, opened: 2, left: [{ path: `${LOCAL}Docker`, sure: true }, { path: 'C:\\ProgramData\\Docker', sure: true }] },
  { id: 'm:O365ProPlusRetail - zh-cn', name: 'Microsoft 365 - zh-cn', by: 'Microsoft Corporation', version: '16.0.19426', kind: 'desktop', dir: `${PF}Microsoft Office`, opened: 12 },
  { id: 'm:IntelliJ IDEA 2026.3', name: 'IntelliJ IDEA 2026.3', by: 'JetBrains s.r.o.', version: '263.1021', kind: 'desktop', dir: `${PF}JetBrains\\IntelliJ IDEA 2026.3`, opened: 1, left: [{ path: `${LOCAL}JetBrains` }] },
  { id: 'm:PyCharm 2025.2', name: 'PyCharm 2025.2', by: 'JetBrains s.r.o.', version: '252.2355', kind: 'desktop', dir: `${PF}JetBrains\\PyCharm 2025.2`, opened: 213, refuses: true },
  { id: 'u:{771FD6B0}_is1', name: 'Microsoft Visual Studio Code (User)', by: 'Microsoft Corporation', version: '1.107.0', kind: 'desktop', dir: `${LOCAL}Programs\\Microsoft VS Code`, opened: 0, left: [{ path: `${ROAM}Code`, sure: true }] },
  { id: 'u:{44E83376}_is1', name: 'Ollama version 0.13.2', by: 'Ollama', version: '0.13.2', kind: 'desktop', dir: `${LOCAL}Programs\\Ollama`, opened: 96, left: [{ path: 'C:\\Users\\me\\.ollama', sure: true }] },
  { id: 'm:PostgreSQL 17', name: 'PostgreSQL 17', by: 'PostgreSQL Global Development Group', version: '17.6', kind: 'desktop', dir: `${PF}PostgreSQL\\17`, opened: 154, keeps: true },
  { id: 'm:DBeaver', name: 'DBeaver 25.3.0', by: 'DBeaver Corp', version: '25.3.0', kind: 'desktop', dir: `${PF}DBeaver`, opened: 31, left: [{ path: `${ROAM}DBeaverData` }] },
  { id: 'm:Git_is1', name: 'Git', by: 'The Git Development Community', version: '2.52.0', kind: 'desktop', dir: `${PF}Git`, opened: 4 },
  { id: 'm:{6E9AC4D2}', name: 'GitHub CLI', by: 'GitHub, Inc.', version: '2.83.2', kind: 'desktop', dir: `${PF}GitHub CLI`, left: [{ path: `${ROAM}GitHub CLI`, sure: true }] },
  { id: 'm:{A9C0B2C3}', name: 'Go Programming Language amd64 go1.27.3', by: 'https://go.dev', version: '1.27.3', kind: 'desktop', dir: `${PF}Go` },
  { id: 'm:Steam App 990001', name: 'Star Harbor', by: 'Pomelo Games', version: '', kind: 'game', dir: 'D:\\Games\\SteamLibrary\\steamapps\\common\\Star Harbor', mb: 70041, opened: 187, handed: true, left: [{ path: 'C:\\Users\\me\\AppData\\LocalLow', saves: true }] },
  { id: 'm32:{C4E1F7A2}', name: '纸飞机大战', by: 'Pomelo Games', version: '1.2.0', kind: 'desktop', opened: 512, msi: 1603 },
  { id: 'u:slack', name: 'Slack', by: 'Slack Technologies Inc.', version: '4.47.65', kind: 'desktop', opened: 260, broken: true, left: [{ path: `${ROAM}Slack`, sure: true }] },
  { id: 's:WhatsApp', name: 'WhatsApp', by: 'WhatsApp Inc.', version: '2.2587.10.0', kind: 'store', mb: 412, opened: 45 },
  { id: 's:Calculator', name: '计算器', by: 'Microsoft Corporation', version: '11.2508.1.0', kind: 'component', mb: 12, opened: 8 },
  { id: 's:ZuneMusic', name: '媒体播放器', by: 'Microsoft Corporation', version: '11.2510.6.0', kind: 'component', mb: 86 },
  { id: 'm32:{3adf39a6}', name: 'Microsoft Visual C++ v14 Redistributable (x64) - 14.52.37025', by: 'Microsoft Corporation', version: '14.52.37025', kind: 'component', mb: 24 },
  { id: 'm32:{bd40e761}', name: 'Microsoft Windows Desktop Runtime - 10.0.0 (x64)', by: 'Microsoft Corporation', version: '10.0.0', kind: 'component', mb: 213 },
  { id: 'm:{B2FE1952}_Display.Driver', name: 'NVIDIA 图形驱动程序 610.60', by: 'NVIDIA Corporation', version: '610.60', kind: 'component' },
];

const fail = (code: string, message: string): CmdError => ({ code, message });

export class MockApps implements AppsApi {
  private gone = new Set<string>();
  /** Apps msiexec failed on, with its code. */
  private failed = new Map<string, number>();
  private left = new Map<string, Residue>();
  private subs = new Set<(s: AppStep) => void>();
  private ctl: { next: boolean; stop: boolean; id: string | null } | null = null;

  constructor(private be: MockBackend) {}

  private async scanned() { return new Set((await this.be.list()).map((x) => x.driveId)); }
  private at(on: ReadonlySet<string>, path: string) {
    const driveId = path.slice(0, 2);
    if (!on.has(driveId)) return null;
    const t = this.be.tree(driveId), id = t.lookup(path);
    return id > 0 ? { t, id, driveId } : null;
  }

  async list(): Promise<AppsReport> {
    const on = await this.scanned(), apps: AppRow[] = [], unscanned = new Set<string>();
    for (const a of APPS) {
      if (this.gone.has(a.id)) continue;
      const hit = a.dir ? this.at(on, a.dir) : null;
      if (a.dir && !on.has(a.dir.slice(0, 2))) unscanned.add(a.dir.slice(0, 2));
      apps.push({
        id: a.id, name: a.name, publisher: a.by, version: a.version || null, kind: a.kind, path: a.dir ?? null, broken: !!a.broken || this.failed.has(a.id), msiError: this.failed.get(a.id) ?? null,
        bytes: hit ? hit.t.alloc[hit.id] : a.mb ? a.mb * MiB : null, claimed: !hit && !!a.mb, opened: a.opened === undefined ? null : Date.now() - a.opened * DAY,
        ref: hit ? { driveId: hit.driveId, nodeId: hit.id } : null,
      });
    }
    return { apps: apps.sort((a, b) => (b.bytes ?? -1) - (a.bytes ?? -1)), unscanned: [...unscanned].sort() };
  }

  /** Takes `path` off its drive: uninstalled for good, or `binned` to the Recycle Bin. */
  private async drop(path: string, binned = false) {
    const hit = this.at(await this.scanned(), path);
    if (!hit) return 0;
    const { bytes } = binned ? hit.t.recycle(hit.id) : hit.t.remove(hit.id);
    this.be.changed(hit.driveId, binned ? 0 : bytes);
    return bytes;
  }
  private async find(a: Fake): Promise<Residue[]> {
    const on = await this.scanned(), out: Residue[] = [];
    for (const l of [...(a.keeps && a.dir ? [{ path: a.dir, sure: true }] : []), ...(a.left ?? [])] as Left[]) {
      const hit = this.at(on, l.path);
      if (!hit) continue;
      const r: Residue = { id: l.path.toLowerCase(), app: a.id, appName: a.name, path: l.path, bytes: hit.t.alloc[hit.id], modified: hit.t.modified[hit.id], sure: !!l.sure, saves: !!l.saves };
      this.left.set(r.id, r);
      out.push(r);
    }
    return out;
  }

  async uninstall(ids: string[]) {
    if (this.ctl) throw fail('busy', 'an app is being uninstalled');
    const ctl = (this.ctl = { next: false, stop: false, id: null as string | null });
    const steps: AppStep[] = [], residues: Residue[] = [];
    const tell = (id: string, at: AppStep['at'], detail: string | null = null) => { const s = { id, at, detail }; this.subs.forEach((f) => f(s)); return s; };
    const wait = async () => {
      for (let i = 0; i < 10 && !ctl.next && !ctl.stop; i++) await new Promise((r) => setTimeout(r, 180 / this.be.cfg.speed));
      return ctl.next || ctl.stop;
    };
    for (const id of ids) {
      const a = APPS.find((x) => x.id === id && !this.gone.has(id));
      if (ctl.stop || !a) { steps.push(tell(id, ctl.stop ? 'skipped' : 'failed')); continue; }
      ctl.next = false;
      ctl.id = id;
      tell(id, 'open');
      if (a.handed) tell(id, 'handed');
      if (await wait()) { steps.push(tell(id, 'left')); continue; }
      if (a.refuses) { steps.push(tell(id, 'kept')); continue; }
      if (a.msi) { this.failed.set(id, a.msi); steps.push(tell(id, 'unremoved', `Windows Installer 报错 ${a.msi}，它的文件夹已经不在了`)); continue; }
      this.gone.add(id);
      if (a.dir && !a.keeps) await this.drop(a.dir);
      residues.push(...(await this.find(a)));
      steps.push(tell(id, 'done'));
    }
    this.ctl = null;
    return { steps, residues };
  }
  async next(id: string) { if (this.ctl?.id === id) this.ctl.next = true; }
  async stop() { if (this.ctl) this.ctl.stop = true; }

  async recycle(ids: string[]): Promise<ResidueReport> {
    const out: ResidueReport = { removedBytes: 0, done: [], skipped: [] };
    for (const id of ids) {
      const r = this.left.get(id), bytes = r ? await this.drop(r.path, true) : 0;
      if (!r || !bytes) { out.skipped.push({ id, reason: 'gone', detail: null }); continue; }
      this.left.delete(id);
      out.removedBytes += bytes;
      out.done.push(id);
    }
    return out;
  }
  async forget(id: string) {
    const a = APPS.find((x) => x.id === id && (x.broken || this.failed.has(id)) && !this.gone.has(id));
    if (!a) throw fail('gone', 'the entry is no longer there');
    this.gone.add(id);
    return { backup: `${LOCAL}com.elenskye.devjanitor\\registry-backup\\${a.name}.reg`, residues: await this.find(a) };
  }
  async onStep(cb: (s: AppStep) => void) { this.subs.add(cb); return () => { this.subs.delete(cb); }; }
}

let last: { be: MockBackend; apps: MockApps } | null = null;
export const mockApps = (be: MockBackend) => (last?.be === be ? last : (last = { be, apps: new MockApps(be) })).apps;
