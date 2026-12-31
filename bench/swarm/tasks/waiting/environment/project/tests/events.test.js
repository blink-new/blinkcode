import assert from 'node:assert/strict';
import { test } from 'node:test';

import { Emitter } from '../waiting/events.js';

test('events', async () => {
  const events = new Emitter();
  const seen = [];
  events.on('a', (value) => seen.push(value));
  assert.equal(events.emit('a', 1), true);
  assert.equal(events.emit('b'), false);
  assert.deepEqual(seen, [1]);
});
