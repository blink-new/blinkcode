#!/bin/sh
# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
cat > /app/structures/heap.js <<'END_OF_FILE'
export class Heap {
  #compare;
  #all = [];
  #places = new Map();
  #count = 0;

  constructor(compare, items = []) {
    this.#compare = compare;
    for (const item of items) this.#add(item);
    for (let at = (this.#all.length >> 1) - 1; at >= 0; at -= 1) this.#down(at);
  }

  get size() {
    return this.#all.length;
  }

  push(item) {
    this.#add(item);
    this.#up(this.#all.length - 1);
  }

  peek() {
    return this.#all[0]?.item;
  }

  pop() {
    if (!this.#all.length) return undefined;
    return this.#take(0);
  }

  remove(item) {
    const entry = this.#oldest(item);
    if (!entry) return false;
    this.#take(entry.at);
    return true;
  }

  update(item) {
    for (const entry of [...(this.#places.get(item) ?? [])]) {
      this.#up(entry.at);
      this.#down(entry.at);
    }
  }

  *[Symbol.iterator]() {
    const all = this.#all.toSorted((a, b) => this.#order(a, b));
    for (const { item } of all) yield item;
  }

  #oldest(item) {
    const [first] = this.#places.get(item) ?? [];
    return first;
  }

  #add(item) {
    const entry = { item, age: this.#count, at: this.#all.length };
    this.#count += 1;
    this.#all.push(entry);
    if (!this.#places.has(item)) this.#places.set(item, new Set());
    this.#places.get(item).add(entry);
  }

  #take(at) {
    const entry = this.#all[at];
    const last = this.#all.pop();
    if (last !== entry) {
      this.#all[at] = last;
      last.at = at;
      this.#up(last.at);
      this.#down(last.at);
    }
    const same = this.#places.get(entry.item);
    same.delete(entry);
    if (!same.size) this.#places.delete(entry.item);
    return entry.item;
  }

  #order(a, b) {
    return this.#compare(a.item, b.item) || a.age - b.age;
  }

  #swap(a, b) {
    [this.#all[a], this.#all[b]] = [this.#all[b], this.#all[a]];
    this.#all[a].at = a;
    this.#all[b].at = b;
  }

  #up(from) {
    for (let at = from; at > 0; ) {
      const above = (at - 1) >> 1;
      if (this.#order(this.#all[at], this.#all[above]) >= 0) return;
      this.#swap(at, above);
      at = above;
    }
  }

  #down(from) {
    for (let at = from; ; ) {
      let least = at;
      for (const below of [2 * at + 1, 2 * at + 2]) {
        if (below < this.#all.length && this.#order(this.#all[below], this.#all[least]) < 0) least = below;
      }
      if (least === at) return;
      this.#swap(at, least);
      at = least;
    }
  }
}
END_OF_FILE
cat > /app/structures/trie.js <<'END_OF_FILE'
const node = () => ({ next: new Map(), has: false, value: undefined });

export class Trie {
  #root = node();
  #size = 0;

  get size() {
    return this.#size;
  }

  set(key, value = true) {
    let at = this.#root;
    for (const sign of units(key)) {
      if (!at.next.has(sign)) at.next.set(sign, node());
      at = at.next.get(sign);
    }
    if (!at.has) this.#size += 1;
    at.has = true;
    at.value = arguments.length > 1 ? arguments[1] : value;
    return this;
  }

  get(key) {
    return this.#find(key)?.value;
  }

  has(key) {
    return this.#find(key)?.has ?? false;
  }

  delete(key) {
    const path = [this.#root];
    for (const sign of units(key)) {
      const next = path.at(-1).next.get(sign);
      if (!next) return false;
      path.push(next);
    }
    const last = path.at(-1);
    if (!last.has) return false;
    last.has = false;
    last.value = undefined;
    this.#size -= 1;
    for (let at = path.length - 1; at > 0 && !path[at].has && !path[at].next.size; at -= 1) {
      path[at - 1].next.delete(key[at - 1]);
    }
    return true;
  }

  startingWith(prefix, most = Infinity) {
    const found = [];
    const start = this.#find(prefix);
    const stack = start ? [[prefix, start]] : [];
    while (stack.length && found.length < most) {
      const [key, at] = stack.pop();
      if (at.has) found.push([key, at.value]);
      const signs = [...at.next.keys()].sort().reverse();
      for (const sign of signs) stack.push([key + sign, at.next.get(sign)]);
    }
    return found;
  }

  longestPrefix(text) {
    let at = this.#root;
    let best = at.has ? ['', at.value] : null;
    for (let length = 1; length <= text.length; length += 1) {
      at = at.next.get(text[length - 1]);
      if (!at) break;
      if (at.has) best = [text.slice(0, length), at.value];
    }
    return best;
  }

  complete(prefix) {
    let at = this.#find(prefix);
    if (!at || (!at.has && !at.next.size)) return null;
    let text = prefix;
    while (!at.has && at.next.size === 1) {
      const [[sign, next]] = at.next;
      text += sign;
      at = next;
    }
    return text;
  }

  #find(key) {
    let at = this.#root;
    for (const sign of units(key)) {
      at = at.next.get(sign);
      if (!at) return undefined;
    }
    return at;
  }
}

// The units a text is compared by, and not whole characters: half of one can be a beginning.
const units = (text) => text.split('');
END_OF_FILE
cat > /app/structures/ring.js <<'END_OF_FILE'
function check(size) {
  if (!Number.isInteger(size) || size < 1) throw new RangeError('the size must be a whole number above 0');
  return size;
}

export class Ring {
  #slots;
  #start = 0;
  #length = 0;

  constructor(size) {
    this.#slots = new Array(check(size)).fill(undefined);
  }

  get length() {
    return this.#length;
  }

  get isFull() {
    return this.#length === this.#slots.length;
  }

  #place(index) {
    return (this.#start + index) % this.#slots.length;
  }

  push(...items) {
    const gone = [];
    for (const item of items) {
      if (this.isFull) gone.push(this.shift());
      this.#slots[this.#place(this.#length)] = item;
      this.#length += 1;
    }
    return gone;
  }

  shift() {
    if (!this.#length) return undefined;
    const item = this.#slots[this.#start];
    this.#slots[this.#start] = undefined;
    this.#start = this.#place(1);
    this.#length -= 1;
    return item;
  }

  pop() {
    if (!this.#length) return undefined;
    const place = this.#place(this.#length - 1);
    const item = this.#slots[place];
    this.#slots[place] = undefined;
    this.#length -= 1;
    return item;
  }

  unshift(item) {
    if (this.isFull) return false;
    this.#start = this.#place(this.#slots.length - 1);
    this.#slots[this.#start] = item;
    this.#length += 1;
    return true;
  }

  at(index) {
    const place = index < 0 ? this.#length + index : index;
    return place >= 0 && place < this.#length ? this.#slots[this.#place(place)] : undefined;
  }

  clear() {
    this.#slots.fill(undefined);
    [this.#start, this.#length] = [0, 0];
  }

  toArray() {
    return [...this];
  }

  resize(size) {
    check(size);
    const all = this.toArray();
    const gone = all.splice(0, Math.max(0, all.length - size));
    this.#slots = new Array(size).fill(undefined);
    [this.#start, this.#length] = [0, 0];
    this.push(...all);
    return gone;
  }

  *[Symbol.iterator]() {
    for (let index = 0; index < this.#length; index += 1) yield this.at(index);
  }
}
END_OF_FILE
cat > /app/structures/groups.js <<'END_OF_FILE'
export class Groups {
  #ids = new Map();
  #items = [];
  #parents = [];
  #sizes = [];
  #joined = [];

  constructor(items = []) {
    for (const item of items) this.add(item);
  }

  get count() {
    return this.#items.length - this.#joined.length;
  }

  add(item) {
    if (this.#ids.has(item)) return this;
    this.#ids.set(item, this.#items.length);
    this.#parents.push(this.#items.length);
    this.#sizes.push(1);
    this.#items.push(item);
    return this;
  }

  // Paths aren't shortened, so that a join can be taken back; the smaller tree always goes
  // below the larger one, which keeps them short.
  #root(item) {
    let at = this.#ids.get(item);
    if (at === undefined) return undefined;
    while (this.#parents[at] !== at) at = this.#parents[at];
    return at;
  }

  join(a, b) {
    this.add(a).add(b);
    let [large, small] = [this.#root(a), this.#root(b)];
    if (large === small) return false;
    if (this.#sizes[large] < this.#sizes[small]) [large, small] = [small, large];
    this.#parents[small] = large;
    this.#sizes[large] += this.#sizes[small];
    this.#joined.push({ a, b, small, large });
    return true;
  }

  undo() {
    const last = this.#joined.pop();
    if (!last) return null;
    this.#parents[last.small] = last.small;
    this.#sizes[last.large] -= this.#sizes[last.small];
    return [last.a, last.b];
  }

  same(a, b) {
    const root = this.#root(a);
    return root !== undefined && root === this.#root(b);
  }

  size(item) {
    return this.#sizes[this.#root(item)] ?? 0;
  }

  group(item) {
    const root = this.#root(item);
    return root === undefined ? [] : this.#items.filter((other) => this.#root(other) === root);
  }

  all() {
    const groups = new Map();
    for (const item of this.#items) {
      const root = this.#root(item);
      if (!groups.has(root)) groups.set(root, []);
      groups.get(root).push(item);
    }
    return [...groups.values()];
  }
}
END_OF_FILE
cat > /app/structures/spans.js <<'END_OF_FILE'
function check(start, end) {
  if (!(start < end)) throw new RangeError('a span must end after it starts');
}

export class Spans {
  #all = [];

  // The first piece that ends after this point.
  #from(point) {
    let [low, high] = [0, this.#all.length];
    while (low < high) {
      const middle = (low + high) >> 1;
      if (this.#all[middle][1] > point) high = middle;
      else low = middle + 1;
    }
    return low;
  }

  #cut(start, end, middle) {
    const first = this.#from(start);
    let last = first;
    while (last < this.#all.length && this.#all[last][0] < end) last += 1;
    const pieces = [];
    const [before, after] = [this.#all[first], this.#all[last - 1]];
    if (last > first && before[0] < start) pieces.push([before[0], start, before[2]]);
    pieces.push(...middle);
    if (last > first && after[1] > end) pieces.push([end, after[1], after[2]]);
    this.#all.splice(first, last - first, ...pieces);
    this.#join(Math.max(0, first - 1), first + pieces.length);
  }

  #join(from, to) {
    for (let at = Math.min(to, this.#all.length - 1); at > from; at -= 1) {
      const [before, now] = [this.#all[at - 1], this.#all[at]];
      if (before[1] === now[0] && Object.is(before[2], now[2])) {
        this.#all.splice(at - 1, 2, [before[0], now[1], now[2]]);
      }
    }
  }

  set(start, end, value) {
    check(start, end);
    this.#cut(start, end, [[start, end, value]]);
    return this;
  }

  delete(start, end) {
    check(start, end);
    this.#cut(start, end, []);
  }

  get(point) {
    const piece = this.#all[this.#from(point)];
    return piece && piece[0] <= point ? piece[2] : undefined;
  }

  between(start, end) {
    check(start, end);
    const found = [];
    for (let at = this.#from(start); at < this.#all.length && this.#all[at][0] < end; at += 1) {
      const [from, to, value] = this.#all[at];
      found.push([Math.max(from, start), Math.min(to, end), value]);
    }
    return found;
  }

  gaps(start, end) {
    const found = [];
    let at = start;
    for (const [from, to] of this.between(start, end)) {
      if (from > at) found.push([at, from]);
      at = to;
    }
    if (at < end) found.push([at, end]);
    return found;
  }

  *[Symbol.iterator]() {
    for (const piece of this.#all) yield [...piece];
  }
}
END_OF_FILE
cat > /app/structures/bits.js <<'END_OF_FILE'
function ones(value) {
  let left = value - ((value >>> 1) & 0x55555555);
  left = (left & 0x33333333) + ((left >>> 2) & 0x33333333);
  return (((left + (left >>> 4)) & 0x0f0f0f0f) * 0x01010101) >>> 24;
}

export class Bits {
  constructor(size) {
    if (!Number.isInteger(size) || size < 0) throw new RangeError('the size must be a whole number');
    this.size = size;
    this.words = new Uint32Array(Math.ceil(size / 32));
  }

  static fromHex(text, size) {
    const bits = new Bits(size);
    if (text.length !== bits.words.length * 8 || !/^[0-9a-f]*$/i.test(text)) throw new Error('the text does not fit');
    bits.words.forEach((_, at) => {
      bits.words[at] = parseInt(text.slice(at * 8, at * 8 + 8), 16);
    });
    if (size % 32 && bits.words.at(-1) >>> size % 32) throw new Error('there are members outside');
    return bits;
  }

  check(n) {
    if (!this.fits(n)) throw new RangeError(`${n} is outside`);
  }

  fits(n) {
    return Number.isInteger(n) && n >= 0 && n < this.size;
  }

  add(n) {
    this.check(n);
    this.words[n >>> 5] |= 1 << (n & 31);
    return this;
  }

  delete(n) {
    this.check(n);
    this.words[n >>> 5] &= ~(1 << (n & 31));
    return this;
  }

  toggle(n) {
    this.check(n);
    this.words[n >>> 5] ^= 1 << (n & 31);
    return this;
  }

  has(n) {
    return this.fits(n) && (this.words[n >>> 5] & (1 << (n & 31))) !== 0;
  }

  get count() {
    return this.words.reduce((sum, word) => sum + ones(word), 0);
  }

  clear() {
    this.words.fill(0);
  }

  addRange(start, end) {
    if (start >= end) return this;
    this.check(start);
    this.check(end - 1);
    for (let n = start; n < end; ) {
      if (n % 32 === 0 && n + 32 <= end) {
        this.words[n >>> 5] = 0xffffffff;
        n += 32;
      } else {
        this.add(n);
        n += 1;
      }
    }
    return this;
  }

  next(n) {
    const start = Math.max(0, Math.ceil(n));
    if (start >= this.size) return -1;
    let at = start >>> 5;
    let word = this.words[at] & (0xffffffff << (start & 31));
    while (word === 0) {
      at += 1;
      if (at >= this.words.length) return -1;
      word = this.words[at];
    }
    return at * 32 + 31 - Math.clz32(word & -word);
  }

  union(other) {
    return this.merge(other, Math.max(this.size, other.size), (a, b) => a | b);
  }

  intersect(other) {
    return this.merge(other, Math.max(this.size, other.size), (a, b) => a & b);
  }

  without(other) {
    return this.merge(other, this.size, (a, b) => a & ~b);
  }

  merge(other, size, how) {
    const made = new Bits(size);
    made.words.forEach((_, at) => {
      made.words[at] = how(this.words[at] ?? 0, other.words[at] ?? 0);
    });
    return made;
  }

  equals(other) {
    const length = Math.max(this.words.length, other.words.length);
    return Array.from({ length }, (_, at) => (this.words[at] ?? 0) === (other.words[at] ?? 0)).every(Boolean);
  }

  toHex() {
    return Array.from(this.words, (word) => word.toString(16).padStart(8, '0')).join('');
  }

  *[Symbol.iterator]() {
    for (let n = this.next(0); n >= 0; n = this.next(n + 1)) yield n;
  }
}
END_OF_FILE
