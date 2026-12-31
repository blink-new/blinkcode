// benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { from256, paint, strip, to256, width } from '/app/colors/terminal.js';

test('terminal', async () => {
  assert.deepEqual([[0, 0, 0], [255, 255, 255], [8, 8, 8], [128, 128, 128], [95, 135, 175], [47, 0, 0], [48, 0, 0], [238, 238, 238], [200, 10, 10]].map(to256), [16, 231, 232, 244, 67, 233, 233, 255, 160]);
  assert.deepEqual([from256(16), from256(67), from256(232), from256(255), from256(231)], [[0, 0, 0], [95, 135, 175], [8, 8, 8], [238, 238, 238], [255, 255, 255]]);
  for (const bad of [15, 256, 20.5]) assert.throws(() => from256(bad), RangeError);
  assert.equal(paint('x', { background: [1, 2, 3], color: [4, 5, 6], underline: true, bold: true }), '\x1b[1;4;38;2;4;5;6;48;2;1;2;3mx\x1b[0m');
  assert.equal(paint('x', { background: [255, 0, 0], color: [0, 0, 0] }, '256'), '\x1b[38;5;16;48;5;196mx\x1b[0m');
  assert.equal(paint('x', { bold: true }, 'none'), 'x');
  assert.equal(paint('x', {}), 'x');
  assert.equal(paint('x', { bold: false }), 'x');
  const inner = paint(`a${paint('b', { underline: true })}c`, { bold: true });
  assert.equal(inner, '\x1b[1ma\x1b[4mb\x1b[0m\x1b[1mc\x1b[0m');
  assert.equal(strip(inner), 'abc');
  assert.equal(width(inner), 3);
  assert.equal(strip('a\x1b[mb[1m'), 'ab[1m');
});
