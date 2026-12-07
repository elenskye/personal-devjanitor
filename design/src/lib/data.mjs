// The invented C: drive every board draws from (no real names or paths: demo projects are Peck's weather-cli, notes-sync, pomelo-site).
// Sizes in GB (binary, shown as Windows shows them). A node: { name, kind: 'dir'|'file', size, cat, clean?, children? }.
//   cat   — file category (what the treemap can colour by): sys app dev media doc pack cache other
//   clean — what DevJanitor can do with it: 'auto' 一键清理能清 · 'ask' 要你定（只列出来 / 交给 Agent） · 'lock' 受保护
// Leaves marked `grain: n` are split into n pseudo files (deterministic) so the treemap gets a real texture.

export const DISK = { letter: 'C:', label: 'Windows', fs: 'NTFS', total: 476 };

const d = (name, children, o = {}) => ({ name, kind: 'dir', children, ...o });
const f = (name, size, o = {}) => ({ name, kind: 'file', size, ...o });
const g = (name, size, grain, o = {}) => ({ name, kind: 'dir', size, grain, ...o }); // a folder we don't spell out

const RAW = d('C:', [
  d('Users', [
    d('me', [
      d('AppData', [
        d('Local', [
          d('Docker', [d('wsl', [d('data', [f('ext4.vhdx', 38.6, { cat: 'dev', clean: 'ask' })])])], { cat: 'dev' }),
          d('pnpm', [g('store', 11.2, 60, { clean: 'auto' })], { cat: 'cache' }),
          d('Packages', [d('Ubuntu', [f('ext4.vhdx', 7.1, { cat: 'dev', clean: 'ask' })]), g('其他', 2.7, 18)], { cat: 'app' }),
          g('npm-cache', 6.4, 40, { cat: 'cache', clean: 'auto' }),
          g('Temp', 4.9, 50, { cat: 'cache', clean: 'auto' }),
          d('Google', [d('Chrome', [g('User Data', 3.8, 24, { clean: 'auto' })])], { cat: 'cache' }),
          g('Programs', 3.1, 16, { cat: 'app' }),
          g('JetBrains', 2.9, 14, { cat: 'cache', clean: 'auto' }),
          d('Microsoft', [g('Edge', 2.4, 16, { clean: 'auto' })], { cat: 'cache' }),
          d('pip', [g('cache', 1.4, 12, { clean: 'auto' })], { cat: 'cache' }),
        ]),
        d('Roaming', [g('Code', 2.2, 12), g('Slack', 1.3, 8), g('discord', 1.1, 8), g('npm', 0.6, 6), g('其他', 4.4, 30)], { cat: 'app' }),
        g('LocalLow', 2.1, 12, { cat: 'app' }),
      ]),
      d('Projects', [
        d('notes-sync', [g('target', 19.8, 70, { cat: 'dev', clean: 'auto' }), g('src', 0.4, 10), g('其他', 1.5, 8)]),
        d('ml-playground', [g('data', 9.9, 14, { cat: 'doc' }), g('.venv', 7.6, 40, { clean: 'auto' }), g('其他', 0.9, 8)]),
        d('weather-cli', [g('node_modules', 4.9, 60, { clean: 'auto' }), g('dist', 0.4, 6, { clean: 'auto' }), g('其他', 1.0, 8)]),
        g('old-experiments', 4.5, 22, { clean: 'ask' }),
        d('pomelo-site', [g('node_modules', 2.8, 40, { clean: 'auto' }), g('.next', 0.7, 8, { clean: 'auto' }), g('其他', 0.4, 6)]),
      ], { cat: 'dev' }),
      d('Downloads', [
        g('压缩包', 12.4, 9, { cat: 'pack', clean: 'ask' }),
        g('视频', 9.7, 6, { cat: 'media' }),
        g('安装包', 8.3, 14, { cat: 'pack', clean: 'ask' }),
        f('ubuntu-26.04-desktop-amd64.iso', 6.1, { cat: 'pack', clean: 'ask', modified: '2026-05-08' }),
        g('其他', 5.1, 30, { cat: 'doc' }),
      ]),
      g('Videos', 17.9, 16, { cat: 'media' }),
      g('Pictures', 18.4, 60, { cat: 'media' }),
      g('Documents', 12.9, 50, { cat: 'doc' }),
      d('.gradle', [g('caches', 5.2, 30, { clean: 'auto' }), g('其他', 0.7, 6)], { cat: 'cache' }),
      d('.cargo', [g('registry', 4.1, 30, { clean: 'auto' }), g('bin', 0.7, 6)], { cat: 'cache' }),
      g('.rustup', 3.6, 14, { cat: 'dev' }),
      g('.nuget', 3.2, 20, { cat: 'cache', clean: 'auto' }),
      g('.vscode', 1.1, 10, { cat: 'app' }),
      g('Desktop', 0.9, 10, { cat: 'doc' }),
    ]),
    g('Public', 1.2, 8, { cat: 'doc' }),
  ]),
  d('Program Files', [
    g('Microsoft Visual Studio', 14.9, 40),
    g('JetBrains', 6.8, 24),
    g('Games', 5.2, 10),
    g('Microsoft Office', 4.1, 20),
    g('Docker', 3.2, 12),
    g('dotnet', 2.3, 14),
    g('其他', 2.1, 20),
  ], { cat: 'app', clean: 'lock' }),
  d('Windows', [
    g('WinSxS', 11.8, 80, { clean: 'ask' }),
    g('System32', 6.9, 60),
    g('Installer', 4.2, 24),
    d('SoftwareDistribution', [g('Download', 2.7, 16, { cat: 'cache', clean: 'auto' }), g('其他', 0.2, 4)]),
    g('SysWOW64', 1.4, 20),
    g('assembly', 1.1, 10),
    g('Temp', 0.8, 12, { cat: 'cache', clean: 'auto' }),
    g('Fonts', 0.6, 10),
    g('其他', 1.7, 24),
  ], { cat: 'sys', clean: 'lock' }),
  f('pagefile.sys', 16.0, { cat: 'sys', clean: 'lock' }),
  f('hiberfil.sys', 12.7, { cat: 'sys', clean: 'ask' }),
  d('ProgramData', [g('Microsoft', 5.6, 30), g('Package Cache', 4.4, 20, { cat: 'cache', clean: 'ask' }), g('Docker', 1.1, 6), g('其他', 1.2, 12)], { cat: 'app', clean: 'lock' }),
  d('Program Files (x86)', [g('Windows Kits', 4.9, 24), g('Microsoft', 3.1, 16), g('其他', 1.7, 14)], { cat: 'app', clean: 'lock' }),
  g('System Volume Information', 9.4, 5, { cat: 'sys', clean: 'ask' }),
  g('$Recycle.Bin', 3.1, 12, { cat: 'cache', clean: 'auto' }),
  g('NTFS 元数据', 1.9, 3, { cat: 'sys', clean: 'lock' }),
  f('swapfile.sys', 0.3, { cat: 'sys', clean: 'lock' }),
]);

