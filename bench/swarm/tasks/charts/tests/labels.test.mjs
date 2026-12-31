// benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { every, fit, short, spread, widthOf } from '/app/charts/labels.js';

test('labels', async () => {
  const wanted = [[0, '0'], [-0.001, '0'], [999, '999'], [1000, '1k'], [1250, '1.3k'], [-1500, '-1.5k'], [12345, '12.3k'], [999949, '999.9k'], [999950, '1M'], [1e6, '1M'], [4.5e9, '4.5B'], [0.126, '0.13'], [12.5, '12.5'], [-3, '-3'], [2.5e12, '2500B']];
  for (const [value, text] of wanted) assert.equal(short(value), text, String(value));
  const near = (value, other) => assert.ok(Math.abs(value - other) < 1e-9, `${value} is not ${other}`);
  near(widthOf('ab', 10), 11.2);
  near(widthOf('Wm.', 10), 21);
  near(widthOf('ÄB i', 10), 20);
  near(widthOf(''), 0);
  assert.deepEqual([fit('abcdef', 28.1, 10), fit('abcdef', 33.6, 10), fit('abcdef', 5.7, 10), fit('abcdef', 5, 10), fit('ab cdef', 22, 10), fit('', 0)], ['abcd…', 'abcdef', '…', '', 'ab…', '']);
  assert.deepEqual([every(['aa', 'aaaa'], 100), every(['aaaaaaaaaa'], 30, 10), every(['aaaaaaaaaa'], 60, 10), every([], 10)], [1, 2, 1, 1]);
  assert.deepEqual(spread([50, 10, 52], 10, 0, 100), [50, 10, 60]);
  assert.deepEqual(spread([98, 97, 5], 10, 0, 100), [95, 85, 5]);
  assert.deepEqual(spread([0, 1, 2], 10, 0, 100), [5, 15, 25]);
  assert.deepEqual(spread([3, 2, 1], 10, 0, 20), [15, 10, 5]);
  assert.deepEqual(spread([], 10, 0, 100), []);
  assert.deepEqual(spread([50, 50], 10, 0, 100), [50, 60]);
});
