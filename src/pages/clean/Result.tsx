// The result of a one-click run (R1-Clean-Done): what was freed, the drive before → after as 48 blocks, and what was
// skipped, grouped by reason (in use · protected · private · gone · failed) with the program / the error.
import type { ReactNode } from 'react';
import type { Drive, SkipReason } from '../../api/types';
import { formatSize, formatTook } from '../../lib/size';
import { label } from './parts';
import type { CleanStore, Report } from './store';

const N = 48;
const ORDER: SkipReason[] = ['inUse', 'protected', 'private', 'gone', 'failed'];
const TAG: Record<SkipReason, ReactNode> = {
  inUse: <em className="pk-tag">IN USE</em>,
  protected: <em className="pk-tag"><i className="pk-i pk-i--lock pk-i--12" />LOCK</em>,
  private: <em className="pk-tag"><i className="pk-i pk-i--lock pk-i--12" />PRIVATE</em>,
  gone: <em className="pk-tag">GONE</em>,
  failed: <em className="pk-tag dj-cl-fail">FAIL</em>,
};
const why = (r: SkipReason, detail: string | null) =>
  r === 'inUse' ? detail ?? '在用' : r === 'protected' ? (detail ? `受保护 · ${detail}` : '受保护') : r === 'private' ? '隐私文件夹' : r === 'gone' ? '已经不在了' : detail ?? '失败';

function DiskBlocks({ used, gone, total }: { used: number; gone: number; total: number }) {
  const per = total / N, u = Math.round(used / per), g = Math.round(gone / per);
  return <span className="dj-cl-blk" aria-hidden="true">{Array.from({ length: N }, (_, i) => <i key={i} className={i < u ? 'is-used' : i < u + g ? 'is-gone' : undefined} />)}</span>;
}

const hhmm = (ms: number) => { const d = new Date(ms); return `${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`; };

export function Result({ store, report: rep, drive }: { store: CleanStore; report: Report; drive: Drive }) {
  const { report: r, items } = rep;
  const byId = new Map(items.map((i) => [i.id, i]));
  const skipped = [...r.skipped].sort((a, b) => ORDER.indexOf(a.reason) - ORDER.indexOf(b.reason));
  const skipBytes = skipped.reduce((a, s) => a + s.bytes, 0);
  const total = drive.totalBytes, usedAfter = total - r.freeAfter, freed = Math.max(0, r.freeAfter - r.freeBefore);
  return (
    <section className="pk-mod dj-cl-res" aria-label="清理结果">
      <p className="pk-mod-head"><span className="pk-mod-label">DONE</span>
        <span className="pk-mod-note dj-code">{hhmm(rep.at)} · {formatTook(rep.tookMs)}</span>
        <button type="button" className="pk-btn pk-btn--ghost pk-btn--sm pk-btn--square" aria-label="收起结果" onClick={() => store.dismissReport()}><i className="pk-i pk-i--x pk-i--12" /></button>
      </p>
      <div className="dj-cl-top">
        <p className="dj-cl-freed"><span className="pk-readout pk-readout--done">{formatSize(r.freedBytes)}</span><span className="dj-name">腾出</span></p>
        <div className="dj-cl-disk" aria-label={`${drive.letter} 可用 ${formatSize(r.freeBefore)} 到 ${formatSize(r.freeAfter)}`}>
          <b>BEFORE</b><DiskBlocks used={total - r.freeBefore} gone={0} total={total} /><span className="dj-cl-free">{formatSize(r.freeBefore)}</span>
          <b>AFTER</b><DiskBlocks used={usedAfter} gone={freed} total={total} /><span className="dj-cl-free is-after">{formatSize(r.freeAfter)}</span>
          <span className="dj-cl-leg t-small">
            <span><i style={{ background: 'var(--color-line-strong)' }} />已用</span><span><i style={{ background: 'var(--color-ok)' }} />腾出</span><span><i style={{ background: 'var(--color-block-off)' }} />可用</span>
          </span>
        </div>
      </div>
      <div className="dj-cl-skips">
        <p className="dj-cl-skips-h"><b>SKIPPED</b><span className="dj-code">{skipped.length ? `${skipped.length} 项 · ${formatSize(skipBytes)}` : '没有'}</span></p>
        {skipped.length > 0 && (
          <div className="pk-tree">
            {skipped.map((s) => {
              const it = byId.get(s.id);
              return (
                <div key={s.id} className="pk-row dj-cl-skip">
                  {TAG[s.reason]}
                  <span className="pk-row-name dj-code" title={it?.path}>{it ? label(it) : s.id}</span>
                  <span className={`dj-cl-why ${s.reason === 'inUse' ? 'dj-code' : 'dj-name'}`}>{why(s.reason, s.detail)}</span>
                  <span className="dj-code dj-cl-sz">{formatSize(s.bytes)}</span>
                </div>);
            })}
          </div>)}
      </div>
    </section>
  );
}
