// benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { initials, middle, pad, truncate } from '/app/textkit/shorten.js';

test('shorten', async () => {
  assert.equal(truncate('hello world', 11), 'hello world');
  assert.equal(truncate('hello wonderful world', 17), 'hello wonderful…');
  assert.equal(truncate('hello wonderful world', 16), 'hello wonderful…');
  assert.equal(truncate('hello wonderful world', 10), 'hello won…');
  assert.equal(truncate('a bcdefghijkl', 8), 'a bcdef…');
  assert.equal(truncate('one, two three', 9, ' …'), 'one, tw …');
  assert.equal(truncate('👨‍👩‍👧👨‍👩‍👧👨‍👩‍👧', 2), '👨‍👩‍👧…');
  assert.equal(truncate('👨‍👩‍👧👨‍👩‍👧', 2), '👨‍👩‍👧👨‍👩‍👧');
  assert.equal(truncate('abcdef', 2, '...'), 'ab');
  assert.equal(truncate('abcdef', 3, '...'), '...');
  assert.equal(truncate('abc', 0), '');
  assert.equal(middle('abcdefgh', 5), 'ab…gh');
  assert.equal(middle('abcdefgh', 4), 'ab…h');
  assert.equal(middle('abcdefgh', 1), '…');
  assert.equal(middle('abcdefgh', 2), 'a…');
  assert.equal(middle('abc', 3), 'abc');
  assert.equal(middle('e\u0301e\u0301e\u0301e\u0301', 3), 'e\u0301…e\u0301');
  assert.equal(initials('Ann Mary Lou Smith', 3), 'AMS');
  assert.equal(initials('  ann  lou smith '), 'AS');
  assert.equal(initials('cher'), 'C');
  assert.equal(initials(''), '');
  assert.equal(initials('Ann Smith', 1), 'S');
  assert.equal(initials('élan vital'), 'ÉV');
  assert.equal(pad('ab', 5, 'both'), ' ab  ');
  assert.equal(pad('👍', 3, 'start'), '  👍');
  assert.equal(pad('abc', 2), 'abc');
});
