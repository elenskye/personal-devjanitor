// The window: top bar · stage · strip (direction A, see docs/architecture.md「视觉」). Pages fill the stage and the two slots.
import { useCallback, useEffect, useState, type ReactNode } from 'react';
import { api as defaultApi } from './api';
import type { Api, AppInfo, Settings, ThemePref, UpdateInfo } from './api/types';
import { drivesIn } from './lib/drives';
import { useHashPage, type Page } from './lib/nav';
import { cachePref, cachedPref, useTheme } from './lib/theme';
import { SlotContext, type SlotTargets } from './shell/Slots';
import { Strip } from './shell/Strip';
import { STAGE_ID, TopBar, tabId } from './shell/TopBar';
import { DiskPage } from './pages/disk/DiskPage';
import { DiskStore, useDisk } from './pages/disk/store';
import { CleanPage } from './pages/clean/CleanPage';
import { CleanStore } from './pages/clean/store';
import { AppsPage } from './pages/apps/AppsPage';
import { AppsStore } from './pages/apps/store';
import { EnvPage } from './pages/env/EnvPage';
import { EnvStore } from './pages/env/store';
import { SetPage } from './pages/SetPage';
import { AgentPage } from './pages/agent/AgentPage';
import { AgentPanel } from './pages/agent/Panel';
import { AgentStore, selectPending, useAgent } from './pages/agent/store';
import { ModelContext } from './pages/agent/Who';

export function App({ api = defaultApi }: { api?: Api }) {
  const [page, go] = useHashPage();
  const [pref, setPrefState] = useState<ThemePref>(cachedPref);
  const theme = useTheme(pref);
  const [info, setInfo] = useState<AppInfo | null>(null);
  // DISK's state outlives the page: switching to SET and back keeps the map, the tree and a running scan
  const [disk] = useState(() => new DiskStore(api));
  const [clean] = useState(() => new CleanStore(api, disk));
  const [apps] = useState(() => new AppsStore(api, disk));
  const [env] = useState(() => new EnvStore(api));
  const [agent] = useState(() => new AgentStore(api));
  const pending = useAgent(agent, selectPending);
  const model = useAgent(agent, (s) => s.model);
  const [settings, setSettings] = useState<Settings | null>(null);
  const [update, setUpdate] = useState<UpdateInfo | null>(null);
  const drives = useDisk(disk, (s) => s.drives);
  const current = useDisk(disk, (s) => s.current);
  // The top bar's chips switch drives; none before anything is scanned or scanning (R1-Disk-First)
  const anyScan = useDisk(disk, (s) => !!s.run || Object.keys(s.summaries).length > 0 || Object.keys(s.fails).length > 0);
  const [slots, setSlots] = useState<SlotTargets>({});
  const topRight = useCallback((el: HTMLElement | null) => setSlots((s) => (s.topRight === el ? s : { ...s, topRight: el })), []);
  const stripLeft = useCallback((el: HTMLElement | null) => setSlots((s) => (s.stripLeft === el ? s : { ...s, stripLeft: el })), []);

  useEffect(() => {
    let live = true;
    disk.start();
    agent.onCardEnd = (c) => {
      if (c.kind === 'command') void disk.refresh(drivesIn(c.command, disk.get().drives), c.state === 'done');
      else if (c.state === 'done') void disk.refresh([c.from.slice(0, 2), c.to.slice(0, 2)]);
    };
    void agent.start();
    api.settingsGet().then((s) => { if (live) { setSettings(s); setPrefState(s.theme); cachePref(s.theme); } }, (e) => console.warn('settings_get', e));
    api.appInfo().then((i) => { if (live) setInfo(i); }, (e) => console.warn('app_info', e));
    // The self-update: the state once, then every change; an event that beats the first answer wins.
    let off: (() => void) | undefined;
    let got = false;
    api.update.onStatus((u) => { got = true; if (live) setUpdate(u); }).then((u) => { if (live) off = u; else u(); }, (e) => console.warn('update://status', e));
    api.update.status().then((u) => { if (live && !got) setUpdate(u); }, (e) => console.warn('update_status', e));
    return () => { live = false; off?.(); };
  }, [api, disk, agent]);

  const setPref = useCallback((p: ThemePref) => {
    setPrefState(p);
    cachePref(p);
    api.settingsSet({ theme: p }).then((s) => { setSettings(s); setPrefState(s.theme); cachePref(s.theme); }, (e) => console.warn('settings_set', e));
  }, [api]);
  /** SET's CLEAN / PRIVACY: saved as they change; what is private or cleanable may differ after, so every drive refetches. */
  const saveSettings = useCallback(async (patch: Partial<Settings>) => {
    const s = await api.settingsSet(patch);
    setSettings(s);
    disk.touchAll();
    return s;
  }, [api, disk]);

  const stage: Record<Page, ReactNode> = {
    disk: <DiskPage store={disk} agent={agent} theme={theme} />,
    clean: <CleanPage store={clean} disk={disk} settings={settings} />,
    apps: <AppsPage store={apps} disk={disk} go={go} />,
    env: <EnvPage store={env} disk={disk} agent={agent} go={go} />,
    agent: <AgentPage agent={agent} disk={disk} theme={theme} go={go} />,
    set: <SetPage pref={pref} setPref={setPref} info={info} settings={settings} save={saveSettings} api={api} agent={agent} update={update} />,
  };

  return (
    <div className="pk pk-dots dj" data-theme={theme}>
      <ModelContext.Provider value={model}>
      <SlotContext.Provider value={slots}>
        <TopBar page={page} go={go} drives={anyScan ? drives : []} drive={current} pickDrive={(id) => { disk.pickDrive(id); if (page !== 'clean') go('disk'); }} rightRef={topRight} pending={pending} update={update} />
        <main className="dj-stage" id={STAGE_ID} role="tabpanel" aria-labelledby={tabId(page)}>{stage[page]}{page !== 'agent' && page !== 'set' && <AgentPanel agent={agent} go={go} />}</main>
        <Strip leftRef={stripLeft} agent={agent} page={page} go={go} />
      </SlotContext.Provider>
      </ModelContext.Provider>
    </div>
  );
}
