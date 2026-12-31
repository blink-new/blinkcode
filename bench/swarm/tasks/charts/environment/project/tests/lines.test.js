import assert from 'node:assert/strict';
import { test } from 'node:test';

import { area, line, smooth } from '../charts/lines.js';

test('lines', async () => {
  assert.equal(line([[0, 0], [10, 5.5]]), 'M0,0L10,5.5');
  assert.equal(area([[0, 5], [10, 3]], 20), 'M0,5L10,3L10,20L0,20Z');
});
