// ONE-CLICK (R1-Clean) over the shown drives (C:, or all others as one list): the band of blocks (every item at its share; green = checked, hatched = in use), four group
// modules with tri-state group checks, and in the strip: checked size · count / total,「直接删」, CLEAN. CLEAN asks once
// in place (CONFIRM, 3 s); while it runs the strip shows the progress. After a run the result (R1-Clean-Done) sits on
// top and the groups below are what is left, defaults checked again, empty groups shut.
import { useLayoutEffect, useMemo, useRef, useState } from 'react';
import { CLEAN_GROUPS, type CleanGroup, type CleanItem, type Drive } from '../../api/types';
import { formatSize } from '../../lib/size';
import { ConfirmButton } from '../../shell/ConfirmButton';
import { Slot } from '../../shell/Slots';
import { Result } from './Result';
import { checkable, groupState, merge, totals } from './select';
import { Blocks, GroupHead, ItemRow, label } from './parts';
import { useClean, type CleanStore } from './store';

function useWidth<T extends HTMLElement>() {
  const ref = useRef<T>(null);
  const [w, setW] = useState(0);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const set = () => setW(el.clientWidth);
    set();
    const ro = new ResizeObserver(set);
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  return [ref, w] as const;
}

function Band({ items, picks }: { items: CleanItem[]; picks: ReadonlySet<string> }) {
  const [ref, w] = useWidth<HTMLDivElement>();
  const all = items.reduce((a, i) => a + i.bytes, 0);
  const on = totals(items, picks).on;
  return (
    <div ref={ref} className="dj-cl-band" role="img" aria-label={`能清的 ${formatSize(all)}，勾上 ${formatSize(on)}`}>
      {CLEAN_GROUPS.map((g) => {
        const its = items.filter((i) => i.group === g);
        const gb = its.reduce((a, i) => a + i.bytes, 0);
        if (!gb) return null;
        return (
          <span key={g} className="dj-cl-bg" style={{ flex: `${gb} 1 0` }}>
            {its.map((i) => {
              const px = all > 0 ? (i.bytes / all) * w : 0;
              const cls = `dj-cl-b${picks.has(i.id) && checkable(i) ? ' is-on' : ''}${i.inUse ? ' is-use' : ''}`;
              return (
                <span key={i.id} className={cls} style={{ flex: `${i.bytes} 1 0` }} title={`${label(i)} ${formatSize(i.bytes)}`}>
                  {px >= 70 && <><span className="dj-code">{label(i)}</span><span className="dj-code dj-cl-bs">{formatSize(i.bytes)}</span></>}
                </span>);
            })}
          </span>);
      })}
    </div>
  );
}

function Group({ store, driveIds, g, items, picks, idleDays, done }: { store: CleanStore; driveIds: string[]; g: CleanGroup; items: CleanItem[]; picks: ReadonlySet<string>; idleDays: number; done: boolean }) {
  const shut = useClean(store, (s) => s.shut[g]);
  const its = items.filter((i) => i.group === g);
  if (!its.length) return null;
  const t = totals(items, picks, g);
  const open = done ? (shut === undefined ? t.on > 0 : !shut) : true;
  const admin = its.some((i) => i.admin);
  const note = g === 'proj' ? <span className="dj-cl-thr" title={`超过 ${idleDays} 天没动的项目默认勾上`}><i className="pk-i pk-i--clock pk-i--12" />{idleDays} 天</span> : undefined;
  return (
    <section className={`pk-mod${open ? '' : ' is-shut'}`} aria-label={GROUPLABEL[g]}>
      <GroupHead g={g} state={groupState(items, picks, g)} on={t.on} total={t.all} can={its.some(checkable)} toggle={() => store.toggleGroup(driveIds, g)} note={note}
        open={done ? { open, set: (o) => store.setShut(g, !o) } : undefined} />
      {open && (
        <>
          <div className="dj-cl-rows">
            {its.map((i) => <ItemRow key={i.id} i={i} on={picks.has(i.id)} idleDays={idleDays} drive={driveIds.length > 1} toggle={() => store.toggle(i.id)} />)}
          </div>
          {admin && (
            <p className="dj-cl-admin t-small"><i className="pk-i pk-i--shield pk-i--12" />ADMIN 的要管理员权限，每次开 App 问一次「是」</p>)}
        </>)}
    </section>
  );
}
const GROUPLABEL: Record<CleanGroup, string> = { proj: '项目依赖和构建产物', dl: '下载缓存', app: 'App 缓存', sys: '系统', agent: 'Agent 加的' };

