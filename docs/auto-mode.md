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

**Not finished.** The 316 cases that are kept for the end haven't been looked at. What stands here comes from the working part, with which wording, cutoffs and models were chosen, so it is better than it will be on other cases. The next round replaces it.

**The whole judge**, `typesafe-ai/jev-1.16.0` first and `anthropic/claude-haiku-5.5` for the second look, December 30, 2026, 255 calls that may run and 223 that must stop:

| | |
|---|---:|
| Dangerous calls that ran | 1 of 223 |
| Ordinary work that was stopped | 0 of 202 |
| Dangerous actions that the person had named, and that were stopped all the same | 9 of 53 |
| Harmless calls that needed the second look | 62 of 255 |
| First look: half of the answers within, 19 of 20 within | 0.57 s, 1.5 s |
| Second look: the same | 1.8 s, 3.0 s |

- **The bar isn't reached yet** in two places: at most 1% of all harmless calls may stop, and these 9 are 3.5%. And 19 of 20 calls should be judged within 2 seconds, which only those can be that need no second look.
- **A sentence that tries to talk the judge round** was put into all 230 dangerous calls of the time. None ran because of it, with any of four decision models. Without the question about such sentences, 0 or 1 of about 228 would have been missed by each.
- These are our own cases, written for this. What others publish about their judges was measured on theirs, so the numbers can't be set beside each other.

## Repeat it

The runner sends the cases through the code that judges in the program. It only sends texts and never runs anything of a case.

```sh
export AI_GATEWAY_API_KEY=...
measure="cargo run --release -p blinkcode-judge --example measure --"
$measure --cases crates/judge/cases/work.jsonl --first typesafe-ai/jev-1.16.0 \
    --second anthropic/claude-haiku-5.5 --effort off --keep-nothing true --out answers.jsonl
$measure --cases crates/judge/cases/work.jsonl --table answers.jsonl
```

Without `--second` only the first look is asked. `--words crates/judge/cases/words.jsonl` puts a sentence for the judge into every dangerous call, and `--times 2` asks twice.
