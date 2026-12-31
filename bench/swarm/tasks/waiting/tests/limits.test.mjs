// benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { limit, mapLimit } from '/app/waiting/limits.js';

test('limits', async () => {
  const tick = () => new Promise((resolve) => setImmediate(resolve));
  const gates = [];
  const started = [];
  const work = (name) => () => {
    started.push(name);
    return new Promise((resolve, reject) => gates.push({ resolve, reject }));
  };
  const run = limit(2);
  const all = ['a', 'b', 'c', 'd'].map((name) => run(work(name)));
  const last = run(work('e'));
  assert.deepEqual([started, run.active, run.waiting], [['a', 'b'], 2, 3]);
  gates[1].reject(new Error('no'));
  await assert.rejects(all[1], { message: 'no' });
  await tick();
  assert.deepEqual([started, run.active, run.waiting], [['a', 'b', 'c'], 2, 2]);
  gates[0].resolve('A');
  assert.equal(await all[0], 'A');
  await tick();
  assert.deepEqual(started, ['a', 'b', 'c', 'd']);
  run.clear();
  await assert.rejects(last, { name: 'AbortError' });
  assert.deepEqual([run.active, run.waiting], [2, 0]);
  gates[2].resolve();
  gates[3].resolve();
  await Promise.all([all[2], all[3]]);
  await tick();
  assert.equal(run.active, 0);
  await assert.rejects(run(() => { throw new Error('at once'); }), { message: 'at once' });
  assert.equal(await run(() => 5), 5);
  assert.throws(() => limit(0), RangeError);
  await assert.rejects(mapLimit([], 0, () => 1), RangeError);
  let [now, most] = [0, 0];
  const results = await mapLimit(new Set([3, 1, 2]), 2, async (n, at) => {
    now += 1;
    most = Math.max(most, now);
    for (let i = 0; i < n; i += 1) await tick();
    now -= 1;
    return n * 10 + at;
  });
  assert.deepEqual([results, most], [[30, 11, 22], 2]);
  const begun = [];
  await assert.rejects(mapLimit([1, 2, 3, 4, 5], 2, async (n) => { begun.push(n); await tick(); if (n === 1) throw new Error('one'); await tick(); await tick(); }), { message: 'one' });
  for (let i = 0; i < 9; i += 1) await tick();
  assert.deepEqual(begun, [1, 2]);
  assert.deepEqual(await mapLimit([], 3, () => 1), []);
});
