// benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { interleave, merge, product, zip, zipLongest } from '/app/lazy/joining.js';

test('joining', async () => {
  const closed = [];
  function* count(name, from = 0, end = Infinity) {
    try {
      for (let n = from; n < end; n += 1) yield n;
    } finally {
      closed.push(name);
    }
  }
  assert.deepEqual([...zip(count('a'), [5, 6], count('b'))], [[0, 5, 0], [1, 6, 1]]);
  assert.deepEqual(closed.sort(), ['a', 'b']);
  assert.deepEqual([...zip()], []);
  assert.deepEqual([...zipLongest('-', 'ab', [], [1])], [['a', '-', 1], ['b', '-', '-']]);
  assert.deepEqual([...zipLongest(0)], []);
  assert.deepEqual([...interleave('abc', [], [1], 'xy')], ['a', 1, 'x', 'b', 'y', 'c']);
  closed.length = 0;
  for (const item of interleave(count('c'), count('d'))) if (item > 1) break;
  assert.deepEqual(closed.sort(), ['c', 'd']);
  assert.deepEqual([...product([1, 2], 'ab', [true])], [[1, 'a', true], [1, 'b', true], [2, 'a', true], [2, 'b', true]]);
  assert.deepEqual([...product()], [[]]);
  assert.deepEqual([...product([1], [])], []);
  assert.deepEqual([...product(new Set([1, 2]).values(), [3, 4].values())], [[1, 3], [1, 4], [2, 3], [2, 4]]);
  assert.deepEqual(product(count('e'), [1]).next().value, [0, 1]);
  const by = (a, b) => a.n - b.n;
  assert.deepEqual([...merge(by, [{ n: 1, x: 'a' }, { n: 2, x: 'a' }], [{ n: 1, x: 'b' }], [{ n: 0, x: 'c' }, { n: 2, x: 'c' }])].map((item) => item.n + item.x), ['0c', '1a', '1b', '2a', '2c']);
  closed.length = 0;
  for (const item of merge((a, b) => a - b, count('f'), count('g', 5, 6))) if (item > 6) break;
  assert.deepEqual(closed.sort(), ['f', 'g']);
  assert.deepEqual([...merge((a, b) => a - b)], []);
});
