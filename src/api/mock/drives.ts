// The mock's drives as trees. C: is the design's invented drive (design/src/lib/data.mjs: same names, sizes, categories),
// its "grain" folders grown into real-looking files and padded with generated filler to a node budget (?mock&nodes=…).
// Deterministic: the same budget gives the same tree. Names are invented (weather-cli, notes-sync, pomelo-site, user me).
import type { Cat } from '../types';
import { CATS } from '../types';
import { DAY, GiB } from '../../lib/size';
import { TreeBuilder, type FakeTree } from './tree';

const CLU = 4096;

// deterministic PRNG (mulberry32) seeded from a string, as in data.mjs
export function rng(seed: string) {
  let h = 1779033703 ^ seed.length;
  for (let i = 0; i < seed.length; i++) { h = Math.imul(h ^ seed.charCodeAt(i), 3432918353); h = (h << 13) | (h >>> 19); }
  let a = h >>> 0;
  return () => { a |= 0; a = (a + 0x6d2b79f5) | 0; let t = Math.imul(a ^ (a >>> 15), 1 | a); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; };
}
type R = () => number;
const pick = <T,>(r: R, a: readonly T[]) => a[Math.floor(r() * a.length)];
const hex = (r: R, n: number) => { let s = ''; for (let i = 0; i < n; i++) s += '0123456789abcdef'[(r() * 16) | 0]; return s; };
const p2 = (n: number) => String(n).padStart(2, '0');

// ---------------------------------------------------------------- spec (design data.mjs RAW)
type Lock = 'tree' | 'self';
type Kind = keyof typeof KINDS;
interface O { cat?: Cat; lock?: Lock; kind?: Kind; recent?: boolean; days?: number }
type Spec =
  | ({ t: 'd'; name: string; kids: Spec[] } & O)
  | ({ t: 'f'; name: string; gb: number } & O)
  | ({ t: 'g'; name: string; gb: number; grain: number } & O)
  | ({ t: 'flat'; name: string; gb: number; count: number } & O);
const d = (name: string, kids: Spec[], o: O = {}): Spec => ({ t: 'd', name, kids, ...o });
const f = (name: string, gb: number, o: O = {}): Spec => ({ t: 'f', name, gb, ...o });
const g = (name: string, gb: number, grain: number, o: O = {}): Spec => ({ t: 'g', name, gb, grain, ...o });
const A = { recent: true } as const;

/** The 100 k-file folder that proves the tree stays smooth. */
export const CAMERA_ROLL = ['Users', 'me', 'Pictures', 'camera-roll'];

const MB = (n: number) => n / 1024;
// What the ENV page's demo (design r1/env-data.mjs) adds to the user folder and to Program Files: taken out of the media
// folders, Downloads' 其他, Program Files' 其他 and Games, so C:'s used total stays as it was (design data.mjs ENV_USER, ENV_PF).
const ENV_USER = 4.2 + 2.6 + 0.9 + 1.5 + 6.3 + 2.8 + MB(752 + 374 + 214 + 306 + 712);
const ENV_PF = MB(338 + 301 + 276 + 236 + 418 + 262 + 358 + 47 + 34);

/** NVIDIA's shader cache without a limit (?mock&state=clean-nvidia): on top of the design's C:. */
export const NVIDIA_GB = 23.4;

