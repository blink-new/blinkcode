// benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { format, render, thread } from '/app/board/comments.js';

test('comments', async () => {
  const make = (id, parent, at, text = `t${id}`) => ({ id, parent, at, text });
  const given = [make(4, 3, 1), make(3, 2, 9), make(2, 1, 5), make(1, null, 7), make(5, 1, 5), make(6, 99, 0), make(7, 1, 4)];
  const copy = structuredClone(given);
  assert.equal(render(thread(given)), '<ul><li>t6</li><li>t1<ul><li>t7</li><li>t2<ul><li>t3<ul><li>t4</li></ul></li></ul></li><li>t5</li></ul></li></ul>');
  assert.deepEqual(given, copy);
  assert.equal(render(thread([make(1, 3, 1), make(2, 1, 1), make(3, 2, 1), make(4, 3, 1)])), '<ul><li>t1<ul><li>t2<ul><li>t3<ul><li>t4</li></ul></li></ul></li></ul></li></ul>');
  assert.equal(render(thread([make(1, 1, 1)])), '<ul><li>t1</li></ul>');
  assert.equal(render([]), '');
  assert.equal(format(`<b>"Hi" & 'bye'</b>`), '&lt;b&gt;&quot;Hi&quot; &amp; &#39;bye&#39;&lt;/b&gt;');
  assert.equal(format('@ann_1, mail x@y.z (@bob)\r\nok\n@'), '<b>@ann_1</b>, mail x@y.z (<b>@bob</b>)<br>ok<br>@');
});
