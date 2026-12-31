#!/bin/sh
# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
cat > /app/textkit/cases.js <<'END_OF_FILE'
export function words(text) {
  return text.match(/\p{Lu}+(?!\p{Ll})(?=\p{Lu}|[^\p{L}\p{N}]|$)|\p{Lu}*[\p{Ll}\p{Lo}\p{Lm}\p{Lt}\p{N}]+|\p{Lu}+/gu)?.flatMap(split) ?? [];
}

function split(piece) {
  const found = /^(\p{Lu}+)(\p{Lu}\p{Ll}.*)$/u.exec(piece);
  return found ? [found[1], found[2]] : [piece];
}

const large = (word) => word.charAt(0).toUpperCase() + word.slice(1).toLowerCase();

export function camel(text) {
  const all = pascal(text);
  const [first] = words(text);
  return first ? first.toLowerCase() + all.slice(first.length) : '';
}

export function pascal(text) {
  return words(text).map(large).join('');
}

export function snake(text) {
  return words(text).join('_').toLowerCase();
}

export function kebab(text) {
  return words(text).join('-').toLowerCase();
}

export function constant(text) {
  return words(text).join('_').toUpperCase();
}

const SMALL = new Set('a an and at by for in of on or the to'.split(' '));

export function title(text) {
  const parts = text.split(/(\s+)/);
  const real = parts.map((part, at) => (/\S/.test(part) ? at : -1)).filter((at) => at >= 0);
  return parts
    .map((part, at) => {
      const inside = at !== real[0] && at !== real.at(-1);
      if (inside && SMALL.has(part.toLowerCase())) return part.toLowerCase();
      const [first = ''] = part;
      return first.toUpperCase() + part.slice(first.length);
    })
    .join('');
}
END_OF_FILE
cat > /app/textkit/html.js <<'END_OF_FILE'
const SIGNS = { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' };
const NAMES = { amp: '&', lt: '<', gt: '>', quot: '"', apos: "'", nbsp: '\u00a0', copy: '©', hellip: '…' };

export function escapeHtml(text) {
  return String(text).replace(/[&<>"']/g, (sign) => SIGNS[sign]);
}

export function unescapeHtml(text) {
  return text.replace(/&(?:#(\d{1,7})|#[xX]([0-9a-fA-F]{1,6})|([a-z]+));/g, (whole, decimal, hex, name) => {
    if (name) return Object.hasOwn(NAMES, name) ? NAMES[name] : whole;
    const code = decimal ? Number(decimal) : parseInt(hex, 16);
    const fits = code > 0 && code <= 0x10ffff && !(code >= 0xd800 && code <= 0xdfff);
    return fits ? String.fromCodePoint(code) : whole;
  });
}

class Html {
  constructor(text) {
    this.text = text;
  }
  toString() {
    return this.text;
  }
}

export function raw(text) {
  return new Html(String(text));
}

function part(value) {
  if (value === null || value === undefined || value === false) return '';
  if (Array.isArray(value)) return value.map(part).join('');
  return value instanceof Html ? value.text : escapeHtml(value);
}

export function html(texts, ...values) {
  return raw(texts.map((text, at) => text + (at < values.length ? part(values[at]) : '')).join(''));
}

export function stripTags(text) {
  const bare = text
    .replace(/<!--[^]*?(?:-->|$)/g, '')
    .replace(/<(script|style)\b[^>]*>[^]*?<\/\1\s*>/gi, '')
    .replace(/<br\s*\/?>|<\/(?:p|div|li|h[1-6])\s*>/gi, '\n')
    .replace(/<\/?[a-zA-Z](?:"[^"]*"|'[^']*'|[^"'>])*>/g, '');
  return unescapeHtml(bare).trim();
}
END_OF_FILE
cat > /app/textkit/templates.js <<'END_OF_FILE'
const escape = (text) =>
  text.replace(/[&<>"']/g, (sign) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[sign]);

function find(scopes, name) {
  const [first, ...rest] = name.split('.');
  for (const scope of scopes) {
    let value;
    if (first === 'this' && 'item' in scope) value = scope.item;
    else if (first.startsWith('@') && scope.about && Object.hasOwn(scope.about, first)) value = scope.about[first];
    else if (has(scope.item, first)) value = scope.item[first];
    else continue;
    return rest.reduce((inner, step) => (has(inner, step) ? inner[step] : undefined), value);
  }
  return undefined;
}

const has = (value, name) => value !== null && value !== undefined && typeof value !== 'string' && Object.hasOwn(Object(value), name);
const isTrue = (value) => (Array.isArray(value) ? value.length > 0 : Boolean(value));
const run = (nodes, scopes) => nodes.map((node) => node(scopes)).join('');
const show = (value) => (value === null || value === undefined ? '' : String(value));

function block(open) {
  const { kind, name, then, otherwise } = open;
  if (kind === 'if') return (scopes) => run(isTrue(find(scopes, name)) ? then : otherwise, scopes);
  return (scopes) => {
    const list = find(scopes, name);
    if (!Array.isArray(list) || list.length === 0) return run(otherwise, scopes);
    return list
      .map((item, at) => {
        const about = { '@index': at, '@first': at === 0, '@last': at === list.length - 1 };
        return run(then, [{ item, about }, ...scopes]);
      })
      .join('');
  };
}

export function compile(source) {
  const root = { then: [], otherwise: [], nodes: null };
  root.nodes = root.then;
  const stack = [root];
  let at = 0;
  for (const found of source.matchAll(/\{\{\{\s*([^{}]*?)\s*\}\}\}|\{\{\s*([^{}]*?)\s*\}\}/g)) {
    const top = stack.at(-1);
    const text = source.slice(at, found.index);
    top.nodes.push(() => text);
    at = found.index + found[0].length;
    const fail = (why) => {
      throw new Error(`line ${source.slice(0, found.index).split('\n').length}: ${why}`);
    };
    const inside = found[2];
    if (inside === undefined) {
      top.nodes.push((scopes) => show(find(scopes, found[1])));
    } else if (inside.startsWith('#')) {
      const [, kind, name] = /^#\s*(\S+)\s+(\S+)$/.exec(inside) ?? fail(`can't read {{${inside}}}`);
      if (kind !== 'if' && kind !== 'each') fail(`there is no block ${kind}`);
      const open = { kind, name, then: [], otherwise: [], nodes: null, fail };
      open.nodes = open.then;
      stack.push(open);
    } else if (inside === 'else') {
      if (stack.length === 1 || top.nodes === top.otherwise) fail('else without a block');
      top.nodes = top.otherwise;
    } else if (inside.startsWith('/')) {
      const name = inside.slice(1).trim();
      if (stack.length === 1 || top.kind !== name) fail(`nothing to close with ${name}`);
      stack.pop();
      stack.at(-1).nodes.push(block(top));
    } else {
      top.nodes.push((scopes) => escape(show(find(scopes, inside))));
    }
  }
  if (stack.length > 1) stack.at(-1).fail(`${stack.at(-1).kind} is never closed`);
  const rest = source.slice(at);
  root.nodes.push(() => rest);
  return (data = {}) => run(root.then, [{ item: data }]);
}
END_OF_FILE
cat > /app/textkit/shorten.js <<'END_OF_FILE'
const segmenter = new Intl.Segmenter('en', { granularity: 'grapheme' });
const signs = (text) => Array.from(segmenter.segment(text), (part) => part.segment);

export function truncate(text, most, end = '…') {
  const all = signs(text);
  if (all.length <= most) return text;
  const room = most - signs(end).length;
  if (room < 0) return all.slice(0, most).join('');
  let cut = room;
  for (let at = room; at > most / 2; at -= 1) {
    if (/^\s/.test(all[at])) {
      cut = at;
      break;
    }
  }
  return all.slice(0, cut).join('').trimEnd() + end;
}

export function middle(text, most) {
  const all = signs(text);
  if (all.length <= most) return text;
  if (most < 1) return '';
  const room = most - 1;
  const back = Math.floor(room / 2);
  return `${all.slice(0, room - back).join('')}…${back ? all.slice(-back).join('') : ''}`;
}

export function initials(name, most = 2) {
  const words = name.split(/\s+/).filter(Boolean);
  const wanted = words.length > most ? [...words.slice(0, most - 1), words.at(-1)] : words;
  return wanted.slice(0, most).map((word) => signs(word)[0].toUpperCase()).join('');
}

export function pad(text, width, side = 'end') {
  const room = Math.max(0, width - signs(text).length);
  const before = side === 'start' ? room : side === 'both' ? Math.floor(room / 2) : 0;
  return ' '.repeat(before) + text + ' '.repeat(room - before);
}
END_OF_FILE
cat > /app/textkit/diffs.js <<'END_OF_FILE'
const linesOf = (text) => (text === '' ? [] : text.replace(/\n$/, '').split('\n'));

export function diffLines(before, after) {
  const a = linesOf(before);
  const b = linesOf(after);
  const most = Array.from({ length: a.length + 1 }, () => new Uint32Array(b.length + 1));
  for (let i = a.length - 1; i >= 0; i -= 1) {
    for (let j = b.length - 1; j >= 0; j -= 1) {
      most[i][j] = a[i] === b[j] ? most[i + 1][j + 1] + 1 : Math.max(most[i + 1][j], most[i][j + 1]);
    }
  }
  const found = [];
  let added = [];
  let [i, j] = [0, 0];
  while (i < a.length || j < b.length) {
    if (i < a.length && j < b.length && a[i] === b[j]) {
      found.push(...added, { kind: 'same', text: a[i] });
      added = [];
      i += 1;
      j += 1;
    } else if (j >= b.length || (i < a.length && most[i + 1][j] >= most[i][j + 1])) {
      found.push({ kind: 'gone', text: a[i] });
      i += 1;
    } else {
      added.push({ kind: 'new', text: b[j] });
      j += 1;
    }
  }
  return [...found, ...added];
}

const span = (start, count) => (count === 1 ? `${start + 1}` : `${count ? start + 1 : start},${count}`);

export function unified(before, after, around = 3) {
  const all = diffLines(before, after);
  const changed = all.map((line, at) => (line.kind === 'same' ? -1 : at)).filter((at) => at >= 0);
  const parts = [];
  for (const at of changed) {
    const last = parts.at(-1);
    const [from, to] = [Math.max(0, at - around), Math.min(all.length, at + around + 1)];
    if (last && from <= last.to) last.to = to;
    else parts.push({ from, to });
  }
  const count = (lines, kind) => lines.filter((line) => line.kind !== kind).length;
  return parts
    .flatMap(({ from, to }) => {
      const [start, some] = [all.slice(0, from), all.slice(from, to)];
      const old = span(count(start, 'new'), count(some, 'new'));
      const now = span(count(start, 'gone'), count(some, 'gone'));
      const signs = { same: ' ', gone: '-', new: '+' };
      return [`@@ -${old} +${now} @@`, ...some.map((line) => signs[line.kind] + line.text)];
    })
    .join('\n');
}

export function patch(before, changes) {
  const old = linesOf(before);
  const out = [];
  let at = 0;
  for (const line of changes === '' ? [] : changes.split('\n')) {
    const head = /^@@ -(\d+)(?:,(\d+))? \+\d+(?:,\d+)? @@/.exec(line);
    if (head) {
      const start = head[2] === '0' ? Number(head[1]) : Number(head[1]) - 1;
      if (start < at || start > old.length) throw new Error(`the part ${line} doesn't fit`);
      out.push(...old.slice(at, start));
      at = start;
    } else if (line[0] === '+') {
      out.push(line.slice(1));
    } else {
      if (at >= old.length || old[at] !== line.slice(1) || !' -'.includes(line[0] ?? 'x')) {
        throw new Error(`line ${at + 1} is not as expected`);
      }
      if (line[0] === ' ') out.push(old[at]);
      at += 1;
    }
  }
  out.push(...old.slice(at));
  return out.length ? out.join('\n') + (before === '' || before.endsWith('\n') ? '\n' : '') : '';
}
END_OF_FILE
