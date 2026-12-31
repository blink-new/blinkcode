import assert from 'node:assert/strict';
import { test } from 'node:test';

import { peekable, replay, tee } from '../lazy/sharing.js';

test('sharing', async () => {
  const [a, b] = tee([1, 2]);
  assert.deepEqual([[...a], [...b]], [[1, 2], [1, 2]]);
});
