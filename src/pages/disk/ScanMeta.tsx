// The top bar's right end for the shown drives (R1-Disk, R1-Clean): how long the scan took (or how old the oldest is) ·
// files, RESCAN (all of them).
import { daysSince, formatCount, formatTook } from '../../lib/size';
import { Slot } from '../../shell/Slots';
import { useDisk, type DiskStore } from './store';

export function ScanMeta({ store, drives }: { store: DiskStore; drives: readonly string[] }) {
  const summaries = useDisk(store, (s) => s.summaries);
  const fails = useDisk(store, (s) => s.fails);
  const running = useDisk(store, (s) => !!s.run);
  const got = drives.filter((d) => summaries[d]), sums = got.map((d) => summaries[d]);
  if (!got.length) return null;
  const days = Math.max(...sums.map((s) => daysSince(s.finishedAt) ?? 0));
  const fail = got.some((d) => fails[d]), old = fail || days >= 1;
  return (
    <Slot name="topRight">
      <span className={`dj-meta dj-code${old ? ' dj-old' : ''}`} title={sums.map((s) => `${got.length > 1 ? `${s.driveId} ` : ''}${new Date(s.finishedAt).toLocaleString()}`).join('\n')}>
        {old && <i className="pk-i pk-i--clock pk-i--12" />}{old ? `${days} 天前` : formatTook(sums.reduce((a, s) => a + s.tookMs, 0))} · {formatCount(sums.reduce((a, s) => a + s.files, 0))}
      </span>
      {!running && !fail && <button type="button" className="pk-btn pk-btn--sm" onClick={() => store.scan(got)}><i className="pk-i pk-i--play" />RESCAN</button>}
    </Slot>
  );
}
