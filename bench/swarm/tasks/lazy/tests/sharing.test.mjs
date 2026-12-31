// benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { peekable, replay, tee } from '/app/lazy/sharing.js';

test('sharing', async () => {
  const seen = { read: 0, closed: 0 };
  function* source(end = Infinity) {
    try {
      for (let n = 1; n <= end; n += 1) {
        seen.read = n;
        yield n;
      }
    } finally {
      seen.closed += 1;
    }
  }
  const [a, b, c] = tee(source(), 3);
  assert.deepEqual([a.next().value, a.next().value, b.next().value, a.next().value, b.next().value, c.next().value], [1, 2, 1, 3, 2, 1]);
  assert.equal(seen.read, 3);
  a.return();
  b.return();
  b.return();
  assert.equal(seen.closed, 0);
  assert.equal(a.next().done, true);
  assert.equal(c.next().value, 2);
  c.return();
  assert.equal(seen.closed, 1);
  const [x, y] = tee(source(2));
  assert.deepEqual([[...x], [...y], x.next().done], [[1, 2], [1, 2], true]);
  const some = peekable(source(3));
  seen.read = 0;
  assert.deepEqual([some.peek(), some.peek(), seen.read], [{ value: 1, done: false }, { value: 1, done: false }, 1]);
  some.push('p');
  some.push('q');
  assert.equal(some.peek().value, 'q');
  assert.deepEqual([...some], ['q', 'p', 1, 2, 3]);
  assert.equal(some.peek().done, true);
  some.push(9);
  assert.deepEqual([...some], [9]);
  seen.read = 0;
  const again = replay(source());
  const [one, two] = [again[Symbol.iterator](), again[Symbol.iterator]()];
  assert.deepEqual([one.next().value, one.next().value, two.next().value, two.next().value, two.next().value, one.next().value], [1, 2, 1, 2, 3, 3]);
  assert.equal(seen.read, 3);
  for (const n of again) if (n === 4) break;
  assert.equal(seen.read, 4);
  const short = replay(source(2));
  assert.deepEqual([[...short], [...short]], [[1, 2], [1, 2]]);
});
