import assert from 'node:assert/strict';
import { test } from 'node:test';

import { between, spread } from '../board/ranks.js';

test('ranks', async () => {
  const rank = between('b', 'd');
  assert.equal(rank, 'c');
  assert.equal(spread(3).length, 3);
});
