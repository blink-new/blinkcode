import assert from 'node:assert/strict';
import { test } from 'node:test';

import { can, invite, roleOn } from '../board/rights.js';

test('rights', async () => {
  const state = { people: { ann: 'owner', bob: 'viewer' }, cards: { c1: { bob: 'editor' } }, removed: [] };
  assert.equal(can(state, 'bob', 'write', 'c1'), true);
  assert.equal(can(state, 'bob', 'write'), false);
});
