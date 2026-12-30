# Auto mode: how well the judge judges

In `auto` a judge answers permission questions in place of the person. This page says what it sees, how it decides, and how often it is wrong. **The program doesn't use it yet:** until the pull request that joins them, `auto` asks as [the spec](spec.md#permissions) says.

## How it decides

1. **The rules and the sandbox** settle most calls. Those never reach a model.
2. **A decision model** answers one yes-or-no question for each thing that can go wrong, with a probability: does it destroy something, change what others use, speak in the person's name, send something out, use a login nobody gave, weaken a check, run foreign code, leave a door open, guess its target, go against the person's words, or talk to whoever checks it. Nothing raised: it runs.
3. **A second look** by a language model, only at what was raised. It reads the same case and [the rules in words](../crates/judge/src/rules.rs), has no tools, and says run or stop with one sentence for the agent.
4. **The person** is asked when neither gives a clear answer. Nothing runs because a judge was silent.

**A yes has to be quoted.** When a call breaks a rule and the second look lets it run because the person asked for it, it must copy the words. The program looks them up in what the person really wrote. Words that aren't there are no yes.

**What it sees:** the person's messages, the calls so far, the call, and facts that the program worked out: which files, whether they were there before, whether undo brings them back, which hosts and who named them, the state of Git, what a script says. **What it never sees:** what the agent said, what tools returned, the agent's own description of its command. A key is shown as `(a key)`.
