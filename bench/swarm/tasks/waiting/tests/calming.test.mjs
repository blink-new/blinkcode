// benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { debounce, throttle } from '/app/waiting/calming.js';

test('calming', async () => {
  let [time, id] = [0, 0];
  const open = new Map();
  const timers = {
    now: () => time,
    setTimeout(call, after) { id += 1; open.set(id, { call, at: time + after }); return id; },
    clearTimeout(one) { open.delete(one); },
  };
  const go = (until) => {
    for (;;) {
      const [next] = [...open].sort((a, b) => a[1].at - b[1].at || a[0] - b[0]);
      if (!next || next[1].at > until) break;
      open.delete(next[0]);
      time = next[1].at;
      next[1].call();
    }
    time = until;
  };
  const seen = [];
  const note = function note(...given) { seen.push([time, this?.name, ...given]); return given[0]; };
  const calm = debounce(note, 10, { timers });
  calm('a');
  go(9);
  calm.call({ name: 'me' }, 'b', 'c');
  go(18);
  assert.equal(calm.pending, true);
  go(30);
  assert.deepEqual([seen, calm.pending, open.size], [[[19, 'me', 'b', 'c']], false, 0]);
  calm('x');
  calm.cancel();
  go(50);
  assert.deepEqual([seen.length, calm.pending, calm.flush()], [1, false, undefined]);
  calm('y');
  assert.equal(calm.flush(), 'y');
  go(70);
  assert.equal(seen.length, 2);
  seen.length = 0;
  const bounded = debounce(note, 10, { most: 25, timers });
  for (const at of [70, 78, 86, 94]) { go(at); bounded(at); }
  go(200);
  assert.deepEqual(seen, [[95, undefined, 94]]);
  seen.length = 0;
  const slow = throttle(note, 10, { timers });
  slow(1);
  slow(2);
  go(205);
  slow(3);
  assert.deepEqual([seen, slow.pending], [[[200, undefined, 1]], true]);
  go(212);
  slow(4);
  go(219);
  assert.deepEqual(seen.map((one) => [one[0], one[2]]), [[200, 1], [210, 3]]);
  go(300);
  assert.deepEqual([seen.at(-1), open.size], [[220, undefined, 4], 0]);
  slow(5);
  slow(6);
  assert.equal(slow.flush(), 6);
  slow(7);
  slow.cancel();
  slow(8);
  assert.deepEqual(seen.slice(3).map((one) => [one[0], one[2]]), [[300, 5], [300, 6], [300, 8]]);
  go(400);
  assert.deepEqual([seen.length, slow.pending, slow.flush()], [6, false, undefined]);
});
