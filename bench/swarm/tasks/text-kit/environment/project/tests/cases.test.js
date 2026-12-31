import assert from 'node:assert/strict';
import { test } from 'node:test';

import { camel, constant, kebab, pascal, snake, title, words } from '../textkit/cases.js';

test('cases', async () => {
  assert.deepEqual(words('someName here'), ['some', 'Name', 'here']);
  assert.equal(snake('someName'), 'some_name');
  assert.equal(title('the lord of the rings'), 'The Lord of the Rings');
});
