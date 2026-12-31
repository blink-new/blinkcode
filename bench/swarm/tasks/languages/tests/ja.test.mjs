// benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { countItems, formatDate, formatNumber, formatTime, joinList, plural, quoted, relative, weekday } from '/app/locales/ja.js';

test('ja', async () => {
  const numbers = {"0,0": "0", "999,0": "999", "1000,0": "1,000", "12345,0": "12,345", "1234567.891,2": "1,234,567.89", "-1234.5,1": "-1,234.5", "-0.001,2": "0.00", "10000,0": "10,000"};
  for (const [given, text] of Object.entries(numbers)) assert.equal(formatNumber(...given.split(',').map(Number)), text, given);
  const dates = {"2024-05-01": "2024年5月1日", "2024-12-31": "2024年12月31日", "1999-02-20": "1999年2月20日", "2025-08-11": "2025年8月11日"};
  for (const [day, text] of Object.entries(dates)) assert.equal(formatDate(new Date(`${day}T23:30:00Z`)), text);
  const times = {"00:05": "00:05", "12:00": "12:00", "13:07": "13:07", "23:59": "23:59", "09:30": "09:30"};
  for (const [time, text] of Object.entries(times)) assert.equal(formatTime(new Date(`2024-05-01T${time}:00Z`)), text);
  for (let day = 0; day < 7; day += 1) assert.equal(weekday(new Date(Date.UTC(2024, 4, 5 + day))), ["日曜日", "月曜日", "火曜日", "水曜日", "木曜日", "金曜日", "土曜日"][day]);
  const counts = {"0": "なし", "1": "1個", "2": "2個", "3": "3個", "4": "4個", "5": "5個", "11": "11個", "12": "12個", "13": "13個", "14": "14個", "21": "21個", "22": "22個", "25": "25個", "101": "101個", "111": "111個", "112": "112個", "1002": "1,002個"};
  for (const [n, text] of Object.entries(counts)) assert.equal(countItems(Number(n)), text);
  const now = Date.UTC(2024, 4, 1);
  for (const [minutes, past, future] of [[1, "1分前", "1分後"], [2, "2分前", "2分後"], [5, "5分前", "5分後"], [59, "59分前", "59分後"], [60, "1時間前", "1時間後"], [150, "2時間前", "2時間後"], [1380, "23時間前", "23時間後"], [1440, "1日前", "1日後"], [10079, "6日前", "6日後"], [10080, "1週間前", "1週間後"], [30240, "3週間前", "3週間後"], [524160, "52週間前", "52週間後"]]) {
    assert.equal(relative(now, now - minutes * 60_000), past);
    assert.equal(relative(now, now + minutes * 60_000), future);
  }
  assert.equal(relative(now, now), "今");
  assert.equal(relative(now, now - 29_000), "今");
  assert.equal(relative(new Date(now), new Date(now + 31_000)), "1分後");
  assert.deepEqual([[], ['a'], ['a', 'b'], ['a', 'b', 'c'], ['a', 'b', 'c', 'd']].map(joinList), ["", "a", "a、b", "a、b、c", "a、b、c、d"]);
  assert.equal(quoted('x'), "「x」");
  assert.deepEqual([1, 2, 5, 12, 21, 22, 0].map(plural), [0, 0, 0, 0, 0, 0, 0]);
});
