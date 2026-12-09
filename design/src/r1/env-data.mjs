// R1 · 环境的演示数据：装了哪些工具（版本行 v、缓存和数据 c）和一个认不出来的文件夹。
// 大小都从假 C 盘（lib/data.mjs）里读；沙盒的假 C 盘（crates/core/src/sandbox/spec.rs）放了同样的文件夹，
// 环境页在沙盒里认出来的应和这里一样（crates/core/src/env/tests.rs 对着查）。
// OLD = 官方停止支持、又不是默认（到 2026-12-07）：Node 18、20，Python 3.10，.NET 8。
import { find } from '../lib/data.mjs';

export const ME = 'C:\\Users\\me';
const at = (...s) => find(...s).size;
const U = (...s) => at('Users', 'me', ...s);
const L = (...s) => U('AppData', 'Local', ...s);

// v: version rows (body) · c: caches and data (the second segment)
// v[i]: { v, def, old, path, size }   c[i]: { name, path, size }
export const GROUPS = [
  { id: 'lang', label: 'LANG', split: 4, tools: [
    { name: 'Node.js', note: '两个管理器', v: [
      { v: '24.12.0', def: true, path: `${ME}\\AppData\\Roaming\\nvm\\v24.12.0`, size: U('AppData', 'Roaming', 'nvm', 'v24.12.0') },
      { v: '22.21.1', path: `${ME}\\AppData\\Roaming\\nvm\\v22.21.1`, size: U('AppData', 'Roaming', 'nvm', 'v22.21.1') },
      { v: '20.19.5', old: true, path: `${ME}\\scoop\\apps\\nodejs-lts\\20.19.5`, size: U('scoop', 'apps', 'nodejs-lts', '20.19.5') },
      { v: '18.20.8', old: true, path: `${ME}\\AppData\\Roaming\\nvm\\v18.20.8`, size: U('AppData', 'Roaming', 'nvm', 'v18.20.8') },
    ], c: [
      { name: 'pnpm store', path: `${ME}\\AppData\\Local\\pnpm\\store`, size: L('pnpm', 'store') },
      { name: 'npm-cache', path: `${ME}\\AppData\\Local\\npm-cache`, size: L('npm-cache') },
      { name: 'npm 全局', path: `${ME}\\AppData\\Roaming\\npm`, size: U('AppData', 'Roaming', 'npm') },
    ] },
    { name: 'Python', note: '两个管理器', v: [
      { v: '3.13.9', def: true, path: `${ME}\\AppData\\Local\\Programs\\Python\\Python313`, size: L('Programs', 'Python', 'Python313') },
      { v: '3.12.10', path: `${ME}\\.pyenv\\pyenv-win\\versions\\3.12.10`, size: U('.pyenv', 'pyenv-win', 'versions', '3.12.10') },
      { v: '3.10.11', old: true, path: `${ME}\\.pyenv\\pyenv-win\\versions\\3.10.11`, size: U('.pyenv', 'pyenv-win', 'versions', '3.10.11') },
    ], c: [
      { name: 'pip cache', path: `${ME}\\AppData\\Local\\pip\\cache`, size: L('pip', 'cache') },
    ] },
    { name: 'Rust', v: [
      { v: 'stable 1.92.0', def: true, path: `${ME}\\.rustup\\toolchains\\stable-x86_64-pc-windows-msvc`, size: U('.rustup', 'toolchains', 'stable-x86_64-pc-windows-msvc') },
      { v: 'nightly 1.94', path: `${ME}\\.rustup\\toolchains\\nightly-2026-08-02-x86_64-pc-windows-msvc`, size: U('.rustup', 'toolchains', 'nightly-2026-08-02-x86_64-pc-windows-msvc') },
    ], c: [
      { name: '.cargo\\registry', path: `${ME}\\.cargo\\registry`, size: U('.cargo', 'registry') },
      { name: '.cargo\\bin', path: `${ME}\\.cargo\\bin`, size: U('.cargo', 'bin') },
    ] },
    { name: 'Java', v: [
      { v: '25.0.1', def: true, path: 'C:\\Program Files\\Eclipse Adoptium\\jdk-25.0.1.8-hotspot', size: at('Program Files', 'Eclipse Adoptium', 'jdk-25.0.1.8-hotspot') },
      { v: '17.0.17', path: 'C:\\Program Files\\Eclipse Adoptium\\jdk-17.0.17.10-hotspot', size: at('Program Files', 'Eclipse Adoptium', 'jdk-17.0.17.10-hotspot') },
    ], c: [
      { name: '.gradle', path: `${ME}\\.gradle`, size: U('.gradle') },
    ] },
    { name: '.NET', v: [
      { v: '10.0.100', def: true, path: 'C:\\Program Files\\dotnet\\sdk\\10.0.100', size: at('Program Files', 'dotnet', 'sdk', '10.0.100') },
      { v: '8.0.416', old: true, path: 'C:\\Program Files\\dotnet\\sdk\\8.0.416', size: at('Program Files', 'dotnet', 'sdk', '8.0.416') },
    ], c: [
      { name: '.nuget', path: `${ME}\\.nuget`, size: U('.nuget') },
    ] },
    { name: 'Go', v: [
      { v: '1.27.3', def: true, path: 'C:\\Program Files\\Go', size: at('Program Files', 'Go') },
    ], c: [
      { name: 'go\\pkg\\mod', path: `${ME}\\go\\pkg\\mod`, size: U('go', 'pkg', 'mod') },
    ] },
    { name: 'Bun', v: [
      { v: '1.3.4', def: true, path: `${ME}\\.bun\\bin`, size: U('.bun', 'bin') },
    ], c: [
      { name: 'install\\cache', path: `${ME}\\.bun\\install\\cache`, size: U('.bun', 'install', 'cache') },
    ] },
  ] },
  { id: 'pkg', label: 'PKG', tools: [
    { name: 'winget', v: [
      { v: '1.12.350', def: true, path: 'C:\\Program Files\\WindowsApps\\Microsoft.DesktopAppInstaller_1.27.350.0_x64', size: at('Program Files', 'WindowsApps', 'Microsoft.DesktopAppInstaller_1.27.350.0_x64') },
    ], c: [] },
    { name: 'scoop', v: [
      { v: '0.5.3', def: true, path: `${ME}\\scoop\\apps`, size: U('scoop', 'apps') },
    ], c: [
      { name: 'scoop\\cache', path: `${ME}\\scoop\\cache`, size: U('scoop', 'cache') },
    ] },
  ] },
  { id: 'build', label: 'BUILD', tools: [
    { name: 'Visual Studio', note: '装了两套', v: [
      { v: 'Community 2026', def: true, path: 'C:\\Program Files\\Microsoft Visual Studio\\18\\Community', size: at('Program Files', 'Microsoft Visual Studio', '18', 'Community') },
      { v: 'Build Tools 2022', path: 'C:\\Program Files\\Microsoft Visual Studio\\2022\\BuildTools', size: at('Program Files', 'Microsoft Visual Studio', '2022', 'BuildTools') },
      { v: 'SDK 10.0.26100', path: 'C:\\Program Files (x86)\\Windows Kits\\10', size: at('Program Files (x86)', 'Windows Kits', '10') },
    ], c: [
      { name: 'Package Cache', path: 'C:\\ProgramData\\Package Cache', size: at('ProgramData', 'Package Cache') },
    ] },
    { name: 'Android SDK', v: [
      { v: 'platforms 36', def: true, path: `${ME}\\AppData\\Local\\Android\\Sdk\\platforms`, size: L('Android', 'Sdk', 'platforms') },
      { v: 'system-images', path: `${ME}\\AppData\\Local\\Android\\Sdk\\system-images`, size: L('Android', 'Sdk', 'system-images') },
    ], c: [
      { name: '.android\\avd', path: `${ME}\\.android\\avd`, size: U('.android', 'avd') },
    ] },
    { name: 'JetBrains', v: [
      { v: 'IDEA 2026.3', def: true, path: 'C:\\Program Files\\JetBrains\\IntelliJ IDEA 2026.3', size: at('Program Files', 'JetBrains', 'IntelliJ IDEA 2026.3') },
      { v: 'PyCharm 2025.2', path: 'C:\\Program Files\\JetBrains\\PyCharm 2025.2', size: at('Program Files', 'JetBrains', 'PyCharm 2025.2') },
    ], c: [
      { name: 'Local\\JetBrains', path: `${ME}\\AppData\\Local\\JetBrains`, size: L('JetBrains') },
    ] },
    { name: 'VS Code', v: [
      { v: '1.107.1', def: true, path: `${ME}\\AppData\\Local\\Programs\\Microsoft VS Code`, size: L('Programs', 'Microsoft VS Code') },
    ], c: [
      { name: 'Roaming\\Code', path: `${ME}\\AppData\\Roaming\\Code`, size: U('AppData', 'Roaming', 'Code') },
      { name: '.vscode', path: `${ME}\\.vscode`, size: U('.vscode') },
    ] },
  ] },
  { id: 'vm', label: 'VM', tools: [
    { name: 'Docker Desktop', note: 'vhdx 只增不减', v: [
      { v: '4.53.0', def: true, path: 'C:\\Program Files\\Docker', size: at('Program Files', 'Docker') },
    ], c: [
      { name: 'ext4.vhdx', path: `${ME}\\AppData\\Local\\Docker\\wsl\\data\\ext4.vhdx`, size: L('Docker', 'wsl', 'data', 'ext4.vhdx') },
      { name: 'ProgramData\\Docker', path: 'C:\\ProgramData\\Docker', size: at('ProgramData', 'Docker') },
    ] },
    { name: 'WSL', v: [
      { v: '2.6.1', def: true, path: 'C:\\Program Files\\WSL', size: at('Program Files', 'WSL') },
    ], c: [
      { name: 'Ubuntu-24.04', path: `${ME}\\AppData\\Local\\Packages\\Ubuntu\\ext4.vhdx`, size: L('Packages', 'Ubuntu', 'ext4.vhdx') },
    ] },
  ] },
  { id: 'ai', label: 'AI', tools: [
    { name: 'Ollama', note: '模型都在用户文件夹', v: [
      { v: '0.13.2', def: true, path: `${ME}\\AppData\\Local\\Programs\\Ollama`, size: L('Programs', 'Ollama') },
    ], c: [
      { name: '.ollama\\models', path: `${ME}\\.ollama\\models`, size: U('.ollama', 'models') },
    ] },
    { name: 'Hugging Face', v: [], c: [
      { name: 'hub', path: `${ME}\\.cache\\huggingface\\hub`, size: U('.cache', 'huggingface', 'hub') },
    ] },
    { name: 'Claude Code', v: [
      { v: '2.3.1', def: true, path: `${ME}\\.local\\share\\claude`, size: U('.local', 'share', 'claude') },
    ], c: [
      { name: '.claude', path: `${ME}\\.claude`, size: U('.claude') },
    ] },
  ] },
  { id: 'db', label: 'DB', tools: [
    { name: 'PostgreSQL', v: [
      { v: '17.6', def: true, path: 'C:\\Program Files\\PostgreSQL\\17', size: at('Program Files', 'PostgreSQL', '17') },
    ], c: [] },
    { name: 'DBeaver', v: [
      { v: '25.3.0', def: true, path: 'C:\\Program Files\\DBeaver', size: at('Program Files', 'DBeaver') },
    ], c: [
      { name: 'DBeaverData', path: `${ME}\\AppData\\Roaming\\DBeaverData`, size: U('AppData', 'Roaming', 'DBeaverData') },
    ] },
  ] },
  { id: 'tools', label: 'TOOLS', tools: [
    { name: 'Git', v: [
      { v: '2.52.0', def: true, path: 'C:\\Program Files\\Git', size: at('Program Files', 'Git') },
    ], c: [] },
    { name: 'GitHub CLI', v: [
      { v: '2.83.1', def: true, path: 'C:\\Program Files\\GitHub CLI', size: at('Program Files', 'GitHub CLI') },
    ], c: [
      { name: 'GitHub CLI', path: `${ME}\\AppData\\Roaming\\GitHub CLI`, size: U('AppData', 'Roaming', 'GitHub CLI') },
    ] },
  ] },
];

// the folder nobody recognised (handed to the Agent)
export const UNKNOWN = { name: '.wdm', path: `${ME}\\.wdm`, size: U('.wdm'), modified: '2026-03-11' };

