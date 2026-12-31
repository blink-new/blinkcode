// benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { filter, parse } from '/app/board/filters.js';

test('filters', async () => {
  const cards = [
    { id: 1, title: 'Fix Login page', labels: ['Bug', 'urgent'], by: 'Ann Lee', list: 'todo', due: '2024-05-01' },
    { id: 2, title: 'Login: new look', labels: ['bug'], by: 'Bob', list: 'doing', due: '2024-06-01' },
    { id: 3, title: 'Docs', labels: ['urgent'], list: 'todo' },
  ];
  const ids = (query) => filter(cards, query).map((card) => card.id).join();
  const wanted = {
    'label:bug label:urgent': '1', '-label:bug': '3', 'label:BUG': '1,2', login: '1,2', '-login': '3', 'login page': '1', '"login page"': '1', '"page login"': '', 'by:"ann lee"': '1', 'by:ann': '', '-by:bob': '1,3',
    'LIST:todo -label:bug': '3', 'before:2024-05-01': '', 'before:2024-05-02': '1', 'after:2024-05-01': '2', '-before:2024-05-02': '2,3', 'after:2024-01-01 before:2024-12-31': '1,2', '': '1,2,3', '  ': '1,2,3', 'login: look': '2', 'label:none': '', '""': '1,2,3',
  };
  for (const [query, found] of Object.entries(wanted)) assert.equal(ids(query), found, query);
});
