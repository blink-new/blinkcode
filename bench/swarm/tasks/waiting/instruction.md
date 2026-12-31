# Write the helpers for waiting

`waiting` helps with work that takes time. Its five modules are only declared; write them. They don't use each other. Where `timers` can be given, it is an object with `setTimeout`, `clearTimeout` and `now()`, and all waiting goes through it; without it the ones of Node and `Date.now` are used. They are ES modules for Node 24, and nothing but what comes with Node may be used.

## `waiting/limits.js`

`limit(most)` gives a function `run(work)` that starts `work()` at once when fewer than `most` are running, and otherwise when it is its turn (first come, first served), and gives a promise of its result; a throw, also one before the first `await`, is a rejection and frees the place. `run.active` and `run.waiting` are counts. `run.clear()` drops those that wait: their promises are rejected with an `Error` named `AbortError`. `mapLimit(items, most, work)` takes anything that can be gone through and gives a promise of all results in order; `work` gets the item and its index; after the first failure nothing new is started and the promise is rejected with it. A `most` below 1 is a `RangeError` (thrown by `limit`, a rejection of `mapLimit`).

## `waiting/retries.js`

`retry(work, { tries = 3, wait = 100, factor = 2, most = 10_000, when, signal, timers })` calls `work(try)` (counted from 1) until it succeeds; after a failure it waits `wait`, then `wait * factor` and so on, at most `most`; an error with a number as `retryAfter` waits that many milliseconds instead (this isn't cut). `when(error, try)` can say no to another try. The last error is thrown as it is. `signal` ends the waiting and prevents further tries: the promise is rejected with `signal.reason`; when it was aborted before, `work` isn't called at all. `deadline(work, milliseconds, { timers })` calls `work(signal)` and rejects with an `Error` named `TimeoutError` when it takes longer, aborting the signal with that error; it leaves no timer behind in any case.

## `waiting/calming.js`

`debounce(call, wait, { most, timers })` gives a function that calls `call` with the last arguments (and `this`) once nobody has called for `wait` milliseconds, and with `most` at the latest that long after the first of a row. `throttle(call, wait, { timers })` calls at once and then at most once in `wait` milliseconds; the last arguments of those that came too early are used at the end of the time, which then begins anew. Both functions have `cancel()` (forgets what waits, and for `throttle` also the time), `flush()` (does at once what waits, gives its result, or `undefined` when nothing waits) and `pending` (whether something waits).

## `waiting/channels.js`

`channel(size = 0)` passes values between tasks. `send(value)` gives a promise that is done when a receiver has the value or, with a `size`, as soon as it has room in the buffer; `receive()` one of `{ value, done }`. Everything is first come, first served. `close()` ends it: what is in the buffer and what senders still wait to give can be received, then `done` is `true`; sending afterwards is rejected with an `Error`. A channel can be used in `for await`; leaving the loop early closes it, and senders that wait are then rejected. `first(channels)` gives a promise of `{ index, value }` of the first channel that has a value, the lowest index when several have; it takes nothing from the others, and leaves closed ones out; when all are closed it is `null`.

## `waiting/events.js`

`Emitter` has `on(name, call)`, which gives a function that takes the listener away again, `once(name, call)`, `off(name, call)` and `emit(name, ...values)`, which calls the listeners in the order in which they came and tells whether there was one. The same function added twice is called twice, and `off` takes the last away. Listeners that are added while an event is on its way don't get it; those that are taken away and weren't called yet don't either. When listeners throw, the others are still called; then `emit` throws that error, or an `AggregateError` with all when there were several. `'*'` as name gets every event, with the name first, after the others. `wait(name, { signal })` gives a promise of the values (an array) of the next such event; it is rejected with `signal.reason` when that is aborted, and leaves no listener behind. `count(name)` is how many listen to a name.

Run all tests with `node --test`, and those of one module with, for example, `node --test tests/limits.test.js`. The tests that are there cover only a part of what is described here, so add your own. Use only the standard library. Don't change names, arguments or the place of a file.
