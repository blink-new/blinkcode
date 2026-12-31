// benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { contrast, level, luminance, over, readable, textOn } from '/app/colors/contrast.js';

test('contrast', async () => {
  const near = (value, wanted, by = 0.005) => assert.ok(Math.abs(value - wanted) <= by, `${value} is not ${wanted}`);
  near(luminance([255, 0, 0]), 0.2126, 1e-6);
  near(luminance([10, 10, 10]), 0.0030353, 1e-6);
  near(contrast([119, 119, 119], [255, 255, 255]), 4.478);
  near(contrast([255, 255, 255], [118, 118, 118]), 4.542);
  assert.equal(contrast([5, 5, 5], [5, 5, 5]), 1);
  const white = [255, 255, 255];
  assert.deepEqual([[0, 0, 0], [118, 118, 118], [119, 119, 119], [148, 148, 148], [150, 150, 150]].map((color) => [level(color, white), level(color, white, true)].join()), ['AAA,AAA', 'AA,AAA', 'fail,AA', 'fail,AA', 'fail,fail']);
  assert.deepEqual(textOn([0, 0, 255]), white);
  assert.deepEqual(textOn([118, 118, 118]), [0, 0, 0]);
  assert.deepEqual(textOn([117, 117, 117]), white);
  assert.deepEqual(readable([0, 0, 0], white), [0, 0, 0]);
  assert.deepEqual(readable([119, 119, 119], white), [118, 118, 118]);
  const fixed = readable([255, 200, 0], white);
  assert.ok(contrast(fixed, white) >= 4.5);
  assert.deepEqual(fixed, [145, 114, 0]);
  assert.deepEqual(readable([100, 100, 100], [128, 128, 128], 21), [0, 0, 0]);
  assert.ok(contrast(readable([0, 0, 90], [0, 0, 30], 7), [0, 0, 30]) >= 7);
  assert.deepEqual(over([255, 0, 0], 0.5, [0, 0, 255]), [128, 0, 128]);
  assert.deepEqual(over([10, 20, 30], 1, white), [10, 20, 30]);
  assert.deepEqual(over([10, 20, 30], 0, white), white);
});
