import assert from 'node:assert/strict';
import { cp, readFile, rm, writeFile } from 'node:fs/promises';
import { createServer, request } from 'node:http';
import { basename, extname, parse } from 'node:path';
import dotenv from 'dotenv';
import type { BuildOptions } from 'esbuild';
import esbuild from 'esbuild';

const isDevelopment = process.env.NODE_ENV === 'development';
const entries = ['public/momo.png', 'src/index.ts', 'src/main.css'];

const buildOptions: BuildOptions = {
  logLevel: 'info',
  entryPoints: isDevelopment ? [...entries, 'public/index.html'] : entries,
  entryNames: isDevelopment ? '[name]' : '[name]-[hash]',
  loader: { '.html': 'copy', '.png': 'copy', '.wasm': 'file' },
  bundle: true,
  format: 'esm',
  minify: !isDevelopment,
  target: 'es2022',
  outdir: './dist',
};

if (!isDevelopment) await rm('dist', { recursive: true, force: true });
await cp('../momo.rs/assets', 'dist/assets', { recursive: true });
await cp('../LICENSE', 'dist/LICENSE.txt');

if (isDevelopment) {
  dotenv.config({ quiet: true });
  const ctx = await esbuild.context(buildOptions);
  await ctx.watch();
  const { port } = await ctx.serve({
    host: '127.0.0.1',
    port: 0,
    servedir: './dist',
  });
  const allowedHosts = new Set([
    'localhost',
    '127.0.0.1',
    process.env.DEV_HOST?.toLowerCase(),
  ]);
  // Funnel preserves the public Host header. Validate it here, then forward
  // with the loopback Host esbuild expects without binding to the tailnet IP.
  createServer((req, res) => {
    if (
      !allowedHosts.has(
        (req.headers.host ?? '').replace(/:\d+$/, '').toLowerCase(),
      )
    ) {
      res.writeHead(403);
      res.end('Forbidden host');
      return;
    }
    const upstream = request(
      {
        hostname: '127.0.0.1',
        port,
        path: req.url,
        method: req.method,
        headers: { ...req.headers, host: `127.0.0.1:${port}` },
      },
      (response) => {
        const statusCode = response.statusCode;
        assert(
          statusCode !== undefined,
          'Upstream response must include a status code',
        );
        res.writeHead(statusCode, response.headers);
        response.pipe(res);
      },
    );
    upstream.on('error', () => {
      if (res.headersSent) res.destroy();
      else {
        res.writeHead(502);
        res.end('Development server unavailable');
      }
    });
    res.on('close', () => upstream.destroy());
    req.pipe(upstream);
  }).listen(8011, '127.0.0.1', () => {
    console.log('Momo Post: http://127.0.0.1:8011');
  });
} else {
  // The loader URL must change when its Wasm filename changes on Pages.
  const { metafile } = await esbuild.build({ ...buildOptions, metafile: true });
  let html = await readFile('public/index.html', 'utf8');
  for (const [path, { entryPoint }] of Object.entries(metafile.outputs)) {
    if (!entryPoint) continue;
    const name = parse(entryPoint).name + extname(path);
    html = html.replaceAll(`"${name}"`, `"${basename(path)}"`);
  }
  await writeFile('dist/index.html', html);
}
