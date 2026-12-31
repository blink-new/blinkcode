import assert from 'node:assert/strict';
import { test } from 'node:test';

import { Spans } from '../structures/spans.js';

test('spans', async () => {
  const spans = new Spans();
  spans.set(0, 10, 'a').set(4, 6, 'b');
  assert.deepEqual([...spans], [[0, 4, 'a'], [4, 6, 'b'], [6, 10, 'a']]);
});
