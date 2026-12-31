// benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { channel, first } from '/app/waiting/channels.js';

test('channels', async () => {
  const tick = () => new Promise((resolve) => setImmediate(resolve));
  const state = async (promise) => Promise.race([promise.then(() => 'done', () => 'failed'), tick().then(() => 'waits')]);
  const plain = channel();
  const sent = [plain.send(1), plain.send(2)];
  assert.equal(await state(sent[0]), 'waits');
  assert.equal((await plain.receive()).value, 1);
  assert.deepEqual([await state(sent[0]), await state(sent[1])], ['done', 'waits']);
  plain.close();
  assert.deepEqual([await plain.receive(), await plain.receive(), await plain.receive()], [{ value: 2, done: false }, { value: undefined, done: true }, { value: undefined, done: true }]);
  await assert.rejects(plain.send(3), Error);
  const wide = channel(2);
  const three = [1, 2, 3].map((n) => wide.send(n));
  assert.deepEqual([await state(three[0]), await state(three[1]), await state(three[2])], ['done', 'done', 'waits']);
  assert.equal((await wide.receive()).value, 1);
  assert.equal(await state(three[2]), 'done');
  wide.close();
  const rest = [];
  for await (const value of wide) rest.push(value);
  assert.deepEqual(rest, [2, 3]);
  const order = channel();
  const got = [order.receive(), order.receive()];
  await order.send('a');
  await order.send('b');
  assert.deepEqual((await Promise.all(got)).map((one) => one.value), ['a', 'b']);
  const open = order.receive();
  order.close();
  assert.equal((await open).done, true);
  const left = channel();
  const lost = [left.send(1), left.send(2)];
  for await (const value of left) { assert.equal(value, 1); break; }
  assert.deepEqual([await state(lost[0]), await state(lost[1])], ['done', 'failed']);
  await assert.rejects(left.send(3), Error);
  const [x, y, z] = [channel(1), channel(1), channel()];
  const early = first([x, y, z]);
  assert.equal(await state(early), 'waits');
  await y.send('y');
  assert.deepEqual(await early, { index: 1, value: 'y' });
  await x.send('x1');
  await y.send('y2');
  assert.deepEqual(await first([x, y, z]), { index: 0, value: 'x1' });
  x.close();
  const next = first([x, z]);
  assert.deepEqual(await first([x, y]), { index: 1, value: 'y2' });
  assert.equal(await state(next), 'waits');
  z.close();
  assert.equal(await next, null);
  assert.equal(await first([]), null);
});
