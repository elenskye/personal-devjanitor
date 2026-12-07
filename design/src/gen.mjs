// Writes design/project/*.dc.html from the board modules and keeps project/canvas.json in step.
//   node design/src/gen.mjs            all pages
//   node design/src/gen.mjs ex1        one page
//   node design/src/gen.mjs --board ex1/treemap.mjs   one board's file only (canvas.json untouched)
// A board module exports default { file, title, w, h, html } (html = the whole .dc.html source).
// canvas.json: a board that is already listed keeps its frame position (the owner may have moved it on the canvas);
// new boards are appended to the right of their page's row.
import { readFileSync, writeFileSync, existsSync, mkdirSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const HERE = dirname(fileURLToPath(import.meta.url));
const PROJECT = join(HERE, '..', 'project');
const PAGES = JSON.parse(readFileSync(join(HERE, 'pages.json'), 'utf8'));

mkdirSync(PROJECT, { recursive: true });
// --board ex1/dir-a.mjs: write just that board's file, leave canvas.json alone (several sessions can work side by side)
if (process.argv[2] === '--board') {
  const m = (await import(pathToFileURL(join(HERE, process.argv[3])).href)).default;
  writeFileSync(join(PROJECT, m.file), m.html);
  console.log(`${m.file}  ${m.w}×${m.h}  ${(m.html.length / 1024).toFixed(0)} KB`);
  process.exit(0);
}
const only = process.argv[2];
const indexPath = join(PROJECT, 'canvas.json');
const index = existsSync(indexPath)
  ? JSON.parse(readFileSync(indexPath, 'utf8'))
  : { v: 3, createdOnFiles: { v: 1, at: new Date().toISOString().replace(/\.\d+Z$/, 'Z') }, title: 'DevJanitor Explore', launch: { view: 'canvas' }, pages: [], boards: {}, order: [], notes: {}, designSystems: [] };

for (const page of PAGES) {
  if (!index.pages.some((p) => p.id === page.id)) index.pages.push({ id: page.id, name: page.name });
  if (only && only !== page.id) continue;
  let x = 0;
  for (const b of Object.values(index.boards)) if (b.page === page.id) x = Math.max(x, b.x + b.w + 80);
  for (const mod of page.boards) {
    const m = (await import(pathToFileURL(join(HERE, page.id, mod)).href)).default;
    writeFileSync(join(PROJECT, m.file), m.html);
    const prev = index.boards[m.file];
    index.boards[m.file] = { x: prev?.x ?? x, y: prev?.y ?? (page.y ?? 0), ...prev, w: m.w, h: m.h, title: m.title, page: page.id, radius: 12, ...(m.interactive ? { is_interactive: true } : {}) };
    if (!prev) x += m.w + 80;
    if (!index.order.includes(m.file)) index.order.push(m.file);
    console.log(`${m.file}  ${m.w}×${m.h}  ${(m.html.length / 1024).toFixed(0)} KB`);
  }
  for (const [id, note] of Object.entries(page.notes ?? {})) index.notes[id] = { ...note, page: page.id };
}
index.launch = { view: 'canvas', page: PAGES[PAGES.length - 1].id };
writeFileSync(indexPath, JSON.stringify(index, null, 2) + '\n');
