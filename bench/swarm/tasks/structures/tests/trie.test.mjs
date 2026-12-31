// benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { Trie } from '/app/structures/trie.js';

test('trie', async () => {
  const trie = new Trie();
  for (const [at, key] of ['tea', 'ten', 'to', 'team', 'Tom', ''].entries()) trie.set(key, at);
  assert.deepEqual([trie.size, trie.get('ten'), trie.get('te'), trie.has('te'), trie.has(''), trie.get('')], [6, 1, undefined, false, true, 5]);
  assert.deepEqual(trie.startingWith('').map(([key]) => key), ['', 'Tom', 'tea', 'team', 'ten', 'to']);
  assert.deepEqual([trie.startingWith('te', 2), trie.startingWith('x'), trie.startingWith('t', 0)], [[['tea', 0], ['team', 3]], [], []]);
  assert.deepEqual([trie.longestPrefix('teammate'), trie.longestPrefix('tennis'), trie.longestPrefix('xyz')], [['team', 3], ['ten', 1], ['', 5]]);
  trie.set('tea', 'new');
  assert.deepEqual([trie.size, trie.get('tea')], [6, 'new']);
  assert.deepEqual([trie.delete(''), trie.delete(''), trie.delete('te'), trie.delete('zzz'), trie.size, trie.longestPrefix('xyz')], [true, false, false, false, 5, null]);
  assert.deepEqual([trie.complete('t'), trie.complete('T'), trie.complete('team'), trie.complete('z')], ['t', 'Tom', 'team', null]);
  trie.delete('to');
  assert.deepEqual([trie.complete('t'), trie.delete('team'), trie.has('tea'), trie.delete('tea'), trie.complete('t')], ['te', true, true, true, 'ten']);
  trie.set('u', undefined);
  assert.deepEqual([trie.has('u'), trie.get('u'), trie.startingWith('u')], [true, undefined, [['u', undefined]]]);
  assert.equal(new Trie().complete(''), null);
  const emoji = new Trie();
  emoji.set('a😀b').set('constructor', 1);
  assert.deepEqual([emoji.get('a😀b'), emoji.delete('a😀b'), emoji.has('constructor'), emoji.has('__proto__')], [true, true, true, false]);
  const large = new Trie();
  for (let n = 0; n < 50000; n += 1) large.set(`k${n}`, n);
  large.set('rare');
  const begin = performance.now();
  for (let n = 0; n < 2000; n += 1) large.startingWith('ra');
  assert.ok(performance.now() - begin < 500);
});