const C_SPEC = (flatCount: number, nvidia: boolean): Spec => d('C:', [
  d('Users', [
    d('me', [
      d('AppData', [
        d('Local', [
          d('Docker', [d('wsl', [d('data', [f('ext4.vhdx', 38.6, { cat: 'dev', days: 333 })])])], { cat: 'dev' }),
          d('pnpm', [g('store', 11.2, 60, A)], { cat: 'cache' }),
          d('Packages', [d('Ubuntu', [f('ext4.vhdx', 7.1, { cat: 'dev', days: 222 })]), g('其他', 2.7, 18)], { cat: 'app' }),
          g('npm-cache', 6.4, 40, { cat: 'cache', ...A }),
          g('Temp', 4.9, 50, { cat: 'cache', ...A }),
          d('Google', [d('Chrome', [g('User Data', 3.8, 24, A)])], { cat: 'cache' }),
          d('Programs', [
            d('Python', [g('Python313', MB(212), 10)]),
            g('Microsoft VS Code', MB(412), 10),
            g('Ollama', 1.4, 6),
            g('其他', 3.1 - MB(212) - MB(412) - 1.4, 10),
          ], { cat: 'app' }),
          g('JetBrains', 2.9, 14, { cat: 'cache', ...A }),
          d('Microsoft', [g('Edge', 2.4, 16, A)], { cat: 'cache' }),
          d('pip', [g('cache', 1.4, 12, A)], { cat: 'cache' }),
          d('Android', [d('Sdk', [d('platforms', [g('android-36', 1.2, 8)]), g('system-images', 3.0, 6)])], { cat: 'dev' }),
          g('DevJanitor', 0.05, 2, { cat: 'app', lock: 'tree' }),
          ...(nvidia ? [d('NVIDIA', [g('DXCache', NVIDIA_GB, 24, A)], { cat: 'cache' })] : []),
        ], { lock: 'self' }),
        d('Roaming', [
          g('Code', 2.2, 12), g('Slack', 1.3, 8), g('discord', 1.1, 8), g('npm', 0.6, 6),
          d('nvm', [g('v24.12.0', MB(96), 8), g('v22.21.1', MB(91), 8), g('v18.20.8', MB(81), 8)], { cat: 'dev' }),
          g('DBeaverData', MB(138), 6), g('GitHub CLI', MB(1), 1),
          g('其他', 4.4 - MB(96 + 91 + 81) - MB(138) - MB(1), 30),
        ], { cat: 'app', lock: 'self' }),
        g('LocalLow', 2.1, 12, { cat: 'app' }),
      ], { lock: 'self' }),
      d('Projects', [
        d('notes-sync', [g('target', 19.8, 70, { cat: 'dev', ...A }), g('src', 0.4, 10), g('其他', 1.5, 8)]),
        d('ml-playground', [d('data', [f('ml-dataset-v3.zip', 2.4, { cat: 'pack', days: 281 }), g('shards', 7.5, 13, { kind: 'data' })], { cat: 'doc' }), g('.venv', 7.6, 40, A), g('其他', 0.9, 8)]),
        d('weather-cli', [g('node_modules', 4.9, 60, A), g('dist', 0.4, 6, A), g('其他', 1.0, 8)]),
        g('old-experiments', 4.5, 22),
        d('pomelo-site', [g('node_modules', 2.8, 40, A), g('.next', 0.7, 8, A), g('其他', 0.4, 6)]),
      ], { cat: 'dev' }),
      // the duplicates, big files and installers of the CLEAN boards (design/src/r1/clean.mjs) are real files here
      d('Downloads', [
        d('压缩包', [f('ml-dataset-v3.zip', 2.4, { days: 281 }), f('2026 相册导出.zip', 1.2, { days: 66 }), g('归档', 8.8, 7, { kind: 'archives' })], { cat: 'pack' }),
        d('视频', [f('GX010231.MP4', 3.6, { days: 116 }), g('clips', 6.1, 5, { kind: 'videos' })], { cat: 'media' }),
        d('安装包', [f('DockerDesktopInstaller.exe', 0.58, { days: 45 }), f('node-v24.11.0-x64.msi', 0.0303, { days: 36 }), g('old', 7.6897, 13, { kind: 'installers' })], { cat: 'pack' }),
        f('ubuntu-26.04-desktop-amd64.iso', 6.1, { cat: 'pack', days: 213 }),
        f('论文终稿.pdf', 0.047, { cat: 'doc', days: 199 }),
        f('node-v24.11.0-x64.msi', 0.0303, { cat: 'pack', days: 36 }),
        g('其他', 5.0227 - (ENV_USER - 18), 30, { cat: 'doc' }),
      ]),
      d('Videos', [
        f('2025-12 年会.mp4', 4.2, { days: 372 }),
        d('2026-08 海边', [f('GX010231.MP4', 3.6, { days: 116 }), g('clips', 1.0, 6, { kind: 'videos' })]),
        g('clips', 9.1 - 7, 10, { kind: 'videos' }),
      ], { cat: 'media' }),
      d('Pictures', [
        { t: 'flat', name: CAMERA_ROLL[3], gb: 14.2 - 7, count: flatCount, cat: 'media', kind: 'camera' },
        g('Screenshots', 1.6, 20, { kind: 'shots' }),
        f('2026 相册导出.zip', 1.2, { cat: 'pack', days: 66 }),
        g('2025', 0.8, 14),
        g('家里', 0.6, 8),
      ], { cat: 'media' }),
      d('Documents', [
        g('工作', 4.0 - 3, 14),
        d('论文', [f('论文终稿.pdf', 0.047, { days: 200 }), g('drafts', 2.053, 9)]),
        d('Zoom', [f('2025-03 组会录屏.mp4', 1.9, { cat: 'media', days: 640 }), g('rec', 0.6, 4, { cat: 'media', kind: 'videos' })]),
        d('备份', [f('ml-dataset-v3.zip', 2.4, { cat: 'pack', days: 233 }), g('phone', 0.2, 4)]),
        d('装机', [f('node-v24.11.0-x64.msi', 0.0303, { cat: 'pack', days: 35 }), g('drivers', 0.3697, 4)]),
        g('私人', 1.3 - 1, 8),
      ], { cat: 'doc' }),
      d('.gradle', [g('caches', 5.2, 30, A), g('其他', 0.7, 6)], { cat: 'cache' }),
      d('.cargo', [g('registry', 4.1, 30, A), g('bin', 0.7, 6)], { cat: 'cache' }),
      d('.rustup', [d('toolchains', [
        g('stable-x86_64-pc-windows-msvc', 1.7, 8),
        g('nightly-2026-08-02-x86_64-pc-windows-msvc', 1.9, 8),
      ])], { cat: 'dev' }),
      d('.ollama', [g('models', 6.3, 12)], { cat: 'other' }),
      d('.cache', [d('huggingface', [g('hub', 2.8, 10, { cat: 'other' })])], { cat: 'cache' }),
      d('.android', [g('avd', 2.6, 6)], { cat: 'other' }),
      d('scoop', [d('apps', [d('nodejs-lts', [g('20.19.5', MB(88), 6)]), g('其他', 1.1 - MB(88), 12, { cat: 'other' })]), g('cache', 0.4, 8, { cat: 'other' })], { cat: 'app' }),
      d('go', [d('pkg', [g('mod', 0.9, 20, A)])], { cat: 'cache' }),
      d('.bun', [g('bin', MB(112), 4), d('install', [g('cache', MB(640), 20, { cat: 'cache', ...A })])], { cat: 'dev' }),
      g('.wdm', MB(712), 23, { cat: 'other' }),
      d('.pyenv', [d('pyenv-win', [d('versions', [g('3.12.10', MB(198), 10), g('3.10.11', MB(176), 10)])])], { cat: 'dev' }),
      g('.claude', MB(306), 12, { cat: 'other' }),
      d('.local', [d('share', [d('claude', [d('versions', [f('2.3.1', MB(214))])])])], { cat: 'other' }),
      g('.nuget', 3.2, 20, { cat: 'cache', ...A }),
      g('.vscode', 1.1, 10, { cat: 'app' }),
      d('Desktop', [f('论文终稿.pdf', 0.047, { days: 198 }), f('node-v24.11.0-x64.msi', 0.0303, { cat: 'pack', days: 35 }), g('其他', 0.8227, 10)], { cat: 'doc' }),
    ], { lock: 'self' }),
    g('Public', 1.2, 8, { cat: 'doc' }),
  ], { lock: 'self' }),
  d('Program Files', [
    d('Microsoft Visual Studio', [d('18', [g('Community', 10.6, 30)]), d('2022', [g('BuildTools', 14.9 - 10.6, 12)])]),
    d('JetBrains', [g('IntelliJ IDEA 2026.3', 4.1, 14), g('PyCharm 2025.2', 6.8 - 4.1, 10)]),
    g('Games', 5.2 - (ENV_PF - 1.6), 10), g('Microsoft Office', 4.1, 20), g('Docker', 3.2, 12),
    d('dotnet', [d('sdk', [g('10.0.100', 1.2, 8), g('8.0.416', 2.3 - 1.2, 6)])]),
    d('Eclipse Adoptium', [g('jdk-25.0.1.8-hotspot', MB(338), 8), g('jdk-17.0.17.10-hotspot', MB(301), 8)]),
    d('PostgreSQL', [g('17', MB(418), 8)]),
    g('Git', MB(358), 10), g('Go', MB(276), 8), g('DBeaver', MB(262), 6), g('WSL', MB(236), 4), g('GitHub CLI', MB(47), 2),
    d('WindowsApps', [g('Microsoft.DesktopAppInstaller_1.27.350.0_x64', MB(34), 4)]),
    g('其他', 2.1 - 1.6, 20),
  ], { cat: 'app', lock: 'tree' }),
  d('Windows', [
    g('WinSxS', 11.8, 80), g('System32', 6.9, 60), 
    d('Installer', [f('3f2a1c8.msi', 1.1, { days: 210 }), f('5b7d20e.msp', 0.5, { days: 160 }), g('{A1B2}', 2.6, 24)]),
    d('SoftwareDistribution', [g('Download', 2.7, 16, { cat: 'cache', ...A }), g('其他', 0.2, 4)]),
    g('SysWOW64', 1.4, 20), g('assembly', 1.1, 10), g('Temp', 0.8, 12, { cat: 'cache', ...A }), g('Fonts', 0.6, 10), g('LiveKernelReports', 0.6, 4), g('其他', 1.1, 20),
  ], { cat: 'sys', lock: 'tree' }),
  f('pagefile.sys', 16.0, { cat: 'sys', lock: 'tree', recent: true }),
  f('hiberfil.sys', 12.7, { cat: 'sys', lock: 'tree', recent: true }),
  d('ProgramData', [g('Microsoft', 5.6, 30), g('Package Cache', 4.4, 20, { cat: 'cache' }), g('Docker', 1.1, 6),
    d('Dell', [d('SARemediation', [d('SystemRepair', [g('Snapshots', 0.9, 6)])])]), g('其他', 0.3, 12)], { cat: 'app', lock: 'tree' }),
  d('Program Files (x86)', [d('Windows Kits', [g('10', 4.9, 24)]), g('Microsoft', 3.1, 16), g('其他', 1.7, 14)], { cat: 'app', lock: 'tree' }),
  g('System Volume Information', 9.4, 5, { cat: 'sys', lock: 'tree', kind: 'sysvol' }),
  g('$Recycle.Bin', 3.1, 12, { cat: 'cache', lock: 'tree', kind: 'recycle', ...A }),
  // NTFS metadata files at the root (the design's「NTFS 元数据」block); 0.4 GB less than the design so a 差额 shows
  f('$MFT', 1.25, { cat: 'sys', lock: 'tree', recent: true }), f('$LogFile', 0.0625, { cat: 'sys', lock: 'tree', recent: true }),
  f('$Secure', 0.11, { cat: 'sys', lock: 'tree', recent: true }), f('$Bitmap', 0.015, { cat: 'sys', lock: 'tree', recent: true }),
  f('$UpCase', 0.000125, { cat: 'sys', lock: 'tree' }), f('$Boot', 0.000008, { cat: 'sys', lock: 'tree' }),
  f('swapfile.sys', 0.3, { cat: 'sys', lock: 'tree', recent: true }),
]);

