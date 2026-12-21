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
const BATCH = [
  'circle-style', 'polygon-style', 'linestring-style', 'point-style',
  'multipoint-style', 'regularshape-style', 'vector-zindex', 'layer-vector',
  'layer-vector-polygon', 'map', 'multiple-layers', 'linestring-style-opacity',
  'linestring-style-offset', 'polygon-style-stroke-offset', 'vector-id',
  'vector-style-rules',
];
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
  args: ['--no-sandbox', '--enable-unsafe-webgpu', '--ignore-gpu-blocklist'],
});
const results = {};
for (const name of cases) {
  const dir = path.join(outDir, name);
  fs.mkdirSync(dir, {recursive: true});
  const expected = path.join(casesDir, name, 'expected.png');
  const rec = {status: 'error', mismatch: null, tolerance: DEFAULT_TOLERANCE, error: null};
  results[name] = rec;
  const page = await browser.newPage({viewport: {width: 256, height: 256}, deviceScaleFactor: 1});
  const logs = [];
  page.on('console', (m) => m.type() === 'error' && logs.push(m.text()));
  page.on('pageerror', (e) => logs.push(String(e.message || e)));
  try {
    await page.goto(`${base}/__case/${name}/`, {waitUntil: 'load', timeout: CASE_TIMEOUT});
    const handle = await page.waitForFunction(() => window.__renderDone, null, {timeout: CASE_TIMEOUT});
    const config = await handle.jsonValue();
    if (config && typeof config.tolerance === 'number') rec.tolerance = config.tolerance;
    const actual = path.join(dir, 'actual.png');
    await page.screenshot({path: actual});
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
