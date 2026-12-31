import assert from 'node:assert/strict';
import { test } from 'node:test';

import { arc, bar, slices } from '../charts/shapes.js';

test('shapes', async () => {
  assert.equal(bar(0, 0, 10, 10), 'M0,10V0H10V10Z');
  assert.deepEqual(slices([1, 1]), [{ from: 0, to: 180 }, { from: 180, to: 360 }]);
});