const D_SPEC = (): Spec => d('D:', [
  d('Games', [d('SteamLibrary', [d('steamapps', [d('common', [
    g('Star Harbor', 68.4, 60), g('Rally Days', 41.7, 40), g('Tiny Kingdoms', 22.3, 30), g('Night Signal', 14.8, 20), g('Paper Fleet', 6.1, 12),
  ]), g('shadercache', 4.2, 20, { cat: 'cache' }), g('downloading', 2.4, 6, { cat: 'cache' })])])], { cat: 'app' }),
  d('Backups', [g('phone', 38.2, 30, { cat: 'pack', kind: 'archives' }), g('laptop-2025', 41.5, 12, { cat: 'pack', kind: 'archives' }), f('photos-2019-2024.7z', 19.6, { cat: 'pack', days: 410 })], { cat: 'pack' }),
  d('Media', [g('Movies', 33.3, 20, { cat: 'media', kind: 'videos' }), g('Music', 11.7, 60, { cat: 'media', kind: 'music' }), g('Recordings', 4.9, 12, { cat: 'media', kind: 'videos' })], { cat: 'media' }),
  d('VMs', [f('dev-box.vhdx', 28.0, { cat: 'dev', days: 40 }), f('win11-test.vhdx', 12.5, { cat: 'dev', days: 190 })], { cat: 'dev' }),
  d('Projects', [g('archive', 5.3, 40, { cat: 'dev' }), g('notes-sync-old', 2.1, 20, { cat: 'dev' })], { cat: 'dev' }),
  g('报税', 0.4, 6, { cat: 'doc' }),
  g('System Volume Information', 1.1, 4, { cat: 'sys', lock: 'tree', kind: 'sysvol' }),
  g('$RECYCLE.BIN', 0.6, 6, { cat: 'cache', lock: 'tree', kind: 'recycle' }),
]);

