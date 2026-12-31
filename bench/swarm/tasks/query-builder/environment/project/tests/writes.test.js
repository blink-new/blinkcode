import assert from 'node:assert/strict';
import { test } from 'node:test';

import { insert, remove, update } from '../sql/writes.js';

test('writes', async () => {
  assert.deepEqual(insert('t', { a: 1, b: 'x' }), { text: 'INSERT INTO "t" ("a", "b") VALUES (?, ?)', values: [1, 'x'] });
  assert.deepEqual(remove('t', { id: 5 }), { text: 'DELETE FROM "t" WHERE "id" = ?', values: [5] });
});
