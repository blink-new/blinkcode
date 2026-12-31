export async function retry(work, { tries = 3, wait = 100, factor = 2, most = 10_000, when, signal, timers = real } = {}) {
  throw new Error('not implemented');
}

export async function deadline(work, milliseconds, { timers = real } = {}) {
  throw new Error('not implemented');
}
