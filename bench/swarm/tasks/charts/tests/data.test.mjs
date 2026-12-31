// benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { extent, group, largest, series, stack } from '/app/charts/data.js';

test('data', async () => {
  const rows = [{ t: 1, a: 5, b: -1 }, { t: 2, a: '7', b: 4 }, { t: 3, a: NaN, b: 0 }, { t: 4, a: 1, b: null }];
  const list = series(rows, 't', ['b', 'a']);
  assert.deepEqual(list, [{ name: 'b', points: [[1, -1], [2, 4], [3, 0], null] }, { name: 'a', points: [[1, 5], null, null, [4, 1]] }]);
  assert.deepEqual([extent(list), extent([]), extent([{ name: 'x', points: [null] }])], [[-1, 5], null, null]);
  assert.deepEqual(stack(list), [{ name: 'b', points: [[1, 0, -1], [2, 0, 4], [3, 0, 0], [4, 0, 0]] }, { name: 'a', points: [[1, 0, 5], [2, 4, 4], [3, 0, 0], [4, 0, 1]] }]);
  const three = stack([1, 2, -3].map((value, at) => ({ name: String(at), points: [['x', value]] })).concat({ name: 'last', points: [['x', -1]] }));
  assert.deepEqual(three.map((one) => one.points[0]), [['x', 0, 1], ['x', 1, 3], ['x', 0, -3], ['x', -3, -4]]);
  assert.deepEqual(stack([]), []);
  const sales = [{ k: 'b', v: 2 }, { k: 'a', v: 5 }, { k: 'b', v: 4 }, { k: 'c', v: 'x' }, { k: 'b' }];
  assert.deepEqual(['sum', 'mean', 'count', 'min', 'max'].map((how) => group(sales, 'k', 'v', how)), [[['b', 6], ['a', 5], ['c', 0]], [['b', 3], ['a', 5], ['c', null]], [['b', 2], ['a', 1], ['c', 0]], [['b', 2], ['a', 5], ['c', null]], [['b', 4], ['a', 5], ['c', null]]]);
  for (const bad of ['median', 'constructor']) assert.throws(() => group(sales, 'k', 'v', bad), Error);
  const pairs = [['a', 1], ['b', 9], ['c', 3], ['d', 3], ['e', 8]];
  assert.deepEqual([largest(pairs, 3), largest(pairs, 4, 'Rest'), largest(pairs, 5), largest(pairs, 1)], [[['b', 9], ['e', 8], ['Other', 7]], [['b', 9], ['c', 3], ['e', 8], ['Rest', 4]], pairs, [['Other', 24]]]);
});
