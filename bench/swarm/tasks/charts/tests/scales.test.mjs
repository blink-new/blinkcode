// benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { band, linear, nice, ticks } from '/app/charts/scales.js';

test('scales', async () => {
  const scale = linear([0, 10], [200, 0]);
  assert.deepEqual([scale(0), scale(10), scale(5), scale(-5), scale.invert(150), linear([3, 3], [0, 10])(99), linear([0, 1], [5, 5]).invert(5)], [200, 0, 100, 300, 2.5, 5, 0.5]);
  assert.deepEqual(ticks(0, 1), [0, 0.2, 0.4, 0.6, 0.8, 1]);
  assert.deepEqual(ticks(0, 0.5, 5), [0, 0.1, 0.2, 0.3, 0.4, 0.5]);
  assert.deepEqual(ticks(-3, 7, 5), [-2, 0, 2, 4, 6]);
  assert.deepEqual(ticks(0, 97, 4), [0, 20, 40, 60, 80]);
  assert.deepEqual(ticks(1234, 5678, 3), [2000, 4000]);
  assert.deepEqual(ticks(1234, 5678, 5), [2000, 3000, 4000, 5000]);
  assert.deepEqual(ticks(0.001, 0.004, 3), [0.001, 0.002, 0.003, 0.004]);
  assert.deepEqual([ticks(5, 5), ticks(5, 4)], [[5], []]);
  assert.equal(Object.is(ticks(-1, 1, 2)[1], 0), true);
  assert.deepEqual([nice(0.13, 0.97), nice(3, 97), nice(0, 10), nice(5, 5), nice(-7, 12, 2), nice(0.1, 0.3)], [[0, 1], [0, 100], [0, 10], [4, 6], [-10, 20], [0.1, 0.3]]);
  const bars = band(['a', 'b', 'c'], [0, 310]);
  assert.deepEqual([bars('a'), bars('b'), bars('c'), bars.width, bars('z')].map((value) => value && Math.round(value * 1e6) / 1e6), [10, 110, 210, 90, undefined]);
  assert.equal(band(['x'], [10, 20], 0)('x'), 10);
  assert.equal(band(['x'], [10, 20], 0).width, 10);
  assert.equal(band([], [0, 10])('x'), undefined);
});
