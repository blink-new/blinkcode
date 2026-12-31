// benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { Bits } from '/app/structures/bits.js';

test('bits', async () => {
  const bits = new Bits(70);
  bits.add(0).add(31).add(32).add(69).add(69).toggle(5).toggle(31);
  assert.deepEqual([[...bits], bits.count, bits.has(31), bits.has(70), bits.has(-1), bits.has(1.5), bits.has('0')], [[0, 5, 32, 69], 4, false, false, false, false, false]);
  assert.deepEqual([bits.next(0), bits.next(1), bits.next(33), bits.next(70), bits.next(-5), bits.next(69)], [0, 5, 69, -1, 0, 69]);
  for (const bad of [70, -1, 0.5, NaN, '3']) for (const name of ['add', 'delete', 'toggle']) assert.throws(() => bits[name](bad), RangeError);
  bits.delete(0).delete(1);
  assert.equal(bits.toHex(), '000000200000000100000020');
  assert.deepEqual([...Bits.fromHex('000000200000000100000020', 70)], [5, 32, 69]);
  for (const [text, size] of [['000000200000000100000040', 70], ['00000020', 70], ['0000002g', 32], ['', 1], ['0000002', 32]]) assert.throws(() => Bits.fromHex(text, size), Error);
  assert.equal(Bits.fromHex('', 0).count, 0);
  assert.equal(Bits.fromHex('ffffffff', 32).count, 32);
  const wide = new Bits(200).addRange(30, 131);
  assert.deepEqual([wide.count, wide.next(0), wide.has(29), wide.has(130), wide.has(131), wide.addRange(5, 5).count], [101, 30, false, true, false, 101]);
  assert.throws(() => wide.addRange(190, 201), RangeError);
  assert.equal(wide.count, 101);
  const [a, b] = [new Bits(10).add(1).add(9), new Bits(100).add(9).add(99)];
  const [both, shared, left, right] = [a.union(b), a.intersect(b), a.without(b), b.without(a)];
  assert.deepEqual([[...both], [...shared], [...left], [...right]], [[1, 9, 99], [9], [1], [99]]);
  assert.deepEqual([[...a], shared.has(9), both.add(98).count, left.equals(new Bits(500).add(1)), left.equals(a), new Bits(0).equals(new Bits(64))], [[1, 9], true, 4, true, false, true]);
  assert.throws(() => left.add(10), RangeError);
  a.clear();
  assert.deepEqual([a.count, [...a], a.next(0)], [0, [], -1]);
  for (const bad of [-1, 1.5]) assert.throws(() => new Bits(bad), RangeError);
});