// deterministic PRNG (mulberry32) seeded from a string
function rng(seed) {
  let h = 1779033703 ^ seed.length;
  for (let i = 0; i < seed.length; i++) { h = Math.imul(h ^ seed.charCodeAt(i), 3432918353); h = (h << 13) | (h >>> 19); }
  let a = h >>> 0;
  return () => { a |= 0; a = (a + 0x6d2b79f5) | 0; let t = Math.imul(a ^ (a >>> 15), 1 | a); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; };
}

function finish(node, parent, path) {
  node.path = parent ? (parent.path === 'C:' ? 'C:\\' + node.name : parent.path + '\\' + node.name) : node.name;
  node.cat = node.cat ?? parent?.cat ?? 'other';
  node.clean = node.clean ?? parent?.clean ?? null;
  node.depth = parent ? parent.depth + 1 : 0;
  const r = rng(node.path);
  if (node.grain) {
    // split into pseudo files with a heavy-tailed size mix
    const ws = Array.from({ length: node.grain }, () => Math.pow(r(), 2.6) + 0.02);
    const sum = ws.reduce((a, b) => a + b, 0);
    node.grains = ws.map((w, i) => ({ name: `#${i}`, kind: 'file', size: (node.size * w) / sum, cat: node.cat, clean: node.clean, depth: node.depth + 1, anon: true }));
  }
  if (node.children) {
    node.children.forEach((c) => finish(c, node));
    node.children.sort((a, b) => b.size - a.size);
    node.size = node.children.reduce((s, c) => s + c.size, 0);
    node.files = node.children.reduce((s, c) => s + c.files, 0);
  } else {
    node.files = node.kind === 'file' ? 1 : Math.max(3, Math.round(node.size * (node.cat === 'media' ? 180 : node.cat === 'pack' ? 6 : 5200) * (0.6 + r() * 0.8)));
  }
  // a plausible "modified" stamp, days before 2026-12-07
  const days = node.clean === 'auto' ? Math.round(r() * 60) : Math.round(r() * r() * 900);
  const t = new Date(Date.UTC(2026, 11, 7) - days * 864e5);
  node.modified = node.modified ?? `${t.getUTCFullYear()}-${String(t.getUTCMonth() + 1).padStart(2, '0')}-${String(t.getUTCDate()).padStart(2, '0')}`;
  return node;
}

