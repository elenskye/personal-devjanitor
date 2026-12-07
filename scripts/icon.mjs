// Usage: node scripts/icon.mjs [--check]
// Builds the app icon files in src-tauri/icons/ from the design's pixel grids (design/src/r1/icon.mjs, ICON export):
//   icon.ico (PNG entries 16 20 24 32 40 48 64 256), 32x32.png, 128x128.png, 128x128@2x.png (256), icon.png (512).
// Rendering mirrors the design's SVG (icon() in design/src/r1/icon.mjs): integer cells only, navy plate gradient
// top-left -> bottom-right, plate edge pixel-by-pixel below 128 px and anti-aliased from 128 px, cyan glow from 64 px.
// Deterministic: same bytes on every run (CI diffs the output). Dependency-free: node:zlib + own CRC32.
// --check: decode every written file again and verify sizes / ICO structure; exits 1 on failure.
import { deflateSync, inflateSync } from 'node:zlib';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { ICON } from '../design/src/r1/icon.mjs';

const OUT = join(dirname(fileURLToPath(import.meta.url)), '..', 'src-tauri', 'icons');
const { g32, g24, g20, g16 } = ICON;
const GRIDS = { g32, g24, g20, g16 };
const hex = (h) => [1, 3, 5].map((i) => parseInt(h.slice(i, i + 2), 16));
const CYAN = hex(ICON.colors.cyan), HI = hex(ICON.colors.highlight);
const [P0, P1] = ICON.colors.plate.map(hex);
const { inset, size: PSIZE, radius } = ICON.plate;
const GLOW_OPACITY = 0.55, GLOW_STD_CELLS = 0.6; // the SVG feDropShadow: flood-opacity .55, stdDeviation .6 cell
// Sizes beyond the design's table (128 / 512 are the master at x4 / x16, per the build brief).
const SIZES = { ...ICON.sizes, 128: ['g32', 4], 512: ['g32', 16] };

/** Rounded-square test for a point (plate-local coords, side s, radius r). */
function inRound(cx, cy, s, r) {
  if (cx < 0 || cy < 0 || cx > s || cy > s) return false;
  const dx = cx < r ? r - cx : cx > s - r ? cx - (s - r) : 0;
  const dy = cy < r ? r - cy : cy > s - r ? cy - (s - r) : 0;
  return dx * dx + dy * dy <= r * r;
}

/** Plate coverage 0..1 per pixel + gradient parameter t per pixel (0 = top-left colour, 1 = bottom-right). */
function plate(px) {
  const off = px * inset, s = px * PSIZE, r = s * radius, smooth = px >= 128;
  const cov = new Float32Array(px * px), t = new Float32Array(px * px);
  const SS = 8; // supersampling per axis for the smooth edge (fixed, so output is deterministic)
  for (let y = 0; y < px; y++) for (let x = 0; x < px; x++) {
    let c;
    if (smooth) {
      let n = 0;
      for (let j = 0; j < SS; j++) for (let i = 0; i < SS; i++) if (inRound(x + (i + 0.5) / SS - off, y + (j + 0.5) / SS - off, s, r)) n++;
      c = n / (SS * SS);
    } else c = inRound(x + 0.5 - off, y + 0.5 - off, s, r) ? 1 : 0; // pixel is in when its centre is inside
    cov[y * px + x] = c;
    // objectBoundingBox gradient (0,0)->(1,1): smooth plate = the inset rect; pixel plate = the full px square
    const [bx, bs] = smooth ? [off, s] : [0, px];
    t[y * px + x] = Math.min(1, Math.max(0, ((x + 0.5 - bx) + (y + 0.5 - bx)) / (2 * bs)));
  }
  return { cov, t };
}

