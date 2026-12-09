// The answer's Markdown subset: paragraphs, - / 1. lists, **bold**, `code`. Nothing else is interpreted (no HTML, no links,
// no images): a half-streamed answer renders as it is, an unclosed ** or ` stays literal until its other half arrives.
import type { ReactNode } from 'react';

const INLINE = /(\*\*[^*\n]+\*\*|`[^`\n]+`)/g;

export function inline(s: string): ReactNode[] {
  return s.split(INLINE).map((part, i) => {
    if (part.length > 4 && part.startsWith('**') && part.endsWith('**')) return <b key={i}>{part.slice(2, -2)}</b>;
    if (part.length > 2 && part.startsWith('`') && part.endsWith('`')) return <code key={i}>{part.slice(1, -1)}</code>;
    return part;
  });
}

type Block = { kind: 'p'; text: string } | { kind: 'ul' | 'ol'; items: string[] };
const UL = /^\s*[-*]\s+(.*)$/, OL = /^\s*\d+[.)]\s+(.*)$/;

export function parse(md: string): Block[] {
  const out: Block[] = [];
  for (const line of md.replace(/\r/g, '').split('\n')) {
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

export function Markdown({ text }: { text: string }) {
  return (
    <div className="dj-md">
      {parse(text).map((b, i) => b.kind === 'p'
        ? <p key={i}>{b.text.split('\n').flatMap((l, k) => (k ? [<br key={`b${k}`} />, ...inline(l)] : inline(l)))}</p>
        : b.kind === 'ul'
          ? <ul key={i}>{b.items.map((t, k) => <li key={k}>{inline(t)}</li>)}</ul>
          : <ol key={i}>{b.items.map((t, k) => <li key={k}>{inline(t)}</li>)}</ol>)}
    </div>
  );
}
