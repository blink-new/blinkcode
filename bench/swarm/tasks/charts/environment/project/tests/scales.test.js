import assert from 'node:assert/strict';
import { test } from 'node:test';

import { band, linear, nice, ticks } from '../charts/scales.js';

test('scales', async () => {
  assert.equal(linear([0, 10], [0, 100])(5), 50);
  assert.deepEqual(ticks(0, 10), [0, 2, 4, 6, 8, 10]);
});
