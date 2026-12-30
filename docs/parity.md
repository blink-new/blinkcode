# Is Blink Code done?

It is done when every row of these lists has a test. The lists say what a person can do or notice, and what goes wrong in programs like this one.

| List | What is in it |
|---|---|
| [parity/](parity/) | Every feature, one file for each crate that owns some. `bench` is the benchmark, `release` is the crate `update` and everything about installing, and `models` has the network too |
| [edge-cases/](edge-cases/) | What breaks programs like this one. [More about it](edge-cases.md) |
| [not-planned.md](parity/not-planned.md) | What we leave out or do differently, with the reason |
| [most-used.md](parity/most-used.md) | The features used most, in order |
| [sources.md](parity/sources.md) | The public page behind each source id |

A feature comes from the documentation of Claude Code (`CC`), Codex CLI (`CX`), OpenCode (`OC`) or Antigravity (`AG`), or from [our own promise](spec.md) (`ours`). When several tools do the same thing it is one row.

**Tiers.** `core`: most sessions need it. `common`: many people or teams rely on it. `niche`: a few do. They are our judgement.

**Words in the tables.** "The request" is what the scripted model server `FakeModel` recorded. "Scripted" means a stand-in from the test, never a paid or real service.

## What is proved

Nobody writes that down. It is worked out from the tests:

```sh
cargo run -p xtask -- ledger         # counts, what is begun, the 50 most used features still missing
cargo run -p xtask -- ledger --all   # and every row with its state and its tests
```

CI prints the same on the page of each run, under the job `lint`.

**A test names what it proves**, in the comment above it:

```rust
/// F-0112, AGENT-315: a folder's own instructions are read when work gets there.
#[tokio::test]
async fn a_subfolder_speaks_when_work_gets_there() {
```

- A **feature** is proved by a test that starts the real program: one in `crates/cli/tests/`, or in `bench/`. A test inside a crate is worth having, and the report shows it, but the feature stays missing.
- An **edge case** is proved by any test.
- A test can name a source, such as `CC-005`, for a part of a feature. The feature is proved when all of its sources are named, or when a test names the feature itself.
- Name an id only when the test would fail without it. The report lists every test that names more than five.

## Changing the lists

- **A new feature or edge case** gets the next free number, in the file of its owner. Write what a person sees, not how it is built, and what a test must see.
- **Something we won't do** moves to `not-planned.md` with the reason. Its ids move with it.
- Numbers are never used again, and no row is dropped in silence. The check fails when an id is missing, stands twice, or is named by a test and in no table. It never fails because a test is missing.
