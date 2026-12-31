import assert from 'node:assert/strict';
import { test } from 'node:test';

import { hslToRgb, hsvToRgb, labToRgb, rgbToCmyk, rgbToHsl, rgbToHsv, rgbToLab } from '../colors/spaces.js';

test('spaces', async () => {
  assert.deepEqual(rgbToHsl([255, 0, 0]), [0, 100, 50]);
  assert.deepEqual(hsvToRgb([120, 100, 100]), [0, 255, 0]);
});
