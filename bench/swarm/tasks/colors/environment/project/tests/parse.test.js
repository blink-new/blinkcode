import assert from 'node:assert/strict';
import { test } from 'node:test';

import { parseColor, toHex } from '../colors/parse.js';

test('parse', async () => {
  assert.deepEqual(parseColor('#f00'), { rgb: [255, 0, 0], alpha: 1 });
  assert.equal(toHex([1, 2, 255]), '#0102ff');
});
