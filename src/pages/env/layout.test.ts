import { describe, expect, it } from 'vitest';
import type { EnvTool } from '../../api/types';
import { mockEnvReport } from '../../api/mock/env';
import { buildC } from '../../api/mock/drives';
import { BAR, bodyOf, cacheOf, layoutEnv, modH, scaleOf, short, toolH, type Group, type Slot } from './layout';

const tool = (id: string, nv: number, nd: number, bytes: number | null = 1): EnvTool => ({
  id, name: id, note: null,
  versions: Array.from({ length: nv }, (_, i) => ({ label: `${i}`, version: `${i}`, path: `C:\\${id}\\v${i}`, bytes, by: null, isDefault: i === 0, old: false, ref: null })),
  data: Array.from({ length: nd }, (_, i) => ({ name: `d${i}`, path: `C:\\${id}\\d${i}`, bytes, ref: null })),
});
const group = (id: Group['id'], ...tools: EnvTool[]): Group => ({ id, tools });
const ids = (c: Slot[]) => c.map((s) => (s.kind === 'unknown' ? 'unknown' : s.group.id));

describe('layoutEnv', () => {
  it('estimates heights like the design', () => {
    expect(toolH(tool('a', 3, 1))).toBe(15 + 24 + 69 + 26 + 1);
    expect(toolH(tool('a', 1, 0))).toBe(15 + 24 + 23 + 1);
    expect(modH([tool('a', 1, 0), tool('b', 1, 0)])).toBe(24 + 30 + 2 * 63);
  });

  it('LANG spans columns 1-2: the rest starts in column 3, then under the shortest column (leftmost on ties)', () => {
    const one = (id: Group['id']) => group(id, tool(`${id}1`, 1, 0));
    const lang = group('lang', tool('a', 1, 0), tool('b', 1, 0));
    // lang: columns 1 and 2 are 129 tall, column 3 is empty
    const l = layoutEnv([lang, one('build'), one('vm'), one('pkg'), one('ai')], true);
    expect(l.wide?.id).toBe('lang');
    // one-tool module = 117 + 12 gap = 129; build -> col 3 (0 -> 129); unknown (96) -> col 1 (tie, leftmost; 129 -> 225);
    // vm -> col 2 (129 -> 258); pkg -> col 3 (129 -> 258); ai -> col 1 (225 is the shortest)
    expect(l.cols.map(ids)).toEqual([['unknown', 'ai'], ['vm'], ['build', 'pkg']]);
  });

  it('takes the modules in ORDER, not in report order', () => {
    const one = (id: Group['id']) => group(id, tool(`${id}1`, 1, 0));
    const l = layoutEnv([one('tools'), one('db'), one('ai'), one('pkg'), one('vm'), one('build')], false);
    expect(l.wide).toBeNull();
    expect(l.cols.map(ids)).toEqual([['build', 'ai'], ['vm', 'db'], ['pkg', 'tools']]); // build, vm, pkg fill 1-2-3; then ai, db, tools
  });

  it('leaves out empty groups and an empty UNKNOWN', () => {
    const l = layoutEnv([group('pkg', tool('p', 1, 0)), group('db')], false);
    expect(l.wide).toBeNull();
    expect(l.cols.flatMap(ids)).toEqual(['pkg']);
  });

  it('the mock report lands as the design shows it', () => {
    const report = mockEnvReport({ scanned: new Set(['C:']), tree: () => buildC(1000) });
    const l = layoutEnv(report.groups, report.unknown.length > 0);
    expect(l.wide?.id).toBe('lang');
    expect(l.cols.map(ids)).toEqual([['vm', 'tools'], ['pkg', 'db'], ['build', 'unknown', 'ai']]);
  });
});

describe('sizes and folding', () => {
  it('one scale: the biggest tool fills BAR, others are proportional, null counts as nothing', () => {
    const a = tool('a', 1, 1, 100), b = tool('b', 1, 0, 50), n = tool('n', 1, 0, null);
    const px = scaleOf([group('lang', a, b, n)]);
    expect(bodyOf(a) + cacheOf(a)).toBe(200);
    expect(px(200)).toBe(BAR);
    expect(px(100)).toBe(BAR / 2);
    expect(px(1)).toBe(1);
    expect(px(0)).toBe(0);
    expect(px(10_000)).toBe(BAR);
    expect(scaleOf([group('lang', n)])(5)).toBe(0);
  });

  it('short() folds the home folder to ~ and the middle to …', () => {
    expect(short('C:\\Users\\me\\.wdm')).toBe('~\\.wdm');
    expect(short('C:\\Program Files\\Go')).toBe('C:\\Program Files\\Go');
    expect(short('C:\\Users\\me\\AppData\\Roaming\\nvm\\v24.12.0')).toBe('~\\…\\nvm\\v24.12.0');
    expect(short('C:\\Program Files\\Eclipse Adoptium\\jdk-25.0.1.8-hotspot')).toBe('C:\\…\\jdk-25.0.1.8-hotspot');
  });
});
