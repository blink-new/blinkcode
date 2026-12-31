// benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { arc, bar, slices } from '/app/charts/shapes.js';

test('shapes', async () => {
  assert.equal(bar(0, 0, 10, 10, 2), 'M0,10V2Q0,0 2,0H8Q10,0 10,2V10Z');
  assert.equal(bar(5, 20, 4, 100, 9), 'M5,120V22Q5,20 7,20H7Q9,20 9,22V120Z');
  assert.equal(bar(0, 50, 10, -20, 3), 'M0,50V67Q0,70 3,70H7Q10,70 10,67V50Z');
  assert.equal(bar(0, 50, 10, -20), 'M0,50V70H10V50Z');
  assert.equal(bar(0, 0, 10, 1, 5), 'M0,1V1Q0,0 1,0H9Q10,0 10,1V1Z');
  assert.deepEqual([bar(0, 0, 0, 5), bar(0, 0, 5, 0, 2)], ['', '']);
  assert.equal(arc(50, 50, 40, 0, 0, 90), 'M50,10A40,40 0 0 1 90,50L50,50Z');
  assert.equal(arc(50, 50, 40, 20, 0, 270), 'M50,10A40,40 0 1 1 10,50L30,50A20,20 0 1 0 50,30Z');
  assert.equal(arc(0, 0, 10, 0, 0, 360), 'M0,-10A10,10 0 0 1 0,10A10,10 0 0 1 0,-10Z');
  assert.equal(arc(0, 0, 10, 5, 90, 450), 'M10,0A10,10 0 0 1 -10,0A10,10 0 0 1 10,0ZM5,0A5,5 0 0 0 -5,0A5,5 0 0 0 5,0Z');
  assert.equal(arc(0, 0, 10, 5, 90, 90), '');
  assert.equal(arc(0, 0, 10, 0, 0, 180).includes(' 0 0 1 '), true);
  assert.deepEqual(slices([1, 2, 1]), [{ from: 0, to: 90 }, { from: 90, to: 270 }, { from: 270, to: 360 }]);
  assert.deepEqual(slices([3, -5, 1, 0, NaN], 10), [{ from: 5, to: 265 }, { from: 270, to: 270 }, { from: 275, to: 355 }, { from: 360, to: 360 }, { from: 360, to: 360 }]);
  assert.deepEqual(slices([1, 359], 4)[0], { from: 0.5, to: 0.5 });
  assert.deepEqual([slices([0, 0]), slices([])], [[{ from: 0, to: 0 }, { from: 0, to: 0 }], []]);
});
