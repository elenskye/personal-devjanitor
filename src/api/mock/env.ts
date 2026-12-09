// The mock's ENV report: the design's demo data (design/src/r1/env-data.mjs) as an EnvReport. Sizes are the design's
// (bytes); `ref` is resolved against the fake C: tree by path where that folder exists there, else null. Before C: is
// scanned (?mock&state=first) every size is null and there are no unknown folders (they come from a scan).
import type { EnvData, EnvGroup, EnvReport, EnvTool, EnvUnknown, EnvVersion } from '../types';
import type { FakeTree } from './tree';

const DEF = 1, OLD = 2;
interface V { label: string; path: string; bytes: number; by: string; flags: number }
interface C { name: string; path: string; bytes: number }
interface T { id: string; name: string; note?: string; v: V[]; c: C[] }
const v = (label: string, path: string, bytes: number, by: string, flags = 0): V => ({ label, path, bytes, by, flags });
const c = (name: string, path: string, bytes: number): C => ({ name, path, bytes });

const GROUPS: { id: EnvGroup; tools: T[] }[] = [
  { id: 'lang', tools: [
    { id: 'node', name: "Node.js", note: "两个管理器", v: [
      v("24.12.0", "C:\\Users\\me\\AppData\\Roaming\\nvm\\v24.12.0", 100663296, "nvm", DEF),
      v("22.21.1", "C:\\Users\\me\\AppData\\Roaming\\nvm\\v22.21.1", 95420416, "nvm"),
      v("20.19.5", "C:\\Users\\me\\scoop\\apps\\nodejs-lts\\20.19.5", 92274688, "scoop", OLD),
      v("18.20.8", "C:\\Users\\me\\AppData\\Roaming\\nvm\\v18.20.8", 84934656, "nvm", OLD),
    ], c: [
      c("pnpm store", "C:\\Users\\me\\AppData\\Local\\pnpm\\store", 12025908429),
      c("npm-cache", "C:\\Users\\me\\AppData\\Local\\npm-cache", 6871947674),
      c("npm 全局", "C:\\Users\\me\\AppData\\Roaming\\npm", 644245094),
    ] },
    { id: 'python', name: "Python", note: "两个管理器", v: [
      v("3.13.9", "C:\\Users\\me\\AppData\\Local\\Programs\\Python\\Python313", 222298112, "python.org", DEF),
      v("3.12.10", "C:\\Users\\me\\.pyenv\\pyenv-win\\versions\\3.12.10", 207618048, "pyenv"),
      v("3.10.11", "C:\\Users\\me\\.pyenv\\pyenv-win\\versions\\3.10.11", 184549376, "pyenv", OLD),
    ], c: [
      c("pip cache", "C:\\Users\\me\\AppData\\Local\\pip\\cache", 1503238554),
    ] },
    { id: 'rust', name: "Rust", v: [
      v("stable 1.92.0", "C:\\Users\\me\\.rustup\\toolchains\\stable-x86_64-pc-windows-msvc", 1825361101, "rustup", DEF),
      v("nightly 1.94", "C:\\Users\\me\\.rustup\\toolchains\\nightly-2026-08-02-x86_64-pc-windows-msvc", 2040109466, "rustup"),
    ], c: [
      c(".cargo\\registry", "C:\\Users\\me\\.cargo\\registry", 4402341478),
      c(".cargo\\bin", "C:\\Users\\me\\.cargo\\bin", 751619277),
    ] },
    { id: 'java', name: "Java", v: [
      v("25.0.1", "C:\\Program Files\\Eclipse Adoptium\\jdk-25.0.1.8-hotspot", 354418688, "安装包", DEF),
      v("17.0.17", "C:\\Program Files\\Eclipse Adoptium\\jdk-17.0.17.10-hotspot", 315621376, "安装包"),
    ], c: [
      c(".gradle", "C:\\Users\\me\\.gradle", 6335076762),
    ] },
    { id: 'dotnet', name: ".NET", v: [
      v("10.0.100", "C:\\Program Files\\dotnet\\sdk\\10.0.100", 1288490189, "安装包", DEF),
      v("8.0.416", "C:\\Program Files\\dotnet\\sdk\\8.0.416", 1181116006, "安装包", OLD),
    ], c: [
      c(".nuget", "C:\\Users\\me\\.nuget", 3435973837),
    ] },
    { id: 'go', name: "Go", v: [
      v("1.27.3", "C:\\Program Files\\Go", 289406976, "安装包", DEF),
    ], c: [
      c("go\\pkg\\mod", "C:\\Users\\me\\go\\pkg\\mod", 966367642),
    ] },
    { id: 'bun', name: "Bun", v: [
      v("1.3.4", "C:\\Users\\me\\.bun\\bin", 117440512, "bun", DEF),
    ], c: [
      c("install\\cache", "C:\\Users\\me\\.bun\\install\\cache", 671088640),
    ] },
  ] },
  { id: 'pkg', tools: [
    { id: 'winget', name: "winget", v: [
      v("1.12.350", "C:\\Program Files\\WindowsApps\\Microsoft.DesktopAppInstaller_1.27.350.0_x64", 35651584, "Store", DEF),
    ], c: [
    ] },
    { id: 'scoop', name: "scoop", v: [
      v("0.5.3", "C:\\Users\\me\\scoop\\apps", 1181116006, "scoop", DEF),
    ], c: [
      c("scoop\\cache", "C:\\Users\\me\\scoop\\cache", 429496730),
    ] },
  ] },
  { id: 'build', tools: [
    { id: 'vs', name: "Visual Studio", note: "装了两套", v: [
      v("Community 2026", "C:\\Program Files\\Microsoft Visual Studio\\18\\Community", 11381663334, "安装包", DEF),
      v("Build Tools 2022", "C:\\Program Files\\Microsoft Visual Studio\\2022\\BuildTools", 4617089843, "安装包"),
      v("SDK 10.0.26100", "C:\\Program Files (x86)\\Windows Kits\\10", 5261334938, "安装包"),
    ], c: [
      c("Package Cache", "C:\\ProgramData\\Package Cache", 4724464026),
    ] },
    { id: 'android', name: "Android SDK", v: [
      v("platforms 36", "C:\\Users\\me\\AppData\\Local\\Android\\Sdk\\platforms", 1288490189, "安装包", DEF),
      v("system-images", "C:\\Users\\me\\AppData\\Local\\Android\\Sdk\\system-images", 3221225472, "安装包"),
    ], c: [
      c(".android\\avd", "C:\\Users\\me\\.android\\avd", 2791728742),
    ] },
    { id: 'jetbrains', name: "JetBrains", v: [
      v("IDEA 2026.3", "C:\\Program Files\\JetBrains\\IntelliJ IDEA 2026.3", 4402341478, "Toolbox", DEF),
      v("PyCharm 2025.2", "C:\\Program Files\\JetBrains\\PyCharm 2025.2", 2899102925, "Toolbox"),
    ], c: [
      c("Local\\JetBrains", "C:\\Users\\me\\AppData\\Local\\JetBrains", 3113851290),
    ] },
    { id: 'vscode', name: "VS Code", v: [
      v("1.107.1", "C:\\Users\\me\\AppData\\Local\\Programs\\Microsoft VS Code", 432013312, "安装包", DEF),
    ], c: [
      c("Roaming\\Code", "C:\\Users\\me\\AppData\\Roaming\\Code", 2362232013),
      c(".vscode", "C:\\Users\\me\\.vscode", 1181116006),
    ] },
  ] },
  { id: 'vm', tools: [
    { id: 'docker', name: "Docker Desktop", note: "vhdx 只增不减", v: [
      v("4.53.0", "C:\\Program Files\\Docker", 3435973837, "安装包", DEF),
    ], c: [
      c("ext4.vhdx", "C:\\Users\\me\\AppData\\Local\\Docker\\wsl\\data\\ext4.vhdx", 41446434406),
      c("ProgramData\\Docker", "C:\\ProgramData\\Docker", 1181116006),
    ] },
    { id: 'wsl', name: "WSL", v: [
      v("2.6.1", "C:\\Program Files\\WSL", 247463936, "安装包", DEF),
    ], c: [
      c("Ubuntu-24.04", "C:\\Users\\me\\AppData\\Local\\Packages\\Ubuntu\\ext4.vhdx", 7623566950),
    ] },
  ] },
  { id: 'ai', tools: [
    { id: 'ollama', name: "Ollama", note: "模型都在用户文件夹", v: [
      v("0.13.2", "C:\\Users\\me\\AppData\\Local\\Programs\\Ollama", 1503238554, "安装包", DEF),
    ], c: [
      c(".ollama\\models", "C:\\Users\\me\\.ollama\\models", 6764573491),
    ] },
    { id: 'hf', name: "Hugging Face", v: [
    ], c: [
      c("hub", "C:\\Users\\me\\.cache\\huggingface\\hub", 3006477107),
    ] },
    { id: 'claude', name: "Claude Code", v: [
      v("2.3.1", "C:\\Users\\me\\.local\\share\\claude", 224395264, "npm", DEF),
    ], c: [
      c(".claude", "C:\\Users\\me\\.claude", 320864256),
    ] },
  ] },
  { id: 'db', tools: [
    { id: 'postgres', name: "PostgreSQL", v: [
      v("17.6", "C:\\Program Files\\PostgreSQL\\17", 438304768, "安装包", DEF),
    ], c: [
    ] },
    { id: 'dbeaver', name: "DBeaver", v: [
      v("25.3.0", "C:\\Program Files\\DBeaver", 274726912, "安装包", DEF),
    ], c: [
      c("DBeaverData", "C:\\Users\\me\\AppData\\Roaming\\DBeaverData", 144703488),
    ] },
  ] },
  { id: 'tools', tools: [
    { id: 'git', name: "Git", v: [
      v("2.52.0", "C:\\Program Files\\Git", 375390208, "安装包", DEF),
    ], c: [
    ] },
    { id: 'gh', name: "GitHub CLI", v: [
      v("2.83.1", "C:\\Program Files\\GitHub CLI", 49283072, "安装包", DEF),
    ], c: [
      c("GitHub CLI", "C:\\Users\\me\\AppData\\Roaming\\GitHub CLI", 1048576),
    ] },
  ] },
];

