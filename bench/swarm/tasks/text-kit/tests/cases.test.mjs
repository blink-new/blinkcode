// benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { camel, constant, kebab, pascal, snake, title, words } from '/app/textkit/cases.js';

test('cases', async () => {
  assert.deepEqual(words('parseHTTPResponse2'), ['parse', 'HTTP', 'Response2']);
  assert.deepEqual(words(' foo--bar_baz.qux '), ['foo', 'bar', 'baz', 'qux']);
  assert.deepEqual(words('ABC'), ['ABC']);
  assert.deepEqual(words('v2Beta'), ['v2', 'Beta']);
  assert.deepEqual(words('größeÄndern'), ['größe', 'Ändern']);
  assert.deepEqual(words(''), []);
  assert.deepEqual(words('--'), []);
  assert.deepEqual(words('aB'), ['a', 'B']);
  assert.deepEqual(words('XMLHttpRequest'), ['XML', 'Http', 'Request']);
  assert.deepEqual([camel, pascal, snake, kebab, constant].map((make) => make('parse HTTPResponse-code')), ['parseHttpResponseCode', 'ParseHttpResponseCode', 'parse_http_response_code', 'parse-http-response-code', 'PARSE_HTTP_RESPONSE_CODE']);
  assert.equal(camel('URL'), 'url');
  assert.equal(camel(''), '');
  assert.equal(camel('XMLHttp'), 'xmlHttp');
  assert.equal(title('a tale OF two  cities and the'), 'A Tale of Two  Cities and The');
  assert.equal(title('iPhone in the uSA'), 'IPhone in the USA');
  assert.equal(title(' of '), ' Of ');
  assert.equal(title(''), '');
});
