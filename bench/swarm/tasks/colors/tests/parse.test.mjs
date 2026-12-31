// benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { parseColor, toHex } from '/app/colors/parse.js';

test('parse', async () => {
  const same = { ' #FFA500 ': [255, 165, 0], Orange: [255, 165, 0], 'rgb(1, 2, 3)': [1, 2, 3], 'rgb( 1 2 3 )': [1, 2, 3], 'rgb(300,-5,1.5)': [255, 0, 2], 'rgb(100%, 0%, 50%)': [255, 0, 128], 'hsl(120, 100%, 50%)': [0, 255, 0], 'HSL(-120deg 100% 25%)': [0, 0, 128], 'hsl(480 100% 50%)': [0, 255, 0], 'hsl(30, 50%, 40%)': [153, 102, 51], 'hsl(5, 0%, 50%)': [128, 128, 128] };
  for (const [text, rgb] of Object.entries(same)) assert.deepEqual(parseColor(text), { rgb, alpha: 1 }, text);
  const alphas = { '#0008': 136 / 255, '#00000080': 128 / 255, 'rgba(0,0,0,.5)': 0.5, 'rgb(0 0 0 / 50%)': 0.5, 'rgb(0 0 0/2)': 1, 'hsl(0 0% 0% / 0.25)': 0.25, transparent: 0, 'rgb(0,0,0,0.1)': 0.1 };
  for (const [text, alpha] of Object.entries(alphas)) assert.deepEqual(parseColor(text), { rgb: [0, 0, 0], alpha }, text);
  for (const bad of ['', 'nothing', '#ff', '#fffff', '#ggg', 'rgb(1,2)', 'rgb(1 2 3 4)', 'rgb(1, 2 3)', 'rgb(1,2,3 / 1)', 'rgb(1 2 3, 1)', 'rgb(1%, 2, 3)', 'hsl(1, 2, 3)', 'rgb(1,2,3', 'constructor', 'rgb(a,b,c)', 'hsl(10%, 1%, 1%)', 'rgb(1..2 2 3)']) assert.equal(parseColor(bad), null, bad);
  assert.equal(toHex([0, 0, 0], 0.5), '#00000080');
  assert.equal(toHex([254.6, -3, 300]), '#ff00ff');
});
