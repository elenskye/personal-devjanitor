// CLEAN's two scopes: C:, or all the other drives together.
import type { Drive } from '../api/types';

export const isSystemDrive = (d: Pick<Drive, 'letter'>) => d.letter.toUpperCase() === 'C:';

/** The drives a command may have changed: the ones it names, and Windows' own (where most programs keep their things). */
export function drivesIn(command: string, drives: readonly Drive[]): string[] {
  const named = new Set([...command.matchAll(/(?<![A-Za-z])([A-Za-z]):(?=[\\/])/g)].map((m) => `${m[1].toUpperCase()}:`));
  return drives.filter((d) => isSystemDrive(d) || named.has(d.letter.toUpperCase())).map((d) => d.id);
}

/** The drives CLEAN shows while `current` is chosen. */
export function scopeDrives(drives: readonly Drive[], current: string | null): Drive[] {
  const cur = drives.find((d) => d.id === current);
  return cur ? drives.filter((d) => isSystemDrive(d) === isSystemDrive(cur)) : [];
}
