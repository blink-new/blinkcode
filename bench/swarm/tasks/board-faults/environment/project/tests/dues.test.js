import assert from 'node:assert/strict';
import { test } from 'node:test';

import { read, status } from '../board/dues.js';

test('dues', async () => {
  const now = new Date('2024-05-03T10:00:00Z');
  assert.equal(read('tomorrow', now), '2024-05-04');
  assert.equal(status('2024-05-01', now), 'late');
});
