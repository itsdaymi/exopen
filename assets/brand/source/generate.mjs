// Builds every ExoPen brand file (the "Doodle" mark). Run from a folder that has these installed:
//   npm i opentype.js @fontsource/newsreader @resvg/resvg-js png-to-ico
//   node generate.mjs <path-to-repo-assets-folder>
import fs from 'node:fs';
import path from 'node:path';
import opentype from 'opentype.js';
import { Resvg } from '@resvg/resvg-js';
import pngToIco from 'png-to-ico';

const ROOT = path.resolve(process.argv[2] ?? 'assets');
const OUT = path.join(ROOT, 'brand');
fs.mkdirSync(path.join(OUT, 'png'), { recursive: true });
const f = (n) => +n.toFixed(2);
const INK = '#151515', PAPER = '#F2F2F2', WHITE = '#FFFFFF';
const dimOf = (fg) => (fg === INK ? 0.34 : fg === WHITE ? 0.26 : 0.3);
const rad = (d) => (d * Math.PI) / 180;

// Seeded noise so every build draws the same "hand".
const rng = (seed) => () => { seed = (seed * 1664525 + 1013904223) >>> 0; return seed / 4294967296; };
// A smooth curve through points (Catmull-Rom).
const through = (p) => {
  let d = `M${f(p[0][0])} ${f(p[0][1])}`;
  for (let i = 0; i < p.length - 1; i++) {
    const a = p[Math.max(0, i - 1)], b = p[i], c = p[i + 1], e = p[Math.min(p.length - 1, i + 2)];
    d += `C${f(b[0] + (c[0] - a[0]) / 6)} ${f(b[1] + (c[1] - a[1]) / 6)} ${f(c[0] - (e[0] - b[0]) / 6)} ${f(c[1] - (e[1] - b[1]) / 6)} ${f(c[0])} ${f(c[1])}`;
  }
  return d;
};
// A zigzag with rounded turns: corners become the control points.
const zigzag = (p) => {
  const mid = (a, b) => [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2];
  let d = `M${f(p[0][0])} ${f(p[0][1])}`;
  for (let i = 1; i < p.length - 1; i++) { const m = mid(p[i], p[i + 1]); d += `Q${f(p[i][0])} ${f(p[i][1])} ${f(m[0])} ${f(m[1])}`; }
  const l = p.at(-1); return d + `L${f(l[0])} ${f(l[1])}`;
};
class Box {
  x1 = Infinity; y1 = Infinity; x2 = -Infinity; y2 = -Infinity;
  add(x, y, r = 0) { this.x1 = Math.min(this.x1, x - r); this.y1 = Math.min(this.y1, y - r); this.x2 = Math.max(this.x2, x + r); this.y2 = Math.max(this.y2, y + r); return this; }
  all(pts, r = 0) { pts.forEach((p) => this.add(p[0], p[1], r)); return this; }
  get w() { return this.x2 - this.x1; } get h() { return this.y2 - this.y1; }
}
const pen = (fg, w, d) => `<path d="${d}" fill="none" stroke="${fg}" stroke-width="${w}" stroke-linecap="round" stroke-linejoin="round"/>`;
const disc = ([x, y], r) => `<circle cx="${f(x)}" cy="${f(y)}" r="${r}"/>`;

// A circle drawn round and round by hand: `turns` passes that never quite land on each other.
function handLoop({ c, r, turns, start, seed, wob = 1.1, grow = 2.4, slide = [2.6, -2.2], squash = 0.9, tilt = -25, twist = 50, n = 28 }) {
  const rnd = rng(seed), ph = [rnd() * 6.28, rnd() * 6.28];
  const pts = [], total = Math.round(n * turns);
  for (let i = 0; i <= total; i++) {
    const t = i / total, th = rad(start) - t * turns * 2 * Math.PI;
    const rr = r + grow * (t - 0.5) + wob * (Math.sin(th * 2 + ph[0]) * 0.6 + Math.sin(t * 11 + ph[1]) * 0.5);
    const x = rr * Math.cos(th), y = rr * Math.sin(th) * squash, a = rad(tilt + twist * t);
    pts.push([c[0] + slide[0] * (t - 0.5) + x * Math.cos(a) - y * Math.sin(a), c[1] + slide[1] * (t - 0.5) + x * Math.sin(a) + y * Math.cos(a)]);
  }
  return pts;
}
// A dot coloured in with a pen: back-and-forth strokes across a circle, spilling over the edge.
function fillScribble({ c, r, angle, pitch, seed, spill = 2.4 }) {
  const rnd = rng(seed), a = rad(angle), dir = [Math.cos(a), Math.sin(a)], nor = [-dir[1], dir[0]];
  const pts = []; let side = 1;
  for (let o = -r + pitch * 0.35; o <= r - pitch * 0.2; o += pitch * (0.88 + rnd() * 0.24)) {
    const half = Math.sqrt(Math.max(0, r * r - o * o));
    for (const s of [side, -side]) {
      const reach = s * (half + (rnd() - 0.25) * spill);
      pts.push([c[0] + nor[0] * o + dir[0] * reach, c[1] + nor[1] * o + dir[1] * reach]);
    }
    side = -side;
  }
  return pts;
}


