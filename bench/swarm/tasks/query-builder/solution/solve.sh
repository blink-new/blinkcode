#!/bin/sh
# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
cat > /app/sql/conditions.js <<'END_OF_FILE'
const SIGNS = { eq: '=', ne: '<>', gt: '>', gte: '>=', lt: '<', lte: '<=', like: 'LIKE' };

function quote(name) {
  return name.split('.').map((part) => {
    if (!part) throw new Error('a name is empty');
    return `"${part.replaceAll('"', '""')}"`;
  }).join('.');
}

const join = (parts, word, none) => {
  if (!parts.length) return { text: none, values: [], count: 1 };
  if (parts.length === 1) return parts[0];
  const texts = parts.map((part) => (part.count > 1 ? `(${part.text})` : part.text));
  return { text: texts.join(` ${word} `), values: parts.flatMap((part) => part.values), count: parts.length };
};

function one(name, operator, value) {
  if (value === undefined) throw new Error(`${name} has no value`);
  const single = (text, values) => ({ text: `${quote(name)} ${text}`, values, count: 1 });
  if (value === null && operator === 'eq') return single('IS NULL', []);
  if (value === null && operator === 'ne') return single('IS NOT NULL', []);
  if (operator === 'in' || operator === 'notIn') {
    if (!value.length) return { text: operator === 'in' ? '1 = 0' : '1 = 1', values: [], count: 1 };
    const marks = value.map(() => '?').join(', ');
    return single(`${operator === 'in' ? 'IN' : 'NOT IN'} (${marks})`, [...value]);
  }
  if (operator === 'between') return single('BETWEEN ? AND ?', [value[0], value[1]]);
  if (!Object.hasOwn(SIGNS, operator)) throw new Error(`there is no operator ${operator}`);
  return single(`${SIGNS[operator]} ?`, [value]);
}

function field(name, value) {
  if (Array.isArray(value)) return [one(name, 'in', value)];
  const isPlain = value !== null && typeof value === 'object' && Object.getPrototypeOf(value) === Object.prototype;
  if (!isPlain) return [one(name, 'eq', value)];
  return Object.entries(value).map(([operator, inner]) => one(name, operator, inner));
}

function build(condition) {
  const parts = Object.entries(condition).flatMap(([name, value]) => {
    if (name === 'or') return [join(value.map(build), 'OR', '1 = 0')];
    if (name === 'and') return [join(value.map(build), 'AND', '1 = 1')];
    if (name === 'not') {
      const inner = build(value);
      return [{ text: `NOT (${inner.text})`, values: inner.values, count: 1 }];
    }
    return field(name, value);
  });
  return join(parts, 'AND', '1 = 1');
}

export function where(condition = {}) {
  const { text, values } = build(condition);
  return { text, values };
}
END_OF_FILE
cat > /app/sql/selects.js <<'END_OF_FILE'
function quote(name) {
  return name.split('.').map((part, at, all) => {
    if (!part) throw new Error('a name is empty');
    return part === '*' && at === all.length - 1 ? '*' : `"${part.replaceAll('"', '""')}"`;
  }).join('.');
}

function named(text) {
  const found = /^(.*\S)\s+as\s+(\S.*)$/i.exec(text.trim());
  return found ? `${quote(found[1])} AS ${quote(found[2])}` : quote(text.trim());
}

function raw(text, values) {
  if (text.split('?').length - 1 !== values.length) throw new Error(`${text} needs another number of values`);
  return { text, values };
}

const START = { table: '', columns: [], isDistinct: false, joins: [], wheres: [], groups: [], havings: [], orders: [], limits: null };

class Select {
  constructor(state) {
    this.state = state;
  }

  with(more) {
    return new Select({ ...this.state, ...more });
  }

  columns(...names) {
    return this.with({ columns: [...this.state.columns, ...names.map(named)] });
  }

  distinct() {
    return this.with({ isDistinct: true });
  }

