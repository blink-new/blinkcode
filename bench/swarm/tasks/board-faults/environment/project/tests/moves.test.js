import assert from 'node:assert/strict';
import { test } from 'node:test';

import { counts, find, move } from '../board/moves.js';

test('moves', async () => {
  assert.deepEqual(move({ a: ['1', '2'], b: [] }, '1', 'b', 0), { a: ['2'], b: ['1'] });
});
