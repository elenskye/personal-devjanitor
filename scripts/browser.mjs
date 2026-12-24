// Shared by shot.mjs, perf.mjs and design/tools/shot.mjs: serve dist/ on a free port, find Playwright (local or the global install).
import http from 'node:http';
import { createRequire } from 'node:module';
import { existsSync, readFileSync, statSync } from 'node:fs';
import { dirname, extname, join, normalize } from 'node:path';
import { fileURLToPath } from 'node:url';

export const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..');
const DIST = join(ROOT, 'dist');
const TYPES = { '.html': 'text/html; charset=utf-8', '.css': 'text/css', '.js': 'text/javascript', '.woff2': 'font/woff2', '.svg': 'image/svg+xml', '.png': 'image/png', '.ico': 'image/x-icon', '.json': 'application/json' };

export async function serve() {
  if (!existsSync(join(DIST, 'index.html'))) { console.error('dist/ is missing: run `pnpm build` first'); process.exit(2); }
  const server = http.createServer((req, res) => {
    const url = decodeURIComponent(new URL(req.url, 'http://x').pathname);
    let file = normalize(join(DIST, url));
    if (!file.startsWith(DIST) || !existsSync(file) || statSync(file).isDirectory()) file = join(DIST, 'index.html');
    res.writeHead(200, { 'content-type': TYPES[extname(file)] ?? 'application/octet-stream' });
    res.end(readFileSync(file));
  });
  await new Promise((r) => server.listen(0, '127.0.0.1', r));
  return { base: `http://127.0.0.1:${server.address().port}`, close: () => server.close() };
}

export async function launch() {
  const require = createRequire(import.meta.url);
  try { return require('playwright').chromium; } catch {
    // createRequire resolves from this file; fall back to the global install (npm root -g).
    const { execSync } = await import('node:child_process');
    return createRequire(join(execSync('npm root -g').toString().trim(), 'noop.js'))('playwright').chromium;
  }
}
