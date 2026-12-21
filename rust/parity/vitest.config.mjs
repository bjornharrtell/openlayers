// Vitest config for the parity run: upstream tests in a real browser against
// the Rust/wasm facade. Test files come from selection.json (candidates) or,
// when set, PARITY_FILES (comma separated repo-relative paths).
// Both upstream node tests and browser specs run in the browser here because
// the wasm package is loaded with fetch.
import fs from 'node:fs';
import path from 'node:path';
import {fileURLToPath} from 'node:url';
import {playwright} from '@vitest/browser-playwright';
import {defineConfig} from 'vitest/config';
import olFacadeAlias from './ol-facade-alias.mjs';

const here = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(here, '..', '..');
const siteDir = path.join(repoRoot, 'rust', 'site');

function selected() {
  const rel = (f) => path.relative(here, path.join(repoRoot, f)).split(path.sep).join('/');
  if (process.env.PARITY_FILES) return process.env.PARITY_FILES.split(',').map(rel);
  const sel = JSON.parse(fs.readFileSync(path.join(here, 'selection.json'), 'utf8'));
  return ['node', 'browser'].flatMap((k) =>
    Object.entries(sel[k]).filter(([, e]) => e.status === 'candidate').map(([f]) => rel(f)),
  );
}

const executablePath = process.env.PARITY_CHROMIUM || '/usr/bin/chromium-browser';

export default defineConfig({
  root: here,
  plugins: [olFacadeAlias({repoRoot, siteDir})],
  resolve: {
    // Tests live outside rust/parity, so bare imports must resolve here.
    alias: {chai: path.join(here, 'node_modules', 'chai', 'index.js')},
  },
  server: {fs: {allow: [repoRoot]}},
  test: {
    include: selected(),
    globals: true,
    setupFiles: [path.join(here, 'setup.js')],
    testTimeout: 20000,
    browser: {
      enabled: true,
      headless: true,
      screenshotFailures: false,
      provider: playwright({
        launchOptions: {
          executablePath,
          args: ['--no-sandbox', '--enable-unsafe-webgpu', '--enable-features=Vulkan', '--ignore-gpu-blocklist'],
        },
      }),
      instances: [{browser: 'chromium'}],
    },
  },
});
