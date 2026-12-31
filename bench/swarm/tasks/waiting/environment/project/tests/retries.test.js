import assert from 'node:assert/strict';
import { test } from 'node:test';

import { deadline, retry } from '../waiting/retries.js';

test('retries', async () => {
  let count = 0;
  assert.equal(await retry(() => { count += 1; if (count < 2) throw new Error('no'); return count; }, { wait: 1 }), 2);
});
