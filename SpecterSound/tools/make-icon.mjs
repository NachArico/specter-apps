// Genera assets/icon.ico y assets/icon.png a partir de los SVG, usando Edge sin ventana.
// Uso: node tools/make-icon.mjs
import { execFileSync } from 'node:child_process';
import { mkdtempSync, readFileSync, writeFileSync, existsSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { deflateSync, inflateSync, crc32 } from 'node:zlib';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const sizes = [16, 20, 24, 32, 40, 48, 64, 128, 256];
const edge = [process.env['ProgramFiles(x86)'], process.env.ProgramFiles]
  .map(p => join(p, 'Microsoft/Edge/Application/msedge.exe')).find(existsSync);
const tmp = mkdtempSync(join(tmpdir(), 'ss-icon-'));
const uri = f => 'data:image/svg+xml;base64,' + readFileSync(join(root, 'assets', f)).toString('base64');
let x = 0;
const at = sizes.map(s => { const p = x; x += s; return p; });
writeFileSync(join(tmp, 'p.html'), '<body style="margin:0;background:transparent">' + sizes.map((s, i) =>
  `<img src="${uri(s <= 32 ? 'icon-small.svg' : 'icon.svg')}" style="position:absolute;top:0;left:${at[i]}px;width:${s}px;height:${s}px">`).join(''));
execFileSync(edge, ['--headless=new', '--disable-gpu', '--no-first-run', '--force-device-scale-factor=1',
  `--user-data-dir=${join(tmp, 'profile')}`, '--default-background-color=00000000', `--window-size=${x + 40},400`,
  `--screenshot=${join(tmp, 'o.png')}`, pathToFileURL(join(tmp, 'p.html')).href], { stdio: 'ignore', timeout: 40000 });

const png = readFileSync(join(tmp, 'o.png'));
const W = png.readUInt32BE(16), H = png.readUInt32BE(20), bpp = png[25] === 6 ? 4 : 3, idat = [];
for (let p = 8; p < png.length;) { const n = png.readUInt32BE(p); if (png.toString('latin1', p + 4, p + 8) === 'IDAT') idat.push(png.subarray(p + 8, p + 8 + n)); p += n + 12; }
const raw = inflateSync(Buffer.concat(idat)), st = W * bpp, px = Buffer.alloc(st * H);
for (let y = 0; y < H; y++) for (let i = 0, f = raw[y * (st + 1)]; i < st; i++) {
  const a = i >= bpp ? px[y * st + i - bpp] : 0, b = y ? px[(y - 1) * st + i] : 0, c = y && i >= bpp ? px[(y - 1) * st + i - bpp] : 0;
  const pa = Math.abs(b - c), pb = Math.abs(a - c), pc = Math.abs(a + b - 2 * c);
  px[y * st + i] = raw[y * (st + 1) + 1 + i] + [0, a, b, (a + b) >> 1, pa <= pb && pa <= pc ? a : pb <= pc ? b : c][f];
}
const rgba = i => { const s = sizes[i], o = Buffer.alloc(s * s * 4); for (let y = 0; y < s; y++) for (let k = 0; k < s; k++) { const q = y * st + (at[i] + k) * bpp; o.set([px[q], px[q + 1], px[q + 2], bpp === 4 ? px[q + 3] : 255], (y * s + k) * 4); } return o; };
const chunk = (t, d) => { const b = Buffer.concat([Buffer.from(t, 'latin1'), d]), o = Buffer.alloc(b.length + 8); o.writeUInt32BE(d.length); b.copy(o, 4); o.writeUInt32BE(crc32(b), b.length + 4); return o; };
const encode = (s, d) => { const h = Buffer.alloc(13); h.writeUInt32BE(s); h.writeUInt32BE(s, 4); h[8] = 8; h[9] = 6; const r = Buffer.alloc((s * 4 + 1) * s); for (let y = 0; y < s; y++) d.copy(r, y * (s * 4 + 1) + 1, y * s * 4, (y + 1) * s * 4); return Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk('IHDR', h), chunk('IDAT', deflateSync(r, { level: 9 })), chunk('IEND', Buffer.alloc(0))]); };
const dib = (s, d) => { const m = Math.ceil(s / 32) * 4, o = Buffer.alloc(40 + s * s * 4 + m * s); o.writeUInt32LE(40); o.writeInt32LE(s, 4); o.writeInt32LE(s * 2, 8); o.writeUInt16LE(1, 12); o.writeUInt16LE(32, 14); for (let y = 0; y < s; y++) for (let k = 0; k < s; k++) { const q = (y * s + k) * 4; o.set([d[q + 2], d[q + 1], d[q], d[q + 3]], 40 + ((s - 1 - y) * s + k) * 4); } return o; };
const imgs = sizes.map((s, i) => s === 256 ? encode(s, rgba(i)) : dib(s, rgba(i)));
const head = Buffer.alloc(6 + 16 * sizes.length); head.writeUInt16LE(1, 2); head.writeUInt16LE(sizes.length, 4);
let off = head.length;
sizes.forEach((s, i) => { const e = 6 + 16 * i; head[e] = head[e + 1] = s % 256; head.writeUInt16LE(1, e + 4); head.writeUInt16LE(32, e + 6); head.writeUInt32LE(imgs[i].length, e + 8); head.writeUInt32LE(off, e + 12); off += imgs[i].length; });
writeFileSync(join(root, 'assets/icon.ico'), Buffer.concat([head, ...imgs]));
writeFileSync(join(root, 'assets/icon.png'), imgs.at(-1));
writeFileSync(process.argv[2] ?? join(tmp, 'x'), png);
try { rmSync(tmp, { recursive: true, force: true }); } catch {}
console.log('icon.ico', off, 'bytes');
