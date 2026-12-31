import assert from 'node:assert/strict';
import { test } from 'node:test';

import { format, render, thread } from '../board/comments.js';

test('comments', async () => {
  const tree = thread([{ id: 2, parent: 1, at: 2, text: 'b' }, { id: 1, parent: null, at: 1, text: 'a' }]);
  assert.equal(render(tree), '<ul><li>a<ul><li>b</li></ul></li></ul>');
});