const E_SPEC = (): Spec => d('E:', [
  g('DCIM', 9.1, 40, { cat: 'media', kind: 'camera' }),
  g('Installers', 6.2, 10, { cat: 'pack', kind: 'installers' }),
  g('Backup', 5.4, 8, { cat: 'pack', kind: 'archives' }),
  g('Docs', 2.6, 30, { cat: 'doc' }),
  g('$RECYCLE.BIN', 0.2, 4, { cat: 'cache', lock: 'tree', kind: 'recycle' }),
]);

// ---------------------------------------------------------------- names of the generated files

const EXT: Record<Cat, readonly string[]> = {
  sys: ['.dll', '.sys', '.exe', '.mui', '.dat', '.cat', '.manifest'],
  app: ['.dll', '.exe', '.pak', '.dat', '.json', '.bin', '.asar', '.db'],
  dev: ['.rs', '.ts', '.js', '.py', '.json', '.lock', '.toml', '.md'],
  cache: ['', '.tmp', '.bin', '.cache', '.dat'],
  media: ['.jpg', '.png', '.mp4', '.mov', '.heic'],
  doc: ['.pdf', '.docx', '.xlsx', '.pptx', '.md', '.txt', '.csv'],
  pack: ['.zip', '.7z', '.rar', '.tar.gz'],
  other: ['.dat', '.log', '.bin'],
};
const WORDS = ['core', 'utils', 'assets', 'data', 'config', 'common', 'shared', 'runtime', 'modules', 'lib', 'resources', 'plugins', 'local', 'profiles', 'logs', 'index', 'storage', 'blob', 'meta', 'parts'];
const PKGS = ['react', 'react-dom', 'typescript', 'vite', 'esbuild', 'rollup', '@babel', 'lodash', 'zod', 'date-fns', 'eslint', 'prettier', 'postcss', 'tailwindcss', 'next', '@types', 'undici', 'sharp', 'chalk', 'commander', 'yaml', 'semver', 'picomatch', 'debug', 'ws', 'acorn', 'terser', 'browserslist', 'caniuse-lite', '@swc', 'vitest', 'jsdom'];
const CRATES = ['serde', 'tokio', 'syn', 'quote', 'proc-macro2', 'rand', 'regex', 'clap', 'anyhow', 'thiserror', 'reqwest', 'hyper', 'rusqlite', 'windows-sys', 'tracing', 'bytes', 'futures', 'itertools', 'memchr', 'once_cell', 'libc', 'log'];
const PYPKGS = ['numpy', 'torch', 'pandas', 'scipy', 'sklearn', 'matplotlib', 'transformers', 'tokenizers', 'pyarrow', 'PIL', 'jupyterlab', 'IPython', 'tqdm', 'requests', 'urllib3', 'certifi', 'safetensors', 'sympy'];
const COMPONENTS = ['windows-shell32', 'windows-kernelbase', 'microsoft-windows-d3d', 'windows-mediaplayer', 'windows-defender', 'windows-ie-htmlrendering', 'netfx4-mscorlib', 'windows-gdiplus', 'windows-directx', 'windows-photos', 'windows-printing', 'windows-search'];
const GAMEFILES = ['pak', 'bin', 'bank', 'vpk', 'dat', 'assets'];

