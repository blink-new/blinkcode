import assert from 'node:assert/strict';
import { test } from 'node:test';

import { Groups } from '../structures/groups.js';

test('groups', async () => {
  const groups = new Groups(['a', 'b', 'c']);
  assert.equal(groups.join('a', 'b'), true);
  assert.deepEqual([groups.same('a', 'b'), groups.count, groups.size('b')], [true, 2, 2]);
});
