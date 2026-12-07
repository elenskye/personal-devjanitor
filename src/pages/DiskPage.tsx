// DISK before anything is scanned: pick drives, SCAN. Ported from design/src/r1/disk-first.mjs (R1-Disk-First).
// Used / total come from the OS before any scan, so the meters are honest here.
import type { Drive } from '../api/types';
import { formatSize, litBlocks } from '../lib/size';
import './disk.css';

const N = 40; // blocks per meter

function DriveRow({ d, on, toggle }: { d: Drive; on: boolean; toggle: () => void }) {
  const lit = litBlocks(d.usedBytes, d.totalBytes, N);
  return (
    <button type="button" className="dj-first-drv" role="checkbox" aria-checked={on} onClick={toggle}
      aria-label={`${d.letter} ${d.label}，已用 ${formatSize(d.usedBytes)}，共 ${formatSize(d.totalBytes)}`}>
      <span className="pk-check"><i className="pk-i pk-i--check pk-i--12" /></span>
      <span className="dj-first-l">{d.letter}</span>
      <span className="dj-first-id">
        <span className="dj-name">{d.label}</span>
        <span className="dj-first-tags">
          <em className="pk-tag">{d.fs.toUpperCase()}</em>
          {!d.fast && <em className="pk-tag"><i className="pk-i pk-i--clock pk-i--12" />SLOW</em>}
        </span>
      </span>
      <span className="dj-first-m" aria-hidden="true">
        {Array.from({ length: N }, (_, i) => <i key={i} className={i < lit ? 'is-on' : undefined} />)}
      </span>
      <span className="dj-first-num"><b>{formatSize(d.usedBytes)}</b><span className="dj-code">/ {formatSize(d.totalBytes)}</span></span>
    </button>
  );
}

export interface DiskPageProps {
  drives: Drive[];
  picked: ReadonlySet<string>;
  toggle: (id: string) => void;
}

export function DiskPage({ drives, picked, toggle }: DiskPageProps) {
  return (
    <div className="dj-first-wrap">
      <section className="pk-mod dj-first-mod" aria-label="选盘">
        <p className="pk-mod-head"><span className="pk-mod-label">DRIVES</span></p>
        <div role="group" aria-label="要扫的盘">
          {drives.map((d) => <DriveRow key={d.id} d={d} on={picked.has(d.id)} toggle={() => toggle(d.id)} />)}
        </div>
        <div className="dj-first-foot">
          <span className="dj-first-hint"><i className="pk-i pk-i--shield pk-i--12" />Windows 会问一次管理员权限</span>
          <span className="dj-sp" />
          {/* Scanning is Phase 3–4: the button is truly disabled until then, not wired to nothing. */}
          <button type="button" className="pk-btn pk-btn--primary" disabled><i className="pk-i pk-i--shield" />SCAN</button>
        </div>
      </section>
    </div>
  );
}
