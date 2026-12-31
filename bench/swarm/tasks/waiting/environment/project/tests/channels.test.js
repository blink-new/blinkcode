import assert from 'node:assert/strict';
import { test } from 'node:test';

import { channel, first } from '../waiting/channels.js';

test('channels', async () => {
  const one = channel();
  const got = one.receive();
  await one.send(5);
  assert.deepEqual(await got, { value: 5, done: false });
});