export const ROOT = finish(RAW, null);
export const USED = ROOT.size;
export const FREE = DISK.total - USED;

export const CATS = [
  { id: 'sys', name: '系统', en: 'SYSTEM' },
  { id: 'app', name: '程序', en: 'APPS' },
  { id: 'dev', name: '开发', en: 'DEV' },
  { id: 'cache', name: '缓存', en: 'CACHE' },
  { id: 'media', name: '影音图片', en: 'MEDIA' },
  { id: 'doc', name: '文档', en: 'DOCS' },
  { id: 'pack', name: '安装包和压缩包', en: 'PACKS' },
  { id: 'other', name: '其他', en: 'OTHER' },
];

/** "38.6 GB" / "412 MB" (binary units, the way Explorer writes them). */
export function size(gb) {
  if (gb >= 100) return `${Math.round(gb)} GB`;
  if (gb >= 1) return `${gb.toFixed(1)} GB`;
  const mb = gb * 1024;
  return mb >= 10 ? `${Math.round(mb)} MB` : `${mb.toFixed(1)} MB`;
}
export const pct = (v, of = USED) => `${((v / of) * 100).toFixed(1)}%`;
export const count = (n) => n.toLocaleString('en-US');

/** Find a node by path segments below C:, e.g. find('Users','me','Projects'). */
export function find(...segs) {
  let n = ROOT;
  for (const s of segs) { n = n.children?.find((c) => c.name === s); if (!n) throw new Error(`no ${segs.join('\\')}`); }
  return n;
}

/** Sum of sizes by predicate over the leaves that carry sizes (dirs with grain count as one). */
export function sum(pred, node = ROOT) {
  if (node.children) return node.children.reduce((s, c) => s + sum(pred, c), 0);
  return pred(node) ? node.size : 0;
}

/** Flat rows of the file tree with the given paths expanded. */
export function rows(expanded = [], node = ROOT, out = []) {
  for (const c of node.children ?? []) {
    const open = expanded.includes(c.path) && !!c.children;
    out.push({ node: c, depth: c.depth - 1, open, hasKids: !!c.children || !!c.grain });
    if (open) rows(expanded, c, out);
  }
  return out;
}

/** The n largest single items (files and unspelled folders) on the disk. */
export function top(n = 10, node = ROOT, acc = []) {
  if (node.children) node.children.forEach((c) => top(n, c, acc)); else acc.push(node);
  return node === ROOT ? acc.sort((a, b) => b.size - a.size).slice(0, n) : acc;
}
