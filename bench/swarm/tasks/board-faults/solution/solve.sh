#!/bin/sh
# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
cat > /app/board/moves.js <<'END_OF_FILE'
export function find(lists, id) {
  for (const [name, ids] of Object.entries(lists)) {
    const index = ids.indexOf(id);
    if (index >= 0) return { name, index };
  }
  return null;
}

export function move(lists, id, to, index) {
  const from = find(lists, id);
  if (!from) throw new Error(`there is no card ${id}`);
  if (!Object.hasOwn(lists, to)) throw new Error(`there is no list ${to}`);
  const left = lists[from.name].filter((other) => other !== id);
  const target = from.name === to ? left : lists[to];
  const place = Math.min(Math.max(0, index), target.length);
  return { ...lists, [from.name]: left, [to]: target.toSpliced(place, 0, id) };
}

export function counts(lists) {
  return Object.fromEntries(Object.entries(lists).map(([name, ids]) => [name, ids.length]));
}
END_OF_FILE
cat > /app/board/history.js <<'END_OF_FILE'
export class History {
  constructor(first, most = 100) {
    this.states = [first];
    this.at = 0;
    this.most = most;
  }

  get now() {
    return this.states[this.at];
  }

  get canUndo() {
    return this.at > 0;
  }

  get canRedo() {
    return this.at < this.states.length - 1;
  }

  push(state) {
    if (Object.is(state, this.now)) return;
    this.states = [...this.states.slice(0, this.at + 1), state].slice(-this.most - 1);
    this.at = this.states.length - 1;
  }

  undo() {
    if (this.canUndo) this.at -= 1;
    return this.now;
  }

  redo() {
    if (this.canRedo) this.at += 1;
    return this.now;
  }
}
END_OF_FILE
cat > /app/board/filters.js <<'END_OF_FILE'
export function parse(query) {
  const conditions = [];
  for (const [, minus, field, quoted, plain] of query.matchAll(/(-)?(?:(label|by|list|before|after):)?(?:"([^"]*)"?|([^\s"]+))/gi)) {
    const value = (quoted ?? plain).toLowerCase();
    if (value) conditions.push({ not: Boolean(minus), field: field?.toLowerCase() ?? 'title', value });
  }
  return conditions;
}

function holds(card, { field, value }) {
  if (field === 'label') return card.labels.some((label) => label.toLowerCase() === value);
  if (field === 'before') return Boolean(card.due) && card.due < value;
  if (field === 'after') return Boolean(card.due) && card.due > value;
  if (field === 'title') return card.title.toLowerCase().includes(value);
  return (card[field] ?? '').toLowerCase() === value;
}

export function filter(cards, query) {
  const conditions = parse(query);
  return cards.filter((card) => conditions.every((condition) => holds(card, condition) !== condition.not));
}
END_OF_FILE
cat > /app/board/ranks.js <<'END_OF_FILE'
const LOW = 96; // One below a: there is nothing at this place.
const HIGH = 123; // One above z.

export function between(before, after) {
  if (before !== null && after !== null && before >= after) throw new Error('the ranks are in the wrong order');
  let start = '';
  let isBelow = after !== null;
  for (let at = 0; ; at += 1) {
    const low = before !== null && before.startsWith(start) && at < before.length ? before.charCodeAt(at) : LOW;
    const high = isBelow && at < after.length ? after.charCodeAt(at) : HIGH;
    // A last letter has to lie between both, and can't be a.
    const [first, last] = [Math.max(low + 1, LOW + 2), high - 1];
    if (first <= last) return start + String.fromCharCode(Math.floor((first + last) / 2));
    const next = low === LOW ? LOW + 1 : low;
    if (next < high) isBelow = false;
    start += String.fromCharCode(next);
  }
}

