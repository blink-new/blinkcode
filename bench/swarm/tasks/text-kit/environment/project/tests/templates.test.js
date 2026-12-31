import assert from 'node:assert/strict';
import { test } from 'node:test';

import { compile } from '../textkit/templates.js';

test('templates', async () => {
  assert.equal(compile('Hello {{name}}!')({ name: '<Ann>' }), 'Hello &lt;Ann&gt;!');
  assert.equal(compile('{{#each a}}{{this}},{{/each}}')({ a: [1, 2] }), '1,2,');
});
