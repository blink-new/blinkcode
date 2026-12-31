// benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { Groups } from '/app/structures/groups.js';

test('groups', async () => {
  const groups = new Groups([1, 2, 3, 4, 2]);
  assert.deepEqual([groups.count, groups.join(4, 2), groups.join(2, 4), groups.join(9, 1), groups.count], [4, true, false, true, 3]);
  assert.deepEqual([groups.all(), groups.group(4), groups.group(77), groups.size(77), groups.same(77, 77), groups.same(3, 3), groups.same(1, 2)], [[[1, 9], [2, 4], [3]], [2, 4], [], 0, false, true, false]);
  groups.join(1, 2);
  assert.deepEqual([groups.size(9), groups.count, groups.undo(), groups.size(9), groups.size(4), groups.undo(), groups.count, groups.all()], [4, 2, [1, 2], 2, 2, [9, 1], 4, [[1], [2, 4], [3], [9]]]);
  assert.deepEqual([groups.undo(), groups.undo(), groups.count], [[4, 2], null, 5]);
  const odd = new Groups();
  const thing = {};
  odd.join(thing, NaN);
  odd.join(undefined, null);
  assert.deepEqual([odd.same(NaN, thing), odd.same(undefined, null), odd.same(NaN, null), odd.same({}, thing), odd.count], [true, true, false, false, 2]);
  assert.equal(odd.same('constructor', 'constructor'), false);
  const large = new Groups();
  const begin = performance.now();
  for (let n = 1; n <= 500000; n += 1) large.join(n, n - 1);
  for (let n = 1; n <= 500000; n += 1) large.same(n, 0);
  assert.ok(performance.now() - begin < 5000);
  assert.equal(large.size(5), 500001);
  while (large.undo());
  assert.equal(large.count, 500001);
});
