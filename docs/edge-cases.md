# Edge cases

What makes programs like this one lose work, leak something, run what they shouldn't, hang, cost money or confuse people. Most rows come from a public bug report or a standard, the others from attacking our own design.

There is one file for each crate that owns some, in [edge-cases/](edge-cases/). A row says how to cause the case and what must happen; both are concrete enough to write the test from. **Harm** says what it costs a person, and how often it happens.

Any test proves an edge case by naming its id in the comment above it: `/// MODEL-014`. Which ones are proved is worked out from the tests, as [parity.md](parity.md) explains. A case that can't happen here moves to [not-planned.md](edge-cases/not-planned.md) with the reason.
