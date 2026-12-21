// Rendering parity: runs test/rendering/cases/<name>/main.js against the facade
// in headless chromium and compares a 256x256 screenshot with expected.png.
// Usage: node render.mjs [case ...]   (default: the BATCH list below)
// Tolerance: fraction of mismatching pixels, per case via render({tolerance})
// else DEFAULT_TOLERANCE (same default as upstream test.js: 0.005);
// pixelmatch per-pixel threshold 0.1 (pixelmatch default, as upstream).
// Outputs rust/parity/out/render/<case>/{actual,diff}.png and render.json.
import fs from 'node:fs';
import path from 'node:path';
import {fileURLToPath} from 'node:url';
import {createServer} from 'vite';
import {chromium} from 'playwright';
import pixelmatch from 'pixelmatch';
import {PNG} from 'pngjs';
import olFacadeAlias from './ol-facade-alias.mjs';

const here = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(here, '..', '..');
const siteDir = path.join(repoRoot, 'rust', 'site');
const casesDir = path.join(repoRoot, 'test', 'rendering', 'cases');
const outDir = path.join(here, 'out', 'render');
const DEFAULT_TOLERANCE = 0.005;
// Default batch: every rendering candidate of selection.json (classify.py).
const selection = JSON.parse(fs.readFileSync(path.join(here, 'selection.json'), 'utf8'));
const BATCH = Object.entries(selection.rendering)
  .filter(([, v]) => v.status === 'candidate')
  .map(([f]) => f.split('/')[3]);
// Per-case tolerance overrides (fraction of mismatching pixels), only for
// cases classified antialiasing-only in RENDERING.md: same geometry, and the
// mismatch is below 0.0015 at pixelmatch threshold 0.3 or after a 3x3 blur
// (measured with analyze.mjs). Values are the measured mismatch plus margin.
const TOLERANCES = {
  // Tolerance = measured mismatch at threshold 0.1 plus margin. Class
  // antialiasing-only: same geometry, mismatch <= 0.003 at threshold 0.3 or
  // after a 3x3 blur (analyze.mjs).
  'layer-tile-stack-opacity': 0.015, // thr0.3 0.0000: opacity rounding
  'layer-tile-two-layers': 0.02, // thr0.3 0.0000: opacity rounding
  'geometry-geographic': 0.01, // thr0.3 0.0011: tile resampling
  'icon-symbol-width-height': 0.01, // thr0.3 0.0000: svg raster edges
  'rotated-view': 0.01, // thr0.3 0.0000: tile resampling when rotated
  'layer-image-extent-rotation': 0.015, // thr0.3 0.0004: image resampling
  'layer-image-extent-rotation-geographic': 0.015, // thr0.3 0.0004: image resampling
  'layer-vectortile-simple': 0.025, // thr0.3 0.0028, blur 0.0000: line antialiasing
  'layer-vectortile-rendermode-vector': 0.025, // thr0.3 0.0029, blur 0.0000
};
const cases = process.argv.slice(2).length ? process.argv.slice(2) : BATCH;
const CASE_TIMEOUT = Number(process.env.PARITY_CASE_TIMEOUT || 20000);

