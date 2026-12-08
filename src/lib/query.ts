// Typed search text → SearchQuery (R1-Disk-Search: the panel head is a field of token chips).
//   .iso            → ext (any of them)
//   >1GB  >1 GB     → at least · <500MB → at most (binary units: KB MB GB TB, B; K M G T too)
//   >180d  >180天   → not modified for more than · <7d  <7天 → modified within
//   anything else   → name text (`*` `?` wildcards); several words stay one text, in order
import type { SearchQuery } from '../api/types';

export type TokenKind = 'ext' | 'min' | 'max' | 'older' | 'newer' | 'text';
export interface Token { kind: TokenKind; /** dim prefix the chip shows: '>' '<' or '' */ op: string; /** the chip's value: ".iso" "1 GB" "180 天" */ value: string }

const UNIT: Record<string, number> = { B: 1, K: 1024, M: 1024 ** 2, G: 1024 ** 3, T: 1024 ** 4 };
const SIZE_RE = /([<>])\s*(\d+(?:\.\d+)?)\s*([KMGT]?B|[KMGT])(?![\p{L}\p{N}])/giu;
const AGE_RE = /([<>])\s*(\d+)\s*(d|天)(?![\p{L}\p{N}])/giu;
const EXT_RE = /^\.[\p{L}\p{N}_-]+$/u;

/** Parses the whole text. Later tokens of the same kind win (">1GB >2GB" = at least 2 GB). */
export function parseQuery(text: string): { query: SearchQuery; tokens: Token[] } {
  const tokens: Token[] = [];
  let rest = text.replace(SIZE_RE, (_m, op: string, n: string, u: string) => {
    const unit = u.toUpperCase().replace(/B$/, '') || 'B';
    tokens.push({ kind: op === '>' ? 'min' : 'max', op, value: `${Number(n)} ${unit === 'B' ? 'B' : `${unit}B`}` });
    return ' ';
  });
  rest = rest.replace(AGE_RE, (_m, op: string, n: string) => {
    tokens.push({ kind: op === '>' ? 'older' : 'newer', op, value: `${Number(n)} 天` });
    return ' ';
  });
  const words: string[] = [];
  for (const w of rest.split(/\s+/)) {
    if (!w) continue;
    if (EXT_RE.test(w)) tokens.push({ kind: 'ext', op: '', value: w.toLowerCase() });
    else words.push(w);
  }
  if (words.length) tokens.push({ kind: 'text', op: '', value: words.join(' ') });
  return { query: toQuery(tokens), tokens };
}

/** Bytes of a size chip value ("1.5 GB"). */
const bytesOf = (v: string) => {
  const [n, u] = v.split(' ');
  return Math.round(Number(n) * UNIT[u === 'B' ? 'B' : u[0]]);
};

export function toQuery(tokens: Token[]): SearchQuery {
  const q: SearchQuery = {};
  const exts: string[] = [];
  for (const t of tokens) {
    if (t.kind === 'ext') { if (!exts.includes(t.value)) exts.push(t.value); }
    else if (t.kind === 'min') q.minBytes = bytesOf(t.value);
    else if (t.kind === 'max') q.maxBytes = bytesOf(t.value);
    else if (t.kind === 'older') q.olderDays = parseInt(t.value, 10);
    else if (t.kind === 'newer') q.newerDays = parseInt(t.value, 10);
    else q.text = q.text ? `${q.text} ${t.value}` : t.value;
  }
  if (exts.length) q.exts = exts;
  return q;
}

/** A word typed into the field becomes a chip when it is one complete non-text token. */
export function chipOf(word: string): Token | null {
  const { tokens } = parseQuery(word);
  return tokens.length === 1 && tokens[0].kind !== 'text' ? tokens[0] : null;
}

export const isEmptyQuery = (q: SearchQuery) => !q.text && !q.exts?.length && q.minBytes == null && q.maxBytes == null && q.olderDays == null && q.newerDays == null && !q.cat;
