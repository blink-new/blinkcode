// Looks at the built site: every link and picture of ours leads somewhere, every page can be found
// and shown by others, and nothing is loaded from elsewhere.
import { existsSync, readdirSync, readFileSync, statSync } from 'node:fs';
import { join } from 'node:path';

const root = new URL('../dist/', import.meta.url).pathname;
const home = 'https://blink-new.github.io/blinkcode/';
const faults = [];
const files = readdirSync(root, { recursive: true }).filter((name) => name.endsWith('.html'));
const read = (name) => readFileSync(join(root, name), 'utf8');
const ids = (html) => new Set([...html.matchAll(/\sid="([^"]+)"/g)].map((found) => found[1]));

/** The file behind an address of this site. */
function target(path) {
  const file = join(root, decodeURIComponent(path));
  return existsSync(file) && statSync(file).isDirectory() ? join(file, 'index.html') : file;
}

for (const name of files) {
  const html = read(name);
  const here = new URL(name.replace(/index\.html$/, ''), home);
  const say = (fault) => faults.push(`${name}: ${fault}`);
  for (const [, address] of html.matchAll(/<(?:a|link|img|script|source)\b[^>]*?\s(?:href|src)="([^"]+)"/g)) {
    const url = new URL(address.replaceAll('&amp;', '&'), here);
    if (!url.href.startsWith(home)) {
      if (url.origin === new URL(home).origin) say(`${address} leads out of /blinkcode/`);
      continue;
    }
    // The page for what isn't there names an address for itself, and nobody is sent to it.
    if (name === '404.html' && url.href === `${home}404/`) continue;
    const file = target(url.pathname.slice('/blinkcode/'.length));
    if (!existsSync(file)) say(`${address} leads nowhere`);
    else if (url.hash && !ids(readFileSync(file, 'utf8')).has(decodeURIComponent(url.hash.slice(1)))) say(`${address}: no such part`);
  }
  for (const [tag, address] of html.matchAll(/<(?:script|img|iframe|source|video|audio)\b[^>]*?\ssrc="(https?:[^"]+)"/g)) {
    if (!address.startsWith(home)) say(`loads something from elsewhere: ${tag}`);
  }
  for (const [tag] of html.matchAll(/<link\b[^>]*rel="(?:stylesheet|preload|preconnect)"[^>]*href="https?:[^"]*"[^>]*>/g)) say(`loads something from elsewhere: ${tag}`);
  if (name === '404.html') continue;
  const meta = (key) => new RegExp(`<meta (?:property|name)="${key}" content="([^"]+)"`).exec(html)?.[1];
  const words = meta('description') ?? '';
  if (words.length < 70 || words.length > 200) say(`the description has ${words.length} letters, and 70 to 200 are shown`);
  if (!html.includes(`<link rel="canonical" href="${here.href}"`)) say('no canonical address');
  const picture = meta('og:image');
  if (!picture?.startsWith(home) || !existsSync(target(picture.slice(home.length)))) say('no picture for links');
  if (!read('../dist/sitemap-0.xml').includes(`<loc>${here.href}</loc>`)) say('not in the sitemap');
}
for (const name of ['llms.txt', 'llms-full.txt', 'sitemap-index.xml']) if (!existsSync(join(root, name))) faults.push(`${name} is missing`);

if (faults.length > 0) {
  console.error(faults.join('\n'));
  process.exit(1);
}
console.log(`${files.length} pages, all links lead somewhere`);
