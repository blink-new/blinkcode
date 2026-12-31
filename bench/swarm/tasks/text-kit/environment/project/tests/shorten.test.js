import assert from 'node:assert/strict';
import { test } from 'node:test';

import { initials, middle, pad, truncate } from '../textkit/shorten.js';

test('shorten', async () => {
  assert.equal(truncate('hello big wide world', 15), 'hello big wide…');
  assert.equal(pad('ab', 4), 'ab  ');
});
