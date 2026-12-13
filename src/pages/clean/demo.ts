// ?mock&state=clean-done: runs R1-Clean-Done's selection (the defaults + 用户 Temp) once the items are in, so the
// page opens on the result. ?mock&state=clean-dupes: checks R1-Clean-Lists' copies. Only in mock mode, only once.
import { copyKey } from './select';
import type { CleanStore } from './store';

let applied = false, dupesApplied = false;

export function applyDupesDemo(store: CleanStore) {
  const p = new URLSearchParams(window.location.search);
  const groups = store.get().dupes.result?.groups;
  if (dupesApplied || !p.has('mock') || p.get('state') !== 'clean-dupes' || !groups) return;
  dupesApplied = true;
  // the board: two of three ml-dataset copies, the GX010231.MP4 in Downloads
  groups.slice(0, 2).forEach((g, gi) => g.copies.slice(1).forEach((c) => store.toggleCopy(gi, copyKey(c))));
}

export async function applyDemo(store: CleanStore, driveId: string) {
  const p = new URLSearchParams(window.location.search);
  if (applied || !p.has('mock') || p.get('state') !== 'clean-done' || driveId !== 'C:') return;
  applied = true;
  const one = store.get().one[driveId];
  if (!one?.items) return;
  const temp = one.items.find((i) => i.rule === 'user-temp');
  store.setPicks(driveId, new Set([...one.picks, ...(temp ? [temp.id] : [])]));
  await store.run([driveId]);
}
