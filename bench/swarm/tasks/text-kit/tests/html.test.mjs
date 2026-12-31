// benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { escapeHtml, html, raw, stripTags, unescapeHtml } from '/app/textkit/html.js';

test('html', async () => {
  assert.equal(escapeHtml(`&'<>"&amp;`), '&amp;&#39;&lt;&gt;&quot;&amp;amp;');
  assert.equal(unescapeHtml('&amp;lt; &#39;&quot;&lt;&gt;&copy;&hellip;&nbsp;|'), '&lt; \'"<>©…\u00a0|');
  assert.equal(unescapeHtml('&#8364;&#x20AC;&#x1F600;'), '€€😀');
  for (const kept of ['&foo;', '&#0;', '&#xD800;', '&#x110000;', '& ', '&amp', '&constructor;']) assert.equal(unescapeHtml(kept), kept);
  assert.equal(String(html`<ul>${['a&b', 'c'].map((item) => html`<li>${item}</li>`)}</ul>`), '<ul><li>a&amp;b</li><li>c</li></ul>');
  assert.equal(`${html`${null}${undefined}${false}${0}${''}${true}|${raw('<hr>')}${[1, [2, '<']]}`}`, '0true|<hr>12&lt;');
  assert.equal(String(html`a\n${1}`), 'a\n1');
  assert.equal(stripTags('<p class="a>b">One &amp; two</p><!-- <p>no</p> --><script>if (a < b) {}</script>Three<br/>4 < 5<style>p{}</style>'), 'One & two\nThree\n4 < 5');
  assert.equal(stripTags('<h2>T</h2><div>x</div><span>y</span>&lt;b&gt;'), 'T\nx\ny<b>');
  assert.equal(stripTags(' <!-- open'), '');
});