interface KindDef { dir: (r: R, depth: number, i: number) => string; file: (r: R, depth: number, i: number, cat: Cat) => string; flat?: number; depth?: number }
const word = (r: R) => pick(r, WORDS);
const generic: KindDef = { dir: (r) => word(r), file: (r, _d, i, cat) => `${word(r)}-${i}${pick(r, EXT[cat])}` };
const KINDS = {
  generic,
  nm: { dir: (r: R, d: number) => (d === 0 ? pick(r, PKGS) : pick(r, ['dist', 'lib', 'esm', 'cjs', 'src', 'types', 'bin'])), file: (r: R, _d: number, i: number) => `${pick(r, ['index', 'main', 'chunk', 'utils', 'parser', 'core', 'shim'])}${i ? `-${i}` : ''}${pick(r, ['.js', '.js', '.mjs', '.d.ts', '.map', '.cjs', '.json'])}` },
  target: { dir: (r: R, d: number) => (d === 0 ? pick(r, ['debug', 'release']) : d === 1 ? pick(r, ['deps', 'build', 'incremental', '.fingerprint']) : `${pick(r, CRATES)}-${hex(r, 16)}`), file: (r: R) => `${pick(r, ['lib', ''])}${pick(r, CRATES).replace(/-/g, '_')}-${hex(r, 16)}${pick(r, ['.rlib', '.rmeta', '.d', '.o', '.pdb', '.dll'])}` },
  venv: { dir: (r: R, d: number) => (d === 0 ? pick(r, ['Lib', 'Scripts', 'share']) : d === 1 ? 'site-packages' : pick(r, PYPKGS)), file: (r: R) => `${pick(r, ['__init__', 'core', 'utils', 'ops', 'functional', '_C', 'modeling'])}${pick(r, ['.py', '.py', '.pyc', '.pyd', '.dll'])}` },
  pnpm: { dir: (r: R, d: number) => (d === 0 ? 'v10' : d === 1 ? 'files' : hex(r, 2)), file: (r: R) => `${hex(r, 30)}${pick(r, ['', '', '-exec', '-index.json'])}` },
  npmc: { dir: (r: R, d: number) => (d === 0 ? pick(r, ['_cacache', '_logs']) : d === 1 ? pick(r, ['content-v2', 'index-v5']) : hex(r, 2)), file: (r: R) => hex(r, 40) },
  temp: { dir: (r: R) => `{${hex(r, 8)}-${hex(r, 4)}-${hex(r, 4)}}`, file: (r: R) => pick(r, [`tmp${hex(r, 4).toUpperCase()}.tmp`, `~DF${hex(r, 6).toUpperCase()}.TMP`, `${word(r)}-${hex(r, 6)}.log`, `${hex(r, 8)}.etl`]) },
  browser: { dir: (r: R, d: number) => (d === 0 ? pick(r, ['Default', 'Profile 1']) : pick(r, ['Cache', 'Code Cache', 'Service Worker', 'IndexedDB', 'GPUCache'])), file: (r: R) => pick(r, [`f_${hex(r, 6)}`, `data_${(r() * 4) | 0}`, `${hex(r, 16)}_0`, 'index']) },
  winsxs: { dir: (r: R) => `amd64_${pick(r, COMPONENTS)}_31bf3856ad364e35_10.0.26100.${1000 + ((r() * 3000) | 0)}_none_${hex(r, 16)}`, file: (r: R) => `${pick(r, COMPONENTS).split('-').pop()}${pick(r, ['.dll', '.dll', '.exe', '.mui', '.manifest'])}` },
  sys32: { dir: (r: R, d: number) => (d === 0 ? pick(r, ['drivers', 'DriverStore', 'catroot', 'en-US', 'wbem', 'spool']) : `${word(r)}.inf_amd64_${hex(r, 16)}`), file: (r: R, _d: number, i: number) => `${pick(r, ['win', 'nt', 'ms', 'd3d', 'kernel', 'user', 'shell', 'net', 'crypt'])}${pick(r, ['32', 'core', 'api', 'svc', 'host', ''])}${i % 7 ? '' : i}${pick(r, ['.dll', '.dll', '.exe', '.sys', '.mui'])}` },
  camera: { dir: () => 'IMG', file: (r: R, _d: number, i: number) => { const t = new Date(Date.UTC(2023, 0, 1) + i * 977_000 + ((r() * 600_000) | 0)); return `IMG_${t.getUTCFullYear()}${p2(t.getUTCMonth() + 1)}${p2(t.getUTCDate())}_${p2(t.getUTCHours())}${p2(t.getUTCMinutes())}${p2(t.getUTCSeconds())}_${i}${r() < 0.06 ? '.mp4' : r() < 0.1 ? '.heic' : '.jpg'}`; } },
  shots: { dir: () => 'old', file: (_r: R, _d: number, i: number) => `Screenshot ${2025 + (i % 2)}-${p2((i % 12) + 1)}-${p2((i % 28) + 1)} ${p2(i % 24)}${p2(i % 60)}${i}.png` },
  videos: { dir: (r: R) => pick(r, ['2024', '2025', 'clips', 'exports']), file: (r: R, _d: number, i: number) => `${pick(r, ['trip', 'demo', 'talk', 'family', 'screen-recording', 'raw'])}-${i}${pick(r, ['.mp4', '.mkv', '.mov'])}` },
  music: { dir: (r: R) => `${pick(r, ['Blue', 'Night', 'Paper', 'Static', 'Glass'])} ${pick(r, ['Rooms', 'Lines', 'Engines', 'Birds'])}`, file: (r: R, _d: number, i: number) => `${p2(i % 20 + 1)} ${pick(r, ['Intro', 'Signal', 'Drift', 'Late', 'Echo', 'Field'])}${pick(r, ['.flac', '.mp3'])}` },
  docs: { dir: (r: R) => pick(r, ['工作', '合同', 'notes', 'papers', 'receipts', 'slides', 'tax-2025']), file: (r: R, _d: number, i: number) => `${pick(r, ['report', 'invoice', '计划', 'draft', 'minutes', 'paper', 'budget', 'notes'])}-${i}${pick(r, EXT.doc)}` },
  archives: { dir: (r: R) => pick(r, ['old', '2024', '2025']), file: (r: R, _d: number, i: number) => `${pick(r, ['backup', 'export', 'photos', 'project', 'dataset', 'logs'])}-${i}${pick(r, EXT.pack)}` },
  installers: { dir: () => 'old', file: (r: R, _d: number, i: number) => `${pick(r, ['setup', 'installer', 'VSCodeUserSetup-x64', 'node-v24-x64', 'python-3.14-amd64', 'Docker Desktop Installer', 'jdk-25_windows-x64_bin'])}-${i}${pick(r, ['.exe', '.msi', '.exe'])}` },
  crates: { dir: (r: R, d: number) => (d === 0 ? pick(r, ['cache', 'src', 'index']) : d === 1 ? `index.crates.io-${hex(r, 16)}` : `${pick(r, CRATES)}-1.${(r() * 40) | 0}.${(r() * 9) | 0}`), file: (r: R) => `${pick(r, CRATES)}-1.${(r() * 40) | 0}.${(r() * 9) | 0}${pick(r, ['.crate', '.rs', '.rs', '.toml'])}` },
  jars: { dir: (r: R, d: number) => (d === 0 ? 'modules-2' : d === 1 ? 'files-2.1' : pick(r, ['org.jetbrains.kotlin', 'com.google.guava', 'androidx.core', 'io.netty', 'org.apache.commons'])), file: (r: R, _d: number, i: number) => `${pick(r, ['kotlin-stdlib', 'guava', 'core', 'netty-common', 'commons-lang3'])}-${i % 9}.${i % 13}${pick(r, ['.jar', '.pom', '.module'])}` },
  data: { dir: (r: R) => pick(r, ['raw', 'processed', 'shards', 'eval']), file: (r: R, _d: number, i: number) => `part-${String(i).padStart(5, '0')}${pick(r, ['.parquet', '.csv', '.npy', '.arrow'])}` },
  sysvol: { dir: () => 'SPP', file: (r: R) => `{${hex(r, 8)}-${hex(r, 4)}-${hex(r, 4)}-${hex(r, 4)}-${hex(r, 12)}}{3808876b-c176-4e48-b7ae-04046e6cc752}` },
  recycle: { dir: (r: R) => `S-1-5-21-${(r() * 1e9) | 0}-${(r() * 1e9) | 0}-1001`, file: (r: R) => `$R${hex(r, 6).toUpperCase()}${pick(r, ['.zip', '.mp4', '', '.log', '.png'])}` },
  game: { dir: (r: R) => pick(r, ['Content', 'Paks', 'Binaries', 'Movies', 'Audio', 'Data']), file: (r: R, _d: number, i: number) => `${pick(r, ['pakchunk', 'data', 'audio', 'world', 'shaders'])}${i}.${pick(r, GAMEFILES)}` },
} satisfies Record<string, KindDef>;

