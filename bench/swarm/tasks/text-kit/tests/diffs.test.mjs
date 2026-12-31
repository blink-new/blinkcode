// benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { diffLines, patch, unified } from '/app/textkit/diffs.js';

test('diffs', async () => {
  const kinds = (a, b) => diffLines(a, b).map((line) => ({ same: ' ', gone: '-', new: '+' })[line.kind] + line.text).join('|');
  assert.equal(kinds('a\nb\nc', 'x\nb\ny\nc'), '-a|+x| b|+y| c');
  assert.equal(kinds('a\nb', 'c\nd'), '-a|-b|+c|+d');
  assert.equal(kinds('', 'a'), '+a');
  assert.equal(kinds('a\n', 'a'), ' a');
  assert.equal(kinds('', ''), '');
  assert.equal(diffLines('a\nb\nc\na\nb\nb\na', 'c\nb\na\nb\na\nc').filter((line) => line.kind === 'same').length, 4);
  assert.equal(unified('a\nb\n', 'a\nb\n'), '');
  const old = Array.from({ length: 20 }, (_, at) => `l${at + 1}`);
  const now = old.with(1, 'two').toSpliced(14, 1);
  assert.equal(unified(old.join('\n'), now.join('\n')), ['@@ -1,5 +1,5 @@', ' l1', '-l2', '+two', ' l3', ' l4', ' l5', '@@ -12,7 +12,6 @@', ' l12', ' l13', ' l14', '-l15', ' l16', ' l17', ' l18'].join('\n'));
  assert.equal(unified('a', 'b'), '@@ -1 +1 @@\n-a\n+b');
  assert.equal(unified('', 'a\nb'), '@@ -0,0 +1,2 @@\n+a\n+b');
  assert.equal(unified('a\nb\nc', 'a\nb\nx\nc', 0), '@@ -2,0 +3 @@\n+x');
  assert.equal(unified('a\nb\nc\nd\ne', 'A\nb\nc\nd\nE', 1), '@@ -1,2 +1,2 @@\n-a\n+A\n b\n@@ -4,2 +4,2 @@\n d\n-e\n+E');
  assert.equal(unified('a\nb\nc\nd', 'A\nb\nc\nD', 1).split('@@ -').length, 2);
  for (const [a, b] of [['', 'x\n'], ['x\n', ''], ['a\nb\nc\n', 'c\nb\na\n'], [`${old.join('\n')}\n`, `${now.join('\n')}\n`], ['a\nb', 'b\nc'], ['--a\n+b\n', '+b\n@@ x\n']]) {
    for (const around of [0, 1, 3]) assert.equal(patch(a, unified(a, b, around)), b, `${a} to ${b}`);
  }
  assert.equal(patch('same', ''), 'same');
  assert.throws(() => patch('a\nX\n', unified('a\nb\n', 'a\nc\n')), Error);
  assert.throws(() => patch('a', '@@ -9 +9 @@\n-a'), Error);
});