  join(table, left, right, kind = 'JOIN') {
    return this.with({ joins: [...this.state.joins, `${kind} ${named(table)} ON ${quote(left)} = ${quote(right)}`] });
  }

  leftJoin(table, left, right) {
    return this.join(table, left, right, 'LEFT JOIN');
  }

  where(text, ...values) {
    return this.with({ wheres: [...this.state.wheres, raw(text, values)] });
  }

  groupBy(...names) {
    return this.with({ groups: [...this.state.groups, ...names.map(quote)] });
  }

  having(text, ...values) {
    return this.with({ havings: [...this.state.havings, raw(text, values)] });
  }

  orderBy(name, direction = 'asc') {
    const upper = String(direction).toUpperCase();
    if (upper !== 'ASC' && upper !== 'DESC') throw new Error(`${direction} is no direction`);
    return this.with({ orders: [...this.state.orders, quote(name) + (upper === 'DESC' ? ' DESC' : '')] });
  }

  limit(count, offset = 0) {
    if (![count, offset].every((value) => Number.isInteger(value) && value >= 0)) throw new Error('a limit is a whole number');
    return this.with({ limits: offset ? [count, offset] : [count] });
  }

  build() {
    const { table, columns, isDistinct, joins, wheres, groups, havings, orders, limits } = this.state;
    const all = (some) => (some.length > 1 ? some.map((one) => `(${one.text})`) : some.map((one) => one.text)).join(' AND ');
    const text = [
      `SELECT ${isDistinct ? 'DISTINCT ' : ''}${columns.join(', ') || '*'} FROM ${table}`,
      ...joins,
      wheres.length && `WHERE ${all(wheres)}`,
      groups.length && `GROUP BY ${groups.join(', ')}`,
      havings.length && `HAVING ${all(havings)}`,
      orders.length && `ORDER BY ${orders.join(', ')}`,
      limits && (limits.length > 1 ? 'LIMIT ? OFFSET ?' : 'LIMIT ?'),
    ].filter(Boolean).join(' ');
    return { text, values: [...wheres, ...havings].flatMap((one) => one.values).concat(limits ?? []) };
  }
}

export function select(table) {
  return new Select({ ...START, table: named(table) });
}
END_OF_FILE
cat > /app/sql/writes.js <<'END_OF_FILE'
function quote(name) {
  return name.split('.').map((part) => {
    if (!part) throw new Error('a name is empty');
    return `"${part.replaceAll('"', '""')}"`;
  }).join('.');
}

const list = (names) => names.map(quote).join(', ');
const returned = (names) => (names === undefined ? '' : ` RETURNING ${names === '*' ? '*' : list(names)}`);

export function insert(table, rows, { onConflict, returning } = {}) {
  const all = Array.isArray(rows) ? rows : [rows];
  const columns = [...new Set(all.flatMap((row) => Object.keys(row).filter((key) => row[key] !== undefined)))];
  if (!columns.length) throw new Error('there is nothing to insert');
  const values = [];
  const texts = all.map((row) => {
    const marks = columns.map((column) => {
      if (!Object.hasOwn(row, column) || row[column] === undefined) return 'DEFAULT';
      values.push(row[column]);
      return '?';
    });
    return `(${marks.join(', ')})`;
  });
  let text = `INSERT INTO ${quote(table)} (${list(columns)}) VALUES ${texts.join(', ')}`;
  if (onConflict) {
    const sets = (onConflict.update ?? []).map((name) => `${quote(name)} = excluded.${quote(name)}`);
    text += ` ON CONFLICT (${list(onConflict.columns)}) DO ${sets.length ? `UPDATE SET ${sets.join(', ')}` : 'NOTHING'}`;
  }
  return { text: text + returned(returning), values };
}

function where(condition, all) {
  const entries = Object.entries(condition ?? {});
  if (!entries.length) {
    if (all === true) return { text: '', values: [] };
    throw new Error('without a condition this would touch every row');
  }
  const values = [];
  const parts = entries.map(([name, value]) => {
    if (value === undefined) throw new Error(`${name} has no value`);
    if (value === null) return `${quote(name)} IS NULL`;
    values.push(value);
    return `${quote(name)} = ?`;
  });
  return { text: ` WHERE ${parts.join(' AND ')}`, values };
}