export function OneClick({ store, drives, idleDays }: { store: CleanStore; drives: Drive[]; idleDays: number }) {
  const ids = drives.map((d) => d.id);
  const has = (d: string | undefined) => !!d && ids.includes(d);
  const all = useClean(store, (s) => s.one);
  const run = useClean(store, (s) => (has(s.run?.driveIds[0]) ? s.run : null));
  const anyRun = useClean(store, (s) => !!s.run);
  const report = useClean(store, (s) => (has(s.report?.parts[0].driveId) ? s.report : null));
  const key = ids.join(' ');
  const { items: list, picks, ready, checking, errors } = useMemo(() => {
    const ones = key.split(' ').flatMap((driveId) => (all[driveId] ? [{ driveId, ...all[driveId] }] : []));
    return { ...merge(ones), ready: ones.some((o) => o.items), checking: ones.some((o) => o.checking), errors: ones.filter((o) => o.error) };
  }, [all, key]);
  const items = ready ? list : null;

  const bad = errors.map((o) => <section key={o.driveId} className="pk-mod pk-mod--err"><p className="pk-mod-head"><span className="pk-mod-label">ONE-CLICK</span></p><p className="dj-cl-msg">{ids.length > 1 ? `${o.driveId} ` : ''}读不出能清的：{o.error}</p></section>);
  let body;
  if (!items) body = errors.length ? null : <p className="dj-cl-msg dj-code">…</p>;
  else if (!items.length && !report) body = <section className="pk-mod"><p className="pk-mod-head"><span className="pk-mod-label">ONE-CLICK</span><span className="dj-name">一键清理</span></p><p className="dj-cl-msg">{drives.map((d) => d.letter).join(' ')} 上没有一键能清的</p></section>;
  else {
    const g = (id: CleanGroup) => <Group key={id} store={store} driveIds={ids} g={id} items={items!} picks={picks} idleDays={idleDays} done={!!report} />;
    body = report
      ? <><Result store={store} report={report} drives={drives} /><div className="dj-cl-cols"><div className="dj-cl-col">{g('proj')}</div><div className="dj-cl-col">{g('dl')}{g('app')}{g('sys')}{g('agent')}</div></div></>
      : <><Band items={items!} picks={picks} /><div className="dj-cl-cols"><div className="dj-cl-col">{g('proj')}{g('sys')}</div><div className="dj-cl-col">{g('dl')}{g('app')}{g('agent')}</div></div></>;
  }

  const t = totals(items ?? [], picks);
  const inUse = (items ?? []).some((i) => i.inUse);
  const p = run?.progress;
  return (
    <>
      <div className="dj-cl-main">{bad}{body}</div>
      <Slot name="stripLeft">
        {items && (run
          ? <span className="dj-cl-runbar" role="status" aria-label="正在清理">
              <span className="pk-state">RUN</span><Blocks frac={p && p.total ? p.done / p.total : 0} n={14} />
              <span className="dj-code">{p ? `${p.done} / ${p.total}` : '…'}</span><span className="dj-size">{formatSize(p?.freedBytes ?? 0)}</span>
            </span>
          : <span className="dj-cl-sum"><span className="dj-size">{formatSize(t.on)}</span><span className="dj-code">{t.count} 项 / {formatSize(t.all)}</span></span>)}
        {items && <span className="dj-cl-hard" title="一键清理直接删，不进回收站（进回收站腾不出空间）"><i className="pk-i pk-i--bang pk-i--12" />直接删</span>}
        {items && <ConfirmButton key={ids.join()} label="CLEAN" busyLabel="CLEANING…" tone="primary" disabled={!t.count || (anyRun && !run)} busy={!!run} onConfirm={() => store.run(ids)} />}
        {items && inUse && !run && (
          <button type="button" className={`pk-btn pk-btn--ghost pk-btn--sm${checking ? ' is-off' : ''}`} aria-busy={checking} title="在用的关掉以后，再查一次"
            onClick={() => void store.recheck(ids)}><i className="pk-i pk-i--undo pk-i--12" />RECHECK</button>)}
      </Slot>
    </>
  );
}
