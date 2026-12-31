import assert from 'node:assert/strict';
import { test } from 'node:test';

import { History } from '../board/history.js';

test('history', async () => {
  const history = new History('a');
  history.push('b');
  assert.equal(history.undo(), 'a');
  assert.equal(history.redo(), 'b');
});
