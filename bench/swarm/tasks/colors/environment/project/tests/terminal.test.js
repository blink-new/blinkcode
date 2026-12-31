import assert from 'node:assert/strict';
import { test } from 'node:test';

import { from256, paint, strip, to256, width } from '../colors/terminal.js';

test('terminal', async () => {
  assert.equal(to256([255, 0, 0]), 196);
  assert.equal(strip(paint('hi', { bold: true })), 'hi');
});
