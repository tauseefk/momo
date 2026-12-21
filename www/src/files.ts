import { merge, Stream } from 'rextream';

export async function pickStamp(): Promise<File | undefined> {
  // Browsers silently ignore file input clicks outside a user gesture.
  if (!navigator.userActivation.isActive) {
    throw new DOMException('Click Open to select a stamp.', 'NotAllowedError');
  }

  const picker = document.createElement('input');
  picker.type = 'file';
  picker.accept = '.momo';

  return new Promise((resolve) => {
    const stop = merge<Event>(
      Stream.fromEvent('change', picker),
      Stream.fromEvent('cancel', picker),
    ).subscribe({
      next: (event) => {
        stop();
        resolve(event.type === 'change' ? picker.files?.[0] : undefined);
      },
      complete: () => {},
    });
    picker.click();
  });
}

export type PngRequest = {
  module: WebAssembly.Module;
  rgba: Uint8Array<ArrayBuffer>;
};

export async function downloadPng(
  module: WebAssembly.Module,
  pixels: Uint8Array,
) {
  const worker = new Worker(import.meta.url, {
    type: 'module',
    name: 'PNG encoder',
  });
  try {
    const png = await new Promise<Uint8Array<ArrayBuffer>>(
      (resolve, reject) => {
        worker.onmessage = ({ data }) => resolve(data);
        worker.onerror = (event) =>
          reject(new Error(event.message || 'Cannot start PNG worker'));
        worker.onmessageerror = () =>
          reject(new Error('Cannot read PNG worker response'));
        // Transfer only the snapshot. The borrowed view shares memory with the editor.
        const rgba = pixels.slice();
        worker.postMessage({ module, rgba } satisfies PngRequest, [
          rgba.buffer,
        ]);
      },
    );
    download('My stamp.png', png);
  } finally {
    worker.terminate();
  }
}

export function download(name: string, bytes: Uint8Array<ArrayBuffer>) {
  const type = name.endsWith('.png') ? 'image/png' : 'application/json';
  const url = URL.createObjectURL(new Blob([bytes], { type }));
  const link = document.createElement('a');
  link.href = url;
  link.download = name;
  link.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}
