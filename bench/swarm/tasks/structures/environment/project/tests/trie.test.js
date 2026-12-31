import assert from 'node:assert/strict';
import { test } from 'node:test';

import { Trie } from '../structures/trie.js';

test('trie', async () => {
  const trie = new Trie();
  trie.set('car', 1).set('cart', 2);
  assert.deepEqual(trie.startingWith('ca'), [['car', 1], ['cart', 2]]);
});
