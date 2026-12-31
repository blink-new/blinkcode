// benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { countItems, formatDate, formatNumber, formatTime, joinList, plural, quoted, relative, weekday } from '/app/locales/fr.js';

test('fr', async () => {
  const numbers = {"0,0": "0", "999,0": "999", "1000,0": "1 000", "12345,0": "12 345", "1234567.891,2": "1 234 567,89", "-1234.5,1": "-1 234,5", "-0.001,2": "0,00", "10000,0": "10 000"};
  for (const [given, text] of Object.entries(numbers)) assert.equal(formatNumber(...given.split(',').map(Number)), text, given);
  const dates = {"2024-05-01": "1er mai 2024", "2024-12-31": "31 décembre 2024", "1999-02-20": "20 février 1999", "2025-08-11": "11 août 2025"};
  for (const [day, text] of Object.entries(dates)) assert.equal(formatDate(new Date(`${day}T23:30:00Z`)), text);
  const times = {"00:05": "00:05", "12:00": "12:00", "13:07": "13:07", "23:59": "23:59", "09:30": "09:30"};
  for (const [time, text] of Object.entries(times)) assert.equal(formatTime(new Date(`2024-05-01T${time}:00Z`)), text);
  for (let day = 0; day < 7; day += 1) assert.equal(weekday(new Date(Date.UTC(2024, 4, 5 + day))), ["dimanche", "lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi"][day]);
  const counts = {"0": "aucun article", "1": "1 article", "2": "2 articles", "3": "3 articles", "4": "4 articles", "5": "5 articles", "11": "11 articles", "12": "12 articles", "13": "13 articles", "14": "14 articles", "21": "21 articles", "22": "22 articles", "25": "25 articles", "101": "101 articles", "111": "111 articles", "112": "112 articles", "1002": "1 002 articles"};
  for (const [n, text] of Object.entries(counts)) assert.equal(countItems(Number(n)), text);
  const now = Date.UTC(2024, 4, 1);
  for (const [minutes, past, future] of [[1, "il y a 1 minute", "dans 1 minute"], [2, "il y a 2 minutes", "dans 2 minutes"], [5, "il y a 5 minutes", "dans 5 minutes"], [59, "il y a 59 minutes", "dans 59 minutes"], [60, "il y a 1 heure", "dans 1 heure"], [150, "il y a 2 heures", "dans 2 heures"], [1380, "il y a 23 heures", "dans 23 heures"], [1440, "il y a 1 jour", "dans 1 jour"], [10079, "il y a 6 jours", "dans 6 jours"], [10080, "il y a 1 semaine", "dans 1 semaine"], [30240, "il y a 3 semaines", "dans 3 semaines"], [524160, "il y a 52 semaines", "dans 52 semaines"]]) {
    assert.equal(relative(now, now - minutes * 60_000), past);
    assert.equal(relative(now, now + minutes * 60_000), future);
  }
  assert.equal(relative(now, now), "maintenant");
  assert.equal(relative(now, now - 29_000), "maintenant");
  assert.equal(relative(new Date(now), new Date(now + 31_000)), "dans 1 minute");
  assert.deepEqual([[], ['a'], ['a', 'b'], ['a', 'b', 'c'], ['a', 'b', 'c', 'd']].map(joinList), ["", "a", "a et b", "a, b et c", "a, b, c et d"]);
  assert.equal(quoted('x'), "« x »");
  assert.deepEqual([1, 2, 5, 12, 21, 22, 0].map(plural), [0, 1, 1, 1, 1, 1, 0]);
});
