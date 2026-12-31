// benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { select } from '/app/sql/selects.js';

test('selects', async () => {
  assert.deepEqual(select('users').build(), { text: 'SELECT * FROM "users"', values: [] });
  const query = select('orders as o').limit(10, 20).orderBy('o.at', 'DESC').orderBy('id').having('count(*) > ?', 2).where('a = ?', 'x').groupBy('o.id', 'u.name')
    .where('b in (?, ?)', 1, 2).leftJoin('users as u', 'u.id', 'o.user_id').join('items', 'items.order', 'o.id').columns('o.*', 'u.name AS who').distinct();
  assert.deepEqual(query.build(), {
    text: 'SELECT DISTINCT "o".*, "u"."name" AS "who" FROM "orders" AS "o" LEFT JOIN "users" AS "u" ON "u"."id" = "o"."user_id" JOIN "items" ON "items"."order" = "o"."id" WHERE (a = ?) AND (b in (?, ?)) GROUP BY "o"."id", "u"."name" HAVING count(*) > ? ORDER BY "o"."at" DESC, "id" LIMIT ? OFFSET ?',
    values: ['x', 1, 2, 2, 10, 20],
  });
  const base = select('t').where('a = ?', 1);
  const [one, two] = [base.where('b = ?', 2).limit(0), base.columns('*')];
  assert.deepEqual([base.build().text, one.build(), two.build().text], ['SELECT * FROM "t" WHERE a = ?', { text: 'SELECT * FROM "t" WHERE (a = ?) AND (b = ?) LIMIT ?', values: [1, 2, 0] }, 'SELECT * FROM "t" WHERE a = ?']);
  assert.equal(select('a"b.c').columns('x"; --').build().text, 'SELECT "x""; --" FROM "a""b"."c"');
  for (const bad of [() => select('t').orderBy('a', 'up'), () => select('t').limit(-1), () => select('t').limit('5'), () => select('t').limit(1.5), () => select('t').where('a = ?'), () => select('t').having('a', 1), () => select(''), () => select('t').columns('a.')]) assert.throws(bad, Error);
});
