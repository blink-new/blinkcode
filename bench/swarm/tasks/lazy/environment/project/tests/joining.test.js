import assert from 'node:assert/strict';
import { test } from 'node:test';

import { interleave, merge, product, zip, zipLongest } from '../lazy/joining.js';

test('joining', async () => {
  assert.deepEqual([...zip([1, 2], 'ab')], [[1, 'a'], [2, 'b']]);
  assert.deepEqual([...merge((a, b) => a - b, [1, 4], [2, 3])], [1, 2, 3, 4]);
});
