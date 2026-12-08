// The strip's left while something is selected (design shell.mjs selection()): icon, path (folder dim, name bright),
// size, share of the drive, LOCK for protected places, SHOW · COPY PATH · RECYCLE.
// RECYCLE turns into CONFIRM in place for 3 s; the second click moves it to the Recycle Bin (decided 2026-12-08).
import { useEffect, useRef, useState } from 'react';
import type { NodeInfo, ScanSummary } from '../../api/types';
import { formatPct, formatSize } from '../../lib/size';
import { copyText } from './clipboard';
import type { DiskStore, Sel } from './store';

export const CONFIRM_MS = 3000;

export function RecycleButton({ onRecycle }: { onRecycle: () => Promise<void> }) {
  const [step, setStep] = useState<'idle' | 'confirm' | 'busy'>('idle');
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const live = useRef(true);
  useEffect(() => () => { live.current = false; clearTimeout(timer.current); }, []);
  const click = () => {
    if (step === 'idle') {
      setStep('confirm');
      timer.current = setTimeout(() => setStep('idle'), CONFIRM_MS);
    } else if (step === 'confirm') {
      clearTimeout(timer.current);
      setStep('busy');
      onRecycle().catch(() => {}).finally(() => { if (live.current) setStep('idle'); });
    }
  };
  return (
    <button type="button" className={`pk-btn pk-btn--sm ${step === 'confirm' ? 'pk-btn--fill' : 'pk-btn--danger'}${step === 'busy' ? ' is-off' : ''}`}
      aria-disabled={step === 'busy'} aria-busy={step === 'busy'} onClick={click}>
      <i className={`pk-i pk-i--${step === 'confirm' ? 'check' : 'trash'}`} />{step === 'idle' ? 'RECYCLE' : step === 'confirm' ? 'CONFIRM' : 'MOVING…'}
    </button>
  );
}

export function Selection({ store, driveId, sel, info, summary, root }: { store: DiskStore; driveId: string; sel: Sel; info: NodeInfo | null; summary: ScanSummary; root: number }) {
  const whole = summary.volumeUsed ?? summary.allocBytes;
  if (sel.kind === 'gap') {
    return (
      <>
        <span className="dj-sw dj-lock dj-sel-gap" aria-hidden="true" />
        <span className="dj-path dj-code"><b>差额</b> · 已用空间里扫描没算到的部分</span>
        <span className="dj-size">{formatSize(summary.gapBytes)}</span>
        <span className="dj-share dj-code">{formatPct(summary.gapBytes, whole)}</span>
      </>
    );
  }
  if (!info) return null;
  const { row, path } = info;
  const cut = path.endsWith('\\') ? path.length : path.lastIndexOf('\\') + 1;
  const canRecycle = !row.lock && row.id !== 0 && row.id !== root;
  return (
    <>
      <i className={`pk-i pk-i--${row.isDir ? 'folder' : 'file'} dj-sel-ico`} />
      <span className="dj-path dj-code" title={path}>{path.slice(0, cut)}<b>{path.slice(cut)}</b></span>
      <span className="dj-size">{formatSize(row.alloc)}</span>
      <span className="dj-share dj-code">{formatPct(row.alloc, whole)}</span>
      {row.lock && <em className="pk-tag" title="受保护的地方：能看，不能移到回收站"><i className="pk-i pk-i--lock pk-i--12" />LOCK</em>}
      <span className="dj-acts">
        <button type="button" className="pk-btn pk-btn--ghost pk-btn--sm" onClick={() => void store.show(driveId, row.id)}><i className="pk-i pk-i--out" />SHOW</button>
        <button type="button" className="pk-btn pk-btn--ghost pk-btn--sm" onClick={() => copyText(path).then(() => store.notify('已复制路径', 'ok'), () => store.notify('复制不了', 'bad'))}>
          <i className="pk-i pk-i--file" />COPY PATH</button>
        {canRecycle && <RecycleButton key={row.id} onRecycle={() => store.recycle(driveId, info)} />}
      </span>
    </>
  );
}
