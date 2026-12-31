// benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { minify, placeholders, split } from '/app/sql/reading.js';

test('reading', async () => {
  assert.deepEqual(split(`a "x;""y"; -- no; not here\nb; /* c; /* d; */ e; */ ; ;$$ f; $$ g; do $x$ h; $$ ; $x$;'it''s;'`), ['a "x;""y"', '-- no; not here\nb', '$$ f; $$ g', "do $x$ h; $$ ; $x$", "'it''s;'"]);
  assert.deepEqual([split(''), split(' ; -- x'), split('a$b;c$d')], [[], [], ['a$b', 'c$d']]);
  assert.equal(minify("select  a, -- note\n\t'x  y'  from/* z */t \n"), "select a, 'x  y' from t");
  assert.equal(minify(' -- only '), '');
  assert.equal(minify("a'b'c \"d  e\""), "a'b'c \"d  e\"");
  assert.equal(placeholders("? '?' \"?\" ?? -- ?\n /* ? */ ? $$ ? $$"), "$1 '?' \"?\" ? -- ?\n /* ? */ $2 $$ ? $$");
  assert.equal(placeholders('???'), '?$1');
  for (const bad of ["'a", '"a""', '/* a', '/* /* a */', '$$ a', '$x$ a $$']) for (const call of [split, minify, placeholders]) assert.throws(() => call(bad), Error, bad);
});