/** Separable gaussian blur of a float plane (edge = transparent). */
function blur(a, w, h, sigma) {
  const rad = Math.ceil(sigma * 3), k = [];
  let sum = 0;
  for (let i = -rad; i <= rad; i++) { const v = Math.exp(-(i * i) / (2 * sigma * sigma)); k.push(v); sum += v; }
  for (let i = 0; i < k.length; i++) k[i] /= sum;
  const tmp = new Float32Array(a.length), out = new Float32Array(a.length);
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) {
    let v = 0;
    for (let i = -rad; i <= rad; i++) { const xx = x + i; if (xx >= 0 && xx < w) v += a[y * w + xx] * k[i + rad]; }
    tmp[y * w + x] = v;
  }
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) {
    let v = 0;
    for (let i = -rad; i <= rad; i++) { const yy = y + i; if (yy >= 0 && yy < h) v += tmp[yy * w + x] * k[i + rad]; }
    out[y * w + x] = v;
  }
  return out;
}

/** Straight-alpha RGBA bytes of the icon at px. */
function render(px) {
  const [name, k] = SIZES[px];
  const g = GRIDS[name];
  if (g.length * k !== px) throw new Error(`${px}: ${name}x${k} does not fill the square`);
  const { cov, t } = plate(px);
  const art = new Float32Array(px * px), artRgb = new Uint8Array(px * px * 3);
  g.forEach((row, cy) => [...row].forEach((ch, cx) => {
    if (ch === '.') return;
    const col = ch === '+' ? HI : CYAN;
    for (let y = cy * k; y < (cy + 1) * k; y++) for (let x = cx * k; x < (cx + 1) * k; x++) {
      art[y * px + x] = 1; artRgb.set(col, (y * px + x) * 3);
    }
  }));
  const glow = px >= ICON.glowFrom ? blur(art, px, px, GLOW_STD_CELLS * k) : null;
  const out = Buffer.alloc(px * px * 4);
  for (let i = 0; i < px * px; i++) {
    // layer 1: plate
    let a = cov[i];
    let rgb = [0, 1, 2].map((c) => P0[c] + (P1[c] - P0[c]) * t[i]);
    // layer 2: glow (cyan, clipped to the plate)
    if (glow) {
      const ga = glow[i] * GLOW_OPACITY * cov[i];
      const na = ga + a * (1 - ga);
      if (na > 0) rgb = rgb.map((v, c) => (CYAN[c] * ga + v * a * (1 - ga)) / na);
      a = na;
    }
    // layer 3: art (opaque cells)
    if (art[i]) { rgb = [0, 1, 2].map((c) => artRgb[i * 3 + c]); a = 1; }
    out[i * 4] = Math.round(rgb[0]); out[i * 4 + 1] = Math.round(rgb[1]); out[i * 4 + 2] = Math.round(rgb[2]);
    out[i * 4 + 3] = Math.round(a * 255);
  }
  return out;
}

// ---------- PNG ----------
const CRC_T = new Uint32Array(256).map((_, n) => { let c = n; for (let j = 0; j < 8; j++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1; return c >>> 0; });
const crc32 = (buf) => { let c = 0xffffffff; for (const b of buf) c = CRC_T[(c ^ b) & 0xff] ^ (c >>> 8); return (c ^ 0xffffffff) >>> 0; };
function chunk(type, data) {
  const head = Buffer.alloc(8); head.writeUInt32BE(data.length, 0); head.write(type, 4, 'ascii');
  const crc = Buffer.alloc(4); crc.writeUInt32BE(crc32(Buffer.concat([head.subarray(4), data])), 0);
  return Buffer.concat([head, data, crc]);
}
function png(rgba, px) {
  const raw = Buffer.alloc((px * 4 + 1) * px); // filter 0 per row
  for (let y = 0; y < px; y++) rgba.copy(raw, y * (px * 4 + 1) + 1, y * px * 4, (y + 1) * px * 4);
  const ihdr = Buffer.alloc(13); ihdr.writeUInt32BE(px, 0); ihdr.writeUInt32BE(px, 4); ihdr[8] = 8; ihdr[9] = 6; // 8-bit RGBA
  return Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk('IHDR', ihdr), chunk('IDAT', deflateSync(raw, { level: 9 })), chunk('IEND', Buffer.alloc(0))]);
}

