import { describe, expect, it } from 'vitest';
import type { CleanRule } from '../../api/types';
import { groupOn, parseFolder, parseWhole, toggleGroupSkip, toggleRuleSkip } from './fields';

describe('parseWhole', () => {
  it('accepts whole numbers in range, trims spaces', () => {
    expect(parseWhole(' 30 ', 1, 3650)).toEqual({ ok: true, value: 30 });
    expect(parseWhole('3650', 1, 3650)).toEqual({ ok: true, value: 3650 });
  });
  it('rejects empty, non-integers and out-of-range', () => {
    expect(parseWhole('', 1, 10).ok).toBe(false);
    expect(parseWhole('1.5', 1, 10).ok).toBe(false);
    expect(parseWhole('-3', 1, 10).ok).toBe(false);
    expect(parseWhole('abc', 1, 10).ok).toBe(false);
    expect(parseWhole('0', 1, 10)).toEqual({ ok: false, error: '1 到 10 之间' });
    expect(parseWhole('11', 1, 10).ok).toBe(false);
  });
});

describe('parseFolder', () => {
  it('normalizes a full path', () => {
    expect(parseFolder('d:/报税/', [])).toEqual({ ok: true, value: 'D:\\报税' });
    expect(parseFolder('e:\\', [])).toEqual({ ok: true, value: 'E:\\' });
  });
  it('rejects relative paths, bad characters and duplicates (any case)', () => {
    expect(parseFolder('报税', []).ok).toBe(false);
    expect(parseFolder('\\\\server\\share', []).ok).toBe(false);
    expect(parseFolder('D:\\a?b', []).ok).toBe(false);
    expect(parseFolder('c:\\users\\me\\docs', ['C:\\Users\\me\\Docs'])).toEqual({ ok: false, error: '已经在里面了' });
  });
});

const rule = (id: string, group: CleanRule['group'], admin = false) => ({ id, group, name: id, admin } as CleanRule);
const RULES = [rule('npm', 'dl'), rule('pip', 'dl'), rule('temp', 'sys'), rule('wu', 'sys', true)];

describe('rule switches', () => {
  it('a group is on when none of its switchable rules is skipped (admin rules ignored)', () => {
    expect(groupOn(RULES, [], 'sys')).toBe(true);
    expect(groupOn(RULES, ['wu'], 'sys')).toBe(true);
    expect(groupOn(RULES, ['pip'], 'dl')).toBe(false);
  });
  it('flipping a group skips or restores all its switchable rules, never admin ones', () => {
    expect(toggleGroupSkip(RULES, [], 'dl')).toEqual(['npm', 'pip']);
    expect(toggleGroupSkip(RULES, ['pip', 'temp'], 'dl')).toEqual(['temp']);
    expect(toggleGroupSkip(RULES, [], 'sys')).toEqual(['temp']);
  });
  it('a single rule toggles in and out', () => {
    expect(toggleRuleSkip(['npm'], 'pip')).toEqual(['npm', 'pip']);
    expect(toggleRuleSkip(['npm', 'pip'], 'npm')).toEqual(['pip']);
  });
});
