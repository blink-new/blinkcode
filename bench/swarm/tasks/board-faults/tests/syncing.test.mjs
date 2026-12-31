// benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { merge } from '/app/board/syncing.js';

test('syncing', async () => {
  const base = { 1: { name: 'a', list: 'x', labels: ['p'] }, 2: { name: 'b' }, 3: { name: 'c' }, 4: { name: 'd' }, 5: { name: 'e' } };
  const mine = { 1: { name: 'A', list: 'x', labels: ['p'] }, 3: { name: 'C' }, 4: { name: 'D1', note: 'm' }, 5: { name: 'e' }, 6: { name: 'new' }, 7: { a: 1, b: 1 } };
  const theirs = { 1: { name: 'a', list: 'y', labels: ['p', 'q'] }, 2: { name: 'b' }, 4: { name: 'D2' }, 5: { name: 'e' }, 7: { a: 2, b: 1, c: 3 }, 8: { name: 'their' } };
  const copies = structuredClone([base, mine, theirs]);
  const found = merge(base, mine, theirs);
  assert.deepEqual(found, {
    cards: { 1: { name: 'A', list: 'y', labels: ['p', 'q'] }, 3: { name: 'C' }, 4: { name: 'D1', note: 'm' }, 5: { name: 'e' }, 6: { name: 'new' }, 7: { a: 1, b: 1, c: 3 }, 8: { name: 'their' } },
    conflicts: ['3', '4.name', '7.a'],
  });
  assert.deepEqual([base, mine, theirs], copies);
  assert.deepEqual(merge({ 1: { a: 1, b: 2 } }, { 1: { a: 1 } }, { 1: { a: 5, b: 2 } }), { cards: { 1: { a: 5 } }, conflicts: [] });
  assert.deepEqual(merge({ 1: { a: [1] } }, { 1: { a: [2] } }, { 1: { a: [2] } }), { cards: { 1: { a: [2] } }, conflicts: [] });
  assert.deepEqual(merge({ 1: { a: 1 } }, {}, {}), { cards: {}, conflicts: [] });
  assert.deepEqual(merge({ 1: { a: 1 } }, {}, { 1: { a: 2 } }), { cards: { 1: { a: 2 } }, conflicts: ['1'] });
  assert.deepEqual(merge({ 1: { a: 1 } }, { 1: { a: 2 } }, { 1: {} }), { cards: { 1: { a: 2 } }, conflicts: ['1.a'] });
  assert.deepEqual(merge({}, {}, {}), { cards: {}, conflicts: [] });
});