const BY_NAME: Record<string, Kind> = {
  node_modules: 'nm', target: 'target', '.venv': 'venv', store: 'pnpm', 'npm-cache': 'npmc', Temp: 'temp', 'User Data': 'browser', Edge: 'browser',
  WinSxS: 'winsxs', System32: 'sys32', SysWOW64: 'sys32', Videos: 'videos', 视频: 'videos', Documents: 'docs', Desktop: 'docs', Public: 'docs',
  压缩包: 'archives', registry: 'crates', caches: 'jars', data: 'data', '2025': 'camera',
};
const kindOf = (s: { name: string; kind?: Kind }, cat: Cat, parent: string): Kind =>
  s.kind ?? BY_NAME[s.name] ?? (parent === 'common' ? 'game' : cat === 'doc' ? 'docs' : cat === 'pack' ? 'archives' : cat === 'media' ? 'videos' : 'generic');

// ---------------------------------------------------------------- building

function emitFiles(b: TreeBuilder, r: R, k: KindDef, depth: number, count: number, bytes: number, cat: number, lock: boolean, age: () => number, from = 0) {
  const w = new Float64Array(count);
  let sum = 0;
  for (let i = 0; i < count; i++) { w[i] = Math.pow(r(), 2.6) + 0.02; sum += w[i]; }
  const names = new Set<string>();
  const now = NOW;
  for (let i = 0; i < count; i++) {
    let nm = k.file(r, depth, from + i, CATS[cat]);
    if (names.has(nm)) nm = nm.replace(/(\.[^.]*)?$/, `-${from + i}$1`);
    names.add(nm);
    // allocated = whole clusters, rounded (not up) so the folder keeps its design size on average; tiny files are
    // resident in the MFT record (0 allocated), as on NTFS
    const target = (bytes * w[i]) / sum;
    b.file(nm, Math.round(target / CLU) * CLU, Math.max(1, Math.round(target - r() * Math.min(target * 0.1, 3000))), now - age(), cat, lock);
  }
}

