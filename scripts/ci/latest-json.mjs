// The updater manifest (latest.json) the app reads from GitHub Releases (see tauri.conf.json plugins.updater.endpoints).
// Used by .github/workflows/release.yml, and by scripts/ci/update-test.mjs for the local test server.
//
//   node scripts/ci/latest-json.mjs --version 1.0.1 --sig <setup.exe.sig> --url <download url> [--notes-file f] [--out latest.json]
//
// Format: https://v2.tauri.app/plugin/updater/#static-json-file (signature = the .sig file's text, not a path).
import { readFileSync, writeFileSync } from 'node:fs';
import { pathToFileURL } from 'node:url';

export function latestJson({ version, signature, url, notes = '', date = new Date() }) {
  if (!/^\d+\.\d+\.\d+$/.test(version)) throw new Error(`not a plain x.y.z version: ${version}`);
  if (!signature.trim()) throw new Error('empty signature');
  return {
    version,
    notes: notes.trim(),
    pub_date: date.toISOString().replace(/\.\d{3}Z$/, 'Z'),
    platforms: { 'windows-x86_64': { signature: signature.trim(), url } },
  };
}

function args(argv) {
  const out = {};
  for (let i = 0; i < argv.length; i += 2) {
    if (!argv[i].startsWith('--') || argv[i + 1] === undefined) throw new Error(`bad argument: ${argv[i]}`);
    out[argv[i].slice(2)] = argv[i + 1];
  }
  return out;
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
  const a = args(process.argv.slice(2));
  for (const k of ['version', 'sig', 'url']) if (!a[k]) throw new Error(`--${k} is required`);
  const json = latestJson({
    version: a.version,
    signature: readFileSync(a.sig, 'utf8'),
    url: a.url,
    notes: a['notes-file'] ? readFileSync(a['notes-file'], 'utf8') : '',
  });
  const text = JSON.stringify(json, null, 2) + '\n';
  if (a.out) writeFileSync(a.out, text);
  else process.stdout.write(text);
}
