// The top bar is the window's title bar (decorations: false). Ported from topBar() / winControls() in design/src/lib/shell.mjs.
//
// Dragging: Tauri's injected drag script (crates/tauri/src/window/scripts/drag.js) starts a drag on mousedown on an element
// carrying data-tauri-drag-region and, on Windows, toggles maximise on a double-click (e.detail === 2 → internal_toggle_maximize).
// A bare attribute only reacts when that element itself is the event target (2.11+ also skips clickable descendants;
// older 2.x only looks at e.target), so it goes on every non-interactive surface: the bar, the brand (children have
// pointer-events:none), the spacer. Buttons, chips and tabs carry no attribute and stay clickable.
import { useEffect, useRef, useState, type KeyboardEvent } from 'react';
import { api } from '../api';
import type { Drive, UpdateInfo } from '../api/types';
import { PAGES, type Page } from '../lib/nav';
import { isSystemDrive } from '../lib/drives';
import { formatSize, litBlocks } from '../lib/size';
import { Mark, WinIcon } from './icons';

const DRAG = { 'data-tauri-drag-region': '' };

function Meter({ on }: { on: number }) {
  return (
    <span className="dj-meter" aria-hidden="true">
      {Array.from({ length: 12 }, (_, i) => <i key={i} className={i < on ? 'is-on' : undefined} />)}
    </span>
  );
}

function DriveChip({ d, on, onPick }: { d: Drive; on: boolean; onPick: () => void }) {
  const free = d.totalBytes - d.usedBytes;
  return (
    <button type="button" className={`pk-chip dj-drive${on ? ' is-on' : ''}`} aria-pressed={on}
      aria-label={`${d.letter} 已用 ${formatSize(d.usedBytes)}，剩 ${formatSize(free)}`} onClick={onPick}>
      {d.letter}
      <Meter on={litBlocks(d.usedBytes, d.totalBytes, 12)} />
      {on && <span className="dj-code">{formatSize(free)}</span>}
    </button>
  );
}

/** CLEAN works on C: or on every other drive at once (decided 2026-12-13): the others are one chip. */
function OthersChip({ ds, on, onPick }: { ds: Drive[]; on: boolean; onPick: () => void }) {
  const used = ds.reduce((a, d) => a + d.usedBytes, 0), total = ds.reduce((a, d) => a + d.totalBytes, 0);
  const names = ds.map((d) => d.letter).join(' ');
  return (
    <button type="button" className={`pk-chip dj-drive${on ? ' is-on' : ''}`} aria-pressed={on} title={names}
      aria-label={`其他盘 ${names} 已用 ${formatSize(used)}，剩 ${formatSize(total - used)}`} onClick={onPick}>
      OTHERS
      <Meter on={litBlocks(used, total, 12)} />
      {on && <span className="dj-code">{formatSize(total - used)}</span>}
    </button>
  );
}

export const tabId = (p: Page) => `dj-tab-${p}`;
export const STAGE_ID = 'dj-stage';

function Tabs({ page, go, pending }: { page: Page; go: (p: Page) => void; pending: number }) {
  const refs = useRef<Partial<Record<Page, HTMLButtonElement | null>>>({});
  const onKey = (e: KeyboardEvent) => {
    const i = PAGES.indexOf(page);
    const j = e.key === 'ArrowRight' ? (i + 1) % PAGES.length : e.key === 'ArrowLeft' ? (i - 1 + PAGES.length) % PAGES.length
      : e.key === 'Home' ? 0 : e.key === 'End' ? PAGES.length - 1 : -1;
    if (j < 0) return;
    e.preventDefault();
    go(PAGES[j]);
    refs.current[PAGES[j]]?.focus();
  };
  return (
    <div className="pk-seg pk-tabs dj-tabs" role="tablist" aria-label="页面" onKeyDown={onKey}>
      {PAGES.map((p) => (
        <button key={p} ref={(el) => { refs.current[p] = el; }} type="button" role="tab" id={tabId(p)}
          aria-selected={p === page} aria-controls={STAGE_ID} tabIndex={p === page ? 0 : -1}
          className={p === page ? 'is-on' : undefined} onClick={() => go(p)}>
          {p.toUpperCase()}{p === 'agent' && pending > 0 && <em aria-label={`${pending} 张等你`}> {pending}</em>}
        </button>
      ))}
    </div>
  );
}

function WinControls() {
  const [max, setMax] = useState(false);
  useEffect(() => {
    let off: (() => void) | undefined, gone = false;
    const sync = () => { api.win.isMaximized().then((m) => { if (!gone) setMax(m); }, () => {}); };
    sync();
    api.win.onResized(sync).then((u) => { if (gone) u(); else off = u; }, () => {});
    return () => { gone = true; off?.(); };
  }, []);
  return (
    <span className="dj-win">
      <button type="button" className="pk-btn pk-btn--ghost pk-btn--sm pk-btn--square" aria-label="最小化" onClick={() => void api.win.minimize()}><WinIcon k="min" /></button>
      <button type="button" className="pk-btn pk-btn--ghost pk-btn--sm pk-btn--square" aria-label={max ? '还原' : '最大化'} onClick={() => void api.win.toggleMaximize()}><WinIcon k={max ? 'restore' : 'max'} /></button>
      <button type="button" className="pk-btn pk-btn--ghost pk-btn--sm pk-btn--square dj-win-close" aria-label="关闭" onClick={() => void api.win.close()}><WinIcon k="close" /></button>
    </span>
  );
}

export interface TopBarProps {
  page: Page;
  go: (p: Page) => void;
  drives: Drive[];
  drive: string | null;
  pickDrive: (id: string) => void;
  /** Cards the Agent waits on you for: the AGENT tab's badge. */
  pending?: number;
  /** Receives the element pages portal their right-end content into. */
  rightRef: (el: HTMLElement | null) => void;
  /** A downloaded update waits (ready, not dismissed with LATER): the UPDATE mark leads to SET → ABOUT. */
  update?: UpdateInfo | null;
}

export function TopBar({ page, go, drives, drive, pickDrive, rightRef, pending = 0, update = null }: TopBarProps) {
  const others = page === 'clean' ? drives.filter((d) => !isSystemDrive(d)) : [];
  const chips = others.length ? drives.filter(isSystemDrive) : drives;
  const onOther = others.find((d) => d.id === drive);
  const ready = update && !update.dismissed && update.status.state === 'ready' ? update.status.version : null;
  return (
    <header className="dj-top" {...DRAG}>
      <span className="dj-brand" {...DRAG}><Mark /><b>DEVJANITOR</b></span>
      {chips.map((d) => <DriveChip key={d.id} d={d} on={d.id === drive} onPick={() => pickDrive(d.id)} />)}
      {others.length > 0 && <OthersChip ds={others} on={!!onOther} onPick={() => { if (!onOther) pickDrive(others[0].id); }} />}
      <Tabs page={page} go={go} pending={pending} />
      <span className="dj-sp" {...DRAG} />
      <span className="dj-slot" ref={rightRef} />
      {ready && (
        <button type="button" className="pk-chip pk-chip--sm is-on dj-update" data-update="mark" aria-label={`有新版本 ${ready}，去设置`} onClick={() => go('set')}>
          UPDATE <span className="dj-code">{ready}</span>
        </button>
      )}
      <WinControls />
    </header>
  );
}
