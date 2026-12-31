// benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { chunk, drop, dropWhile, slide, take, takeWhile } from '/app/lazy/cutting.js';

test('cutting', async () => {
  const seen = { read: 0, closed: 0 };
  function* source() {
    try {
      for (let n = 1; ; n += 1) {
        seen.read = n;
        yield n;
      }
    } finally {
      seen.closed += 1;
    }
  }
  assert.deepEqual([...take(source(), 3)], [1, 2, 3]);
  assert.deepEqual(seen, { read: 3, closed: 1 });
  seen.read = 0;
  assert.deepEqual([...take(source(), 0)], []);
  assert.equal(seen.read, 0);
  assert.deepEqual([...take(drop(source(), 3), 2)], [4, 5]);
  assert.deepEqual([...drop('ab', 5)], []);
  assert.deepEqual([...drop('ab', 0)], ['a', 'b']);
  seen.closed = 0;
  assert.deepEqual([...takeWhile(source(), (n, at) => n < 9 && at < 4)], [1, 2, 3, 4]);
  assert.equal(seen.closed, 1);
  assert.deepEqual([...dropWhile([1, 5, 1, 7], (n, at) => n < 5 || at > 1)], [5, 1, 7]);
  assert.deepEqual([...dropWhile([], () => true)], []);
  assert.deepEqual([...chunk('abcd', 2)], [['a', 'b'], ['c', 'd']]);
  assert.deepEqual([...take(slide(source(), 3), 2)], [[1, 2, 3], [2, 3, 4]]);
  assert.deepEqual([...slide([1, 2], 3)], []);
  const [first, second] = slide([1, 2, 3], 2);
  first.push(9);
  assert.deepEqual(second, [2, 3]);
  for (const make of [chunk, slide]) assert.throws(() => make([1], 0).next(), RangeError);
});
