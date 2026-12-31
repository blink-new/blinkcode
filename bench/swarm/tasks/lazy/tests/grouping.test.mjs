// benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { countBy, groupRuns, indexBy, partition, top, unique } from '/app/lazy/grouping.js';

test('grouping', async () => {
  assert.deepEqual([...groupRuns([1, 3, 2, 4, 5], (n) => n % 2)], [[1, [1, 3]], [0, [2, 4]], [1, [5]]]);
  assert.deepEqual([...groupRuns([NaN, NaN, undefined])], [[NaN, [NaN, NaN]], [undefined, [undefined]]]);
  assert.deepEqual([...groupRuns([])], []);
  function* endless() {
    for (let n = 0; ; n += 1) yield n;
  }
  assert.deepEqual(groupRuns(endless(), (n) => n >> 2).next().value, [0, [0, 1, 2, 3]]);
  const some = unique(endless(), (n) => n % 3);
  assert.deepEqual([some.next().value, some.next().value, some.next().value], [0, 1, 2]);
  assert.deepEqual([...unique([1, '1', 1, NaN, NaN])], [1, '1', NaN]);
  assert.deepEqual(partition(new Set([1, 2, 3]), (n) => n > 1), [[2, 3], [1]]);
  assert.deepEqual([...countBy(['b', 'a', 'b'])], [['b', 2], ['a', 1]]);
  assert.deepEqual([...indexBy([{ id: 2, v: 1 }, { id: 1 }, { id: 2, v: 3 }], (item) => item.id)], [[2, { id: 2, v: 3 }], [1, { id: 1 }]]);
  assert.deepEqual(top([{ n: 1, x: 'a' }, { n: 2, x: 'b' }, { n: 1, x: 'c' }, { n: 2, x: 'd' }, { n: 0 }], 3, (a, b) => a.n - b.n).map((item) => item.x), ['b', 'd', 'a']);
  assert.deepEqual(top([1, 2], 0), []);
  assert.deepEqual(top(['b', 'c', 'a'], 9), ['c', 'b', 'a']);
});
