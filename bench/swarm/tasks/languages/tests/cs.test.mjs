// benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { countItems, formatDate, formatNumber, formatTime, joinList, plural, quoted, relative, weekday } from '/app/locales/cs.js';

test('cs', async () => {
  const numbers = {"0,0": "0", "999,0": "999", "1000,0": "1 000", "12345,0": "12 345", "1234567.891,2": "1 234 567,89", "-1234.5,1": "-1 234,5", "-0.001,2": "0,00", "10000,0": "10 000"};
  for (const [given, text] of Object.entries(numbers)) assert.equal(formatNumber(...given.split(',').map(Number)), text, given);
  const dates = {"2024-05-01": "1. května 2024", "2024-12-31": "31. prosince 2024", "1999-02-20": "20. února 1999", "2025-08-11": "11. srpna 2025"};
  for (const [day, text] of Object.entries(dates)) assert.equal(formatDate(new Date(`${day}T23:30:00Z`)), text);
  const times = {"00:05": "00:05", "12:00": "12:00", "13:07": "13:07", "23:59": "23:59", "09:30": "09:30"};
  for (const [time, text] of Object.entries(times)) assert.equal(formatTime(new Date(`2024-05-01T${time}:00Z`)), text);
  for (let day = 0; day < 7; day += 1) assert.equal(weekday(new Date(Date.UTC(2024, 4, 5 + day))), ["neděle", "pondělí", "úterý", "středa", "čtvrtek", "pátek", "sobota"][day]);
  const counts = {"0": "žádné položky", "1": "1 položka", "2": "2 položky", "3": "3 položky", "4": "4 položky", "5": "5 položek", "11": "11 položek", "12": "12 položek", "13": "13 položek", "14": "14 položek", "21": "21 položek", "22": "22 položek", "25": "25 položek", "101": "101 položek", "111": "111 položek", "112": "112 položek", "1002": "1 002 položek"};
  for (const [n, text] of Object.entries(counts)) assert.equal(countItems(Number(n)), text);
  const now = Date.UTC(2024, 4, 1);
  for (const [minutes, past, future] of [[1, "před 1 minutou", "za 1 minutou"], [2, "před 2 minutami", "za 2 minutami"], [5, "před 5 minutami", "za 5 minutami"], [59, "před 59 minutami", "za 59 minutami"], [60, "před 1 hodinou", "za 1 hodinou"], [150, "před 2 hodinami", "za 2 hodinami"], [1380, "před 23 hodinami", "za 23 hodinami"], [1440, "před 1 dnem", "za 1 dnem"], [10079, "před 6 dny", "za 6 dny"], [10080, "před 1 týdnem", "za 1 týdnem"], [30240, "před 3 týdny", "za 3 týdny"], [524160, "před 52 týdny", "za 52 týdny"]]) {
    assert.equal(relative(now, now - minutes * 60_000), past);
    assert.equal(relative(now, now + minutes * 60_000), future);
  }
  assert.equal(relative(now, now), "nyní");
  assert.equal(relative(now, now - 29_000), "nyní");
  assert.equal(relative(new Date(now), new Date(now + 31_000)), "za 1 minutou");
  assert.deepEqual([[], ['a'], ['a', 'b'], ['a', 'b', 'c'], ['a', 'b', 'c', 'd']].map(joinList), ["", "a", "a a b", "a, b a c", "a, b, c a d"]);
  assert.equal(quoted('x'), "„x“");
  assert.deepEqual([1, 2, 5, 12, 21, 22, 0].map(plural), [0, 1, 2, 2, 2, 2, 2]);
});
