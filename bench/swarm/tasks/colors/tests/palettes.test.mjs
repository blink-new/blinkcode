// benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { common, mix, nearest, reduce, scale } from '/app/colors/palettes.js';

test('palettes', async () => {
  assert.deepEqual(mix([0, 10, 20], [100, 0, 20], 0.25), [25, 8, 20]);
  assert.deepEqual([mix([1, 1, 1], [9, 9, 9], -5), mix([1, 1, 1], [9, 9, 9], 5)], [[1, 1, 1], [9, 9, 9]]);
  const [a, b, c] = [[0, 0, 0], [100, 0, 0], [100, 200, 0]];
  assert.deepEqual(scale([a, b, c], 5), [a, [50, 0, 0], b, [100, 100, 0], c]);
  assert.deepEqual(scale([a, b, c], 2), [a, c]);
  assert.deepEqual(scale([a, b, c], 1), [a]);
  assert.deepEqual(scale([b], 3), [b, b, b]);
  assert.throws(() => scale([], 3), RangeError);
  assert.throws(() => scale([a], 0), RangeError);
  assert.equal(nearest([10, 10, 10], [[30, 10, 10], [10, 25, 10], [10, 10, 26]]), 2);
  assert.equal(nearest([0, 0, 0], [[5, 5, 5], [5, 5, 5]]), 0);
  assert.equal(nearest([0, 0, 0], []), -1);
  const pixels = [b, a, c, a, c, [1, 1, 1]];
  assert.deepEqual(common(pixels, 3), [a, c, b]);
  assert.deepEqual(common([], 3), []);
  assert.deepEqual(reduce([[0, 0, 0], [10, 0, 0], [200, 0, 0], [220, 0, 0], [210, 90, 0]], 2), [[70, 0, 0], [215, 45, 0]]);
  assert.deepEqual(reduce([[0, 0, 0], [10, 0, 0], [200, 0, 0], [220, 0, 0], [210, 90, 0]], 3), [[5, 0, 0], [200, 0, 0], [215, 45, 0]]);
  assert.deepEqual(reduce([a, a, b, b], 9), [a, b]);
  assert.deepEqual(reduce([], 4), []);
  assert.deepEqual(reduce([a, b], 1), [[50, 0, 0]]);
  const given = [b, a];
  reduce(given, 2);
  assert.deepEqual(given, [b, a]);
});
