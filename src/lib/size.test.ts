import { describe, expect, it } from 'vitest';
import { formatSize, litBlocks } from './size';

const GiB = 1024 ** 3, MiB = 1024 ** 2;

describe('formatSize (design: data.mjs size())', () => {
  it('writes the design numbers', () => {
    expect(formatSize(397.9 * GiB)).toBe('398 GB');
    expect(formatSize(78.1 * GiB)).toBe('78.1 GB');
    expect(formatSize(23.4 * GiB)).toBe('23.4 GB');
    expect(formatSize(410 * MiB)).toBe('410 MB');
    expect(formatSize(931 * GiB)).toBe('931 GB');
    expect(formatSize(476 * GiB)).toBe('476 GB');
  });
  it('switches units at the design thresholds', () => {
    expect(formatSize(100 * GiB)).toBe('100 GB');
    expect(formatSize(99.94 * GiB)).toBe('99.9 GB');
    expect(formatSize(1 * GiB)).toBe('1.0 GB');
    expect(formatSize(1023 * MiB)).toBe('1023 MB');
    expect(formatSize(10 * MiB)).toBe('10 MB');
    expect(formatSize(4.24 * MiB)).toBe('4.2 MB');
  });
  it('handles the ends beyond the design', () => {
    expect(formatSize(0)).toBe('0 B');
    expect(formatSize(-5)).toBe('0 B');
    expect(formatSize(NaN)).toBe('0 B');
    expect(formatSize(512)).toBe('512 B');
    expect(formatSize(300 * 1024)).toBe('300 KB');
    expect(formatSize(1863 * GiB)).toBe('1.82 TB');
  });
});

describe('litBlocks', () => {
  it('rounds used / total to blocks and clamps', () => {
    expect(litBlocks(397.9, 476, 40)).toBe(33);
    expect(litBlocks(397.9, 476, 12)).toBe(10);
    expect(litBlocks(5, 0, 12)).toBe(0);
    expect(litBlocks(10, 5, 12)).toBe(12);
  });
});

describe('counts, shares, ages, durations', () => {
  it('formats them the way the design writes them', async () => {
    const { formatCount, formatPct, formatAge, formatTook, formatDate, daysSince } = await import('./size');
    expect(formatCount(1429959)).toBe('1,429,959');
    expect(formatPct(19.8, 397.9)).toBe('5.0%');
    expect(formatPct(1, 0)).toBe('0.0%');
    const now = Date.UTC(2026, 11, 7, 12);
    expect(formatAge(now - 213 * 864e5 - 1000, now)).toBe('213 天');
    expect(formatAge(0, now)).toBe('–');
    expect(daysSince(now + 5000, now)).toBe(0);
    expect(formatTook(2400)).toBe('2.4 s');
    expect(formatTook(221_000)).toBe('03:41');
    expect(formatTook(3_723_000)).toBe('1:02:03');
    expect(formatDate(0)).toBe('–');
    expect(formatDate(new Date(2026, 4, 8, 10).getTime())).toBe('2026-05-08');
    const { formatWhen } = await import('./size');
    const at = new Date(2026, 4, 8, 9, 12).getTime();
    expect(formatWhen(at, new Date(2026, 4, 8, 20).getTime())).toBe('今天 09:12');
    expect(formatWhen(at, new Date(2026, 4, 9, 20).getTime())).toBe('2026-05-08 09:12');
    expect(formatWhen(0)).toBe('–');
  });
});
