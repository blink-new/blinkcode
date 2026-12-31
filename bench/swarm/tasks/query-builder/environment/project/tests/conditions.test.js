import assert from 'node:assert/strict';
import { test } from 'node:test';

import { where } from '../sql/conditions.js';

test('conditions', async () => {
  assert.deepEqual(where({ name: 'a', age: { gt: 5 } }), { text: '"name" = ? AND "age" > ?', values: ['a', 5] });
});
