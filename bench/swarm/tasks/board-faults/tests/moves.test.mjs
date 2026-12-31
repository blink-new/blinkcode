// benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { counts, find, move } from '/app/board/moves.js';

test('moves', async () => {
  const lists = { a: ['1', '2', '3', '4'], b: ['5'], c: [] };
  const copy = structuredClone(lists);
  assert.deepEqual(move(lists, '1', 'a', 2).a, ['2', '3', '1', '4']);
  assert.deepEqual(move(lists, '4', 'a', 0).a, ['4', '1', '2', '3']);
  assert.deepEqual(move(lists, '1', 'a', 99).a, ['2', '3', '4', '1']);
  assert.deepEqual(move(lists, '2', 'a', 1).a, lists.a);
  const moved = move(lists, '2', 'b', -3);
  assert.deepEqual(moved, { a: ['1', '3', '4'], b: ['2', '5'], c: [] });
  assert.equal(moved.c, lists.c);
  assert.deepEqual(lists, copy);
  assert.notEqual(move(lists, '1', 'a', 0).a, lists.a);
  assert.throws(() => move(lists, '9', 'a', 0), Error);
  assert.throws(() => move(lists, '1', 'z', 0), Error);
  assert.throws(() => move(lists, '1', 'constructor', 0), Error);
  assert.deepEqual(lists, copy);
  assert.deepEqual(counts(moved), { a: 3, b: 2, c: 0 });
  assert.deepEqual(find(lists, '5'), { name: 'b', index: 0 });
});
