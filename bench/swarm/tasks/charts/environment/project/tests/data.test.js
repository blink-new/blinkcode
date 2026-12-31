import assert from 'node:assert/strict';
import { test } from 'node:test';

import { extent, group, largest, series, stack } from '../charts/data.js';

test('data', async () => {
  assert.deepEqual(series([{ t: 1, a: 5 }, { t: 2 }], 't', ['a']), [{ name: 'a', points: [[1, 5], null] }]);
  assert.deepEqual(group([{ k: 'x', v: 1 }, { k: 'x', v: 2 }], 'k', 'v'), [['x', 3]]);
});
