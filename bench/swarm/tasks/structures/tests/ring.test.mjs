// benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { Ring } from '/app/structures/ring.js';

test('ring', async () => {
  const ring = new Ring(3);
  assert.deepEqual([ring.push('a', 'b'), ring.isFull, ring.push('c', 'd', 'e'), ring.isFull, [...ring]], [[], false, ['a', 'b'], true, ['c', 'd', 'e']]);
  assert.deepEqual([ring.at(0), ring.at(2), ring.at(3), ring.at(-1), ring.at(-3), ring.at(-4)], ['c', 'e', undefined, 'e', 'c', undefined]);
  assert.deepEqual([ring.unshift('x'), ring.pop(), ring.unshift('x'), ring.toArray(), ring.shift(), ring.shift(), ring.shift(), ring.shift(), ring.pop(), ring.length], [false, 'e', true, ['x', 'c', 'd'], 'x', 'c', 'd', undefined, undefined, 0]);
  ring.push(undefined, 1);
  assert.deepEqual([ring.length, ring.toArray()], [2, [undefined, 1]]);
  ring.push(2, 3);
  assert.deepEqual([ring.resize(2), ring.toArray(), ring.resize(5), ring.push(4, 5, 6), ring.push(7), ring.toArray()], [[1], [2, 3], [], [], [2], [3, 4, 5, 6, 7]]);
  ring.clear();
  assert.deepEqual([ring.length, ring.at(0), ring.push(9), ring.toArray()], [0, undefined, [], [9]]);
  for (const bad of [0, -1, 1.5, NaN, '3', undefined]) {
    assert.throws(() => new Ring(bad), RangeError);
    assert.throws(() => ring.resize(bad), RangeError);
  }
  assert.deepEqual(ring.toArray(), [9]);
  const large = new Ring(100000);
  const begin = performance.now();
  for (let n = 0; n < 400000; n += 1) large.push(n);
  for (let n = 0; n < 50000; n += 1) { large.shift(); large.pop(); large.at(5); }
  assert.ok(performance.now() - begin < 2000);
  assert.equal(large.length, 0);
});
