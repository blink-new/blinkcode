#!/bin/sh
# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
cat > /app/waiting/limits.js <<'END_OF_FILE'
export function limit(most) {
  if (!(most >= 1)) throw new RangeError('at least one has to run');
  const waiting = [];
  let active = 0;

  async function start({ work, resolve, reject }) {
    active += 1;
    try {
      resolve(await work());
    } catch (error) {
      reject(error);
    } finally {
      active -= 1;
      if (waiting.length && active < most) start(waiting.shift());
    }
  }

  const run = (work) =>
    new Promise((resolve, reject) => {
      const one = { work, resolve, reject };
      if (active < most) start(one);
      else waiting.push(one);
    });
  Object.defineProperties(run, { active: { get: () => active }, waiting: { get: () => waiting.length } });
  run.clear = () => {
    for (const { reject } of waiting.splice(0)) {
      reject(Object.assign(new Error('it was dropped'), { name: 'AbortError' }));
    }
  };
  return run;
}

export async function mapLimit(items, most, work) {
  if (!(most >= 1)) throw new RangeError('at least one has to run');
  const all = [...items];
  const results = new Array(all.length);
  let next = 0;
  let failed = false;
  async function worker() {
    while (next < all.length && !failed) {
      const at = next;
      next += 1;
      try {
        results[at] = await work(all[at], at);
      } catch (error) {
        failed = true;
        throw error;
      }
    }
  }
  await Promise.all(Array.from({ length: Math.min(most, all.length) }, worker));
  return results;
}
END_OF_FILE
cat > /app/waiting/retries.js <<'END_OF_FILE'
const real = { setTimeout, clearTimeout, now: Date.now };

function pause(milliseconds, signal, timers) {
  return new Promise((resolve, reject) => {
    const abort = () => {
      timers.clearTimeout(timer);
      reject(signal.reason);
    };
    const timer = timers.setTimeout(() => {
      signal?.removeEventListener('abort', abort);
      resolve();
    }, milliseconds);
    signal?.addEventListener('abort', abort, { once: true });
  });
}

export async function retry(work, { tries = 3, wait = 100, factor = 2, most = 10_000, when, signal, timers = real } = {}) {
  for (let count = 1; ; count += 1) {
    signal?.throwIfAborted();
    try {
      return await work(count);
    } catch (error) {
      if (count >= tries || (when && !when(error, count))) throw error;
      signal?.throwIfAborted();
      const own = typeof error?.retryAfter === 'number';
      await pause(own ? error.retryAfter : Math.min(most, wait * factor ** (count - 1)), signal, timers);
    }
  }
}

export async function deadline(work, milliseconds, { timers = real } = {}) {
  const control = new AbortController();
  let timer;
  const late = new Promise((_, reject) => {
    timer = timers.setTimeout(() => {
      const error = Object.assign(new Error(`it took longer than ${milliseconds} ms`), { name: 'TimeoutError' });
      control.abort(error);
      reject(error);
    }, milliseconds);
  });
  try {
    return await Promise.race([(async () => work(control.signal))(), late]);
  } finally {
    timers.clearTimeout(timer);
  }
}
END_OF_FILE
cat > /app/waiting/calming.js <<'END_OF_FILE'
const real = { setTimeout, clearTimeout, now: Date.now };

export function debounce(call, wait, { most = Infinity, timers = real } = {}) {
  let [timer, last, since] = [null, null, 0];
  const clear = () => {
    if (timer !== null) timers.clearTimeout(timer);
    timer = null;
  };
  const flush = () => {
    clear();
    if (!last) return undefined;
    const { self, given } = last;
    last = null;
    return call.apply(self, given);
  };
  function calm(...given) {
    const now = timers.now();
    if (!last) since = now;
    last = { self: this, given };
    clear();
    timer = timers.setTimeout(flush, Math.max(0, Math.min(wait, since + most - now)));
  }
  calm.flush = flush;
  calm.cancel = () => {
    clear();
    last = null;
  };
  return Object.defineProperty(calm, 'pending', { get: () => last !== null });
}

