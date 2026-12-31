import assert from 'node:assert/strict';
import { test } from 'node:test';

import { every, fit, short, spread, widthOf } from '../charts/labels.js';

test('labels', async () => {
  assert.deepEqual([short(1200), short(3e6), short(0.5)], ['1.2k', '3M', '0.5']);
  assert.equal(fit('abc', 100), 'abc');
});
