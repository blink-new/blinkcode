// benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { area, line, smooth } from '/app/charts/lines.js';

test('lines', async () => {
  assert.equal(line([[0, 0], [1 / 3, 2 / 3], null, [5, 5], null, null, [6, -0.001], [7, 1]]), 'M0,0L0.33,0.67M5,5h0M6,0L7,1');
  assert.equal(line([]), '');
  assert.equal(line([null]), '');
  assert.equal(area([[0, 5], null, [2, 2], [4, 3]], 10), 'M0,5L0,10L0,10ZM2,2L4,3L4,10L2,10Z');
  assert.equal(smooth([[0, 0], [10, 10]]), 'M0,0L10,10');
  assert.equal(smooth([[4, 4]]), 'M4,4h0');
  assert.equal(smooth([[0, 0], [30, 30], [60, 0]]), 'M0,0C10,15 20,30 30,30C40,30 50,15 60,0');
  assert.equal(smooth([[0, 0], [30, 30], [60, 60]]), 'M0,0C10,10 20,20 30,30C40,40 50,50 60,60');
  assert.equal(smooth([[0, 0], [30, 0], [60, 30]]), 'M0,0C10,0 20,0 30,0C40,0 50,15 60,30');
  assert.equal(smooth([[0, 0], [30, 90], [90, 120], null, [100, 1], [110, 2]]), 'M0,0C10,40 20,80 30,90C50,110 70,115 90,120M100,1L110,2');
});
