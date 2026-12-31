#!/bin/sh
# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
cat > /app/lazy/cutting.js <<'END_OF_FILE'
export function* take(items, count) {
  let left = count;
  if (left <= 0) return;
  for (const item of items) {
    left -= 1;
    yield item;
    if (left <= 0) return;
  }
}

export function* drop(items, count) {
  let left = count;
  for (const item of items) {
    if (left > 0) left -= 1;
    else yield item;
  }
}

export function* takeWhile(items, test) {
  let at = 0;
  for (const item of items) {
    if (!test(item, at)) return;
    yield item;
    at += 1;
  }
}

export function* dropWhile(items, test) {
  let at = 0;
  let drops = true;
  for (const item of items) {
    drops &&= Boolean(test(item, at));
    at += 1;
    if (!drops) yield item;
  }
}

const check = (size) => {
  if (!(size >= 1)) throw new RangeError('the size must be at least 1');
};

export function* chunk(items, size) {
  check(size);
  let some = [];
  for (const item of items) {
    some.push(item);
    if (some.length === size) {
      yield some;
      some = [];
    }
  }
  if (some.length) yield some;
}

export function* slide(items, size) {
  check(size);
  const some = [];
  for (const item of items) {
    some.push(item);
    if (some.length > size) some.shift();
    if (some.length === size) yield [...some];
  }
}
END_OF_FILE
cat > /app/lazy/joining.js <<'END_OF_FILE'
const open = (many) => many.map((items) => items[Symbol.iterator]());

export function* zip(...many) {
  const all = open(many);
  const done = new Set();
  try {
    while (all.length) {
      const row = [];
      for (const one of all) {
        const step = one.next();
        if (step.done) {
          done.add(one);
          return;
        }
        row.push(step.value);
      }
      yield row;
    }
  } finally {
    for (const one of all) if (!done.has(one)) one.return?.();
  }
}

export function* zipLongest(filler, ...many) {
  const all = open(many);
  const done = new Set();
  try {
    while (done.size < all.length) {
      const row = all.map((one) => {
        if (done.has(one)) return filler;
        const step = one.next();
        if (step.done) done.add(one);
        return step.done ? filler : step.value;
      });
      if (done.size < all.length) yield row;
    }
  } finally {
    for (const one of all) if (!done.has(one)) one.return?.();
  }
}

export function* interleave(...many) {
  let all = open(many);
  try {
    while (all.length) {
      for (const one of [...all]) {
        const step = one.next();
        if (step.done) all = all.filter((other) => other !== one);
        else yield step.value;
      }
    }
  } finally {
    for (const one of all) one.return?.();
  }
}

export function* product(...many) {
  if (!many.length) {
    yield [];
    return;
  }
  const [first, ...rest] = many;
  const kept = rest.map((items) => [...items]);
  function* tails(at) {
    if (at === kept.length) yield [];
    else for (const item of kept[at]) for (const tail of tails(at + 1)) yield [item, ...tail];
  }
  if (kept.some((items) => !items.length)) return;
  for (const item of first) for (const tail of tails(0)) yield [item, ...tail];
}

export function* merge(compare, ...many) {
  const all = open(many);
  let heads = [];
  try {
    for (const one of all) {
      const step = one.next();
      if (!step.done) heads.push({ one, value: step.value });
    }
    while (heads.length) {
      const best = heads.reduce((low, head) => (compare(head.value, low.value) < 0 ? head : low));
      yield best.value;
      const step = best.one.next();
      if (step.done) heads = heads.filter((head) => head !== best);
      else best.value = step.value;
    }
  } finally {
    for (const { one } of heads) one.return?.();
  }
}
END_OF_FILE
cat > /app/lazy/grouping.js <<'END_OF_FILE'
const itself = (item) => item;

export function* groupRuns(items, key = itself) {
  let run = null;
  for (const item of items) {
    const now = key(item);
    if (run && Object.is(run[0], now)) {
      run[1].push(item);
      continue;
    }
    if (run) yield run;
    run = [now, [item]];
  }
  if (run) yield run;
}

export function* unique(items, key = itself) {
  const seen = new Set();
  for (const item of items) {
    const now = key(item);
    if (seen.has(now)) continue;
    seen.add(now);
    yield item;
  }
}

export function partition(items, test) {
  const both = [[], []];
  for (const item of items) both[test(item) ? 0 : 1].push(item);
  return both;
}

