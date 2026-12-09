import { fireEvent, render, screen, within } from '@testing-library/react';
import { useState } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { mockApi } from '../../api/mock';
import { resetMockBackend } from '../../api/mock/backend';
import { mockEnvReport } from '../../api/mock/env';
import type { Api, EnvReport } from '../../api/types';
import { SlotContext } from '../../shell/Slots';
import { AgentStore } from '../agent/store';
import { DiskStore } from '../disk/store';
import { EnvPage } from './EnvPage';
import { EnvStore } from './store';

function Shell({ children }: { children: React.ReactNode }) {
  const [el, setEl] = useState<HTMLElement | null>(null);
  return (
    <SlotContext.Provider value={{ stripLeft: el }}>
      <div>{children}</div>
      <footer ref={setEl} aria-label="strip" />
    </SlotContext.Provider>
  );
}
const strip = () => screen.getByRole('contentinfo', { name: 'strip' });

async function setup(api: Api = mockApi) {
  const disk = new DiskStore(api);
  disk.start();
  await vi.waitFor(() => expect(disk.get().loaded).toBe(true));
  const env = new EnvStore(api);
  const go = vi.fn();
  const agent = new AgentStore(api);
  render(<Shell><EnvPage store={env} disk={disk} agent={agent} go={go} /></Shell>);
  return { disk, env, go, agent };
}
const withReport = (report: () => Promise<EnvReport>): Api => ({ ...mockApi, env: { report } });

beforeEach(() => { resetMockBackend({ state: 'done', nodes: 4000, speed: 50 }); });
afterEach(() => { vi.restoreAllMocks(); });

describe('mock report', () => {
  it('scanned: sizes are bytes, the unknown folder is there, nothing unscanned', async () => {
    const r = await mockApi.env.report();
    expect(r.unscanned).toEqual([]);
    expect(r.groups.map((g) => g.id)).toEqual(['lang', 'pkg', 'build', 'vm', 'ai', 'db', 'tools']);
    const node = r.groups[0].tools.find((t) => t.id === 'node')!;
    expect(node.versions.map((v) => v.label)).toEqual(['24.12.0', '22.21.1', '20.19.5', '18.20.8']);
    expect(node.versions[0]).toMatchObject({ isDefault: true, old: false, by: 'nvm', version: '24.12.0' });
    expect(node.versions.filter((v) => v.old).map((v) => v.label)).toEqual(['20.19.5', '18.20.8']);
    expect(node.versions.every((v) => typeof v.bytes === 'number')).toBe(true);
    expect(node.data.map((d) => d.bytes!)).toEqual([...node.data.map((d) => d.bytes!)].sort((a, b) => b - a));
    expect(r.unknown).toHaveLength(1);
    expect(r.unknown[0]).toMatchObject({ name: '.wdm', path: 'C:\\Users\\me\\.wdm' });
    // every path is a folder of the fake C: (sizes and refs come from the tree)
    expect(node.data.find((d) => d.name === 'npm 全局')!.ref).toMatchObject({ driveId: 'C:' });
    expect(node.versions[0].ref).toMatchObject({ driveId: 'C:' });
    expect(r.unknown[0].ref).toMatchObject({ driveId: 'C:' });
    expect(r.groups.flatMap((g) => g.tools).every((t) => t.versions.every((v) => v.ref && v.bytes! > 0) && t.data.every((d) => d.ref && d.bytes! > 0))).toBe(true);
  });

  it('C: not scanned: every size is null, no unknown folders, C: listed as unscanned', () => {
    const r = mockEnvReport({ scanned: new Set(), tree: () => { throw new Error('no tree'); } });
    expect(r.unscanned).toEqual(['C:']);
    expect(r.unknown).toEqual([]);
    const all = r.groups.flatMap((g) => g.tools);
    expect(all.length).toBeGreaterThan(10);
    expect(all.every((t) => t.versions.every((v) => v.bytes === null && v.ref === null) && t.data.every((d) => d.bytes === null && d.ref === null))).toBe(true);
  });
});

