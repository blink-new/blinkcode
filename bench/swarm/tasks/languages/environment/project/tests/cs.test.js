import assert from 'node:assert/strict';
import { test } from 'node:test';

import { countItems, formatDate, formatNumber, formatTime, joinList, plural, quoted, relative, weekday } from '../locales/cs.js';

test('cs', async () => {
  assert.equal(formatNumber(1.5, 1), "1,5");
  assert.equal(weekday(new Date('2024-05-01T00:00:00Z')), "středa");
  assert.equal(joinList(['a', 'b']), "a a b");
});
