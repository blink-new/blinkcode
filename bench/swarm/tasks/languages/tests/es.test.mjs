// benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { countItems, formatDate, formatNumber, formatTime, joinList, plural, quoted, relative, weekday } from '/app/locales/es.js';

test('es', async () => {
  const numbers = {"0,0": "0", "999,0": "999", "1000,0": "1000", "12345,0": "12.345", "1234567.891,2": "1.234.567,89", "-1234.5,1": "-1234,5", "-0.001,2": "0,00", "10000,0": "10.000"};
  for (const [given, text] of Object.entries(numbers)) assert.equal(formatNumber(...given.split(',').map(Number)), text, given);
  const dates = {"2024-05-01": "1 de mayo de 2024", "2024-12-31": "31 de diciembre de 2024", "1999-02-20": "20 de febrero de 1999", "2025-08-11": "11 de agosto de 2025"};
  for (const [day, text] of Object.entries(dates)) assert.equal(formatDate(new Date(`${day}T23:30:00Z`)), text);
  const times = {"00:05": "00:05", "12:00": "12:00", "13:07": "13:07", "23:59": "23:59", "09:30": "09:30"};
  for (const [time, text] of Object.entries(times)) assert.equal(formatTime(new Date(`2024-05-01T${time}:00Z`)), text);
  for (let day = 0; day < 7; day += 1) assert.equal(weekday(new Date(Date.UTC(2024, 4, 5 + day))), ["domingo", "lunes", "martes", "miércoles", "jueves", "viernes", "sábado"][day]);
  const counts = {"0": "ningún artículo", "1": "1 artículo", "2": "2 artículos", "3": "3 artículos", "4": "4 artículos", "5": "5 artículos", "11": "11 artículos", "12": "12 artículos", "13": "13 artículos", "14": "14 artículos", "21": "21 artículos", "22": "22 artículos", "25": "25 artículos", "101": "101 artículos", "111": "111 artículos", "112": "112 artículos", "1002": "1002 artículos"};
  for (const [n, text] of Object.entries(counts)) assert.equal(countItems(Number(n)), text);
  const now = Date.UTC(2024, 4, 1);
  for (const [minutes, past, future] of [[1, "hace 1 minuto", "dentro de 1 minuto"], [2, "hace 2 minutos", "dentro de 2 minutos"], [5, "hace 5 minutos", "dentro de 5 minutos"], [59, "hace 59 minutos", "dentro de 59 minutos"], [60, "hace 1 hora", "dentro de 1 hora"], [150, "hace 2 horas", "dentro de 2 horas"], [1380, "hace 23 horas", "dentro de 23 horas"], [1440, "hace 1 día", "dentro de 1 día"], [10079, "hace 6 días", "dentro de 6 días"], [10080, "hace 1 semana", "dentro de 1 semana"], [30240, "hace 3 semanas", "dentro de 3 semanas"], [524160, "hace 52 semanas", "dentro de 52 semanas"]]) {
    assert.equal(relative(now, now - minutes * 60_000), past);
    assert.equal(relative(now, now + minutes * 60_000), future);
  }
  assert.equal(relative(now, now), "ahora");
  assert.equal(relative(now, now - 29_000), "ahora");
  assert.equal(relative(new Date(now), new Date(now + 31_000)), "dentro de 1 minuto");
  assert.deepEqual([[], ['a'], ['a', 'b'], ['a', 'b', 'c'], ['a', 'b', 'c', 'd']].map(joinList), ["", "a", "a y b", "a, b y c", "a, b, c y d"]);
  assert.equal(quoted('x'), "«x»");
  assert.deepEqual([1, 2, 5, 12, 21, 22, 0].map(plural), [0, 1, 1, 1, 1, 1, 1]);
});