describe('EnvPage', () => {
  it('shows modules, DEFAULT only where there are several versions, OLD on end-of-support ones, folded paths', async () => {
    await setup();
    const lang = await screen.findByRole('region', { name: 'LANG' });
    const node = within(lang).getByText('Node.js').closest('.dj-env-tool') as HTMLElement;
    expect(within(node).getAllByText('DEFAULT')).toHaveLength(1);
    expect(within(node).getAllByText('OLD')).toHaveLength(2);
    expect(within(node).getByText('~\\…\\nvm\\v24.12.0')).toBeTruthy();
    const go = within(lang).getByText('Go').closest('.dj-env-tool') as HTMLElement;
    expect(within(go).queryByText('DEFAULT')).toBeNull();
    expect(within(go).queryByText('OLD')).toBeNull();
    for (const l of ['PKG', 'BUILD', 'VM', 'AI', 'DB', 'TOOLS', 'UNKNOWN']) expect(screen.getByRole('region', { name: l })).toBeTruthy();
    expect(screen.getByText('认不出')).toBeTruthy();
    expect(within(node).getByText('两个管理器')).toBeTruthy();
  });

  it('clicking a row selects it: the strip shows path, size, OLD, COPY PATH; SHOW IN DISK', async () => {
    await setup();
    const row = (await screen.findAllByRole('button', { name: /18\.20\.8/ }))[0];
    fireEvent.click(row);
    expect(row.getAttribute('aria-pressed')).toBe('true');
    const s = within(strip());
    expect(s.getByText('v18.20.8').tagName).toBe('B');
    expect(s.getByText('81 MB')).toBeTruthy();
    expect(s.getByText('OLD')).toBeTruthy();
    expect(s.getByRole('button', { name: /SHOW IN DISK/ })).toBeTruthy();
    const write = vi.fn(() => Promise.resolve());
    Object.defineProperty(navigator, 'clipboard', { value: { writeText: write }, configurable: true });
    fireEvent.click(s.getByRole('button', { name: /COPY PATH/ }));
    expect(write).toHaveBeenCalledWith('C:\\Users\\me\\AppData\\Roaming\\nvm\\v18.20.8');
  });

  it('a data chip selects too, and the unknown row; ASK asks the Agent 「这是什么」 with that folder as context', async () => {
    const { agent } = await setup();
    expect(agent.get().context).toBeNull();
    fireEvent.click(await screen.findByRole('button', { name: /pnpm store/ }));
    expect(within(strip()).getByText('store')).toBeTruthy();
    const u = screen.getByTitle('C:\\Users\\me\\.wdm');
    fireEvent.click(u);
    expect(within(strip()).getByText('.wdm')).toBeTruthy();
    expect(within(strip()).getByText('712 MB')).toBeTruthy();
    // the selection is the prompt's context chip
    expect(agent.get().context).toMatchObject({ label: '.WDM', path: 'C:\\Users\\me\\.wdm', driveId: 'C:' });
    const spy = vi.spyOn(mockApi.agent, 'ask');
    fireEvent.click(within(u).getByRole('button', { name: /ASK/ }));
    await vi.waitFor(() => expect(agent.get().panel).toBe('open'));
    expect(spy).toHaveBeenCalledWith('这是什么', expect.objectContaining({ label: '.WDM', path: 'C:\\Users\\me\\.wdm' }));
  });

  it('SHOW IN DISK picks the drive, selects the node in DISK and goes there', async () => {
    const base = await mockApi.env.report();
    const users = (await mockApi.scan.children('C:', 0, 'alloc', true, 0, 50)).rows.find((r) => r.name === 'Users')!;
    const report: EnvReport = structuredClone(base);
    const first = report.groups[0].tools[0].versions[0];
    first.ref = { driveId: 'C:', nodeId: users.id };
    const { disk, go } = await setup(withReport(async () => report));
    const row = (await screen.findAllByRole('button', { name: /24\.12\.0/ }))[0];
    fireEvent.click(row);
    fireEvent.click(within(strip()).getByRole('button', { name: /SHOW IN DISK/ }));
    expect(go).toHaveBeenCalledWith('disk');
    expect(disk.get().current).toBe('C:');
    expect(disk.view('C:').sel).toEqual({ kind: 'node', id: users.id });
  });

  it('C: not scanned: hint and SCAN C:, sizes are —, no unknown module; SCAN goes to DISK and starts that scan', async () => {
    resetMockBackend({ state: 'first', nodes: 4000, speed: 50 });
    const { disk, go } = await setup();
    await screen.findByRole('region', { name: 'LANG' });
    expect(screen.getByText(/C: 还没扫过：先扫一遍才有大小和认不出来的文件夹/)).toBeTruthy();
    expect(screen.queryByRole('region', { name: 'UNKNOWN' })).toBeNull();
    const lang = screen.getByRole('region', { name: 'LANG' });
    expect(within(lang).getAllByText('—').length).toBeGreaterThan(10);
    expect(lang.querySelectorAll('.dj-env-bar i')).toHaveLength(0);
    fireEvent.click(screen.getByRole('button', { name: /SCAN C:/ }));
    expect(go).toHaveBeenCalledWith('disk');
    expect(disk.get().run?.driveId).toBe('C:');
  });

  it('reloads when a scan finishes: sizes appear', async () => {
    resetMockBackend({ state: 'first', nodes: 4000, speed: 50 });
    const { disk } = await setup();
    await screen.findByText(/还没扫过/);
    fireEvent.click(screen.getByRole('button', { name: /SCAN C:/ }));
    await vi.waitFor(() => expect(disk.get().summaries['C:']).toBeTruthy(), { timeout: 5000 });
    await vi.waitFor(() => expect(screen.queryByText(/还没扫过/)).toBeNull());
    expect(screen.getByRole('region', { name: 'UNKNOWN' })).toBeTruthy();
    expect(screen.getByText('认不出')).toBeTruthy();
  });

  it('error: message and RETRY', async () => {
    const report = vi.fn<() => Promise<EnvReport>>().mockRejectedValueOnce({ code: 'io', message: 'boom' });
    report.mockResolvedValue(await mockApi.env.report());
    await setup(withReport(report));
    expect(await screen.findByText(/boom/)).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: 'RETRY' }));
    expect(await screen.findByRole('region', { name: 'LANG' })).toBeTruthy();
    expect(report).toHaveBeenCalledTimes(2);
  });

  it('loading: a quiet state until the report arrives', async () => {
    let done!: (r: EnvReport) => void;
    await setup(withReport(() => new Promise((r) => { done = r; })));
    expect(await screen.findByText(/正在看/)).toBeTruthy();
    done(await mockApi.env.report());
    expect(await screen.findByRole('region', { name: 'LANG' })).toBeTruthy();
  });
});
