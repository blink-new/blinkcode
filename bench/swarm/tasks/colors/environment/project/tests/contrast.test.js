import assert from 'node:assert/strict';
import { test } from 'node:test';

import { contrast, level, luminance, over, readable, textOn } from '../colors/contrast.js';

test('contrast', async () => {
  assert.equal(contrast([0, 0, 0], [255, 255, 255]), 21);
  assert.deepEqual(textOn([255, 255, 0]), [0, 0, 0]);
});
