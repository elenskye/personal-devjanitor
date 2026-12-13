// CLEAN's two scopes: C:, or all the other drives together.
import type { Drive } from '../api/types';

export const isSystemDrive = (d: Pick<Drive, 'letter'>) => d.letter.toUpperCase() === 'C:';

/** The drives CLEAN shows while `current` is chosen. */
export function scopeDrives(drives: readonly Drive[], current: string | null): Drive[] {
  const cur = drives.find((d) => d.id === current);
  return cur ? drives.filter((d) => isSystemDrive(d) === isSystemDrive(cur)) : [];
}
