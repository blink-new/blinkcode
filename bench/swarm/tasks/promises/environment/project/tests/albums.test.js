import assert from 'node:assert/strict';
import { test } from 'node:test';

import { Albums } from '../stores/albums.js';

test('albums', async () => {
  const disk = (files = {}) => ({
    files, reads: 0,
    read(name, done) { this.reads += 1; setTimeout(() => (Object.hasOwn(files, name) ? done(null, files[name]) : done(new Error(`no ${name}`))), name.length % 3); },
    write(name, text, done) { setTimeout(() => { files[name] = text; done(null); }, 1); },
  });
  const all = new Albums(disk());
  await all.save(1, { artist: 'x' });
  assert.deepEqual(await all.load(1), { artist: 'x' });
});
