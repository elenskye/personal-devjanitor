// The SCAN module top-left while a scan runs or after it failed: RUN (R1-Disk-Scan), the walk fallback with the folders
// it can't read (R1-Disk-Slow), ERROR with one human sentence + the technical details (R1-Disk-Error).
import { useEffect, useState } from 'react';
import type { Drive, Mode } from '../../api/types';
import { formatCount, formatSize, formatTook } from '../../lib/size';
import { progressFrac, type DiskStore, type Fail, type Run } from './store';
import { copyText } from '../../lib/clipboard';

const N = 28; // blocks

function Blocks({ frac, still, stopAt }: { frac: number; still?: boolean; stopAt?: boolean }) {
  const on = Math.floor(frac * N);
  return (
    <div className={`pk-blocks${still ? ' pk-blocks--still dj-dead' : ''}`} style={{ ['--pk-n' as string]: N }} aria-hidden="true">
      {Array.from({ length: N }, (_, i) => (
        <i key={i} className={i < on ? 'is-on' : i === on ? (stopAt ? 'dj-stop' : still ? undefined : 'is-head') : undefined}
          style={i < on && !still ? { animationDelay: `${(i * 0.07).toFixed(2)}s` } : undefined} />))}
    </div>
  );
}

function useNow(ms: number) {
  const [now, setNow] = useState(Date.now);
  useEffect(() => { const t = setInterval(() => setNow(Date.now()), ms); return () => clearInterval(t); }, [ms]);
  return now;
}

const via = (src: 'mft' | 'walk') => (src === 'mft' ? 'MFT' : '普通遍历');

export function ScanRun({ store, run, drive }: { store: DiskStore; run: Run; drive: Drive }) {
  const now = useNow(200);
  const p = run.progress;
  const frac = progressFrac(p, drive.usedBytes);
  const walk = p ? p.at !== null : !drive.fast;
  const slow = walk && drive.fast; // the MFT was planned: admin was refused
  const pct = Math.floor(frac * 100);
  const gap = Math.max(0, drive.usedBytes - (p?.bytes ?? 0));
  const denied = p?.denied ?? [];
  return (
    <section className={`pk-mod pk-mod--run dj-scan${slow ? ' dj-scan--slow' : ''}`} aria-label="扫描">
      <p className="pk-mod-head"><span className="pk-mod-label">SCAN</span><span className="pk-mod-note dj-code">{drive.letter} · {via(walk ? 'walk' : 'mft')}</span></p>
      <div className="dj-scan-top"><span className="pk-state">RUN</span><b className="pk-readout pk-readout--num" aria-label={`${pct}%`}>{pct}%</b></div>
      <Blocks frac={frac} />
      <div className="dj-scan-read">
        <div><span>FILES</span><b className="pk-readout pk-readout--num">{formatCount(p?.entries ?? 0)}</b></div>
        <div><span>TIME</span><b className="pk-readout pk-readout--num">{formatTook(now - run.startedAt)}</b></div>
      </div>
      <p className="dj-scan-at">
        <i className="pk-i pk-i--folder pk-i--12" />
        <span className="dj-code">{p?.at ?? (p?.phase === 'build' ? '建树' : `读 ${drive.letter} 的 MFT`)}</span>
        <span className="dj-sp" />
        <button type="button" className={`pk-btn pk-btn--sm${slow ? ' pk-btn--ghost' : ''}`} onClick={() => store.stop()}><i className="pk-i pk-i--stop" />STOP</button>
      </p>
      {slow && (
        <>
          <div className="pk-tree dj-scan-denied" aria-label="读不了">
            {denied.map((d) => <div key={d} className="pk-row"><i className="pk-i pk-i--lock pk-i--12" /><span className="pk-row-name dj-code">{d}</span><span className="dj-code">读不了</span></div>)}
            {(p?.deniedCount ?? 0) > denied.length && <div className="pk-row"><i className="pk-i pk-i--lock pk-i--12" /><span className="pk-row-name dj-code">还有 {p!.deniedCount! - denied.length} 个</span><span className="dj-code">读不了</span></div>}
            <div className="pk-row dj-scan-sum"><span className="dj-sw dj-lock" aria-hidden="true" /><span className="pk-row-name dj-name">差额</span><span className="dj-code">{formatSize(gap)}</span></div>
          </div>
          <div className="dj-scan-foot">
            <span className="dj-scan-hint"><i className="pk-i pk-i--shield pk-i--12" />没有管理员权限 · 慢</span>
            <span className="dj-sp" />
            <button type="button" className="pk-btn pk-btn--primary pk-btn--sm" onClick={() => store.rescanAsAdmin()}><i className="pk-i pk-i--shield" />RESCAN AS ADMIN</button>
          </div>
        </>
      )}
    </section>
  );
}

/** One sentence per error code (technical details go to the log box). */
export const SCAN_ERR: Record<string, string> = {
  helper: '扫描助手中途退出了',
  uacDenied: '没给管理员权限，读不了 MFT',
  refused: '扫描助手没连上',
  ntfs: '这块盘的 MFT 读不懂',
  io: '读盘的时候出错了',
  db: '扫描结果存不进数据库',
  noDataDir: '找不到 App 的数据文件夹',
  dbTooNew: '数据库是更新版本的 DevJanitor 写的',
  notScanned: '这块盘还没扫过',
  unsupported: '这里扫不了这块盘',
};

/** RETRY asks Windows for admin again when the helper is gone (or was refused) on an MFT drive. */
export const retryAsksUac = (f: Fail, drive: Drive, mode: Mode | null) => drive.fast && mode !== 'sandbox' && (f.code === 'helper' || f.code === 'uacDenied' || f.code === 'refused');

export function ScanError({ store, fail, drive, mode }: { store: DiskStore; fail: Fail; drive: Drive; mode: Mode | null }) {
  const log = `${fail.message}`;
  const uac = retryAsksUac(fail, drive, mode);
  return (
    <section className="pk-mod pk-mod--err dj-scan dj-scan--err" aria-label="扫描出错">
      <p className="pk-mod-head"><span className="pk-mod-label">SCAN</span><span className="pk-mod-note dj-code">{drive.letter} · {via(fail.source)}</span>
        {/* app only: put the error away and keep using the previous map */}
        {store.get().summaries[drive.id] && <button type="button" className="pk-btn pk-btn--ghost pk-btn--sm pk-btn--square" aria-label="先不管，用上一次的" onClick={() => store.dismiss(drive.id)}><i className="pk-i pk-i--x" /></button>}</p>
      <div className="dj-scan-top"><span className="pk-state pk-state--err">ERROR</span><b>{fail.frac === null ? '–' : `${Math.round(fail.frac * 100)}%`}</b></div>
      <Blocks frac={fail.frac ?? 0} still stopAt={fail.frac !== null} />
      <p className="dj-scan-what"><i className="pk-i pk-i--bang" /><span className="dj-name">{SCAN_ERR[fail.code] ?? '扫描出错了'}</span></p>
      <pre className="dj-scan-log">{log}</pre>
      <div className="dj-scan-foot">
        <button type="button" className="pk-btn pk-btn--ghost pk-btn--sm" onClick={() => copyText(`${drive.letter} · ${via(fail.source)} · ${fail.code}\n${log}`).then(() => store.notify('已复制', 'ok'), () => store.notify('复制不了', 'bad'))}>
          <i className="pk-i pk-i--file" />COPY</button>
        <span className="dj-sp" />
        <button type="button" className="pk-btn pk-btn--primary" onClick={() => store.retry(drive.id)}>{uac && <i className="pk-i pk-i--shield" />}RETRY</button>
      </div>
    </section>
  );
}
