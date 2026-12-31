import assert from 'node:assert/strict';
import { test } from 'node:test';

import { common, mix, nearest, reduce, scale } from '../colors/palettes.js';

test('palettes', async () => {
  assert.deepEqual(mix([0, 0, 0], [255, 255, 255]), [128, 128, 128]);
  assert.deepEqual(scale([[0, 0, 0], [10, 10, 10]], 3), [[0, 0, 0], [5, 5, 5], [10, 10, 10]]);
});
