// The answer's Markdown subset: paragraphs, - / 1. lists, GFM tables, **bold**, `code`. Nothing else is interpreted (no HTML,
// no links, no images): a half-streamed answer renders as it is, an unclosed ** or ` stays literal until its other half
// arrives, a table stays lines of text until its separator row has every column.
import { Fragment, type ReactNode } from 'react';

const INLINE = /(\*\*[^*\n]+\*\*|`[^`\n]+`)/g;

export function inline(s: string): ReactNode[] {
  return s.split(INLINE).map((part, i) => {
    if (part.length > 4 && part.startsWith('**') && part.endsWith('**')) return <b key={i}>{part.slice(2, -2)}</b>;
    if (part.length > 2 && part.startsWith('`') && part.endsWith('`')) return <code key={i}>{part.slice(1, -1)}</code>;
    return part;
  });
}

type Align = 'left' | 'center' | 'right';
type Table = { kind: 'table'; head: string[]; align: Align[]; rows: string[][] };
type Block = { kind: 'p'; text: string } | { kind: 'ul' | 'ol'; items: string[] } | Table;
const UL = /^\s*[-*]\s+(.*)$/, OL = /^\s*\d+[.)]\s+(.*)$/;
const RULE = /^:?-+:?$/;

/** A table row's cells; `\|` is a pipe inside one. */
const cells = (line: string) => line.trim().replace(/^\|/, '').replace(/(?<!\\)\|$/, '').split(/(?<!\\)\|/).map((c) => c.replace(/\\\|/g, '|').trim());

/** The table that starts with `head`: null unless `rule` is its separator row, a mark for every column. */
function tableAt(head: string, rule: string | undefined): Table | null {
  if (!head.includes('|') || !rule?.includes('|')) return null;
  const names = cells(head), marks = cells(rule);
  if (marks.length !== names.length || !marks.every((m) => RULE.test(m))) return null;
  const align = marks.map((m): Align => (!m.endsWith(':') ? 'left' : m.startsWith(':') ? 'center' : 'right'));
  return { kind: 'table', head: names, align, rows: [] };
}

/** As many cells as the head has: missing ones empty, extra ones stay in the last (nothing is dropped). */
function fit(row: string[], n: number) {
  if (row.length > n) return [...row.slice(0, n - 1), row.slice(n - 1).join(' | ')];
  return [...row, ...Array<string>(n - row.length).fill('')];
}

export function parse(md: string): Block[] {
  const out: Block[] = [];
  const lines = md.replace(/\r/g, '').split('\n');
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    const table = tableAt(line, lines[i + 1]);
    if (table) {
      for (i += 2; i < lines.length && lines[i].includes('|'); i++) table.rows.push(fit(cells(lines[i]), table.head.length));
      i--;
      out.push(table);
      continue;
    }
    const u = UL.exec(line), o = u ? null : OL.exec(line);
    const last = out[out.length - 1];
    if (u || o) {
      const kind = u ? 'ul' : 'ol';
      if (last && last.kind === kind) last.items.push((u ?? o)![1]);
      else out.push({ kind, items: [(u ?? o)![1]] });
    } else if (!line.trim()) {
      out.push({ kind: 'p', text: '' }); // a blank line ends the block
    } else if (last && last.kind === 'p' && last.text) {
      last.text += `\n${line}`;
    } else if (last && last.kind === 'p' && !last.text) {
      last.text = line;
    } else {
      out.push({ kind: 'p', text: line });
    }
  }
  return out.filter((b) => b.kind !== 'p' || b.text);
}

/** Columns on the screen, roughly: a CJK character takes two. */
const width = (s: string) => Array.from(s.replace(/\*\*|`/g, ''), (c): number => (c > '\u2e7f' ? 2 : 1)).reduce((a, b) => a + b, 0);

/** The columns that stay on one line (sizes, dates): the narrowest first, as long as together they fit the panel. */
function oneLine(t: Table) {
  const widest = t.head.map((h, k) => Math.max(...[h, ...t.rows.map((r) => r[k])].map(width)));
  const out = widest.map(() => false);
  let room = 28;
  for (const [w, k] of widest.map((w, k) => [w, k]).sort((a, b) => a[0] - b[0])) {
    if (w > 10 || w > room) break;
    out[k] = true;
    room -= w;
  }
  return out;
}

function TableView({ t }: { t: Table }) {
  const tight = oneLine(t);
  const cls = (k: number) => [t.align[k] === 'left' ? '' : `is-${t.align[k]}`, tight[k] ? 'is-tight' : ''].filter(Boolean).join(' ') || undefined;
  return (
    <table>
      <thead><tr>{t.head.map((c, k) => <th key={k} className={cls(k)}>{inline(c)}</th>)}</tr></thead>
      <tbody>{t.rows.map((r, i) => <tr key={i}>{r.map((c, k) => <td key={k} className={cls(k)}>{inline(c)}</td>)}</tr>)}</tbody>
    </table>
  );
}

export function Markdown({ text }: { text: string }) {
  return (
    <div className="dj-md">
      {parse(text).map((b, i) => b.kind === 'p'
        ? <p key={i}>{b.text.split('\n').map((l, k) => <Fragment key={k}>{k > 0 && <br />}{inline(l)}</Fragment>)}</p>
        : b.kind === 'table' ? <TableView key={i} t={b} />
        : b.kind === 'ul'
          ? <ul key={i}>{b.items.map((t, k) => <li key={k}>{inline(t)}</li>)}</ul>
          : <ol key={i}>{b.items.map((t, k) => <li key={k}>{inline(t)}</li>)}</ol>)}
    </div>
  );
}
