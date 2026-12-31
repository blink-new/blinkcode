// benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { can, invite, roleOn } from '/app/board/rights.js';

test('rights', async () => {
  const state = { people: { ann: 'owner', bob: 'viewer', dan: 'owner', eve: 'editor' }, cards: { c1: { bob: 'editor', gus: 'owner', eve: 'viewer' }, c2: {} }, removed: ['dan'] };
  const copy = structuredClone(state);
  const all = (person, card) => ['read', 'write', 'share', 'delete', 'name'].filter((action) => can(state, person, action, card)).join();
  assert.deepEqual([all('ann'), all('ann', 'c2'), all('bob'), all('bob', 'c1'), all('bob', 'c2')], ['read,write,share,delete,name', 'read,write,share,delete,name', 'read,name', 'read,write,name', 'read,name']);
  assert.deepEqual([all('gus'), all('gus', 'c1'), all('gus', 'c2')], ['name', 'read,write,share,delete,name', 'name']);
  assert.deepEqual([all('dan'), all('dan', 'c1'), all('nobody'), all('constructor'), all('eve', 'c1')], ['', '', '', '', 'read,write,name']);
  assert.throws(() => can(state, 'ann', 'fly'), Error);
  assert.throws(() => can(state, 'ann', 'constructor'), Error);
  assert.throws(() => can(state, 'ann', 'read', 'c9'), Error);
  const next = invite(state, 'gus', 'hal', 'editor', 'c1');
  assert.deepEqual([can(next, 'hal', 'write', 'c1'), can(next, 'hal', 'read'), can(state, 'hal', 'write', 'c1')], [true, false, false]);
  assert.deepEqual([invite(state, 'ann', 'dan', 'viewer').removed, invite(state, 'ann', 'dan', 'viewer').people.dan], [[], 'viewer']);
  for (const bad of [['gus', 'hal', 'viewer'], ['bob', 'hal', 'viewer', 'c1'], ['dan', 'hal', 'viewer'], ['ann', 'hal', 'king'], ['ann', 'hal', 'viewer', 'c9']]) assert.throws(() => invite(state, ...bad), Error, bad.join());
  assert.deepEqual(state, copy);
});
