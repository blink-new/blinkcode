// benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { insert, remove, update } from '/app/sql/writes.js';

test('writes', async () => {
  assert.deepEqual(insert('s.t', [{ a: 1 }, { b: null, a: 2 }, { b: 3, a: undefined }], { returning: ['id', 'a'] }), { text: 'INSERT INTO "s"."t" ("a", "b") VALUES (?, DEFAULT), (?, ?), (DEFAULT, ?) RETURNING "id", "a"', values: [1, 2, null, 3] });
  assert.equal(insert('t', { a: 1, b: 2 }, { onConflict: { columns: ['a', 'c'], update: ['b'] }, returning: '*' }).text, 'INSERT INTO "t" ("a", "b") VALUES (?, ?) ON CONFLICT ("a", "c") DO UPDATE SET "b" = excluded."b" RETURNING *');
  assert.equal(insert('t', { a: 1 }, { onConflict: { columns: ['a'] } }).text, 'INSERT INTO "t" ("a") VALUES (?) ON CONFLICT ("a") DO NOTHING');
  assert.equal(insert('t', { a: 1 }, { onConflict: { columns: ['a'], update: [] } }).text.endsWith('DO NOTHING'), true);
  assert.deepEqual(update('t', { a: 1, b: null, c: undefined, d: { add: -5 }, e: [1] }, { id: 7, x: null }, { returning: ['a'] }), { text: 'UPDATE "t" SET "a" = ?, "b" = NULL, "d" = "d" + ?, "e" = ? WHERE "id" = ? AND "x" IS NULL RETURNING "a"', values: [1, -5, [1], 7] });
  assert.deepEqual(update('t', { a: 1 }, {}, { all: true }), { text: 'UPDATE "t" SET "a" = ?', values: [1] });
  assert.deepEqual(remove('t', undefined, { all: true }), { text: 'DELETE FROM "t"', values: [] });
  assert.equal(remove('t', { a: 0 }, { returning: '*' }).text, 'DELETE FROM "t" WHERE "a" = ? RETURNING *');
  for (const bad of [() => insert('t', []), () => insert('t', {}), () => insert('t', { a: undefined }), () => update('t', {}, { id: 1 }), () => update('t', { a: undefined }, { id: 1 }), () => update('t', { a: 1 }, {}), () => update('t', { a: 1 }), () => update('t', { a: 1 }, { id: undefined }), () => remove('t', {}), () => remove('t', { id: undefined }), () => remove('t', {}, { all: 1 }), () => remove('', { a: 1 })]) assert.throws(bad, Error);
});
