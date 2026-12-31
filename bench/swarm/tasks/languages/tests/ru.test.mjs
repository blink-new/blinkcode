// benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { countItems, formatDate, formatNumber, formatTime, joinList, plural, quoted, relative, weekday } from '/app/locales/ru.js';

test('ru', async () => {
  const numbers = {"0,0": "0", "999,0": "999", "1000,0": "1 000", "12345,0": "12 345", "1234567.891,2": "1 234 567,89", "-1234.5,1": "-1 234,5", "-0.001,2": "0,00", "10000,0": "10 000"};
  for (const [given, text] of Object.entries(numbers)) assert.equal(formatNumber(...given.split(',').map(Number)), text, given);
  const dates = {"2024-05-01": "1 мая 2024 г.", "2024-12-31": "31 декабря 2024 г.", "1999-02-20": "20 февраля 1999 г.", "2025-08-11": "11 августа 2025 г."};
  for (const [day, text] of Object.entries(dates)) assert.equal(formatDate(new Date(`${day}T23:30:00Z`)), text);
  const times = {"00:05": "00:05", "12:00": "12:00", "13:07": "13:07", "23:59": "23:59", "09:30": "09:30"};
  for (const [time, text] of Object.entries(times)) assert.equal(formatTime(new Date(`2024-05-01T${time}:00Z`)), text);
  for (let day = 0; day < 7; day += 1) assert.equal(weekday(new Date(Date.UTC(2024, 4, 5 + day))), ["воскресенье", "понедельник", "вторник", "среда", "четверг", "пятница", "суббота"][day]);
  const counts = {"0": "нет товаров", "1": "1 товар", "2": "2 товара", "3": "3 товара", "4": "4 товара", "5": "5 товаров", "11": "11 товаров", "12": "12 товаров", "13": "13 товаров", "14": "14 товаров", "21": "21 товар", "22": "22 товара", "25": "25 товаров", "101": "101 товар", "111": "111 товаров", "112": "112 товаров", "1002": "1 002 товара"};
  for (const [n, text] of Object.entries(counts)) assert.equal(countItems(Number(n)), text);
  const now = Date.UTC(2024, 4, 1);
  for (const [minutes, past, future] of [[1, "1 минуту назад", "через 1 минуту"], [2, "2 минуты назад", "через 2 минуты"], [5, "5 минут назад", "через 5 минут"], [59, "59 минут назад", "через 59 минут"], [60, "1 час назад", "через 1 час"], [150, "2 часа назад", "через 2 часа"], [1380, "23 часа назад", "через 23 часа"], [1440, "1 день назад", "через 1 день"], [10079, "6 дней назад", "через 6 дней"], [10080, "1 неделю назад", "через 1 неделю"], [30240, "3 недели назад", "через 3 недели"], [524160, "52 недели назад", "через 52 недели"]]) {
    assert.equal(relative(now, now - minutes * 60_000), past);
    assert.equal(relative(now, now + minutes * 60_000), future);
  }
  assert.equal(relative(now, now), "сейчас");
  assert.equal(relative(now, now - 29_000), "сейчас");
  assert.equal(relative(new Date(now), new Date(now + 31_000)), "через 1 минуту");
  assert.deepEqual([[], ['a'], ['a', 'b'], ['a', 'b', 'c'], ['a', 'b', 'c', 'd']].map(joinList), ["", "a", "a и b", "a, b и c", "a, b, c и d"]);
  assert.equal(quoted('x'), "«x»");
  assert.deepEqual([1, 2, 5, 12, 21, 22, 0].map(plural), [0, 1, 2, 2, 0, 1, 2]);
});
