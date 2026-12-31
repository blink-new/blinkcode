// benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { compile } from '/app/textkit/templates.js';

test('templates', async () => {
  assert.equal(compile('{{ user.name }}|{{{x}}}|{{none}}|{{user.a.b}}|{{list.1}}')({ user: { name: '"A"' }, x: '<b>', list: [1, 0] }), '&quot;A&quot;|<b>|||0');
  assert.equal(compile('{{#if a}}yes{{else}}no{{/if}}')({ a: [] }), 'no');
  assert.equal(compile('{{#if a}}yes{{/if}}.')({ a: 0 }), '.');
  assert.equal(compile('{{#each rows}}{{@index}}{{#if @last}}!{{else}},{{/if}}{{name}}{{title}} {{/each}}')({ title: 'T', name: 'out', rows: [{ name: 'a' }, {}] }), '0,aT 1!outT ');
  assert.equal(compile('{{#each a}}{{#each this}}{{this}}{{@index}}{{/each}};{{else}}none{{/each}}')({ a: [[5, 6], [7]] }), '5061;70;');
  assert.equal(compile('{{#each a}}x{{else}}none{{/each}}')({}), 'none');
  assert.equal(compile('{{#each a}}{{#if @first}}f{{/if}}{{this.n}}{{/each}}')({ a: [{ n: 1 }, { n: null }] }), 'f1');
  assert.equal(compile('{{constructor}}{{a.constructor}}{{toString}}')({ a: {} }), '');
  assert.equal(compile('a { b } {{x}}')({ x: false }), 'a { b } false');
  assert.equal(compile('')(), '');
  for (const [source, line] of [['a\n{{#if x}}', 2], ['{{#if x}}\n\n{{/each}}', 3], ['\n{{else}}', 2], ['{{/if}}', 1], ['{{#with x}}{{/with}}', 1], ['{{#if x}}{{else}}\n{{else}}{{/if}}', 2], ['{{#if}}{{/if}}', 1]]) {
    assert.throws(() => compile(source), { message: new RegExp(`^line ${line}: `) }, source);
  }
  const twice = compile('{{#each a}}{{this}}{{/each}}');
  assert.equal(twice({ a: ['1'] }) + twice({ a: ['2'] }), '12');
});
