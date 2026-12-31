import assert from 'node:assert/strict';
import { test } from 'node:test';

import { escapeHtml, html, raw, stripTags, unescapeHtml } from '../textkit/html.js';

test('html', async () => {
  assert.equal(escapeHtml('<a href="x">'), '&lt;a href=&quot;x&quot;&gt;');
  assert.equal(String(html`<b>${'<i>'}</b>`), '<b>&lt;i&gt;</b>');
});
