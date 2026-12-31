import assert from 'node:assert/strict';
import { test } from 'node:test';

import { Ring } from '../structures/ring.js';

test('ring', async () => {
  const ring = new Ring(2);
  assert.deepEqual([ring.push(1, 2, 3), ring.toArray(), ring.length], [[1], [2, 3], 2]);
});