export function update(table, changes, condition, { returning, all } = {}) {
  const values = [];
  const sets = Object.entries(changes).filter(([, value]) => value !== undefined).map(([name, value]) => {
    if (value === null) return `${quote(name)} = NULL`;
    const adds = typeof value === 'object' && Object.keys(value).join() === 'add';
    values.push(adds ? value.add : value);
    return `${quote(name)} = ${adds ? `${quote(name)} + ` : ''}?`;
  });
  if (!sets.length) throw new Error('there is nothing to change');
  const limits = where(condition, all);
  return { text: `UPDATE ${quote(table)} SET ${sets.join(', ')}${limits.text}${returned(returning)}`, values: [...values, ...limits.values] };
}

export function remove(table, condition, { returning, all } = {}) {
  const limits = where(condition, all);
  return { text: `DELETE FROM ${quote(table)}${limits.text}${returned(returning)}`, values: limits.values };
}
END_OF_FILE
cat > /app/sql/tables.js <<'END_OF_FILE'
import { isDeepStrictEqual } from 'node:util';

const TYPES = { id: 'INTEGER PRIMARY KEY', text: 'TEXT', int: 'INTEGER', decimal: 'NUMERIC', bool: 'BOOLEAN', time: 'TIMESTAMP', json: 'JSON' };

function quote(name) {
  if (!name) throw new Error('a name is empty');
  return `"${name.replaceAll('"', '""')}"`;
}

function full(column) {
  if (typeof column !== 'string') return { ...column };
  const found = /^(\w+)([!?]?)$/.exec(column);
  if (!found) throw new Error(`there is no type ${column}`);
  return { type: found[1], ...(found[2] === '!' ? { required: true } : {}) };
}

function literal(value) {
  if (value === 'now()') return 'CURRENT_TIMESTAMP';
  if (typeof value === 'string') return `'${value.replaceAll("'", "''")}'`;
  return String(value).toUpperCase();
}

function target(references) {
  const { to, cascade } = typeof references === 'string' ? { to: references } : references;
  const [table, column] = to.split('.');
  return `REFERENCES ${quote(table)} (${quote(column)})${cascade ? ' ON DELETE CASCADE' : ''}`;
}

function define(name, column) {
  const about = full(column);
  if (!Object.hasOwn(TYPES, about.type)) throw new Error(`there is no type ${about.type}`);
  return [
    quote(name),
    TYPES[about.type],
    about.required && 'NOT NULL',
    about.unique && 'UNIQUE',
    about.default !== undefined && `DEFAULT ${literal(about.default)}`,
    about.references && target(about.references),
    about.check && `CHECK (${about.check})`,
  ].filter(Boolean).join(' ');
}

export function createTable(name, columns, { ifNotExists, primaryKey } = {}) {
  const parts = Object.entries(columns).map(([column, about]) => define(column, about));
  if (!parts.length) throw new Error('a table has at least one column');
  if (primaryKey) parts.push(`PRIMARY KEY (${primaryKey.map(quote).join(', ')})`);
  return `CREATE TABLE ${ifNotExists ? 'IF NOT EXISTS ' : ''}${quote(name)} (${parts.join(', ')})`;
}

export function diffTables(before, after) {
  const made = Object.keys(after).filter((name) => !Object.hasOwn(before, name));
  const gone = Object.keys(before).filter((name) => !Object.hasOwn(after, name));
  const changes = Object.keys(after).filter((name) => Object.hasOwn(before, name)).flatMap((name) => changesOf(name, before[name], after[name]));
  return [...made.map((name) => createTable(name, after[name])), ...changes, ...gone.map((name) => `DROP TABLE ${quote(name)}`)];
}

