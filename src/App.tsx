// The window: top bar · stage · strip (direction A, see docs/architecture.md「视觉」). Pages fill the stage and the two slots.
import { useCallback, useEffect, useState, type ReactNode } from 'react';
import { api } from './api';
import type { AppInfo, Drive, ThemePref } from './api/types';
import { useHashPage, type Page } from './lib/nav';
import { cachePref, cachedPref, useTheme } from './lib/theme';
import { SlotContext, type SlotTargets } from './shell/Slots';
import { Strip } from './shell/Strip';
import { STAGE_ID, TopBar, tabId } from './shell/TopBar';
import { DiskPage } from './pages/DiskPage';
import { SetPage } from './pages/SetPage';
import { Later } from './pages/Later';

const defaultDrive = (ds: Drive[]) => (ds.find((d) => d.letter.toUpperCase() === 'C:') ?? ds[0])?.id ?? null;

export function App() {
  const [page, go] = useHashPage();
  const [pref, setPrefState] = useState<ThemePref>(cachedPref);
  const theme = useTheme(pref);
  const [info, setInfo] = useState<AppInfo | null>(null);
  const [drives, setDrives] = useState<Drive[]>([]);
  const [drive, setDrive] = useState<string | null>(null);
  // The top bar's chips switch between drives that have a scan (design: none before the first scan, R1-Disk-First).
  // Nothing is scanned until Phase 3–4, so the list stays empty.
  const scanned: Drive[] = [];
  const [picked, setPicked] = useState<ReadonlySet<string>>(new Set());
  const [slots, setSlots] = useState<SlotTargets>({});
  const topRight = useCallback((el: HTMLElement | null) => setSlots((s) => (s.topRight === el ? s : { ...s, topRight: el })), []);
  const stripLeft = useCallback((el: HTMLElement | null) => setSlots((s) => (s.stripLeft === el ? s : { ...s, stripLeft: el })), []);

  useEffect(() => {
    let live = true;
    api.settingsGet().then((s) => { if (live) { setPrefState(s.theme); cachePref(s.theme); } }, (e) => console.warn('settings_get', e));
    api.appInfo().then((i) => { if (live) setInfo(i); }, (e) => console.warn('app_info', e));
    api.drivesList().then((ds) => {
      if (!live) return;
      setDrives(ds);
      const d = defaultDrive(ds);
      setDrive(d);
      setPicked(new Set(d ? [d] : []));
    }, (e) => console.warn('drives_list', e));
    return () => { live = false; };
  }, []);

  const setPref = useCallback((p: ThemePref) => {
    setPrefState(p);
    cachePref(p);
    api.settingsSet({ theme: p }).then((s) => { setPrefState(s.theme); cachePref(s.theme); }, (e) => console.warn('settings_set', e));
  }, []);

  const toggle = useCallback((id: string) => setPicked((s) => {
    const n = new Set(s);
    if (!n.delete(id)) n.add(id);
    return n;
  }), []);

  const stage: Record<Page, ReactNode> = {
    disk: <DiskPage drives={drives} picked={picked} toggle={toggle} />,
    clean: <Later label="CLEAN" phase={5} />,
    env: <Later label="ENV" phase={6} />,
    agent: <Later label="AGENT" phase={7} />,
    set: <SetPage pref={pref} setPref={setPref} info={info} />,
  };

  return (
    <div className="pk pk-dots dj" data-theme={theme}>
      <SlotContext.Provider value={slots}>
        <TopBar page={page} go={go} drives={scanned} drive={drive} pickDrive={setDrive} rightRef={topRight} />
        <main className="dj-stage" id={STAGE_ID} role="tabpanel" aria-labelledby={tabId(page)}>{stage[page]}</main>
        <Strip leftRef={stripLeft} />
      </SlotContext.Provider>
    </div>
  );
}