const pageHtml = (name) => `<!DOCTYPE html><html><head><meta charset="utf-8">
<style>html,body{margin:0;padding:0;width:100%;height:100%}#map{width:100%;height:100%}.ol-control{display:none}</style>
<script>
window.__renderDone = null;
window.render = (options = {}) => {
  const {map, ...config} = options;
  const done = () => { window.__renderDone = config; };
  if (map && typeof map.once === 'function') {
    map.once('rendercomplete', done);
    setTimeout(done, 3000);
  } else {
    setTimeout(done, 1000);
  }
};
window.__errors = [];
// Headless chromium here never composites WebGPU canvas content (screenshots
// and drawImage give blank). So the harness hands the renderer an offscreen
// texture in place of the canvas texture and reads it back after each submit.
{
  const st = {dev: null, fmt: null, tex: null, used: false, busy: false, w: 0, h: 0, pixels: null};
  window.__gpu = st;
  const cfg = GPUCanvasContext.prototype.configure;
  GPUCanvasContext.prototype.configure = function (c) { st.dev = c.device; st.fmt = c.format; return cfg.call(this, c); };
  const gct = GPUCanvasContext.prototype.getCurrentTexture;
  GPUCanvasContext.prototype.getCurrentTexture = function () {
    const cv = this.canvas;
    if (!st.dev) return gct.call(this);
    if (!st.tex || st.w !== cv.width || st.h !== cv.height) {
      st.w = cv.width; st.h = cv.height;
      st.tex = st.dev.createTexture({size: [st.w, st.h], format: st.fmt, usage: GPUTextureUsage.RENDER_ATTACHMENT | GPUTextureUsage.COPY_SRC});
    }
    st.used = true;
    return st.tex;
  };
  // Frames are drawn into st.tex (see above); read it back on demand.
  window.__snapshot = async () => {
    if (!st.tex) return null;
    const w = st.w, h = st.h, bgra = st.fmt.startsWith('bgra');
    const bpr = Math.ceil(w * 4 / 256) * 256;
    const buf = st.dev.createBuffer({size: bpr * h, usage: GPUBufferUsage.COPY_DST | GPUBufferUsage.MAP_READ});
    const e = st.dev.createCommandEncoder();
    e.copyTextureToBuffer({texture: st.tex}, {buffer: buf, bytesPerRow: bpr}, [w, h]);
    st.dev.queue.submit([e.finish()]);
    await buf.mapAsync(GPUMapMode.READ);
    const src = new Uint8Array(buf.getMappedRange());
    const out = new Uint8ClampedArray(w * h * 4);
    for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) {
      const i = y * bpr + x * 4, o = (y * w + x) * 4;
      out[o] = bgra ? src[i + 2] : src[i]; out[o + 1] = src[i + 1]; out[o + 2] = bgra ? src[i] : src[i + 2]; out[o + 3] = 255;
    }
    buf.destroy();
    const c = document.createElement('canvas');
    c.width = w; c.height = h;
    c.getContext('2d').putImageData(new ImageData(out, w, h), 0, 0);
    return c.toDataURL('image/png');
  };
}
addEventListener('error', (e) => window.__errors.push(String(e.message)));
addEventListener('unhandledrejection', (e) => window.__errors.push(String(e.reason && e.reason.message || e.reason)));
</script></head>
<body><div id="map"></div>
<script type="module" src="/@fs${path.join(casesDir, name, 'main.js')}"></script></body></html>`;

function compare(actualPath, expectedPath, diffPath) {
  const a = PNG.sync.read(fs.readFileSync(actualPath));
  const e = PNG.sync.read(fs.readFileSync(expectedPath));
  if (a.width !== e.width || a.height !== e.height) {
    return {error: `size ${a.width}x${a.height}, expected ${e.width}x${e.height}`};
  }
  const diff = new PNG({width: e.width, height: e.height});
  const count = pixelmatch(a.data, e.data, diff.data, e.width, e.height, {threshold: 0.1});
  fs.writeFileSync(diffPath, PNG.sync.write(diff));
  return {mismatch: count / (e.width * e.height), pixels: count};
}

