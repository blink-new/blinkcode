import assert from 'node:assert/strict';
import { test } from 'node:test';

import { limit, mapLimit } from '../waiting/limits.js';

test('limits', async () => {
  const run = limit(1);
  assert.deepEqual(await Promise.all([run(async () => 1), run(() => 2)]), [1, 2]);
  assert.deepEqual(await mapLimit([1, 2], 2, async (n) => n * 2), [2, 4]);
});
