import assert from 'node:assert/strict';
import { test } from 'node:test';

import { select } from '../sql/selects.js';

test('selects', async () => {
  assert.deepEqual(select('users').columns('id', 'name').where('age > ?', 5).build(), { text: 'SELECT "id", "name" FROM "users" WHERE age > ?', values: [5] });
});
