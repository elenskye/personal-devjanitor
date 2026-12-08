// ?mock&state=done|drill|search|disk-clean opens the view the design board shows (R1-Disk, R1-Disk-Drill, R1-Disk-Search,
// R1-Disk-Clean), for screenshots and a quick look. Only in mock mode, only once, only with an explicit state=… in the URL.
import { parseQuery } from '../../lib/query';
import type { DiskStore } from './store';

let applied = false;

export function demoState(search: string): string | null {
  const p = new URLSearchParams(search);
  return p.has('mock') ? p.get('state') : null;
}

export async function applyDemo(store: DiskStore, state: string | null) {
  if (applied || !state || !['done', 'drill', 'search', 'disk-clean'].includes(state)) return;
  applied = true;
  const api = store.api, C = 'C:';
  const find = async (segs: string[]) => {
    let n = 0;
    for (const s of segs) {
      const r = (await api.scan.children(C, n, 'alloc', true, 0, 500)).rows.find((x) => x.name === s);
      if (!r) return -1;
      n = r.id;
    }
    return n;
  };
  const P = ['Users', 'me', 'Projects'];
  if (state === 'disk-clean') {
    // both panels shut, the map by cleanability, Docker's WSL disk selected
    store.setLook('clean');
    store.setTreeOpen(false);
    const vhdx = await find(['Users', 'me', 'AppData', 'Local', 'Docker', 'wsl', 'data', 'ext4.vhdx']);
    if (vhdx >= 0) store.select(C, { kind: 'node', id: vhdx });
  } else if (state === 'done') {
    const ids = await Promise.all([['Users'], ['Users', 'me'], P, [...P, 'notes-sync'], [...P, 'notes-sync', 'target']].map(find));
    for (const id of ids.slice(0, 4)) store.toggle(C, id, true);
    store.select(C, { kind: 'node', id: ids[4] });
  } else if (state === 'drill') {
    const [proj, ml, ns] = await Promise.all([find(P), find([...P, 'ml-playground']), find([...P, 'notes-sync'])]);
    store.drill(C, proj, { kind: 'node', id: ml });
    store.toggle(C, ml, true);
    store.toggle(C, ns, true);
  } else {
    const text = '.vhdx .iso >1GB >180d';
    const result = await api.scan.search(C, 0, parseQuery(text).query, 200);
    store.setSearch(C, { text, result, busy: false });
    const iso = result.rows.find((r) => r.name.endsWith('.iso'));
    if (iso) store.select(C, { kind: 'node', id: iso.id });
  }
}
