// benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { History } from '/app/board/history.js';

test('history', async () => {
  const history = new History(1);
  for (const n of [2, 3, 4]) history.push(n);
  history.undo();
  history.undo();
  assert.deepEqual([history.now, history.canUndo, history.canRedo], [2, true, true]);
  history.push(2);
  assert.equal(history.canRedo, true);
  history.push(9);
  assert.deepEqual([history.canRedo, history.redo(), history.undo(), history.undo(), history.undo(), history.canUndo], [false, 9, 2, 1, 1, false]);
  assert.equal(history.redo(), 2);
  const short = new History(0, 3);
  for (let n = 1; n <= 10; n += 1) short.push(n);
  assert.deepEqual([short.undo(), short.undo(), short.undo(), short.undo(), short.canUndo], [9, 8, 7, 7, false]);
  assert.deepEqual([short.redo(), short.redo(), short.redo(), short.redo()], [8, 9, 10, 10]);
  const none = new History(NaN);
  none.push(NaN);
  assert.equal(none.canUndo, false);
});
