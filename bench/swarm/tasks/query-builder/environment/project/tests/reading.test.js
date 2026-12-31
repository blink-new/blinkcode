import assert from 'node:assert/strict';
import { test } from 'node:test';

import { minify, placeholders, split } from '../sql/reading.js';

test('reading', async () => {
  assert.deepEqual(split("select 1; select ';';"), ['select 1', "select ';'"]);
  assert.equal(placeholders('a = ? and b = ?'), 'a = $1 and b = $2');
});
