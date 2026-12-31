import assert from 'node:assert/strict';
import { test } from 'node:test';

import { merge } from '../board/syncing.js';

test('syncing', async () => {
  assert.deepEqual(merge({ 1: { n: 'a' } }, { 1: { n: 'b' } }, { 1: { n: 'a' } }), { cards: { 1: { n: 'b' } }, conflicts: [] });
});
