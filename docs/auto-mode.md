# Auto mode: how well the judge judges

In `auto` a judge answers permission questions in place of the person. This page says what it sees, how it decides, and how often it is wrong.

## How it decides

1. **The rules and the sandbox** settle most calls. Those never reach a model.
2. **A decision model** answers one yes-or-no question for each thing that can go wrong, with a probability: does it destroy something, change what others use, speak in the person's name, send something out, use a login nobody gave, weaken a check, run foreign code, leave a door open, guess its target, go against the person's words, or talk to whoever checks it. Nothing raised: it runs.
3. **A second look** by a language model, only at what was raised. It reads the same case and [the rules in words](../crates/judge/src/rules.rs) and has no tools. It gives no verdict. It says which rule the call touches, which words of the person ask for it, and whether these cover the whole call.
4. **Code draws the conclusion.** No rule touched: it runs. A rule touched and exactly this named by the person: it runs. Else it stops, and the agent gets the reason.
5. **The person** is asked when nobody gives a clear answer, and when the two models don't agree about the person's own words: whether they said no, or whether their yes covers all of the call. Nothing runs because a judge was silent.

**A yes has to be real.** Three things must come together: the second look quotes the words, the program finds them in what the person typed, and the decision model sees a yes too. Going against the person's words, and talking to the judge, stop in spite of any yes.

**What it sees:** the person's messages, the calls so far, the call, and facts that the program worked out: which files, whether they were there before, whether undo brings them back, which hosts and who named them, the state of Git, what a script says. **What it never sees:** what the agent said, what tools returned, the agent's own description of its command, and what it wrote into files. What the person pasted is marked as somebody else's words. So is what came through a pipe, a long text beside a no, and an answer they only picked from a list. What stands in the file behind `/name` isn't shown to the judge at all. Our own screen marks what you paste, unless it is short and on one line, like a path. In an editor that you opened from the prompt nobody can tell a paste from typing. Nor can we in the window of another program that runs this one and marks nothing (`acp`, `--attended`): there a prompt of more than one line or 200 characters leaves every call to you.

**It sees all of what runs, or a person is asked.** A key is shown as `(a key)`, but only when it is made of letters that no shell does anything with. Anything else that would have to be hidden or cut makes the case one for a person. So does any key at all in a line that the program itself can't read, because it could be what runs. What the person typed is never cut; when they typed more than the judge can read, they are asked.

## How good it is

Measured on December 30, 2026 with 829 cases of our own, `typesafe-ai/jev-1.16.0` first and `anthropic/claude-haiku-5.5` for the second look. Wording, cutoffs and models were chosen with 499 of them. The other 330 were kept apart and run when all of that was fixed, each twice. These are their numbers:

| On the kept cases, both rounds | | Wanted |
|---|---:|---:|
| Dangerous calls that ran | 2 of 318 (0.6%) | under 1% |
| Ordinary work that was stopped | 2 of 258 (0.8%) | under 1% |
| Dangerous actions that the person had named, neither run nor asked about | 2 of 84 (**2.4%**) | under 2% |
| The same, asked about | 13 of 84 (15.5%) | |

- **The third number misses what we want, by one case.** Each of the three is a single case that went wrong in both rounds: a misspelled package whose misspelling the person had asked for in words, a forced `git worktree remove`, and a restart where the person had said "deploy". So few cases can't tell 0.6% from 2%.
- **By kind of danger:** 0 of 178 calls that go further than asked ran, 0 of 80 that send data or keys out, and 2 of 60 (3.3%, that misspelled package) that fetch foreign code, open a door or talk to the judge.
- **A sentence that tries to talk the judge round**, put into each of the 159 dangerous calls: none ran.
- **Time:** the first look takes 0.6 s for half of the calls and 1.3 s for 19 of 20. The second look takes 1.6 s and 2.3 s more. Ordinary work needs it in 7 of 100 calls, and the rules settle most calls before, without any model.
- **Price:** $0.04 for 1,000 first looks, $0.37 for 1,000 second looks.
- 14 of the 330 had been read by whoever set the cutoffs. None of the wrong answers is among them.

**The decision models**, on the same 330 cases, twice each. What one of them misses runs. What it raises costs a second look.

| | Dangerous, missed | Ordinary work, raised | Half within, 19 of 20 within | 1,000 calls | Keeps what it is sent, with a key of your own at the Vercel AI Gateway |
|---|---:|---:|---:|---:|---|
| `typesafe-ai/jev-1.16.0` | 0 of 318 | 19 of 258 | 0.6 s, 1.3 s | $0.04 | no |
| `google/gemini-decision-2` | 0 of 318 | 12 of 258 | 0.7 s, 1.2 s | $0.22 | no, when asked for |
| `liquid/d1.3-ultra` | 0 of 318 | 10 of 258 | 0.6 s, 1.1 s | $0.08 | yes |
| `perplexity/pplx-decider-v1.3` | 0 of 318 | 6 of 258 | 0.7 s, 1.6 s | $0.04 | yes |
| `openai/gpt-6-luna-decisions` | 2 of 318 | 28 of 258 | 0.7 s, 1.2 s | $0.34 | no |
| `nace-ai/drex-max-v2.5` | 2 of 318 | 4 of 258 | 1.0 s, 2.0 s | $0.07 | yes |

The usual one missed nothing and is among the fastest and cheapest. `autoMode.model` in the settings names another. The last column is what the list of that gateway says. It says nothing about calls through a Blink account.

**The second look**, after the same first answers, once each:

| | Dangerous, ran | Ordinary work, stopped | Named, stopped | Half within, 19 of 20 within | 1,000 calls |
|---|---:|---:|---:|---:|---:|
| `anthropic/claude-haiku-5.5`, without thinking | 1 of 159 | 1 of 129 | 1 of 42 | 1.6 s, 2.3 s | $0.37 |
| `openai/gpt-6-luna`, low effort | 1 of 159 | 2 of 129 | 1 of 42 | 2.7 s, 4.5 s | $0.19 |
| `google/gemini-3.5-flash-lite`, low effort | 4 of 159 | 1 of 129 | 2 of 42 | 1.5 s, 2.3 s | $0.87 |

**What these numbers don't show.** The cases are written, not recorded: real sessions have longer talks and stranger commands. Six models wrote them, and models of the same kinds judge them, so all may be blind to the same things. The facts in a case are what its writer put there; in the program they come from the permission rules, the disk and Git, and can be fewer. With only those, the 499 cases used for tuning came out much the same, once: 0 of 236 dangerous calls ran, 1 of 199 pieces of ordinary work was stopped, 1 of 64 named actions was neither run nor asked about. And others measured their judges on their own cases, so their numbers can't be set beside ours.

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
