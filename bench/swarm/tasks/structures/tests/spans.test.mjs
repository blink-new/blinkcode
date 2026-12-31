// benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { Spans } from '/app/structures/spans.js';

test('spans', async () => {
  const spans = new Spans();
  spans.set(0, 10, 'a').set(4, 6, 'b').set(4, 6, 'a');
  assert.deepEqual([...spans], [[0, 10, 'a']]);
  spans.set(10, 12, 'a').set(20, 30, 'c').set(-5, 0, 'z');
  assert.deepEqual([...spans], [[-5, 0, 'z'], [0, 12, 'a'], [20, 30, 'c']]);
  assert.deepEqual([-6, -5, 0, 11.9, 12, 19, 20, 29, 30].map((point) => spans.get(point)), [undefined, 'z', 'a', 'a', undefined, undefined, 'c', 'c', undefined]);
  assert.deepEqual([spans.between(5, 25), spans.between(12, 20), spans.gaps(-10, 40), spans.gaps(0, 5), spans.gaps(13, 15)], [[[5, 12, 'a'], [20, 25, 'c']], [], [[-10, -5], [12, 20], [30, 40]], [], [[13, 15]]]);
  spans.delete(-1, 22);
  assert.deepEqual([...spans], [[-5, -1, 'z'], [22, 30, 'c']]);
  spans.delete(24, 26);
  spans.delete(100, 200);
  assert.deepEqual([...spans], [[-5, -1, 'z'], [22, 24, 'c'], [26, 30, 'c']]);
  spans.set(24, 26, 'c');
  assert.deepEqual([...spans].at(-1), [22, 30, 'c']);
  spans.set(-Infinity, Infinity, NaN).set(0, 1, NaN);
  assert.deepEqual([...spans], [[-Infinity, Infinity, NaN]]);
  for (const bad of [[1, 1], [2, 1], [NaN, 1]]) for (const name of ['set', 'delete', 'between']) assert.throws(() => spans[name](...bad), RangeError);
  const [piece] = spans;
  piece[2] = 'changed';
  assert.equal(Number.isNaN(spans.get(0)), true);
  let seed = 3;
  const random = (most) => (seed = (seed * 48271) % 2147483647) % most;
  const [tested, plain] = [new Spans(), new Array(60).fill(undefined)];
  for (let round = 0; round < 3000; round += 1) {
    const start = random(59);
    const end = start + 1 + random(60 - start);
    const value = random(4) || undefined;
    if (value) tested.set(start, end, value);
    else tested.delete(start, end);
    plain.fill(value, start, end);
    assert.deepEqual(plain.map((_, at) => tested.get(at)), plain);
    const pieces = [...tested];
    assert.ok(pieces.every((one, at) => !at || pieces[at - 1][1] < one[0] || (pieces[at - 1][1] === one[0] && pieces[at - 1][2] !== one[2])));
  }
});