export function spread(count) {
  let length = 1;
  while (25 * 26 ** (length - 1) < count) length += 1;
  const all = 25 * 26 ** (length - 1);
  return Array.from({ length: count }, (_, at) => {
    // The last letter has 25 values, as it can't be a; the ones before it have 26.
    let left = Math.floor(((at + 0.5) * all) / count);
    let text = String.fromCharCode(98 + (left % 25));
    left = Math.floor(left / 25);
    for (let place = 1; place < length; place += 1) {
      text = String.fromCharCode(97 + (left % 26)) + text;
      left = Math.floor(left / 26);
    }
    return text;
  });
}
END_OF_FILE
cat > /app/board/comments.js <<'END_OF_FILE'
const SIGNS = { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' };

export function thread(comments) {
  const known = new Map(comments.map((comment) => [comment.id, { ...comment, replies: [] }]));
  const tops = [];
  for (const comment of known.values()) {
    const parent = isTop(comment, known) ? null : known.get(comment.parent);
    (parent ? parent.replies : tops).push(comment);
  }
  const sort = (list) => list.sort((a, b) => a.at - b.at || (a.id < b.id ? -1 : 1));
  for (const comment of known.values()) sort(comment.replies);
  return sort(tops);
}

function isTop(comment, known) {
  const seen = new Set([comment.id]);
  let least = comment.id;
  for (let above = known.get(comment.parent); above; above = known.get(above.parent)) {
    if (above.id === comment.id) return least === comment.id;
    if (seen.has(above.id)) return false;
    seen.add(above.id);
    if (above.id < least) least = above.id;
  }
  return !known.has(comment.parent);
}

export function format(text) {
  return text
    .replace(/[&<>"']/g, (sign) => SIGNS[sign])
    .replace(/(?<![\w@&#;])@(\w+)/g, '<b>@$1</b>')
    .replace(/\r?\n/g, '<br>');
}

export function render(tree) {
  if (!tree.length) return '';
  return `<ul>${tree.map((comment) => `<li>${format(comment.text)}${render(comment.replies)}</li>`).join('')}</ul>`;
}
END_OF_FILE
cat > /app/board/dues.js <<'END_OF_FILE'
const DAYS = ['sunday', 'monday', 'tuesday', 'wednesday', 'thursday', 'friday', 'saturday'];
const DAY = 86_400_000;
const text = (time) => new Date(time).toISOString().slice(0, 10);
const start = (now) => Date.UTC(now.getUTCFullYear(), now.getUTCMonth(), now.getUTCDate());

export function status(due, now) {
  if (!due) return 'none';
  const days = (Date.parse(`${due}T00:00:00Z`) - start(now)) / DAY;
  if (days < 0) return 'late';
  if (days === 0) return 'today';
  return days <= 3 ? 'soon' : 'later';
}

function real(year, month, day) {
  const time = Date.UTC(year, month - 1, day);
  const found = new Date(time);
  return found.getUTCMonth() === month - 1 && found.getUTCDate() === day ? text(time) : null;
}

export function read(given, now) {
  const words = given.trim().toLowerCase();
  const today = start(now);
  if (words === 'today') return text(today);
  if (words === 'tomorrow') return text(today + DAY);
  const later = /^in (\d{1,4}) (day|week)s?$/.exec(words);
  if (later) return text(today + Number(later[1]) * DAY * (later[2] === 'week' ? 7 : 1));
  const weekday = DAYS.indexOf(words.replace(/^next /, ''));
  if (weekday >= 0) return text(today + ((weekday - now.getUTCDay() + 6) % 7 + 1) * DAY);
  const iso = /^(\d{4})-(\d{2})-(\d{2})$/.exec(words);
  if (iso) return real(Number(iso[1]), Number(iso[2]), Number(iso[3]));
  const short = /^(\d{1,2})\/(\d{1,2})(?:\/(\d{4}))?$/.exec(words);
  if (!short) return null;
  const [month, day] = [Number(short[1]), Number(short[2])];
  if (short[3]) return real(Number(short[3]), month, day);
  for (let year = now.getUTCFullYear(); year < now.getUTCFullYear() + 9; year += 1) {
    const found = real(year, month, day);
    if (found && found >= text(today)) return found;
  }
  return null;
}
END_OF_FILE
cat > /app/board/syncing.js <<'END_OF_FILE'
import { isDeepStrictEqual } from 'node:util';

export function merge(base, mine, theirs) {
  const cards = {};
  const conflicts = [];
  for (const id of new Set([...Object.keys(base), ...Object.keys(mine), ...Object.keys(theirs)])) {
    const [old, own, other] = [base, mine, theirs].map((side) => (Object.hasOwn(side, id) ? side[id] : null));
    if (own && other) {
      cards[id] = mergeCard(id, old ?? {}, own, other, conflicts);
      continue;
    }
    const left = own ?? other;
    if (!left) continue;
    if (!old) cards[id] = left;
    else if (!isDeepStrictEqual(left, old)) {
      cards[id] = left;
      conflicts.push(id);
    }
  }
  return { cards, conflicts: conflicts.sort() };
}

function mergeCard(id, old, own, other, conflicts) {
  const card = {};
  for (const field of new Set([...Object.keys(own), ...Object.keys(other), ...Object.keys(old)])) {
    const [was, one, two] = [old[field], own[field], other[field]];
    const value = isDeepStrictEqual(one, was) ? two : one;
    if (value !== undefined) card[field] = value;
    if (![two, was].some((known) => isDeepStrictEqual(one, known)) && !isDeepStrictEqual(two, was)) {
      conflicts.push(`${id}.${field}`);
    }
  }
  return card;
}
END_OF_FILE
cat > /app/board/rights.js <<'END_OF_FILE'
const ROLES = ['viewer', 'editor', 'owner'];
const NEEDS = { read: 'viewer', write: 'editor', share: 'owner', delete: 'owner', name: 'viewer' };
const own = (table, key) => (table && Object.hasOwn(table, key) ? table[key] : undefined);
const strength = (role) => ROLES.indexOf(role);

export function roleOn(state, person, card) {
  if (state.removed.includes(person)) return null;
  if (card !== undefined && !Object.hasOwn(state.cards, card)) throw new Error(`there is no card ${card}`);
  const roles = [own(state.people, person), card === undefined ? undefined : own(state.cards[card], person)];
  return ROLES.findLast((role) => roles.includes(role)) ?? null;
}

export function can(state, person, action, card) {
  if (!Object.hasOwn(NEEDS, action)) throw new Error(`there is no action ${action}`);
  if (action === 'name' && !state.removed.includes(person)) {
    if (Object.values(state.cards).some((people) => own(people, person))) return true;
  }
  return strength(roleOn(state, person, card)) >= strength(NEEDS[action]);
}

export function invite(state, by, person, role, card) {
  if (!ROLES.includes(role)) throw new Error(`there is no role ${role}`);
  if (!can(state, by, 'share', card) || strength(role) > strength(roleOn(state, by, card))) {
    throw new Error(`${by} can't share this`);
  }
  const removed = state.removed.filter((other) => other !== person);
  if (card === undefined) return { ...state, removed, people: { ...state.people, [person]: role } };
  return { ...state, removed, cards: { ...state.cards, [card]: { ...state.cards[card], [person]: role } } };
}
END_OF_FILE
