import assert from 'node:assert/strict';
import { test } from 'node:test';

import { cycle, iterate, permutations, range, subsets } from '../lazy/making.js';

test('making', async () => {
  assert.deepEqual([...range(3)], [0, 1, 2]);
  assert.deepEqual([...permutations('ab')], [['a', 'b'], ['b', 'a']]);
});
