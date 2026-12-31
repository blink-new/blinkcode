import assert from 'node:assert/strict';
import { test } from 'node:test';

import { Heap } from '../structures/heap.js';

test('heap', async () => {
  const heap = new Heap((a, b) => a - b, [3, 1, 2]);
  assert.deepEqual([heap.pop(), heap.peek(), heap.size], [1, 2, 2]);
});
