import { describe, expect, it } from 'vitest';
import { MAP_ASK, MAP_AUTO, MAP_CUT, MAP_DIR, MAP_LOCK, MAP_PRIVATE, MAP_REST, type MapData } from '../../api/types';
import { cleanSegs } from './Legend';
import { cleanKey, isFolder, MAP_GAP, mapModel } from './mapModel';

describe('the CLEAN look', () => {
  it('picks a colour per block: auto, ask, then protected / private / 差额 hatched, else plain', () => {
    expect(cleanKey(0)).toBe('none');
    expect(cleanKey(MAP_AUTO)).toBe('auto');
    expect(cleanKey(MAP_ASK | MAP_LOCK)).toBe('ask'); // hiberfil.sys: protected, but listed for you
    expect(cleanKey(MAP_LOCK)).toBe('lock');
    expect(cleanKey(MAP_DIR | MAP_PRIVATE)).toBe('lock');
    expect(cleanKey(MAP_AUTO | MAP_PRIVATE)).toBe('lock');
    expect(cleanKey(MAP_GAP)).toBe('lock');
    expect(cleanKey(MAP_REST | MAP_AUTO)).toBe('auto');
  });
  it('the 差额 flag does not collide with the API bits', () => {
    for (const f of [MAP_DIR, MAP_CUT, MAP_LOCK, MAP_REST, MAP_AUTO, MAP_ASK, MAP_PRIVATE]) expect(MAP_GAP & f).toBe(0);
  });
  it('privacy folders are no drill target', () => {
    const data: MapData = { root: 0, ids: [0, 1, 2], parent: [-1, 0, 0], alloc: [3, 2, 1], flags: [MAP_DIR, MAP_DIR | MAP_CUT, MAP_DIR | MAP_PRIVATE], cat: [0, 0, 0], names: ['', 'a', 'b'], cats: [], cleans: [] };
    const m = mapModel(data, 0);
    expect(isFolder(m, 1)).toBe(true);
    expect(isFolder(m, 2)).toBe(false);
  });
  it('legend: four segments in order, small ones kept readable', () => {
    const s = cleanSegs([88, 115, 104, 0.5]);
    expect(s.map((x) => [x.k, x.name])).toEqual([['auto', '一键能清'], ['ask', '要你定'], ['none', '不用动'], ['lock', '受保护']]);
    expect(s[3].v).toBe(0.5);
    expect(s[3].flex).toBeCloseTo(307.5 * 0.075);
    expect(s[1].flex).toBe(115);
  });
});
