// benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { where } from '/app/sql/conditions.js';

test('conditions', async () => {
  const day = new Date(0);
  const wanted = [
    [{}, '1 = 1', []], [undefined, '1 = 1', []], [{ a: null }, '"a" IS NULL', []], [{ a: { ne: null } }, '"a" IS NOT NULL', []], [{ a: { eq: null } }, '"a" IS NULL', []],
    [{ a: [1, 2] }, '"a" IN (?, ?)', [1, 2]], [{ a: [] }, '1 = 0', []], [{ a: { notIn: [] } }, '1 = 1', []], [{ a: { notIn: [3] } }, '"a" NOT IN (?)', [3]],
    [{ 't.a': { gte: 1, lt: 5 }, b: true }, '"t"."a" >= ? AND "t"."a" < ? AND "b" = ?', [1, 5, true]], [{ a: { between: [1, 2] } }, '"a" BETWEEN ? AND ?', [1, 2]], [{ a: day }, '"a" = ?', [day]], [{ a: { like: '%x' } }, '"a" LIKE ?', ['%x']],
    [{ or: [{ a: 1 }, { b: 2, c: 3 }] }, '"a" = ? OR ("b" = ? AND "c" = ?)', [1, 2, 3]], [{ x: 0, or: [{ a: 1 }, { b: 2 }] }, '"x" = ? AND ("a" = ? OR "b" = ?)', [0, 1, 2]],
    [{ or: [] }, '1 = 0', []], [{ and: [] }, '1 = 1', []], [{ or: [{ a: 1, b: 2 }] }, '"a" = ? AND "b" = ?', [1, 2]], [{ not: { a: 1 } }, 'NOT ("a" = ?)', [1]], [{ not: { or: [{ a: 1 }, { a: 2 }] }, b: 3 }, 'NOT ("a" = ? OR "a" = ?) AND "b" = ?', [1, 2, 3]],
    [{ and: [{ or: [{ a: 1 }, { b: 2 }] }, { c: 3 }] }, '("a" = ? OR "b" = ?) AND "c" = ?', [1, 2, 3]], [{ 'we"ird; DROP': "'; --" }, '"we""ird; DROP" = ?', ["'; --"]],
  ];
  for (const [condition, text, values] of wanted) assert.deepEqual(where(condition), { text, values });
  for (const bad of [{ a: undefined }, { a: { foo: 1 } }, { a: { constructor: 1 } }, { '': 1 }, { 'a.': 1 }, { a: { gt: undefined } }]) assert.throws(() => where(bad), Error);
});
