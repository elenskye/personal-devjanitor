// Before a release (release.yml runs it first; run it yourself before pushing a tag):
//
//   node scripts/ci/release-check.mjs v1.0.0
//
// The tag, package.json, the Cargo workspace version and tauri.conf.json must say the same x.y.z, and
// tauri.conf.json must carry the updater's public key (an empty one = installed apps could never verify an update).
import { readFileSync } from 'node:fs';

const root = new URL('../../', import.meta.url);
const read = (p) => readFileSync(new URL(p, root), 'utf8');

const tag = process.argv[2] ?? '';
const problems = [];
if (!/^v\d+\.\d+\.\d+$/.test(tag)) problems.push(`tag "${tag}" is not vX.Y.Z`);
const want = tag.replace(/^v/, '');

const conf = JSON.parse(read('src-tauri/tauri.conf.json'));
const versions = {
  'package.json': JSON.parse(read('package.json')).version,
  'Cargo.toml [workspace.package]': /\[workspace\.package\][^[]*?\nversion\s*=\s*"([^"]+)"/.exec(read('Cargo.toml'))?.[1],
  'src-tauri/tauri.conf.json': conf.version,
};
for (const [file, v] of Object.entries(versions)) if (v !== want) problems.push(`${file} says ${v}, the tag says ${want}`);

const pubkey = conf.plugins?.updater?.pubkey ?? '';
if (!pubkey.trim()) problems.push('src-tauri/tauri.conf.json plugins.updater.pubkey is empty (see docs/architecture.md「正式版」)');
else if (!Buffer.from(pubkey, 'base64').toString('utf8').includes('minisign public key')) problems.push('plugins.updater.pubkey is not a minisign public key (paste the whole .pub file content)');

if (problems.length) {
  console.error(`release check failed:\n- ${problems.join('\n- ')}`);
  process.exit(1);
}
console.log(`release check ok: ${tag}`);