// ---------- The mark (100-unit grid): a marked-up screen.
// Four things on the desktop: one circled twice, one scribbled in, one underlined, one left alone.
const mark = (() => {
  const R = 6.6, S = 30, W = 3;
  const lit = [S, 0], dims = [[0, 0], [S, S]], inked = [0, S];
  const loop = handLoop({ c: lit, r: 15.2, turns: 2.2, start: -55, seed: 11, grow: 4.6, slide: [5.2, -3.6], squash: 0.94, twist: 75, wob: 0.9 });
  const fill = fillScribble({ c: inked, r: 9.6, angle: -38, pitch: 4.4, seed: 5, spill: 2 });
  const under = [[S - 11.5, S + 13.4], [S - 7, S + 11.4], [S - 2.2, S + 14.6], [S + 2.6, S + 11.6], [S + 7.4, S + 14.8], [S + 12.2, S + 11.8], [S + 15.5, S + 13]];
  const box = new Box().all(dims, R).all(loop, W / 2).all(fill, W / 2).all(under, W / 2);
  return {
    box, nudge: [-0.3, 0.3], fit: 1,
    draw: (fg, dim = dimOf(fg)) => `<g fill="${fg}" fill-opacity="${dim}">${dims.map((p) => disc(p, R)).join('')}</g><g fill="${fg}">${disc(lit, R)}</g>` +
      pen(fg, W, through(loop)) + pen(fg, W, zigzag(fill)) + pen(fg, W, through(under)),
  };
})();
// 24 to 48 px: fewer, heavier strokes. One pass and a bit round the dot, three strokes of scribble, no underline.
const mark32 = (() => {
  const R = 8.4, S = 34, W = 5.6;
  const lit = [S, 0], dims = [[0, 0], [S, S]], inked = [0, S];
  const loop = handLoop({ c: lit, r: 18.4, turns: 1.22, start: -50, seed: 11, grow: 5.5, slide: [2.5, -2], squash: 0.96, twist: 20, wob: 0.5, n: 30 });
  const fill = fillScribble({ c: inked, r: 11.5, angle: 52, pitch: 6.3, seed: 4, spill: 1.2 }); // strokes run across the line to the ring: along it they read as a magnifier handle
  const box = new Box().all(dims, R).all(loop, W / 2).all(fill, W / 2);
  return {
    box, nudge: [-0.4, 0.4], fit: 66 / Math.max(box.w, box.h),
    draw: (fg, dim = dimOf(fg)) => `<g fill="${fg}" fill-opacity="${dim}">${dims.map((p) => disc(p, R)).join('')}</g><g fill="${fg}">${disc(lit, R)}</g>` +
      pen(fg, W, through(loop)) + pen(fg, W, zigzag(fill)),
  };
})();
// 16 px: drawn by hand on the pixel grid. The circled dot and a short zigzag of scribble.
const mark16 = (fg) => `<circle cx="10" cy="6" r="1.5" fill="${fg}"/><circle cx="10" cy="6" r="3.75" fill="none" stroke="${fg}" stroke-width="1.5"/>` +
  `<path d="M2.4 10.6L4.6 13.4L5 9.4L7.2 12.2" fill="none" stroke="${fg}" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/><circle cx="11.5" cy="12.5" r="1.5" fill="${fg}" fill-opacity="0.4"/>`;

const svg = (vb, body) => `<svg xmlns="http://www.w3.org/2000/svg" viewBox="${vb}">${body}</svg>\n`;
const tile = (bg, fg, m, dim) => svg('0 0 100 100', `<rect width="100" height="100" rx="23" fill="${bg}"/>` +
  `<g transform="translate(${f(50 + m.nudge[0])} ${f(50 + m.nudge[1])}) scale(${f(m.fit)}) translate(${f(-(m.box.x1 + m.box.x2) / 2)} ${f(-(m.box.y1 + m.box.y2) / 2)})">${m.draw(fg, dim)}</g>`);