const UNKNOWN = { name: '.wdm', path: 'C:\\Users\\me\\.wdm', bytes: 712 * 1024 ** 2, modified: Date.UTC(2026, 2, 11) };
/** Where the scans are: the drives that have one, and their trees. */
export interface EnvSource { scanned: ReadonlySet<string>; tree(driveId: string): FakeTree }

const bareVersion = (label: string) => /\d[\d.]*$/.exec(label)?.[0] ?? null;

export function mockEnvReport(src: EnvSource): EnvReport {
  const on = src.scanned.has('C:');
  const tree = on ? src.tree('C:') : null;
  const refOf = (path: string) => {
    const id = tree ? tree.lookup(path) : -1;
    return id >= 0 ? { driveId: 'C:', nodeId: id } : null;
  };
  const groups = GROUPS.map((g) => ({
    id: g.id,
    tools: g.tools.map((t): EnvTool => ({
      id: t.id, name: t.name, note: t.note ?? null,
      versions: t.v.map((x): EnvVersion => ({
        label: x.label, version: bareVersion(x.label), path: x.path, bytes: on ? x.bytes : null, by: x.by,
        isDefault: (x.flags & DEF) !== 0, old: (x.flags & OLD) !== 0, ref: refOf(x.path),
      })),
      data: t.c.map((x): EnvData => ({ name: x.name, path: x.path, bytes: on ? x.bytes : null, ref: refOf(x.path) })).sort((a, b) => (b.bytes ?? 0) - (a.bytes ?? 0)),
    })),
  }));
  // The unknown folder: when the fake tree doesn't hold it yet, its ref points at the nearest folder above it that exists.
  let unknown: EnvUnknown[] = [];
  if (tree) {
    const segs = UNKNOWN.path.split('\\');
    let id = -1;
    for (let n = segs.length; n > 0 && id < 0; n--) id = tree.lookup(segs.slice(0, n).join('\\'));
    unknown = [{ ...UNKNOWN, ref: { driveId: 'C:', nodeId: Math.max(0, id) } }];
  }
  return { groups, unknown, unscanned: on ? [] : ['C:'], tookMs: 42 };
}
