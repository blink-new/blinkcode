import assert from 'node:assert/strict';
import { test } from 'node:test';

import { createTable, diffTables } from '../sql/tables.js';

test('tables', async () => {
  assert.equal(createTable('t', { id: 'id', name: 'text!' }), 'CREATE TABLE "t" ("id" INTEGER PRIMARY KEY, "name" TEXT NOT NULL)');
});
