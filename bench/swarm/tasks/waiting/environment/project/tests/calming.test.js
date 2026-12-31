import assert from 'node:assert/strict';
import { test } from 'node:test';

import { debounce, throttle } from '../waiting/calming.js';

test('calming', async () => {
  const seen = [];
  const calm = debounce((n) => seen.push(n), 5);
  calm(1);
  calm(2);
  assert.deepEqual([seen, calm.pending], [[], true]);
  calm.flush();
  assert.deepEqual(seen, [2]);
});
