import { describe, expect, it } from 'vitest';
import { pagesFor, scrollToShow, visibleRange } from './vlist';

describe('visibleRange', () => {
  it('covers the viewport plus overscan and clamps at both ends', () => {
    expect(visibleRange(0, 230, 23, 100_000, 5)).toEqual({ start: 0, end: 15 });
    expect(visibleRange(23 * 1000, 230, 23, 100_000, 5)).toEqual({ start: 995, end: 1015 });
    expect(visibleRange(23 * 99_995, 230, 23, 100_000, 5)).toEqual({ start: 99_990, end: 100_000 });
  });
  it('partial rows at the edges are included', () => {
    expect(visibleRange(10, 23, 23, 50, 0)).toEqual({ start: 0, end: 2 });
  });
  it('empty or broken input renders nothing', () => {
    expect(visibleRange(0, 300, 23, 0)).toEqual({ start: 0, end: 0 });
    expect(visibleRange(-50, 300, 0, 10)).toEqual({ start: 0, end: 0 });
  });
  it('a 100 k list renders a few dozen rows wherever it is scrolled', () => {
    for (let top = 0; top < 23 * 100_000; top += 23 * 7919) {
      const r = visibleRange(top, 437, 23, 100_000);
      expect(r.end - r.start).toBeLessThanOrEqual(Math.ceil(437 / 23) + 1 + 12);
    }
  });
});

describe('scrollToShow', () => {
  it('moves the least needed, or not at all', () => {
    expect(scrollToShow(5, 0, 230, 23)).toBeNull();
    expect(scrollToShow(9, 0, 230, 23)).toBeNull();
    expect(scrollToShow(10, 0, 230, 23)).toBe(23);
    expect(scrollToShow(2, 100, 230, 23)).toBe(46);
    expect(scrollToShow(70_000, 0, 230, 23)).toBe(70_001 * 23 - 230);
  });
});

describe('pagesFor', () => {
  it('lists the pages a window touches', () => {
    expect(pagesFor(0, 30, 500)).toEqual([0]);
    expect(pagesFor(490, 520, 500)).toEqual([0, 1]);
    expect(pagesFor(5, 5, 500)).toEqual([]);
  });
});