const server = await createServer({
  root: here,
  configFile: false,
  logLevel: 'error',
  plugins: [
    olFacadeAlias({repoRoot, siteDir}),
    {
      name: 'case-pages',
      configureServer(s) {
        s.middlewares.use((req, res, next) => {
          // Upstream test server serves test/rendering/data at /data.
          const d = /^\/data\/([^?]+)/.exec(req.url);
          if (!d || d[1].includes('..')) return next();
          const f = path.join(repoRoot, 'test', 'rendering', 'data', d[1]);
          if (!fs.existsSync(f)) return next();
          const types = {'.svg': 'image/svg+xml', '.png': 'image/png', '.json': 'application/json', '.geojson': 'application/json', '.jpg': 'image/jpeg'};
          res.setHeader('Content-Type', types[path.extname(f)] || 'application/octet-stream');
          res.end(fs.readFileSync(f));
        });
        s.middlewares.use((req, res, next) => {
          const m = /^\/__case\/([^/]+)\/$/.exec(req.url.split('?')[0]);
          if (!m) return next();
          s.transformIndexHtml(req.url, pageHtml(m[1])).then((html) => {
            res.setHeader('Content-Type', 'text/html');
            res.end(html);
          });
        });
      },
    },
  ],
  server: {port: 0, fs: {allow: [repoRoot]}, hmr: false},
  optimizeDeps: {noDiscovery: true, include: []},
});
await server.listen();
const base = server.resolvedUrls.local[0].replace(/\/$/, '');
const browser = await chromium.launch({
  executablePath: process.env.PARITY_CHROMIUM || '/usr/bin/chromium-browser',
  args: ['--no-sandbox', '--enable-unsafe-webgpu', '--ignore-gpu-blocklist', ...(process.env.PARITY_CHROMIUM_ARGS ? process.env.PARITY_CHROMIUM_ARGS.split(' ') : [])],
});
const results = {};
{
  const p = await browser.newPage();
  await p.goto(`${base}/__case/map/`, {waitUntil: 'load'}).catch(() => {});
  const info = await p.evaluate(async () => {
    if (!navigator.gpu) return 'navigator.gpu missing';
    const a = await navigator.gpu.requestAdapter();
    if (!a) return 'no adapter';
    const i = a.info || {};
    return `vendor=${i.vendor} arch=${i.architecture} device=${i.device} desc=${i.description} fallback=${a.isFallbackAdapter}`;
  }).catch((e) => 'adapter query failed: ' + e.message);
  console.log('WebGPU adapter:', info);
  await p.close();
}
for (const name of cases) {
  const dir = path.join(outDir, name);
  fs.mkdirSync(dir, {recursive: true});
  const expected = path.join(casesDir, name, 'expected.png');
  const rec = {status: 'error', mismatch: null, tolerance: TOLERANCES[name] ?? DEFAULT_TOLERANCE, error: null};
  results[name] = rec;
  const page = await browser.newPage({viewport: {width: 256, height: 256}, deviceScaleFactor: 1});
  const logs = [];
  page.on('console', (m) => {
    if (process.env.PARITY_DEBUG) console.log(`  [${m.type()}] ${m.text().slice(0, 300)}`);
    if (m.type() === 'error') logs.push(m.text());
  });
  page.on("requestfailed", (r) => process.env.PARITY_DEBUG && console.log("  [reqfail]", r.url())); page.on("response", (r) => process.env.PARITY_DEBUG && console.log("  [resp]", r.status(), r.url().slice(0, 150)));
  page.on('pageerror', (e) => logs.push(String(e.message || e)));
  try {
    await page.goto(`${base}/__case/${name}/`, {waitUntil: 'load', timeout: CASE_TIMEOUT});
    const handle = await page.waitForFunction(() => window.__renderDone, null, {timeout: CASE_TIMEOUT});
    const config = await handle.jsonValue();
    if (config && typeof config.tolerance === 'number') rec.tolerance = Math.max(rec.tolerance, config.tolerance);
    const actual = path.join(dir, 'actual.png');
    if (process.env.PARITY_DELAY) await page.waitForTimeout(Number(process.env.PARITY_DELAY));
    if (process.env.PARITY_DEBUG) console.log(await page.evaluate(() => JSON.stringify(window.__errors)));
    const dataUrl = await page.evaluate(() => window.__snapshot());
    if (dataUrl) fs.writeFileSync(actual, Buffer.from(dataUrl.split(',')[1], 'base64'));
    else await page.screenshot({path: actual});
    const c = compare(actual, expected, path.join(dir, 'diff.png'));
    if (c.error) {
      rec.error = c.error;
    } else {
      rec.mismatch = c.mismatch;
      rec.status = c.mismatch <= rec.tolerance ? 'passed' : 'failed';
    }
  } catch (e) {
    rec.error = String(e.message || e).split('\n')[0].slice(0, 300);
    if (logs.length) rec.error += ' | page: ' + logs[0].slice(0, 300);
  }
  if (rec.status !== 'passed' && !rec.error && logs.length) rec.error = 'page: ' + logs[0].slice(0, 300);
  console.log(`${rec.status.padEnd(7)} ${name}` + (rec.mismatch != null ? ` mismatch=${rec.mismatch.toFixed(4)}` : '') + (rec.error ? ` ${rec.error}` : ''));
  await page.close();
}
fs.writeFileSync(path.join(here, 'out', 'render.json'), JSON.stringify(results, null, 1));
await browser.close();
await server.close();
