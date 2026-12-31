import assert from 'node:assert/strict';
import { test } from 'node:test';

import { Bits } from '../structures/bits.js';

test('bits', async () => {
  const bits = new Bits(40);
  bits.add(3).add(35);
  assert.deepEqual([[...bits], bits.count, bits.has(4)], [[3, 35], 2, false]);
});