export function countBy(items, key = itself) {
  const counts = new Map();
  for (const item of items) {
    const now = key(item);
    counts.set(now, (counts.get(now) ?? 0) + 1);
  }
  return counts;
}

export function indexBy(items, key = itself) {
  const found = new Map();
  for (const item of items) found.set(key(item), item);
  return found;
}

export function top(items, count, compare = (a, b) => (a < b ? -1 : a > b ? 1 : 0)) {
  const best = [];
  for (const item of items) {
    let [low, high] = [0, best.length];
    while (low < high) {
      const middle = (low + high) >> 1;
      if (compare(best[middle], item) >= 0) low = middle + 1;
      else high = middle;
    }
    if (low >= count) continue;
    best.splice(low, 0, item);
    if (best.length > count) best.pop();
  }
  return best;
}
END_OF_FILE
cat > /app/lazy/sharing.js <<'END_OF_FILE'
export function tee(items, count = 2) {
  const source = items[Symbol.iterator]();
  let ended = false;
  let open = count;
  // One linked list: what nobody holds any more is freed by itself.
  const node = () => ({ step: null, next: null });
  const start = node();
  function one() {
    let at = start;
    let left = false;
    const leave = () => {
      if (left) return;
      left = true;
      at = null;
      open -= 1;
      if (open === 0 && !ended) source.return?.();
    };
    return {
      next() {
        if (left) return { value: undefined, done: true };
        if (!at.step) {
          at.step = ended ? { value: undefined, done: true } : source.next();
          if (at.step.done) ended = true;
          at.next = node();
        }
        const { step } = at;
        if (step.done) {
          leave();
          return { value: undefined, done: true };
        }
        at = at.next;
        return { value: step.value, done: false };
      },
      return(value) {
        leave();
        return { value, done: true };
      },
      [Symbol.iterator]() {
        return this;
      },
    };
  }
  return Array.from({ length: count }, one);
}

export function peekable(items) {
  const source = items[Symbol.iterator]();
  const waiting = [];
  return {
    next() {
      return waiting.length ? waiting.pop() : source.next();
    },
    peek() {
      if (!waiting.length) waiting.push(source.next());
      return waiting.at(-1);
    },
    push(value) {
      waiting.push({ value, done: false });
    },
    return(value) {
      source.return?.();
      return { value, done: true };
    },
    [Symbol.iterator]() {
      return this;
    },
  };
}

export function replay(items) {
  const source = items[Symbol.iterator]();
  const known = [];
  let ended = false;
  return {
    *[Symbol.iterator]() {
      for (let at = 0; ; at += 1) {
        if (at === known.length) {
          if (ended) return;
          const step = source.next();
          if (step.done) {
            ended = true;
            return;
          }
          known.push(step.value);
        }
        yield known[at];
      }
    },
  };
}
END_OF_FILE
cat > /app/lazy/making.js <<'END_OF_FILE'
export function range(start, end, step = 1) {
  const [from, to] = end === undefined ? [0, start] : [start, end];
  if (step === 0) throw new RangeError('the step must not be 0');
  const length = Math.max(0, Math.ceil((to - from) / step));
  return {
    length,
    at(index) {
      const place = index < 0 ? length + index : index;
      return place >= 0 && place < length ? from + place * step : undefined;
    },
    includes(value) {
      const place = Math.round((value - from) / step);
      return place >= 0 && place < length && from + place * step === value;
    },
    *[Symbol.iterator]() {
      for (let n = 0; n < length; n += 1) yield from + n * step;
    },
  };
}

export function* iterate(seed, next) {
  for (let value = seed; ; value = next(value)) yield value;
}

export function* cycle(items) {
  const known = [];
  for (const item of items) {
    known.push(item);
    yield item;
  }
  while (known.length) yield* known;
}

export function* permutations(items) {
  const all = [...items];
  function* from(chosen, left) {
    if (!left.length) yield chosen;
    for (const [at, item] of left.entries()) yield* from([...chosen, item], left.toSpliced(at, 1));
  }
  yield* from([], all);
}

export function* subsets(items) {
  const all = [...items];
  function* choose(size, from) {
    if (size === 0) yield [];
    for (let at = from; size > 0 && at <= all.length - size; at += 1) {
      for (const rest of choose(size - 1, at + 1)) yield [all[at], ...rest];
    }
  }
  for (let size = 0; size <= all.length; size += 1) yield* choose(size, 0);
}
END_OF_FILE