// ---------- ICO ----------
function ico(entries) { // entries: [{ px, png }]
  const head = Buffer.alloc(6); head.writeUInt16LE(1, 2); head.writeUInt16LE(entries.length, 4); // type 1 = icon
  const dir = Buffer.alloc(16 * entries.length);
  let offset = 6 + dir.length;
  entries.forEach((e, i) => {
    const o = i * 16;
    dir[o] = e.px >= 256 ? 0 : e.px; dir[o + 1] = e.px >= 256 ? 0 : e.px; // 0 means 256
    dir.writeUInt16LE(1, o + 4); dir.writeUInt16LE(32, o + 6); // planes, bpp
    dir.writeUInt32LE(e.png.length, o + 8); dir.writeUInt32LE(offset, o + 12);
    offset += e.png.length;
  });
  return Buffer.concat([head, dir, ...entries.map((e) => e.png)]);
}

// ---------- check ----------
function pngSize(buf) {
  if (buf.subarray(0, 8).toString('hex') !== '89504e470d0a1a0a') throw new Error('not a PNG');
  const w = buf.readUInt32BE(16), h = buf.readUInt32BE(20);
  let p = 8, idat = [];
  while (p < buf.length) { // verify every chunk CRC, inflate the pixel data
    const len = buf.readUInt32BE(p), type = buf.toString('ascii', p + 4, p + 8);
    if (crc32(buf.subarray(p + 4, p + 8 + len)) !== buf.readUInt32BE(p + 8 + len)) throw new Error(`bad CRC in ${type}`);
    if (type === 'IDAT') idat.push(buf.subarray(p + 8, p + 8 + len));
    p += 12 + len;
  }
  if (inflateSync(Buffer.concat(idat)).length !== (w * 4 + 1) * h) throw new Error('bad pixel data length');
  return [w, h];
}
function checkFile(name, buf) {
  if (name.endsWith('.ico')) {
    if (buf.readUInt16LE(0) !== 0 || buf.readUInt16LE(2) !== 1) throw new Error('bad ICONDIR');
    const n = buf.readUInt16LE(4), got = [];
    for (let i = 0; i < n; i++) {
      const o = 6 + i * 16, w = buf[o] || 256, h = buf[o + 1] || 256;
      const data = buf.subarray(buf.readUInt32LE(o + 12), buf.readUInt32LE(o + 12) + buf.readUInt32LE(o + 8));
      const [pw, ph] = pngSize(data);
      if (pw !== w || ph !== h) throw new Error(`entry ${i}: header ${w}x${h} but PNG ${pw}x${ph}`);
      got.push(w);
    }
    return `ICO ${got.join(' ')}`;
  }
  const [w, h] = pngSize(buf);
  return `PNG ${w}x${h}`;
}

// ---------- main ----------
const ICO_SIZES = [16, 20, 24, 32, 40, 48, 64, 256];
const cache = new Map();
const pngOf = (px) => { if (!cache.has(px)) cache.set(px, png(render(px), px)); return cache.get(px); };
const files = {
  'icon.ico': ico(ICO_SIZES.map((px) => ({ px, png: pngOf(px) }))),
  '32x32.png': pngOf(32),
  '128x128.png': pngOf(128),
  '128x128@2x.png': pngOf(256),
  'icon.png': pngOf(512),
};
mkdirSync(OUT, { recursive: true });
let failed = false;
for (const [name, buf] of Object.entries(files)) {
  writeFileSync(join(OUT, name), buf);
  let note = '';
  if (process.argv.includes('--check')) {
    try { note = '  ' + checkFile(name, readFileSync(join(OUT, name))); } catch (e) { note = '  FAIL ' + e.message; failed = true; }
  }
  console.log(`${join('src-tauri/icons', name)}  ${buf.length} bytes${note}`);
}
if (failed) process.exit(1);
