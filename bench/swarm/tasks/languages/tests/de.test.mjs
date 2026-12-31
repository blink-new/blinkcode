// benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { countItems, formatDate, formatNumber, formatTime, joinList, plural, quoted, relative, weekday } from '/app/locales/de.js';

test('de', async () => {
  const numbers = {"0,0": "0", "999,0": "999", "1000,0": "1.000", "12345,0": "12.345", "1234567.891,2": "1.234.567,89", "-1234.5,1": "-1.234,5", "-0.001,2": "0,00", "10000,0": "10.000"};
  for (const [given, text] of Object.entries(numbers)) assert.equal(formatNumber(...given.split(',').map(Number)), text, given);
  const dates = {"2024-05-01": "1. Mai 2024", "2024-12-31": "31. Dezember 2024", "1999-02-20": "20. Februar 1999", "2025-08-11": "11. August 2025"};
  for (const [day, text] of Object.entries(dates)) assert.equal(formatDate(new Date(`${day}T23:30:00Z`)), text);
  const times = {"00:05": "00:05", "12:00": "12:00", "13:07": "13:07", "23:59": "23:59", "09:30": "09:30"};
  for (const [time, text] of Object.entries(times)) assert.equal(formatTime(new Date(`2024-05-01T${time}:00Z`)), text);
  for (let day = 0; day < 7; day += 1) assert.equal(weekday(new Date(Date.UTC(2024, 4, 5 + day))), ["Sonntag", "Montag", "Dienstag", "Mittwoch", "Donnerstag", "Freitag", "Samstag"][day]);
  const counts = {"0": "keine Artikel", "1": "1 Artikel", "2": "2 Artikel", "3": "3 Artikel", "4": "4 Artikel", "5": "5 Artikel", "11": "11 Artikel", "12": "12 Artikel", "13": "13 Artikel", "14": "14 Artikel", "21": "21 Artikel", "22": "22 Artikel", "25": "25 Artikel", "101": "101 Artikel", "111": "111 Artikel", "112": "112 Artikel", "1002": "1.002 Artikel"};
  for (const [n, text] of Object.entries(counts)) assert.equal(countItems(Number(n)), text);
  const now = Date.UTC(2024, 4, 1);
  for (const [minutes, past, future] of [[1, "vor 1 Minute", "in 1 Minute"], [2, "vor 2 Minuten", "in 2 Minuten"], [5, "vor 5 Minuten", "in 5 Minuten"], [59, "vor 59 Minuten", "in 59 Minuten"], [60, "vor 1 Stunde", "in 1 Stunde"], [150, "vor 2 Stunden", "in 2 Stunden"], [1380, "vor 23 Stunden", "in 23 Stunden"], [1440, "vor 1 Tag", "in 1 Tag"], [10079, "vor 6 Tagen", "in 6 Tagen"], [10080, "vor 1 Woche", "in 1 Woche"], [30240, "vor 3 Wochen", "in 3 Wochen"], [524160, "vor 52 Wochen", "in 52 Wochen"]]) {
    assert.equal(relative(now, now - minutes * 60_000), past);
    assert.equal(relative(now, now + minutes * 60_000), future);
  }
  assert.equal(relative(now, now), "jetzt");
  assert.equal(relative(now, now - 29_000), "jetzt");
  assert.equal(relative(new Date(now), new Date(now + 31_000)), "in 1 Minute");
  assert.deepEqual([[], ['a'], ['a', 'b'], ['a', 'b', 'c'], ['a', 'b', 'c', 'd']].map(joinList), ["", "a", "a und b", "a, b und c", "a, b, c und d"]);
  assert.equal(quoted('x'), "„x“");
  assert.deepEqual([1, 2, 5, 12, 21, 22, 0].map(plural), [0, 1, 1, 1, 1, 1, 1]);
});
