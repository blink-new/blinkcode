import assert from 'node:assert/strict';
import { test } from 'node:test';

import { countBy, groupRuns, indexBy, partition, top, unique } from '../lazy/grouping.js';

test('grouping', async () => {
  assert.deepEqual([...groupRuns('aab')], [['a', ['a', 'a']], ['b', ['b']]]);
  assert.deepEqual(top([3, 1, 2], 2), [3, 2]);
});
