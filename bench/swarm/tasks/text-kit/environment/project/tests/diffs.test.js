import assert from 'node:assert/strict';
import { test } from 'node:test';

import { diffLines, patch, unified } from '../textkit/diffs.js';

test('diffs', async () => {
  assert.deepEqual(diffLines('a\nb', 'a\nc'), [{ kind: 'same', text: 'a' }, { kind: 'gone', text: 'b' }, { kind: 'new', text: 'c' }]);
  assert.equal(patch('a\nb\n', unified('a\nb\n', 'a\nc\n')), 'a\nc\n');
});
