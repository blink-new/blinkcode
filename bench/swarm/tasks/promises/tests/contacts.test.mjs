// benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { Contacts } from '/app/stores/contacts.js';

test('contacts', async () => {
  const disk = (files = {}) => ({
    files, reads: 0,
    read(name, done) { this.reads += 1; setTimeout(() => (Object.hasOwn(files, name) ? done(null, files[name]) : done(new Error(`no ${name}`))), name.length % 3); },
    write(name, text, done) { setTimeout(() => { files[name] = text; done(null); }, 1); },
  });
  const store = disk({ 'contact:1': '{"phone":"x"}', 'contact:22': '{"phone":"y","n":1}', 'contact:bad': '{' });
  const all = new Contacts(store);
  assert.deepEqual(await all.loadMany([22, 1, 22]), [{ phone: 'y', n: 1 }, { phone: 'x' }, { phone: 'y', n: 1 }]);
  assert.deepEqual(await all.loadMany(new Set()), []);
  await assert.rejects(all.load(9), { message: 'no contact:9' });
  await assert.rejects(all.loadMany([1, 9]), { message: 'no contact:9' });
  await assert.rejects(all.load('bad'), (error) => error.message === 'contact bad is damaged' && error.cause instanceof SyntaxError);
  assert.equal(await all.save(3, { phone: 'x', more: [1] }), undefined);
  assert.equal(store.files['contact:3'], JSON.stringify({ phone: 'x', more: [1] }));
  for (const wrong of [{}, { phone: 5 }, null, undefined]) await assert.rejects(all.save(4, wrong), { name: 'TypeError', message: 'phone must be a string' });
  assert.equal(Object.hasOwn(store.files, 'contact:4'), false);
  const changes = await Promise.all([all.update(1, { a: 1 }), all.update(1, { b: 2 }), all.update(1, { phone: 5 }).catch((error) => error.name), all.update(1, { c: 3 })]);
  assert.deepEqual(changes, [{ phone: 'x', a: 1 }, { phone: 'x', a: 1, b: 2 }, 'TypeError', { phone: 'x', a: 1, b: 2, c: 3 }]);
  assert.deepEqual(await all.load(1), { phone: 'x', a: 1, b: 2, c: 3 });
  await assert.rejects(all.update(77, {}), { message: 'no contact:77' });
  const control = new AbortController();
  const slow = new Contacts({ read() {}, write() {} });
  const waits = [slow.load(1, { signal: control.signal }), slow.save(1, { phone: 'x' }, { signal: control.signal }), slow.loadMany([1, 2], { signal: control.signal }), slow.update(1, {}, { signal: control.signal })];
  control.abort(new Error('enough'));
  for (const one of await Promise.allSettled(waits)) assert.equal(one.reason?.message, 'enough');
  const before = store.reads;
  await assert.rejects(all.load(1, { signal: control.signal }), { message: 'enough' });
  assert.equal(store.reads, before, 'nothing is read for one that was stopped before');
  await assert.rejects(new Contacts({ read() { throw new Error('at once'); } }).load(1), { message: 'at once' });
});
