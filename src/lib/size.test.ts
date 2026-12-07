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
