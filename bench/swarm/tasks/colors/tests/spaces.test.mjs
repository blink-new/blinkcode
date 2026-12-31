// benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { hslToRgb, hsvToRgb, labToRgb, rgbToCmyk, rgbToHsl, rgbToHsv, rgbToLab } from '/app/colors/spaces.js';

test('spaces', async () => {
  const near = (found, wanted, by = 1e-6) => found.forEach((value, at) => assert.ok(Math.abs(value - wanted[at]) <= by, `${found} is not ${wanted}`));
  near(rgbToHsl([153, 102, 51]), [30, 50, 40]);
  near(rgbToHsl([255, 0, 128]), [329.8823529, 100, 50], 1e-4);
  near(rgbToHsl([128, 128, 128]), [0, 0, 50.1960784], 1e-4);
  near(rgbToHsl([255, 255, 255]), [0, 0, 100]);
  near(rgbToHsl([0, 0, 0]), [0, 0, 0]);
  near(rgbToHsv([153, 102, 51]), [30, 66.6666667, 60], 1e-4);
  near(rgbToHsv([0, 0, 0]), [0, 0, 0]);
  near(rgbToCmyk([255, 128, 0]), [0, 49.8039216, 100, 0], 1e-4);
  near(rgbToCmyk([51, 51, 51]), [0, 0, 0, 80]);
  assert.deepEqual(rgbToCmyk([0, 0, 0]), [0, 0, 0, 100]);
  near(rgbToLab([255, 0, 0]), [53.24, 80.09, 67.2], 0.02);
  near(rgbToLab([255, 255, 255]), [100, 0, 0], 0.02);
  near(rgbToLab([0, 0, 0]), [0, 0, 0], 1e-6);
  near(rgbToLab([1, 2, 3]), [0.5098, -0.1224, -0.4706], 0.001);
  near(labToRgb([200, 0, 0]), [255, 255, 255]);
  for (const rgb of [[1, 2, 3], [250, 3, 99], [12, 200, 34], [90, 90, 91], [0, 0, 255]]) {
    near(hslToRgb(rgbToHsl(rgb)), rgb);
    near(hsvToRgb(rgbToHsv(rgb)), rgb);
    near(labToRgb(rgbToLab(rgb)), rgb, 0.01);
  }
});
