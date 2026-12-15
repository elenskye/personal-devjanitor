// Check an updater signature against the public key in src-tauri/tauri.conf.json, the way installed apps will
// (minisign: Ed25519 over BLAKE2b-512 of the file, plus the global signature over the trusted comment).
// release.yml runs it before publishing, so a TAURI_SIGNING_PRIVATE_KEY secret that doesn't belong to the committed
// public key fails the release instead of shipping a version no installed app can update from.
//
//   node scripts/ci/verify-sig.mjs <file> [<file>.sig] [--pubkey <base64 .pub content>]
import { createHash, createPublicKey, verify } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { pathToFileURL } from 'node:url';

const b64lines = (text) =>
  Buffer.from(text.trim(), 'base64')
    .toString('utf8')
    .split(/\r?\n/)
    .filter((l) => l.length);

export function verifySig({ data, sig, pubkey }) {
  const pk = Buffer.from(b64lines(pubkey).find((l) => !l.startsWith('untrusted comment:')) ?? '', 'base64');
  if (pk.length !== 42 || pk.subarray(0, 2).toString() !== 'Ed') throw new Error('not a minisign public key');
  const keyId = pk.subarray(2, 10);
  const key = createPublicKey({
    key: Buffer.concat([Buffer.from('302a300506032b6570032100', 'hex'), pk.subarray(10)]),
    format: 'der',
    type: 'spki',
  });

  const lines = b64lines(sig);
  const i = lines.findIndex((l) => l.startsWith('trusted comment: '));
  if (i < 1 || !lines[i + 1]) throw new Error('not a minisign signature');
  const s = Buffer.from(lines[i - 1], 'base64');
  if (s.length !== 74) throw new Error('not a minisign signature');
  const alg = s.subarray(0, 2).toString();
  if (!s.subarray(2, 10).equals(keyId)) {
    throw new Error(`signed by key ${hex(s.subarray(2, 10))}, the public key is ${hex(keyId)}`);
  }
  const msg = alg === 'ED' ? createHash('blake2b512').update(data).digest() : alg === 'Ed' ? data : null;
  if (!msg) throw new Error(`unknown signature algorithm ${alg}`);
  if (!verify(null, msg, key, s.subarray(10))) throw new Error('signature does not match the file');
  const trusted = Buffer.from(lines[i].slice('trusted comment: '.length));
  if (!verify(null, Buffer.concat([s.subarray(10), trusted]), key, Buffer.from(lines[i + 1], 'base64'))) {
    throw new Error('global signature (trusted comment) does not match');
  }
  return { keyId: hex(keyId) };
}

const hex = (b) => Buffer.from(b).reverse().toString('hex').toUpperCase();

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
  const argv = process.argv.slice(2);
  const k = argv.indexOf('--pubkey');
  const pubkey =
    k >= 0
      ? argv.splice(k, 2)[1]
      : JSON.parse(readFileSync(new URL('../../src-tauri/tauri.conf.json', import.meta.url), 'utf8')).plugins.updater
          .pubkey;
  const [file, sigFile = `${file}.sig`] = argv;
  if (!file) throw new Error('usage: verify-sig.mjs <file> [<file>.sig] [--pubkey <base64>]');
  try {
    const { keyId } = verifySig({ data: readFileSync(file), sig: readFileSync(sigFile, 'utf8'), pubkey });
    console.log(`signature ok: ${file} (key ${keyId})`);
  } catch (e) {
    console.error(`signature check failed: ${file}: ${e.message}`);
    process.exit(1);
  }
}
