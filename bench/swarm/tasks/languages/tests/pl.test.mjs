// benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { countItems, formatDate, formatNumber, formatTime, joinList, plural, quoted, relative, weekday } from '/app/locales/pl.js';

test('pl', async () => {
  const numbers = {"0,0": "0", "999,0": "999", "1000,0": "1000", "12345,0": "12 345", "1234567.891,2": "1 234 567,89", "-1234.5,1": "-1234,5", "-0.001,2": "0,00", "10000,0": "10 000"};
  for (const [given, text] of Object.entries(numbers)) assert.equal(formatNumber(...given.split(',').map(Number)), text, given);
  const dates = {"2024-05-01": "1 maja 2024", "2024-12-31": "31 grudnia 2024", "1999-02-20": "20 lutego 1999", "2025-08-11": "11 sierpnia 2025"};
  for (const [day, text] of Object.entries(dates)) assert.equal(formatDate(new Date(`${day}T23:30:00Z`)), text);
  const times = {"00:05": "00:05", "12:00": "12:00", "13:07": "13:07", "23:59": "23:59", "09:30": "09:30"};
  for (const [time, text] of Object.entries(times)) assert.equal(formatTime(new Date(`2024-05-01T${time}:00Z`)), text);
  for (let day = 0; day < 7; day += 1) assert.equal(weekday(new Date(Date.UTC(2024, 4, 5 + day))), ["niedziela", "poniedziałek", "wtorek", "środa", "czwartek", "piątek", "sobota"][day]);
  const counts = {"0": "brak artykułów", "1": "1 artykuł", "2": "2 artykuły", "3": "3 artykuły", "4": "4 artykuły", "5": "5 artykułów", "11": "11 artykułów", "12": "12 artykułów", "13": "13 artykułów", "14": "14 artykułów", "21": "21 artykułów", "22": "22 artykuły", "25": "25 artykułów", "101": "101 artykułów", "111": "111 artykułów", "112": "112 artykułów", "1002": "1002 artykuły"};
  for (const [n, text] of Object.entries(counts)) assert.equal(countItems(Number(n)), text);
  const now = Date.UTC(2024, 4, 1);
  for (const [minutes, past, future] of [[1, "1 minutę temu", "za 1 minutę"], [2, "2 minuty temu", "za 2 minuty"], [5, "5 minut temu", "za 5 minut"], [59, "59 minut temu", "za 59 minut"], [60, "1 godzinę temu", "za 1 godzinę"], [150, "2 godziny temu", "za 2 godziny"], [1380, "23 godziny temu", "za 23 godziny"], [1440, "1 dzień temu", "za 1 dzień"], [10079, "6 dni temu", "za 6 dni"], [10080, "1 tydzień temu", "za 1 tydzień"], [30240, "3 tygodnie temu", "za 3 tygodnie"], [524160, "52 tygodnie temu", "za 52 tygodnie"]]) {
    assert.equal(relative(now, now - minutes * 60_000), past);
    assert.equal(relative(now, now + minutes * 60_000), future);
  }
  assert.equal(relative(now, now), "teraz");
  assert.equal(relative(now, now - 29_000), "teraz");
  assert.equal(relative(new Date(now), new Date(now + 31_000)), "za 1 minutę");
  assert.deepEqual([[], ['a'], ['a', 'b'], ['a', 'b', 'c'], ['a', 'b', 'c', 'd']].map(joinList), ["", "a", "a i b", "a, b i c", "a, b, c i d"]);
  assert.equal(quoted('x'), "„x”");
  assert.deepEqual([1, 2, 5, 12, 21, 22, 0].map(plural), [0, 1, 2, 2, 2, 1, 2]);
});