const files = {};
files['icon-dark.svg'] = tile(INK, WHITE, mark);
files['icon-light.svg'] = tile(PAPER, INK, mark);
files['icon-32.svg'] = tile(INK, WHITE, mark32, 0.34);
files['icon-16.svg'] = svg('0 0 16 16', `<rect width="16" height="16" rx="3.5" fill="${INK}"/>` + mark16(WHITE));
const { box } = mark;
files['mark.svg'] = svg(`${f(box.x1 - 1)} ${f(box.y1 - 1)} ${f(box.w + 2)} ${f(box.h + 2)}`, mark.draw('currentColor'));

// ---------- Wordmark: Newsreader 500, lowercase, outlined, hand-spaced (same recipe as Lyceum)
const font = opentype.parse(fs.readFileSync('node_modules/@fontsource/newsreader/files/newsreader-latin-500-normal.woff').buffer);
const SIZE = 100, TRACK = -0.01, ADJ = [1.1, -0.6, 0.4, -0.2, 0.3];
const glyphs = font.stringToGlyphs('exopen');
let x = 0; const parts = [], xs = [];
glyphs.forEach((g, i) => {
  x = Math.round(x * 100) / 100; xs.push(x); parts.push(g.getPath(x, 0, SIZE).toPathData(3));
  x += (g.advanceWidth / font.unitsPerEm) * SIZE + TRACK * SIZE;
  if (i < glyphs.length - 1) x += (font.getKerningValue(g, glyphs[i + 1]) / font.unitsPerEm) * SIZE + (ADJ[i] || 0);
});
const wd = parts.join('');
const wbb = new opentype.Path(); glyphs.forEach((g, i) => wbb.extend(g.getPath(xs[i], 0, SIZE)));
const bb = wbb.getBoundingBox();
const xh = (font.tables.os2.sxHeight / font.unitsPerEm) * SIZE;

files['wordmark.svg'] = svg(`${f(bb.x1 - 1)} ${f(bb.y1 - 1)} ${f(bb.x2 - bb.x1 + 2)} ${f(bb.y2 - bb.y1 + 2)}`, `<path fill="currentColor" d="${wd}"/>`);

// ---------- Lockup: mark = 2.15 x-heights tall, centred on mid-x-height
const sc = (2.15 * xh) / box.h, gap = 13.5 * sc, my0 = -xh / 2 - (box.h * sc) / 2;
const lock = (fg) => `<g transform="translate(${(-box.x1 * sc).toFixed(3)} ${(my0 - box.y1 * sc).toFixed(3)}) scale(${sc.toFixed(5)})">${mark.draw(fg)}</g><path transform="translate(${f(box.w * sc + gap - bb.x1)} 0)" fill="${fg}" d="${wd}"/>`;
const lw = box.w * sc + gap + (bb.x2 - bb.x1), ltop = Math.min(my0, bb.y1), lbot = Math.max(my0 + box.h * sc, bb.y2);
const lockVB = `-2 ${f(ltop - 2)} ${f(lw + 4)} ${f(lbot - ltop + 4)}`;
files['lockup.svg'] = svg(lockVB, lock('currentColor'));
files['lockup-dark.svg'] = svg(lockVB, lock(WHITE));
files['lockup-light.svg'] = svg(lockVB, lock(INK));

for (const [n, s] of Object.entries(files)) fs.writeFileSync(path.join(OUT, `exopen-${n}`), s);
fs.writeFileSync(path.join(ROOT, 'icon.svg'), files['icon-dark.svg']); // the README points here

// ---------- Raster exports: each size uses the drawing made for it
const png = (s, size) => new Resvg(s, { fitTo: { mode: 'width', value: size } }).render().asPng();
const sizes = { 16: 'icon-16.svg', 24: 'icon-32.svg', 32: 'icon-32.svg', 48: 'icon-32.svg', 64: 'icon-dark.svg', 128: 'icon-dark.svg', 256: 'icon-dark.svg', 512: 'icon-dark.svg' };
const bufs = {};
for (const [size, src] of Object.entries(sizes)) { bufs[size] = png(files[src], +size); fs.writeFileSync(path.join(OUT, 'png', `exopen-${size}.png`), bufs[size]); }
fs.writeFileSync(path.join(OUT, 'exopen.ico'), await pngToIco([16, 24, 32, 48, 64, 256].map((s) => bufs[s])));
console.log('ok', f(box.w), 'x', f(box.h), 'fit32', f(mark32.fit));
