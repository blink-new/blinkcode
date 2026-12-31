// benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { Heap } from '/app/structures/heap.js';

test('heap', async () => {
  const by = (a, b) => a.n - b.n;
  const make = (n, x) => ({ n, x });
  const items = [make(2, 'a'), make(1, 'b'), make(2, 'c'), make(1, 'd'), make(0, 'e')];
  const heap = new Heap(by, items);
  heap.push(make(1, 'f'));
  assert.equal([...heap].map((item) => item.x).join(''), 'ebdfac');
  assert.equal(heap.size, 6);
  assert.equal(heap.remove(items[1]), true);
  assert.equal(heap.remove(items[1]), false);
  items[0].n = -1;
  heap.update(items[0]);
  items[4].n = 1;
  heap.update(items[4]);
  assert.deepEqual(Array.from({ length: 6 }, () => heap.pop()?.x), ['a', 'd', 'e', 'f', 'c', undefined]);
  assert.deepEqual([heap.size, heap.peek(), [...heap]], [0, undefined, []]);
  heap.update(items[0]);
  const plain = new Heap((a, b) => a - b, [5, 5, 3, NaN].slice(0, 3));
  assert.equal(plain.remove(5) && plain.remove(5) && !plain.remove(5), true);
  assert.deepEqual([...plain], [3]);
  let seed = 7;
  const random = () => (seed = (seed * 48271) % 2147483647);
  const numbers = Array.from({ length: 5000 }, () => random() % 1000);
  const large = new Heap((a, b) => a - b);
  for (const n of numbers) large.push(n);
  for (const n of numbers.slice(0, 1000)) assert.equal(large.remove(n), true);
  const wanted = numbers.slice(1000).sort((a, b) => a - b);
  assert.deepEqual(Array.from({ length: 4000 }, () => large.pop()), wanted);
  let compared = 0;
  new Heap((a, b) => { compared += 1; return a - b; }, Array.from({ length: 4096 }, (_, at) => -at));
  assert.ok(compared < 4096 * 3, `${compared} comparisons`);
});
