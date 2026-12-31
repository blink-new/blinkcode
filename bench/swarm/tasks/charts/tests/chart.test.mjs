// benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { chart } from '/app/charts/chart.js';

test('chart', async () => {
  const rows = [{ m: 'Jan', a: 10, b: 5 }, { m: 'Feb', a: null, b: -10 }, { m: '<Mar>', a: 30, b: 0 }];
  const all = (text, pattern) => Array.from(text.matchAll(pattern), (found) => found.slice(1));
  const lines = chart(rows, { kind: 'line', x: 'm', y: ['a', 'b'], title: 'A & "B"' });
  assert.ok(lines.includes('role="img"><title>A &amp; &quot;B&quot;</title><'));
  assert.deepEqual(all(lines, /<text class="y" x="34" y="([^"]*)" text-anchor="end">([^<]*)</g), [['270', '-10'], ['205', '0'], ['140', '10'], ['75', '20'], ['10', '30']]);
  assert.deepEqual(all(lines, /<text class="x" x="([^"]*)" y="290" text-anchor="middle">([^<]*)</g), [['40', 'Jan'], ['315', 'Feb'], ['590', '&lt;Mar&gt;']]);
  assert.deepEqual(all(lines, /<path class="line" fill="none" stroke="([^"]*)" d="([^"]*)"\/>/g), [['#4269d0', 'M40,140h0M590,10h0'], ['#efb118', 'M40,172.5L315,270L590,205']]);
  assert.equal(all(lines, /(<line class="grid" x1="40" x2="590" y1="205" y2="205"\/>)/g).length, 1);
  const bars = chart(rows, { kind: 'bar', x: 'm', y: ['a', 'b'], width: 360, height: 140, colors: ['red'] });
  assert.deepEqual(all(bars, /<path class="bar" fill="red" d="([^"]*)"\/>/g), [['M50,85V60H140V85Z'], ['M250,85V10H340V85Z'], ['M50,60V47.5H140V60Z'], ['M150,110V85H240V110Z']]);
  assert.deepEqual(all(bars, /<text class="x" x="([^"]*)" y="130"/g), [['95'], ['195'], ['295']]);
  const pie = chart([{ n: 'x', v: 1 }, { n: 'y', v: 0 }, { n: 'z', v: 3000 }, { n: 'w', v: -4 }], { kind: 'pie', x: 'n', y: 'v', width: 100, height: 200 });
  assert.deepEqual(all(pie, /<path class="slice" fill="([^"]*)" d="M50,60[^"]*"><title>([^<]*)<\/title>/g), [['#4269d0', 'x: 1']]);
  assert.deepEqual(all(pie, /<title>([^<]*)<\/title>/g), [['x: 1'], ['z: 3k']]);
  assert.ok(chart([{ n: 'x', v: 5 }], { kind: 'pie', x: 'n', y: ['v'] }).includes('d="M300,10A140,140 0 0 1 300,290A140,140 0 0 1 300,10Z"'));
  const none = '<text x="300" y="150" text-anchor="middle">No data</text></svg>';
  for (const [given, kind] of [[[], 'line'], [[{ v: null }], 'bar'], [[{ v: -1 }], 'pie'], [[{ v: 'x' }], 'pie']]) assert.ok(chart(given, { kind, x: 'n', y: 'v' }).endsWith(`role="img">${none}`), kind);
  const one = chart([{ n: 1, v: 5 }], { kind: 'line', x: 'n', y: 'v' });
  assert.deepEqual([all(one, /<path class="line"[^>]* d="([^"]*)"/g), all(one, /<text class="x" x="([^"]*)"/g)], [[['M315,140h0']], [['315']]]);
  const many = chart(Array.from({ length: 100 }, (_, at) => ({ n: `day ${at}`, v: at })), { kind: 'line', x: 'n', y: 'v' });
  assert.deepEqual(all(many, /<text class="x"[^>]*>([^<]*)</g).slice(0, 3), [['day 0'], ['day 8'], ['day 16']]);
  assert.equal(all(chart(rows, { kind: 'line', x: 'm', y: ['a', 'b', 'a', 'b', 'a'] }), /stroke="([^"]*)"/g).at(-1)[0], '#4269d0');
  for (const kind of ['area', 'constructor', undefined]) assert.throws(() => chart(rows, { kind, x: 'm', y: 'a' }), Error);
});
