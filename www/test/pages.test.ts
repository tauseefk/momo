import assert from 'node:assert/strict';
import { once } from 'node:events';
import { readdir, readFile, stat } from 'node:fs/promises';
import { test } from 'node:test';
import { Worker } from 'node:worker_threads';

test('Pages can serve the site and its assets below a project path', async () => {
  const root = new URL('https://example.org/project/');
  const html = await readFile('dist/index.html', 'utf8');
  const stylesheet = html.match(/rel="stylesheet" href="(main-[\w-]+\.css)"/);
  assert(stylesheet, 'Expected a versioned stylesheet');
  const css = await readFile(`dist/${stylesheet[1]}`, 'utf8');
  assert.match(html, /<title>MOMO<\/title>/);
  assert.match(html, /<canvas id="drawing"/);
  assert.doesNotMatch(html, /<footer\b/);
  assert.match(html, /<link rel="license" href="LICENSE\.txt"/);
  assert.deepEqual(
    await readFile('dist/LICENSE.txt'),
    await readFile('../LICENSE'),
  );
  for (const [, path] of [
    ...html.matchAll(/(?:href|src)="([^"]+)"/g),
    ...css.matchAll(/url\(["']?([^"')]+)["']?\)/g),
  ]) {
    const url = new URL(path, root);
    assert(url.href.startsWith(root.href), `${path} leaves the project`);
    const file = await stat(`dist/${url.href.slice(root.href.length)}`);
    assert(file.isFile() && file.size > 0, path);
  }
});

test('the web editor ships the native assets at their catalog paths', async () => {
  const source = '../momo.rs/assets';
  for (const file of await readdir(source, { recursive: true })) {
    if (!(await stat(`${source}/${file}`)).isFile()) continue;
    assert.deepEqual(
      await readFile(`dist/assets/${file}`),
      await readFile(`${source}/${file}`),
      file,
    );
  }
});

test('the versioned Pages bundle runs the editor and PNG worker from one Wasm module', async (t) => {
  const html = await readFile('dist/index.html', 'utf8');
  const entry = html.match(/<script type="module" src="(index-[\w-]+\.js)"/);
  assert(entry, 'Expected a versioned loader for the current Wasm build');
  const script = await readFile(`dist/${entry[1]}`, 'utf8');
  const files = await readdir('dist');
  const wasm = files.filter((file) => file.endsWith('.wasm'));
  assert.equal(wasm.length, 1);
  assert(script.includes(`./${wasm[0]}`));
  const module = await WebAssembly.compile(await readFile(`dist/${wasm[0]}`));
  assert(
    WebAssembly.Module.exports(module).some(
      (entry) => entry.name === 'start' && entry.kind === 'function',
    ),
  );

  // Give the production bundle a worker message port, without a DOM or a server.
  const worker = new Worker(
    `const { parentPort, workerData } = require('node:worker_threads');
     globalThis.self = { postMessage: (data, options) => parentPort.postMessage(data, options.transfer) };
     import(workerData).then(() => parentPort.on('message', data => self.onmessage({ data })));`,
    {
      eval: true,
      workerData: new URL(`../dist/${entry[1]}`, import.meta.url).href,
    },
  );
  t.after(() => worker.terminate());
  const rgba = new Uint8Array(1248 * 1008 * 4);
  const reply = once(worker, 'message', { signal: AbortSignal.timeout(5000) });
  worker.postMessage({ module, rgba }, [rgba.buffer]);
  const [bytes] = await reply;
  const png = Buffer.from(bytes);
  assert.equal(png.toString('hex', 0, 8), '89504e470d0a1a0a');
  assert.equal(png.readUInt32BE(16), 1248);
  assert.equal(png.readUInt32BE(20), 1008);
});
