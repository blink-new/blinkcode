import assert from 'node:assert/strict';
import { test } from 'node:test';

import { filter, parse } from '../board/filters.js';

test('filters', async () => {
  const cards = [{ title: 'Fix login', labels: ['bug'], by: 'Ann', list: 'todo' }, { title: 'Write docs', labels: [], list: 'done' }];
  assert.deepEqual(filter(cards, 'login'), [cards[0]]);
  assert.deepEqual(filter(cards, 'list:done'), [cards[1]]);
});
