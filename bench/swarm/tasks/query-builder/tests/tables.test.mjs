// benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { createTable, diffTables } from '/app/sql/tables.js';

test('tables', async () => {
  assert.equal(createTable('a"b', { user: { type: 'int', required: true, unique: true, default: 0, references: 'users.id', check: 'user > 0' }, at: { type: 'time', default: 'now()' }, note: { type: 'text', default: "it's" }, on: { type: 'bool', default: true }, x: { type: 'json', default: null }, y: 'decimal?' }, { ifNotExists: true, primaryKey: ['user', 'at'] }),
    `CREATE TABLE IF NOT EXISTS "a""b" ("user" INTEGER NOT NULL UNIQUE DEFAULT 0 REFERENCES "users" ("id") CHECK (user > 0), "at" TIMESTAMP DEFAULT CURRENT_TIMESTAMP, "note" TEXT DEFAULT 'it''s', "on" BOOLEAN DEFAULT TRUE, "x" JSON DEFAULT NULL, "y" NUMERIC, PRIMARY KEY ("user", "at"))`);
  assert.equal(createTable('t', { a: { type: 'int', references: { to: 'u.id', cascade: true } } }), 'CREATE TABLE "t" ("a" INTEGER REFERENCES "u" ("id") ON DELETE CASCADE)');
  const before = { old: { id: 'id' }, same: { id: 'id', a: 'text!' }, t: { id: 'id', a: 'text', b: 'int', c: 'int' } };
  const after = { t: { id: 'id', x: { type: 'int', required: true, default: 1 }, b: { type: 'int', required: false }, y: 'text' }, fresh: { id: 'id' }, same: { id: 'id', a: { type: 'text', required: true } } };
  assert.deepEqual(diffTables(before, after), ['CREATE TABLE "fresh" ("id" INTEGER PRIMARY KEY)', 'ALTER TABLE "t" ADD COLUMN "x" INTEGER NOT NULL DEFAULT 1', 'ALTER TABLE "t" ADD COLUMN "y" TEXT', 'ALTER TABLE "t" DROP COLUMN "a"', 'ALTER TABLE "t" DROP COLUMN "c"', 'DROP TABLE "old"']);
  assert.deepEqual(diffTables(before, before), []);
  assert.throws(() => diffTables({ t: { a: 'int' } }, { t: { a: 'text' } }), /t\.a/);
  assert.throws(() => diffTables({ t: { a: 'int' } }, { t: { a: 'int', b: 'int!' } }), /t\.b/);
  for (const bad of [{}, { a: 'float' }, { a: 'constructor' }, { a: { type: 'nope' } }, { a: 'text!!' }]) assert.throws(() => createTable('t', bad), Error);
});