/** A folder we don't spell out (a design "grain"): `count` nodes below, nested like the real thing. */
function grow(b: TreeBuilder, r: R, k: KindDef, depth: number, count: number, bytes: number, cat: number, lock: boolean, age: () => number) {
  if (count <= 36 || depth >= (k.depth ?? 5)) { emitFiles(b, r, k, depth, Math.max(1, count), bytes, cat, lock, age); return; }
  const nd = Math.max(2, Math.min(40, Math.round(Math.pow(count, 0.42))));
  const here = Math.min(24, Math.round(count * 0.08));
  const left = count - nd - here;
  const w = Array.from({ length: nd }, () => Math.pow(r(), 1.7) + 0.05);
  const ws = w.reduce((a, x) => a + x, 0);
  const sizeW = w.map((x) => x * (0.6 + r() * 0.8));
  const ss = sizeW.reduce((a, x) => a + x, 0) * (1 + (here ? 0.08 : 0));
  const names = new Set<string>();
  for (let i = 0; i < nd; i++) {
    let nm = k.dir(r, depth, i);
    if (names.has(nm)) nm = `${nm}-${i}`;
    names.add(nm);
    b.open(nm, lock);
    grow(b, r, k, depth + 1, Math.max(1, Math.round((left * w[i]) / ws)), (bytes * sizeW[i]) / ss, cat, lock, age);
    b.close();
  }
  if (here) emitFiles(b, r, k, depth, here, bytes - (bytes * sizeW.reduce((a, x) => a + x, 0)) / ss, cat, lock, age, nd);
}

