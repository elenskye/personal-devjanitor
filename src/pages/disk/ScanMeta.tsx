// The top bar's right end for a scanned drive (R1-Disk, R1-Clean): how long the scan took (or how old it is) · files, RESCAN.
import { daysSince, formatCount, formatTook } from '../../lib/size';
import { Slot } from '../../shell/Slots';
import { useDisk, type DiskStore } from './store';

export function ScanMeta({ store, driveId }: { store: DiskStore; driveId: string | null }) {
  const summary = useDisk(store, (s) => (driveId ? s.summaries[driveId] : undefined));
  const fail = useDisk(store, (s) => (driveId ? s.fails[driveId] : undefined));
  const running = useDisk(store, (s) => !!s.run);
  if (!summary || !driveId) return null;
  const days = daysSince(summary.finishedAt) ?? 0;
  const old = !!fail || days >= 1;
  return (
    <Slot name="topRight">
      <span className={`dj-meta dj-code${old ? ' dj-old' : ''}`} title={new Date(summary.finishedAt).toLocaleString()}>
        {old && <i className="pk-i pk-i--clock pk-i--12" />}{old ? `${days} 天前` : formatTook(summary.tookMs)} · {formatCount(summary.files)}
      </span>
      {!running && !fail && <button type="button" className="pk-btn pk-btn--sm" onClick={() => store.rescan(driveId)}><i className="pk-i pk-i--play" />RESCAN</button>}
    </Slot>
  );
}
