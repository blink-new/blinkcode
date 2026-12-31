// benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { deadline, retry } from '/app/waiting/retries.js';

test('retries', async () => {
  function clock() {
    let [time, id] = [0, 0];
    const open = new Map();
    const waits = [];
    return {
      waits, open,
      now: () => time,
      setTimeout(call, after) { id += 1; waits.push(after); open.set(id, { call, at: time + after }); return id; },
      clearTimeout(one) { open.delete(one); },
      async run(until = Infinity) {
        for (;;) {
          for (let i = 0; i < 5; i += 1) await new Promise((resolve) => setImmediate(resolve));
          const [next] = [...open].sort((a, b) => a[1].at - b[1].at);
          if (!next || next[1].at > until) return;
          open.delete(next[0]);
          time = next[1].at;
          next[1].call();
        }
      },
    };
  }
  const fails = (count, extra = {}) => { const seen = []; const work = (at) => { seen.push(at); if (seen.length <= count) throw Object.assign(new Error(`e${at}`), extra); return `ok${at}`; }; return Object.assign(work, { seen }); };
  let timers = clock();
  let work = fails(4);
  let done = retry(work, { tries: 5, wait: 100, factor: 3, most: 500, timers });
  await timers.run();
  assert.equal(await done, 'ok5');
  assert.deepEqual([timers.waits, work.seen], [[100, 300, 500, 500], [1, 2, 3, 4, 5]]);
  timers = clock();
  done = assert.rejects(retry(fails(9), { timers }), { message: 'e3' });
  await timers.run();
  await done;
  assert.deepEqual(timers.waits, [100, 200]);
  timers = clock();
  done = retry(fails(1, { retryAfter: 60_000 }), { timers });
  await timers.run();
  assert.deepEqual([await done, timers.waits], ['ok2', [60_000]]);
  timers = clock();
  work = fails(9);
  done = assert.rejects(retry(work, { tries: 9, when: (error, at) => error.message === 'e1' && at === 1, timers }), { message: 'e2' });
  await timers.run();
  await done;
  const control = new AbortController();
  timers = clock();
  work = fails(9);
  done = assert.rejects(retry(work, { signal: control.signal, timers }), { message: 'enough' });
  await timers.run(50);
  control.abort(new Error('enough'));
  await done;
  assert.deepEqual([work.seen, timers.open.size], [[1], 0]);
  work = fails(0);
  await assert.rejects(retry(work, { signal: control.signal }), { message: 'enough' });
  assert.deepEqual(work.seen, []);
  timers = clock();
  let given;
  done = assert.rejects(deadline((signal) => { given = signal; return new Promise(() => {}); }, 50, { timers }), { name: 'TimeoutError' });
  await timers.run();
  await done;
  assert.equal(given.aborted && given.reason.name, 'TimeoutError');
  timers = clock();
  assert.equal(await deadline(async () => 7, 50, { timers }), 7);
  await assert.rejects(deadline(() => { throw new Error('at once'); }, 50, { timers }), { message: 'at once' });
  assert.equal(timers.open.size, 0);
});
