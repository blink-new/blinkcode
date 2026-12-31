import assert from 'node:assert/strict';
import { test } from 'node:test';

import { chart } from '../charts/chart.js';

test('chart', async () => {
  const text = chart([{ n: 'a', v: 1 }], { kind: 'bar', x: 'n', y: 'v' });
  assert.equal(text.startsWith('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 600 300" width="600" height="300" role="img">'), true);
  assert.equal(text.endsWith('</svg>'), true);
});
