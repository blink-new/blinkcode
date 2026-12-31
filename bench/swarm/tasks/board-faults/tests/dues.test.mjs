// benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { read, status } from '/app/board/dues.js';

test('dues', async () => {
  const now = new Date('2024-05-03T10:00:00Z');
  assert.deepEqual(['2024-05-02', '2024-05-03', '2024-05-04', '2024-05-06', '2024-05-07', '', null].map((due) => status(due, now)), ['late', 'today', 'soon', 'soon', 'later', 'none', 'none']);
  assert.equal(status('2024-05-03', new Date('2024-05-03T23:59:59Z')), 'today');
  assert.equal(status('2024-05-03', new Date('2024-05-03T00:00:00Z')), 'today');
  const wanted = {
    ' Today ': '2024-05-03', 'in 3 days': '2024-05-06', 'in 1 day': '2024-05-04', 'in 2 weeks': '2024-05-17', friday: '2024-05-10', 'next friday': '2024-05-10', 'Next Thursday': '2024-05-09', saturday: '2024-05-04', '2024-02-29': '2024-02-29', '2023-02-29': null,
    '5/3': '2024-05-03', '5/2': '2025-05-02', '5/4': '2024-05-04', '2/29': '2028-02-29', '2/30': null, '13/1': null, '5/1/2025': '2025-05-01', '0/5': null, yesterday: null, 'in x days': null, '': null, 'next': null, 'next 5/1': null, '2024-5-1': null,
  };
  for (const [words, day] of Object.entries(wanted)) assert.equal(read(words, now), day, words);
  assert.equal(read('tomorrow', new Date('2024-12-31T23:59:00Z')), '2025-01-01');
});
