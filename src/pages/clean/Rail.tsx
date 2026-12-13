// CLEAN's page navigation (design clean.mjs rail(), Peck K8: one English word, a line of Chinese under it) with sizes.
import type { ReactNode } from 'react';
import { formatSize } from '../../lib/size';
import type { View } from './store';

const ITEMS: { id: View; label: string; zh: string; sep?: boolean }[] = [
  { id: 'one', label: 'ONE-CLICK', zh: '一键清理' },
  { id: 'big', label: 'BIG', zh: '大文件', sep: true },
  { id: 'dupes', label: 'DUPES', zh: '重复文件' },
  { id: 'packs', label: 'INSTALLERS', zh: '安装包和压缩包' },
  { id: 'left', label: 'LEFTOVERS', zh: 'App 残留' },
  { id: 'sys', label: 'SYSTEM', zh: '系统占用', sep: true },
];

/** `foot`: under the views (the shown drives without a scan). */
export function Rail({ view, go, sizes, foot }: { view: View; go: (v: View) => void; sizes: Partial<Record<View, number | null>>; foot?: ReactNode }) {
  return (
    <nav className="dj-cl-rail" aria-label="清理">
      {ITEMS.map((it) => {
        const v = sizes[it.id];
        return (
          <span key={it.id} style={{ display: 'contents' }}>
            {it.sep && <i className="dj-cl-sep" aria-hidden="true" />}
            <button type="button" className={`dj-cl-nav${it.id === view ? ' is-on' : ''}`} aria-current={it.id === view ? 'page' : undefined} onClick={() => go(it.id)}>
              <b>{it.label}</b><span className="dj-code">{v == null ? '—' : formatSize(v)}</span><em>{it.zh}</em>
            </button>
          </span>);
      })}
      {foot}
    </nav>
  );
}
