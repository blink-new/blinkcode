// benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { cycle, iterate, permutations, range, subsets } from '/app/lazy/making.js';

test('making', async () => {
  const some = range(1, 10, 4);
  assert.deepEqual([[...some], [...some], some.length, some.at(-1), some.at(1), some.at(3), some.at(-4)], [[1, 5, 9], [1, 5, 9], 3, 9, 5, undefined, undefined]);
  assert.deepEqual([[...range(5, 0, -2)], [...range(0, 5, -1)], [...range(0)], [...range(2, 2)]], [[5, 3, 1], [], [], []]);
  assert.deepEqual([...range(0, 1, 0.1)].at(-1), 0.9);
  assert.equal(range(0, 1, 0.1).length, 10);
  assert.throws(() => range(0, 5, 0), RangeError);
  const large = range(0, 2 ** 40, 2);
  assert.deepEqual([large.length, large.includes(2 ** 39), large.includes(7), large.includes(2 ** 40), large.includes(-2), large.at(-1)], [2 ** 39, true, false, false, false, 2 ** 40 - 2]);
  assert.equal(range(5, 0, -2).includes(3) && !range(5, 0, -2).includes(4), true);
  const doubled = iterate(1, (n) => n * 2);
  assert.deepEqual([doubled.next().value, doubled.next().value, doubled.next().value], [1, 2, 4]);
  let reads = 0;
  function* source() {
    reads += 1;
    yield* 'ab';
  }
  const round = cycle(source());
  assert.equal(Array.from({ length: 5 }, () => round.next().value).join(''), 'ababa');
  assert.equal(reads, 1);
  assert.deepEqual([...cycle([])], []);
  assert.deepEqual([...permutations('abc')].map((one) => one.join('')), ['abc', 'acb', 'bac', 'bca', 'cab', 'cba']);
  assert.deepEqual([...permutations([])], [[]]);
  assert.equal([...permutations([1, 1])].length, 2);
  assert.deepEqual([...subsets('abc')].map((one) => one.join('')), ['', 'a', 'b', 'c', 'ab', 'ac', 'bc', 'abc']);
  assert.deepEqual([...subsets([])], [[]]);
  assert.deepEqual(permutations(range(30)).next().value.length, 30);
});