function changesOf(table, before, after) {
  const added = [];
  for (const [name, column] of Object.entries(after)) {
    const about = full(column);
    if (Object.hasOwn(before, name)) {
      if (!isDeepStrictEqual(clean(full(before[name])), clean(about))) throw new Error(`${table}.${name} was changed`);
      continue;
    }
    if (about.required && about.default === undefined) throw new Error(`${table}.${name} needs a default`);
    added.push(`ALTER TABLE ${quote(table)} ADD COLUMN ${define(name, column)}`);
  }
  const dropped = Object.keys(before).filter((name) => !Object.hasOwn(after, name));
  return [...added, ...dropped.map((name) => `ALTER TABLE ${quote(table)} DROP COLUMN ${quote(name)}`)];
}

const clean = (about) => Object.fromEntries(Object.entries(about).filter(([, value]) => value !== undefined && value !== false));
END_OF_FILE
cat > /app/sql/reading.js <<'END_OF_FILE'
function* pieces(text) {
  let at = 0;
  let plain = 0;
  const closing = (end, from) => {
    const found = text.indexOf(end, from);
    if (found < 0) throw new Error(`${text.slice(at, at + 10)} is never closed`);
    return found + end.length;
  };
  const endOf = () => {
    const sign = text[at];
    if (sign === "'" || sign === '"') {
      let end = closing(sign, at + 1);
      while (text[end] === sign) end = closing(sign, end + 1);
      return ['quote', end];
    }
    if (text.startsWith('--', at)) {
      const end = text.indexOf('\n', at);
      return ['comment', end < 0 ? text.length : end];
    }
    if (text.startsWith('/*', at)) return ['comment', endOfBlock()];
    const tag = sign === '$' && !/[\w$]/.test(text[at - 1] ?? '') && /^\$(?:[A-Za-z_]\w*)?\$/.exec(text.slice(at));
    return tag ? ['quote', closing(tag[0], at + tag[0].length)] : null;
  };
  const endOfBlock = () => {
    let depth = 0;
    for (let place = at; place < text.length; place += 1) {
      const two = text.slice(place, place + 2);
      if (two !== '/*' && two !== '*/') continue;
      depth += two === '/*' ? 1 : -1;
      place += 1;
      if (depth === 0) return place + 1;
    }
    throw new Error('a comment is never closed');
  };
  while (at < text.length) {
    const found = endOf();
    if (!found) {
      at += 1;
      continue;
    }
    if (plain < at) yield { kind: 'plain', text: text.slice(plain, at) };
    yield { kind: found[0], text: text.slice(at, found[1]) };
    [at, plain] = [found[1], found[1]];
  }
  if (plain < at) yield { kind: 'plain', text: text.slice(plain) };
}

export function split(text) {
  const found = [];
  let [now, isReal] = ['', false];
  const end = () => {
    if (isReal) found.push(now.trim());
    [now, isReal] = ['', false];
  };
  for (const piece of pieces(text)) {
    if (piece.kind !== 'plain') {
      now += piece.text;
      isReal ||= piece.kind === 'quote';
      continue;
    }
    piece.text.split(';').forEach((part, at) => {
      if (at) end();
      now += part;
      isReal ||= part.trim() !== '';
    });
  }
  end();
  return found;
}

export function minify(text) {
  let out = '';
  let gap = false;
  const add = (more) => {
    out += (gap && out ? ' ' : '') + more;
    gap = false;
  };
  for (const { kind, text: some } of pieces(text)) {
    if (kind === 'comment') gap = true;
    else if (kind === 'quote') add(some);
    else {
      for (const [word] of some.matchAll(/\s+|\S+/g)) {
        if (/\s/.test(word)) gap = true;
        else add(word);
      }
    }
  }
  return out;
}

export function placeholders(text) {
  let count = 0;
  const number = (found) => {
    if (found === '??') return '?';
    count += 1;
    return `$${count}`;
  };
  return Array.from(pieces(text), (piece) => (piece.kind === 'plain' ? piece.text.replace(/\?\??/g, number) : piece.text)).join('');
}
END_OF_FILE
