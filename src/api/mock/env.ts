// The mock's ENV report: the design's demo data (design/src/r1/env-data.mjs) as an EnvReport. Sizes (allocated bytes) and
// `ref` come from the fake C: tree by path, as env-data.mjs reads them from data.mjs. Before C: is
// scanned (?mock&state=first) every size is null and there are no unknown folders (they come from a scan).
import type { EnvData, EnvGroup, EnvReport, EnvTool, EnvUnknown, EnvVersion } from '../types';
import type { FakeTree } from './tree';

const DEF = 1, OLD = 2;
interface V { label: string; path: string; by: string; flags: number }
interface C { name: string; path: string }
interface T { id: string; name: string; note?: string; v: V[]; c: C[] }
const v = (label: string, path: string, by: string, flags = 0): V => ({ label, path, by, flags });
const c = (name: string, path: string): C => ({ name, path });

const GROUPS: { id: EnvGroup; tools: T[] }[] = [
  { id: 'lang', tools: [
    { id: 'node', name: "Node.js", note: "两个管理器", v: [
      v("24.12.0", "C:\\Users\\me\\AppData\\Roaming\\nvm\\v24.12.0", "nvm", DEF),
      v("22.21.1", "C:\\Users\\me\\AppData\\Roaming\\nvm\\v22.21.1", "nvm"),
      v("20.19.5", "C:\\Users\\me\\scoop\\apps\\nodejs-lts\\20.19.5", "scoop", OLD),
      v("18.20.8", "C:\\Users\\me\\AppData\\Roaming\\nvm\\v18.20.8", "nvm", OLD),
    ], c: [
      c("pnpm store", "C:\\Users\\me\\AppData\\Local\\pnpm\\store"),
      c("npm-cache", "C:\\Users\\me\\AppData\\Local\\npm-cache"),
      c("npm 全局", "C:\\Users\\me\\AppData\\Roaming\\npm"),
    ] },
    { id: 'python', name: "Python", note: "两个管理器", v: [
      v("3.13.9", "C:\\Users\\me\\AppData\\Local\\Programs\\Python\\Python313", "python.org", DEF),
      v("3.12.10", "C:\\Users\\me\\.pyenv\\pyenv-win\\versions\\3.12.10", "pyenv"),
      v("3.10.11", "C:\\Users\\me\\.pyenv\\pyenv-win\\versions\\3.10.11", "pyenv", OLD),
    ], c: [
      c("pip cache", "C:\\Users\\me\\AppData\\Local\\pip\\cache"),
    ] },
    { id: 'rust', name: "Rust", v: [
      v("stable 1.92.0", "C:\\Users\\me\\.rustup\\toolchains\\stable-x86_64-pc-windows-msvc", "rustup", DEF),
      v("nightly 1.94", "C:\\Users\\me\\.rustup\\toolchains\\nightly-2026-08-02-x86_64-pc-windows-msvc", "rustup"),
    ], c: [
      c(".cargo\\registry", "C:\\Users\\me\\.cargo\\registry"),
      c(".cargo\\bin", "C:\\Users\\me\\.cargo\\bin"),
    ] },
    { id: 'java', name: "Java", v: [
      v("25.0.1", "C:\\Program Files\\Eclipse Adoptium\\jdk-25.0.1.8-hotspot", "安装包", DEF),
      v("17.0.17", "C:\\Program Files\\Eclipse Adoptium\\jdk-17.0.17.10-hotspot", "安装包"),
    ], c: [
      c(".gradle", "C:\\Users\\me\\.gradle"),
    ] },
    { id: 'dotnet', name: ".NET", v: [
      v("10.0.100", "C:\\Program Files\\dotnet\\sdk\\10.0.100", "安装包", DEF),
      v("8.0.416", "C:\\Program Files\\dotnet\\sdk\\8.0.416", "安装包", OLD),
    ], c: [
      c(".nuget", "C:\\Users\\me\\.nuget"),
    ] },
    { id: 'go', name: "Go", v: [
      v("1.27.3", "C:\\Program Files\\Go", "安装包", DEF),
    ], c: [
      c("go\\pkg\\mod", "C:\\Users\\me\\go\\pkg\\mod"),
    ] },
    { id: 'bun', name: "Bun", v: [
      v("1.3.4", "C:\\Users\\me\\.bun\\bin", "bun", DEF),
    ], c: [
      c("install\\cache", "C:\\Users\\me\\.bun\\install\\cache"),
    ] },
  ] },
  { id: 'pkg', tools: [
    { id: 'winget', name: "winget", v: [
      v("1.12.350", "C:\\Program Files\\WindowsApps\\Microsoft.DesktopAppInstaller_1.27.350.0_x64", "Store", DEF),
    ], c: [
    ] },
    { id: 'scoop', name: "scoop", v: [
      v("0.5.3", "C:\\Users\\me\\scoop\\apps", "scoop", DEF),
    ], c: [
      c("scoop\\cache", "C:\\Users\\me\\scoop\\cache"),
    ] },
  ] },
  { id: 'build', tools: [
    { id: 'vs', name: "Visual Studio", note: "装了两套", v: [
      v("Community 2026", "C:\\Program Files\\Microsoft Visual Studio\\18\\Community", "安装包", DEF),
      v("Build Tools 2022", "C:\\Program Files\\Microsoft Visual Studio\\2022\\BuildTools", "安装包"),
      v("SDK 10.0.26100", "C:\\Program Files (x86)\\Windows Kits\\10", "安装包"),
    ], c: [
      c("Package Cache", "C:\\ProgramData\\Package Cache"),
    ] },
    { id: 'android', name: "Android SDK", v: [
      v("platforms 36", "C:\\Users\\me\\AppData\\Local\\Android\\Sdk\\platforms", "安装包", DEF),
      v("system-images", "C:\\Users\\me\\AppData\\Local\\Android\\Sdk\\system-images", "安装包"),
    ], c: [
      c(".android\\avd", "C:\\Users\\me\\.android\\avd"),
    ] },
    { id: 'jetbrains', name: "JetBrains", v: [
      v("IDEA 2026.3", "C:\\Program Files\\JetBrains\\IntelliJ IDEA 2026.3", "Toolbox", DEF),
      v("PyCharm 2025.2", "C:\\Program Files\\JetBrains\\PyCharm 2025.2", "Toolbox"),
    ], c: [
      c("Local\\JetBrains", "C:\\Users\\me\\AppData\\Local\\JetBrains"),
    ] },
    { id: 'vscode', name: "VS Code", v: [
      v("1.107.1", "C:\\Users\\me\\AppData\\Local\\Programs\\Microsoft VS Code", "安装包", DEF),
    ], c: [
      c("Roaming\\Code", "C:\\Users\\me\\AppData\\Roaming\\Code"),
      c(".vscode", "C:\\Users\\me\\.vscode"),
    ] },
  ] },
  { id: 'vm', tools: [
    { id: 'docker', name: "Docker Desktop", note: "vhdx 只增不减", v: [
      v("4.53.0", "C:\\Program Files\\Docker", "安装包", DEF),
    ], c: [
      c("ext4.vhdx", "C:\\Users\\me\\AppData\\Local\\Docker\\wsl\\data\\ext4.vhdx"),
      c("ProgramData\\Docker", "C:\\ProgramData\\Docker"),
    ] },
    { id: 'wsl', name: "WSL", v: [
      v("2.6.1", "C:\\Program Files\\WSL", "安装包", DEF),
    ], c: [
      c("Ubuntu-24.04", "C:\\Users\\me\\AppData\\Local\\Packages\\Ubuntu\\ext4.vhdx"),
    ] },
  ] },
  { id: 'ai', tools: [
    { id: 'ollama', name: "Ollama", note: "模型都在用户文件夹", v: [
      v("0.13.2", "C:\\Users\\me\\AppData\\Local\\Programs\\Ollama", "安装包", DEF),
    ], c: [
      c(".ollama\\models", "C:\\Users\\me\\.ollama\\models"),
    ] },
    { id: 'hf', name: "Hugging Face", v: [
    ], c: [
      c("hub", "C:\\Users\\me\\.cache\\huggingface\\hub"),
    ] },
    { id: 'claude', name: "Claude Code", v: [
      v("2.3.1", "C:\\Users\\me\\.local\\share\\claude", "npm", DEF),
    ], c: [
      c(".claude", "C:\\Users\\me\\.claude"),
    ] },
  ] },
  { id: 'db', tools: [
    { id: 'postgres', name: "PostgreSQL", v: [
      v("17.6", "C:\\Program Files\\PostgreSQL\\17", "安装包", DEF),
    ], c: [
    ] },
    { id: 'dbeaver', name: "DBeaver", v: [
      v("25.3.0", "C:\\Program Files\\DBeaver", "安装包", DEF),
    ], c: [
      c("DBeaverData", "C:\\Users\\me\\AppData\\Roaming\\DBeaverData"),
    ] },
  ] },
  { id: 'tools', tools: [
    { id: 'git', name: "Git", v: [
      v("2.52.0", "C:\\Program Files\\Git", "安装包", DEF),
    ], c: [
    ] },
    { id: 'gh', name: "GitHub CLI", v: [
      v("2.83.1", "C:\\Program Files\\GitHub CLI", "安装包", DEF),
    ], c: [
      c("GitHub CLI", "C:\\Users\\me\\AppData\\Roaming\\GitHub CLI"),
    ] },
  ] },
];

