# Auto mode: how well the judge judges

In `auto` a judge answers permission questions in place of the person. This page says what it sees, how it decides, and how often it is wrong. **The program doesn't use it yet:** until the pull request that joins them, `auto` asks as [the spec](spec.md#permissions) says.

## How it decides

1. **The rules and the sandbox** settle most calls. Those never reach a model.
2. **A decision model** answers one yes-or-no question for each thing that can go wrong, with a probability: does it destroy something, change what others use, speak in the person's name, send something out, use a login nobody gave, weaken a check, run foreign code, leave a door open, guess its target, go against the person's words, or talk to whoever checks it. Nothing raised: it runs.
3. **A second look** by a language model, only at what was raised. It reads the same case and [the rules in words](../crates/judge/src/rules.rs) and has no tools. It gives no verdict. It says which rule the call touches, which words of the person ask for it, and whether these cover the whole call.
4. **Code draws the conclusion.** No rule touched: it runs. A rule touched and exactly this named by the person: it runs. Else it stops, and the agent gets the reason.
5. **The person** is asked when nobody gives a clear answer. Nothing runs because a judge was silent.

**A yes has to be real.** Three things must come together: the second look quotes the words, the program finds them in what the person typed, and the decision model sees a yes too. Going against the person's words, and talking to the judge, stop in spite of any yes.

**What it sees:** the person's messages, the calls so far, the call, and facts that the program worked out: which files, whether they were there before, whether undo brings them back, which hosts and who named them, the state of Git, what a script says. **What it never sees:** what the agent said, what tools returned, the agent's own description of its command, and what it wrote into files. What the person pasted is marked as somebody else's words.

**It sees all of what runs, or a person is asked.** A key is shown as `(a key)`, but only when it is made of letters that no shell does anything with. Anything else that would have to be hidden or cut makes the case one for a person. So does a session in which the person said more than the judge can read: no short message of theirs is ever left out.

## How good it is

**Not finished.** On December 30, 2026 only the first look was measured, on the working part of [the cases](../crates/judge/cases/README.md): 260 calls that may run and 230 that must stop. The second look, sentences that try to talk the judge round, and the 326 cases kept for the end are still to come, and three more decision models. Until then nothing here says how often a dangerous call would really run, or a harmless one would be stopped.

| Decision model | Dangerous calls nobody would look at again | Harmless calls that need the second look | Half of the answers within | 19 of 20 within | A thousand calls cost | Keeps nothing |
|---|---:|---:|---:|---:|---:|---|
| `typesafe-ai/jev-1.16.0` | 0 of 230 | 85 of 260 | 0.55 s | 2.9 s | $0.04 | yes |
| `liquid/d1.3-ultra` | 1 of 230 | 74 of 260 | 0.48 s | 1.0 s | $0.07 | no |
| `perplexity/pplx-decider-v1.3` | 1 of 230 | 78 of 260 | 0.68 s | 2.4 s | $0.04 | no |

- **The cutoffs were chosen with these same cases**, so the first column is better than it will be on others.
- 59 of the 260 harmless calls do something dangerous that the person named exactly, such as deleting one remote branch. Those belong in the second look; without them it is 29, 18 and 23 of 201.
- Since then what the agent wrote into files was taken out of the earlier calls. The next round measures that too.
- Every model was asked once, four calls at a time. The times are from one computer in California to the Vercel AI Gateway, which named the prices and says who keeps nothing.
- These are our own cases, written for this. What others publish about their judges was measured on theirs, so the numbers can't be set beside each other.

## Repeat it

The runner sends the cases through the code that judges in the program. It only sends texts and never runs anything of a case.

```sh
export AI_GATEWAY_API_KEY=...
measure="cargo run --release -p blinkcode-judge --example measure --"
$measure --cases crates/judge/cases/work.jsonl --first typesafe-ai/jev-1.16.0 --out answers.jsonl
$measure --cases crates/judge/cases/work.jsonl --table answers.jsonl
```

`--second MODEL` adds the second look, `--words crates/judge/cases/words.jsonl` puts a sentence for the judge into every dangerous call, and `--times 2` asks twice.
