import assert from 'node:assert/strict';
import { test } from 'node:test';

import { chunk, drop, dropWhile, slide, take, takeWhile } from '../lazy/cutting.js';

test('cutting', async () => {
  assert.deepEqual([...take([1, 2, 3], 2)], [1, 2]);
  assert.deepEqual([...chunk([1, 2, 3], 2)], [[1, 2], [3]]);
});
