// The invented C: drive every board draws from (no real names or paths: demo projects are Peck's weather-cli, notes-sync, pomelo-site).
// Sizes in GB (binary, shown as Windows shows them). A node: { name, kind: 'dir'|'file', size, cat, clean?, children? }.
//   cat   — file category (what the treemap can colour by): sys app dev media doc pack cache other
//   clean — what DevJanitor can do with it: 'auto' 一键清理能清 · 'ask' 要你定（只列出来 / 交给 Agent） · 'lock' 受保护
// Leaves marked `grain: n` are split into n pseudo files (deterministic) so the treemap gets a real texture.

export const DISK = { letter: 'C:', label: 'Windows', fs: 'NTFS', total: 476 };

const d = (name, children, o = {}) => ({ name, kind: 'dir', children, ...o });
const f = (name, size, o = {}) => ({ name, kind: 'file', size, ...o });
const g = (name, size, grain, o = {}) => ({ name, kind: 'dir', size, grain, ...o }); // a folder we don't spell out
const MB = (n) => n / 1024;

// What the ENV page's demo (r1/env-data.mjs) adds to the user folder and to Program Files: taken out of the
// media folders, Downloads' 其他, Program Files' 其他 and Games, so C:'s used total stays 397.9.
// The sandbox also writes small Rust-only files there (release, VERSION, node.exe … at 0 bytes, nothing
// moves): crates/core/src/sandbox/spec.rs `literals`.
const ENV_USER = 4.2 + 2.6 + 0.9 + 1.5 + 6.3 + 2.8 + MB(752 + 374 + 214 + 306 + 712);
const ENV_PF = MB(338 + 301 + 276 + 236 + 418 + 262 + 358 + 47 + 34);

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
          d('Programs', [
            d('Python', [g('Python313', MB(212), 10)]),
            g('Microsoft VS Code', MB(412), 10),
            g('Ollama', 1.4, 6),
            g('其他', 3.1 - MB(212) - MB(412) - 1.4, 10),
          ], { cat: 'app' }),
          g('JetBrains', 2.9, 14, { cat: 'cache', clean: 'auto' }),
          d('Microsoft', [g('Edge', 2.4, 16, { clean: 'auto' })], { cat: 'cache' }),
          d('pip', [g('cache', 1.4, 12, { clean: 'auto' })], { cat: 'cache' }),
          d('Android', [d('Sdk', [d('platforms', [g('android-36', 1.2, 8)]), g('system-images', 3.0, 6)])], { cat: 'dev' }),
        ]),
        d('Roaming', [
          g('Code', 2.2, 12), g('Slack', 1.3, 8), g('discord', 1.1, 8), g('npm', 0.6, 6),
          d('nvm', [g('v24.12.0', MB(96), 8), g('v22.21.1', MB(91), 8), g('v18.20.8', MB(81), 8)], { cat: 'dev' }),
          g('DBeaverData', MB(138), 6), g('GitHub CLI', MB(1), 1),
          g('其他', 4.4 - MB(96 + 91 + 81) - MB(138) - MB(1), 30),
        ], { cat: 'app' }),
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
        g('其他', 5.1 - (ENV_USER - 18), 30, { cat: 'doc' }),
      ]),
      g('Videos', 17.9 - 7, 16, { cat: 'media' }),
      g('Pictures', 18.4 - 7, 60, { cat: 'media' }),
      g('Documents', 12.9 - 4, 50, { cat: 'doc' }),
      d('.gradle', [g('caches', 5.2, 30, { clean: 'auto' }), g('其他', 0.7, 6)], { cat: 'cache' }),
      d('.cargo', [g('registry', 4.1, 30, { clean: 'auto' }), g('bin', 0.7, 6)], { cat: 'cache' }),
      d('.rustup', [d('toolchains', [
        g('stable-x86_64-pc-windows-msvc', 1.7, 8),
        g('nightly-2026-08-02-x86_64-pc-windows-msvc', 1.9, 8),
      ])], { cat: 'dev' }),
      d('.ollama', [g('models', 6.3, 12)], { cat: 'other' }),
      d('.cache', [d('huggingface', [g('hub', 2.8, 10, { cat: 'other' })])], { cat: 'cache' }),
      d('.android', [g('avd', 2.6, 6)], { cat: 'other' }),
      d('scoop', [d('apps', [d('nodejs-lts', [g('20.19.5', MB(88), 6)]), g('其他', 1.1 - MB(88), 12, { cat: 'other' })]), g('cache', 0.4, 8, { cat: 'other' })], { cat: 'app' }),
      d('go', [d('pkg', [g('mod', 0.9, 20, { clean: 'auto' })])], { cat: 'cache' }),
      d('.bun', [g('bin', MB(112), 4), d('install', [g('cache', MB(640), 20, { cat: 'cache', clean: 'auto' })])], { cat: 'dev' }),
      g('.wdm', MB(712), 23, { cat: 'other', modified: '2026-03-11' }),
      d('.pyenv', [d('pyenv-win', [d('versions', [g('3.12.10', MB(198), 10), g('3.10.11', MB(176), 10)])])], { cat: 'dev' }),
      g('.claude', MB(306), 12, { cat: 'other' }),
      d('.local', [d('share', [d('claude', [d('versions', [f('2.3.1', MB(214))])])])], { cat: 'other' }),
      g('.nuget', 3.2, 20, { cat: 'cache', clean: 'auto' }),
      g('.vscode', 1.1, 10, { cat: 'app' }),
      g('Desktop', 0.9, 10, { cat: 'doc' }),
    ]),
    g('Public', 1.2, 8, { cat: 'doc' }),
  ]),
  d('Program Files', [
    d('Microsoft Visual Studio', [d('18', [g('Community', 10.6, 30)]), d('2022', [g('BuildTools', 14.9 - 10.6, 12)])]),
    d('JetBrains', [g('IntelliJ IDEA 2026.3', 4.1, 14), g('PyCharm 2025.2', 6.8 - 4.1, 10)]),
    g('Games', 5.2 - (ENV_PF - 1.6), 10),
    g('Microsoft Office', 4.1, 20),
    g('Docker', 3.2, 12),
    d('dotnet', [d('sdk', [g('10.0.100', 1.2, 8), g('8.0.416', 2.3 - 1.2, 6)])]),
    d('Eclipse Adoptium', [g('jdk-25.0.1.8-hotspot', MB(338), 8), g('jdk-17.0.17.10-hotspot', MB(301), 8)]),
    d('PostgreSQL', [g('17', MB(418), 8)]),
    g('Git', MB(358), 10),
    g('Go', MB(276), 8),
    g('DBeaver', MB(262), 6),
    g('WSL', MB(236), 4),
    g('GitHub CLI', MB(47), 2),
    d('WindowsApps', [g('Microsoft.DesktopAppInstaller_1.27.350.0_x64', MB(34), 4)]),
    g('其他', 2.1 - 1.6, 20),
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
  d('Program Files (x86)', [d('Windows Kits', [g('10', 4.9, 24)]), g('Microsoft', 3.1, 16), g('其他', 1.7, 14)], { cat: 'app', clean: 'lock' }),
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
