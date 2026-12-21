// Triage helper: for each case in out/render.json, re-measure the mismatch with a
// larger pixelmatch threshold and after a 3x3 box blur of both images.
// Usage: node analyze.mjs [case ...]  (reads out/render/<case>/actual.png)
import fs from 'node:fs';
import path from 'node:path';
import {fileURLToPath} from 'node:url';
import pixelmatch from 'pixelmatch';
import {PNG} from 'pngjs';

const here = path.dirname(fileURLToPath(import.meta.url));
const casesDir = path.join(here, '..', '..', 'test', 'rendering', 'cases');
const res = JSON.parse(fs.readFileSync(path.join(here, 'out', 'render.json'), 'utf8'));
const names = process.argv.slice(2).length ? process.argv.slice(2) : Object.keys(res);

function blur(img) {
  const {width: w, height: h, data} = img;
  const out = new PNG({width: w, height: h});
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) for (let c = 0; c < 4; c++) {
    let s = 0, n = 0;
    for (let dy = -1; dy <= 1; dy++) for (let dx = -1; dx <= 1; dx++) {
      const xx = x + dx, yy = y + dy;
      if (xx < 0 || yy < 0 || xx >= w || yy >= h) continue;
      s += data[(yy * w + xx) * 4 + c]; n++;
    }
    out.data[(y * w + x) * 4 + c] = s / n;
  }
  return out;
}
console.log('case\tthr0.1\tthr0.3\tblur0.1\tblur0.3\tbbox(diff thr0.1)');
for (const n of names) {
  const ap = path.join(here, 'out', 'render', n, 'actual.png');
  if (!fs.existsSync(ap) || res[n]?.mismatch == null) continue;
  const a = PNG.sync.read(fs.readFileSync(ap));
  const e = PNG.sync.read(fs.readFileSync(path.join(casesDir, n, 'expected.png')));
  if (a.width !== e.width || a.height !== e.height) continue;
  const t = a.width * a.height;
  const m = (x, y, th, d) => pixelmatch(x.data, y.data, d, a.width, a.height, {threshold: th, includeAA: true}) / t;
  const d = new PNG({width: a.width, height: a.height});
  const m1 = m(a, e, 0.1, d.data);
  let x0 = 1e9, y0 = 1e9, x1 = -1, y1 = -1;
  for (let y = 0; y < a.height; y++) for (let x = 0; x < a.width; x++) {
    const i = (y * a.width + x) * 4;
    if (d.data[i] === 255 && d.data[i + 1] === 0 && d.data[i + 2] === 0) { x0 = Math.min(x0, x); y0 = Math.min(y0, y); x1 = Math.max(x1, x); y1 = Math.max(y1, y); }
  }
  const ab = blur(a), eb = blur(e);
  console.log([n, m1.toFixed(4), m(a, e, 0.3, d.data).toFixed(4), m(ab, eb, 0.1, d.data).toFixed(4), m(ab, eb, 0.3, d.data).toFixed(4), x1 < 0 ? '-' : `${x0},${y0}-${x1},${y1}`].join('\t'));
}
