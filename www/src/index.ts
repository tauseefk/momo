import init, { assetPaths, encodePng, initSync, start } from '../momo/momo.js';
import wasmUrl from '../momo/momo_bg.wasm?url';
import type { PngRequest } from './files.ts';

// The worker loads this same versioned bundle, without starting GPUI or fetching assets.
if (typeof document === 'undefined') {
  self.onmessageerror = () => {
    throw new Error('Cannot read the stamp snapshot');
  };
  self.onmessage = ({ data }: MessageEvent<PngRequest>) => {
    initSync({ module: data.module });
    const png = encodePng(data.rgba);
    self.postMessage(png, { transfer: [png.buffer] });
  };
} else {
  const status = document.getElementById('status');
  const drawing = document.querySelector<HTMLCanvasElement>('#drawing');
  if (!status || !drawing) throw new Error('Missing Momo Post host elements');

  try {
    await init({ module_or_path: new URL(wasmUrl, import.meta.url) });
    const assets = new Map<string, ArrayBuffer>();
    await Promise.all(
      assetPaths().map(async (path) => {
        const response = await fetch(
          new URL(`assets/${path}`, import.meta.url),
        );
        // The editor reports missing presets and keeps the other borders usable.
        if (response.ok) assets.set(path, await response.arrayBuffer());
      }),
    );
    await start(drawing, assets);
    // GPUI focuses a hidden textarea for shortcuts. If it's editable, Firefox
    // on macOS hides the cursor on every Space repeat until the mouse moves.
    document.querySelector('body > textarea')?.setAttribute('readonly', '');
    status.remove();
  } catch (error) {
    console.error('Momo Post could not start', error);
    status.textContent =
      'Momo Post couldn’t load. Reload or try a browser with WebGPU or WebGL 2 enabled.';
  }
}
