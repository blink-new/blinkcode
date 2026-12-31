// benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { between, spread } from '/app/board/ranks.js';

test('ranks', async () => {
  const check = (before, after) => {
    const rank = between(before, after);
    assert.ok(/^[a-z]*[b-z]$/.test(rank) && (before === null || rank > before) && (after === null || rank < after), `${rank} is not between ${before} and ${after}`);
    return rank;
  };
  assert.equal(check(null, null), 'n');
  assert.deepEqual([check('b', 'c'), check(null, 'b'), check('z', null), check(null, 'ab'), check('az', 'b'), check('ab', 'ad'), check('b', 'bb'), check('an', 'b')], ['bn', 'an', 'zn', 'aan', 'azn', 'ac', 'ban', 'at']);
  let [low, high] = [null, null];
  for (let n = 0; n < 200; n += 1) {
    if (n % 3) high = check(low, high);
    else low = check(low, high);
  }
  let last = null;
  for (let n = 0; n < 300; n += 1) last = check(last, null);
  last = null;
  for (let n = 0; n < 300; n += 1) last = check(null, last);
  assert.ok(last.length < 90, 'it grows slowly');
  for (const [before, after] of [['b', 'b'], ['c', 'b'], ['bb', 'b']]) assert.throws(() => between(before, after), Error);
  for (const count of [0, 1, 25, 26, 1000]) {
    const ranks = spread(count);
    assert.equal(ranks.length, count);
    assert.ok(ranks.every((rank, at) => /[b-z]$/.test(rank) && rank.length === ranks[0].length && (at === 0 || rank > ranks[at - 1])), String(count));
  }
  assert.deepEqual([spread(1), spread(5)], [['n'], ['d', 'i', 'n', 's', 'x']]);
});