const UNKNOWN = { name: '.wdm', path: 'C:\\Users\\me\\.wdm', modified: Date.UTC(2026, 2, 11) };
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
  const sizeOf = (path: string) => {
    const id = tree ? tree.lookup(path) : -1;
    return id >= 0 ? tree!.alloc[id] : null;
  };
  const groups = GROUPS.map((g) => ({
    id: g.id,
    tools: g.tools.map((t): EnvTool => ({
      id: t.id, name: t.name, note: t.note ?? null,
      versions: t.v.map((x): EnvVersion => ({
        label: x.label, version: bareVersion(x.label), path: x.path, bytes: sizeOf(x.path), by: x.by,
        isDefault: (x.flags & DEF) !== 0, old: (x.flags & OLD) !== 0, ref: refOf(x.path),
      })),
      data: t.c.map((x): EnvData => ({ name: x.name, path: x.path, bytes: sizeOf(x.path), ref: refOf(x.path) })).sort((a, b) => (b.bytes ?? 0) - (a.bytes ?? 0)),
    })),
  }));
  const wdm = tree ? tree.lookup(UNKNOWN.path) : -1;
  const unknown: EnvUnknown[] = tree && wdm >= 0 ? [{ ...UNKNOWN, bytes: tree.alloc[wdm], ref: { driveId: 'C:', nodeId: wdm } }] : [];
  return { groups, unknown, unscanned: on ? [] : ['C:'], tookMs: 42 };
}
