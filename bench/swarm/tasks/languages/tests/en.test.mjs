// benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { countItems, formatDate, formatNumber, formatTime, joinList, plural, quoted, relative, weekday } from '/app/locales/en.js';

test('en', async () => {
  const numbers = {"0,0": "0", "999,0": "999", "1000,0": "1,000", "12345,0": "12,345", "1234567.891,2": "1,234,567.89", "-1234.5,1": "-1,234.5", "-0.001,2": "0.00", "10000,0": "10,000"};
  for (const [given, text] of Object.entries(numbers)) assert.equal(formatNumber(...given.split(',').map(Number)), text, given);
  const dates = {"2024-05-01": "May 1, 2024", "2024-12-31": "December 31, 2024", "1999-02-20": "February 20, 1999", "2025-08-11": "August 11, 2025"};
  for (const [day, text] of Object.entries(dates)) assert.equal(formatDate(new Date(`${day}T23:30:00Z`)), text);
  const times = {"00:05": "12:05 AM", "12:00": "12:00 PM", "13:07": "1:07 PM", "23:59": "11:59 PM", "09:30": "9:30 AM"};
  for (const [time, text] of Object.entries(times)) assert.equal(formatTime(new Date(`2024-05-01T${time}:00Z`)), text);
  for (let day = 0; day < 7; day += 1) assert.equal(weekday(new Date(Date.UTC(2024, 4, 5 + day))), ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"][day]);
  const counts = {"0": "no items", "1": "1 item", "2": "2 items", "3": "3 items", "4": "4 items", "5": "5 items", "11": "11 items", "12": "12 items", "13": "13 items", "14": "14 items", "21": "21 items", "22": "22 items", "25": "25 items", "101": "101 items", "111": "111 items", "112": "112 items", "1002": "1,002 items"};
  for (const [n, text] of Object.entries(counts)) assert.equal(countItems(Number(n)), text);
  const now = Date.UTC(2024, 4, 1);
  for (const [minutes, past, future] of [[1, "1 minute ago", "in 1 minute"], [2, "2 minutes ago", "in 2 minutes"], [5, "5 minutes ago", "in 5 minutes"], [59, "59 minutes ago", "in 59 minutes"], [60, "1 hour ago", "in 1 hour"], [150, "2 hours ago", "in 2 hours"], [1380, "23 hours ago", "in 23 hours"], [1440, "1 day ago", "in 1 day"], [10079, "6 days ago", "in 6 days"], [10080, "1 week ago", "in 1 week"], [30240, "3 weeks ago", "in 3 weeks"], [524160, "52 weeks ago", "in 52 weeks"]]) {
    assert.equal(relative(now, now - minutes * 60_000), past);
    assert.equal(relative(now, now + minutes * 60_000), future);
  }
  assert.equal(relative(now, now), "now");
  assert.equal(relative(now, now - 29_000), "now");
  assert.equal(relative(new Date(now), new Date(now + 31_000)), "in 1 minute");
  assert.deepEqual([[], ['a'], ['a', 'b'], ['a', 'b', 'c'], ['a', 'b', 'c', 'd']].map(joinList), ["", "a", "a and b", "a, b, and c", "a, b, c, and d"]);
  assert.equal(quoted('x'), "“x”");
  assert.deepEqual([1, 2, 5, 12, 21, 22, 0].map(plural), [0, 1, 1, 1, 1, 1, 1]);
});