let NOW = Date.now();

function build(spec: Spec, budget: number): FakeTree {
  NOW = Date.now();
  const b = new TreeBuilder();
  // nodes the skeleton and flat folders take; the rest is shared by the grains (by their design grain count)
  let fixed = 0, grains = 0;
  const count = (s: Spec): void => {
    fixed++;
    if (s.t === 'd') s.kids.forEach(count); else if (s.t === 'g') grains += s.grain; else if (s.t === 'flat') fixed += s.count;
  };
  count(spec);
  const per = Math.max(1, (budget - fixed) / Math.max(1, grains));
  const walk = (s: Spec, cat: Cat, lockTree: boolean, parent: string) => {
    const c = s.cat ?? cat;
    const lock = lockTree || s.lock === 'tree';
    const r = rng(`${parent}\\${s.name}`);
    const recent = !!s.recent || c === 'cache';
    const age = () => (s.days ?? (recent ? r() * 60 : r() * r() * 900)) * DAY + r() * DAY * 0.9;
    const ci = CATS.indexOf(c);
    if (s.t === 'd') {
      b.open(s.name, lock || s.lock === 'self');
      for (const k of s.kids) walk(k, c, lock, s.name);
      b.close();
    } else if (s.t === 'f') {
      const bytes = Math.round(s.gb * GiB);
      b.file(s.name, Math.ceil(bytes / CLU) * CLU, bytes, NOW - age(), ci, lock);
    } else if (s.t === 'flat') {
      b.open(s.name, lock);
      emitFiles(b, r, KINDS[kindOf(s, c, parent)], 0, s.count, s.gb * GiB, ci, lock, age);
      b.close();
    } else {
      b.open(s.name, lock);
      grow(b, r, KINDS[kindOf(s, c, parent)], 0, Math.max(1, Math.round(s.grain * per) - 1), s.gb * GiB, ci, lock, age);
      b.close();
    }
  };
  walk(spec, 'other', false, '');
  return b.build();
}

export const DEFAULT_NODES = 200_000;

/** C: with about `nodes` nodes (at least the skeleton); the camera roll is 100 k files once the budget allows. */
export const buildC = (nodes = DEFAULT_NODES, nvidia = false) => build(C_SPEC(nodes >= 150_000 ? 100_000 : Math.max(50, Math.floor(nodes * 0.3)), nvidia), nodes);
export const buildD = (nodes = DEFAULT_NODES) => build(D_SPEC(), Math.max(3000, Math.min(60_000, Math.floor(nodes / 4))));
export const buildE = () => build(E_SPEC(), 3000);
