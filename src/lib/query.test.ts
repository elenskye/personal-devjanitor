import { describe, expect, it } from 'vitest';
import { chipOf, isEmptyQuery, parseQuery } from './query';

const GiB = 1024 ** 3, MiB = 1024 ** 2;

describe('parseQuery', () => {
  it('reads the design query: .vhdx .iso > 1 GB > 180 天', () => {
    const { query, tokens } = parseQuery('.vhdx .iso >1 GB >180天');
    expect(query).toEqual({ exts: ['.vhdx', '.iso'], minBytes: GiB, olderDays: 180 });
    expect(tokens.map((t) => `${t.op}${t.value}`).sort()).toEqual(['.iso', '.vhdx', '>1 GB', '>180 天'].sort());
  });
  it('size: binary units, both directions, spaces and short units', () => {
    expect(parseQuery('>1GB').query).toEqual({ minBytes: GiB });
    expect(parseQuery('<500MB').query).toEqual({ maxBytes: 500 * MiB });
    expect(parseQuery('> 1.5 g').query).toEqual({ minBytes: 1.5 * GiB });
    expect(parseQuery('<10kb').query).toEqual({ maxBytes: 10240 });
    expect(parseQuery('>100B').query).toEqual({ minBytes: 100 });
    expect(parseQuery('<500MB').tokens[0]).toEqual({ kind: 'max', op: '<', value: '500 MB' });
  });
  it('age: d or 天, older and newer', () => {
    expect(parseQuery('>180d').query).toEqual({ olderDays: 180 });
    expect(parseQuery('<7天').query).toEqual({ newerDays: 7 });
    expect(parseQuery('< 7 d').query).toEqual({ newerDays: 7 });
  });
  it('everything else is name text, wildcards kept, words joined', () => {
    expect(parseQuery('IMG_*.jpg').query).toEqual({ text: 'IMG_*.jpg' });
    expect(parseQuery('node_modules  ?ack >2GB').query).toEqual({ text: 'node_modules ?ack', minBytes: 2 * GiB });
    expect(parseQuery('7days').query).toEqual({ text: '7days' });
    expect(parseQuery('.ISO').query).toEqual({ exts: ['.iso'] });
  });
  it('empty text is an empty query', () => {
    expect(parseQuery('   ').query).toEqual({});
    expect(isEmptyQuery(parseQuery('').query)).toBe(true);
    expect(isEmptyQuery({ exts: ['.iso'] })).toBe(false);
  });
  it('chipOf turns one complete token into a chip, text stays text', () => {
    expect(chipOf('.iso')).toEqual({ kind: 'ext', op: '', value: '.iso' });
    expect(chipOf('>1GB')).toEqual({ kind: 'min', op: '>', value: '1 GB' });
    expect(chipOf('notes')).toBeNull();
    expect(chipOf('>1GB .iso')).toBeNull();
  });
  it('chips keep the typed order', () => {
    expect(parseQuery('.vhdx .iso >1GB >180d').tokens.map((t) => t.op + t.value)).toEqual(['.vhdx', '.iso', '>1 GB', '>180 天']);
    expect(parseQuery('<7天 big .zip').tokens.map((t) => t.kind)).toEqual(['newer', 'ext', 'text']);
  });
});