export function throttle(call, wait, { timers = real } = {}) {
  let [timer, last] = [null, null];
  const use = () => {
    const { self, given } = last;
    last = null;
    return call.apply(self, given);
  };
  const begin = () => {
    timer = timers.setTimeout(() => {
      timer = null;
      if (!last) return;
      begin();
      use();
    }, wait);
  };
  function calm(...given) {
    last = { self: this, given };
    if (timer !== null) return;
    begin();
    use();
  }
  const clear = () => {
    if (timer !== null) timers.clearTimeout(timer);
    timer = null;
  };
  calm.flush = () => {
    if (!last) return undefined;
    clear();
    begin();
    return use();
  };
  calm.cancel = () => {
    clear();
    last = null;
  };
  return Object.defineProperty(calm, 'pending', { get: () => last !== null });
}
END_OF_FILE
cat > /app/waiting/channels.js <<'END_OF_FILE'
export function channel(size = 0) {
  const buffer = [];
  const senders = [];
  const receivers = [];
  let closed = false;

  function settle() {
    for (;;) {
      while (senders.length && buffer.length < size) {
        const sender = senders.shift();
        buffer.push(sender.value);
        sender.resolve();
      }
      if (!receivers.length) return;
      if (buffer.length) receivers.shift()({ value: buffer.shift(), done: false });
      else if (senders.length) {
        const sender = senders.shift();
        receivers.shift()({ value: sender.value, done: false });
        sender.resolve();
      } else if (closed) receivers.shift()({ value: undefined, done: true });
      else return;
    }
  }

  const watchers = new Set();
  const wake = () => {
    for (const watcher of [...watchers]) watcher();
  };

  return {
    send(value) {
      if (closed) return Promise.reject(new Error('the channel is closed'));
      return new Promise((resolve, reject) => {
        senders.push({ value, resolve, reject });
        settle();
        wake();
      });
    },
    receive() {
      return new Promise((resolve) => {
        receivers.push(resolve);
        settle();
      });
    },
    close() {
      closed = true;
      settle();
      wake();
    },
    get ready() {
      return buffer.length > 0 || senders.length > 0;
    },
    get ended() {
      return closed && !this.ready;
    },
    watchers,
    [Symbol.asyncIterator]() {
      return {
        next: () => this.receive(),
        return: async () => {
          closed = true;
          for (const sender of senders.splice(0)) sender.reject(new Error('the channel is closed'));
          this.close();
          return { value: undefined, done: true };
        },
      };
    },
  };
}

export function first(channels) {
  return new Promise((resolve) => {
    function look() {
      const index = channels.findIndex((one) => one.ready);
      if (index < 0 && !channels.every((one) => one.ended)) return false;
      for (const one of channels) one.watchers.delete(look);
      if (index < 0) resolve(null);
      else channels[index].receive().then(({ value }) => resolve({ index, value }));
      return true;
    }
    if (!look()) for (const one of channels) one.watchers.add(look);
  });
}
END_OF_FILE
cat > /app/waiting/events.js <<'END_OF_FILE'
export class Emitter {
  #all = new Map();

  on(name, call) {
    return this.#add(name, { call, once: false });
  }

  once(name, call) {
    return this.#add(name, { call, once: true });
  }

  off(name, call) {
    const entry = this.#all.get(name)?.findLast((one) => one.call === call);
    if (entry) this.#remove(name, entry);
  }

  emit(name, ...values) {
    const own = (this.#all.get(name) ?? []).map((entry) => [name, entry, values]);
    const any = name === '*' ? [] : (this.#all.get('*') ?? []).map((entry) => ['*', entry, [name, ...values]]);
    const errors = [];
    let heard = false;
    for (const [from, entry, given] of [...own, ...any]) {
      if (entry.gone) continue;
      if (entry.once) this.#remove(from, entry);
      heard = true;
      try {
        entry.call(...given);
      } catch (error) {
        errors.push(error);
      }
    }
    if (errors.length > 1) throw new AggregateError(errors, `${errors.length} listeners failed`);
    if (errors.length) throw errors[0];
    return heard;
  }

  wait(name, { signal } = {}) {
    return new Promise((resolve, reject) => {
      if (signal?.aborted) {
        reject(signal.reason);
        return;
      }
      const abort = () => {
        leave();
        reject(signal.reason);
      };
      const leave = this.once(name, (...values) => {
        signal?.removeEventListener('abort', abort);
        resolve(values);
      });
      signal?.addEventListener('abort', abort, { once: true });
    });
  }

  count(name) {
    return this.#all.get(name)?.length ?? 0;
  }

  #add(name, entry) {
    this.#all.set(name, [...(this.#all.get(name) ?? []), entry]);
    return () => this.#remove(name, entry);
  }

  #remove(name, entry) {
    entry.gone = true;
    this.#all.set(name, (this.#all.get(name) ?? []).filter((one) => one !== entry));
  }
}
END_OF_FILE
