import assert from 'node:assert/strict';
import { getEventListeners } from 'node:events';
import { test } from 'node:test';
import { pickStamp } from '../src/files.ts';

for (const outcome of ['change', 'cancel']) {
  test(`stamp picker detaches both listeners after ${outcome}`, async (t) => {
    const file = new File(['stamp'], 'Postage.momo');
    const picker = Object.assign(new EventTarget(), {
      type: '',
      accept: '',
      files: [file],
      click() {
        picker.dispatchEvent(new Event(outcome));
      },
    });
    Object.assign(navigator, { userActivation: { isActive: true } });
    Object.assign(globalThis, { document: { createElement: () => picker } });
    t.after(() => {
      Reflect.deleteProperty(navigator, 'userActivation');
      Reflect.deleteProperty(globalThis, 'document');
    });

    assert.equal(await pickStamp(), outcome === 'change' ? file : undefined);
    assert.equal(picker.type, 'file');
    assert.equal(picker.accept, '.momo');
    assert.equal(getEventListeners(picker, 'change').length, 0);
    assert.equal(getEventListeners(picker, 'cancel').length, 0);
  });
}

test('opening without a user gesture rejects instead of waiting for a file', async (t) => {
  Object.assign(navigator, { userActivation: { isActive: false } });
  t.after(() => {
    Reflect.deleteProperty(navigator, 'userActivation');
  });
  await assert.rejects(pickStamp(), { name: 'NotAllowedError' });
});
