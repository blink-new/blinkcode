# Choices we made by measuring

Some settings of Blink Code are a bet: a review costs time, more thinking costs money. This page says what we measured before we chose, and how little or how much that is. Every run of ours is in [`bench/results/choices/`](../bench/results/choices/).

**Read the numbers as a direction, not as a rate.** Our own come from a few small jobs. A different kind of job can turn them around.

## Nobody looks a second time by default

After a change, should somebody look at it again before you get the answer? We tried two ways: a **fresh review** by an agent that hasn't seen the work, with tools and at most 10 steps, and an **own look**, for which the same agent gets its whole change once more.

**On planted mistakes both did very well.** We put three wrong answers in front of them that pass the project's own tests: a discount that guesses whether `0.5` means half a percent or half the price, a fix that covers one depth and no other, and a date in the past that becomes a negative wait.

| 9 wrong and 10 right answers each | Fresh review | Own look |
|---|---:|---:|
| Mistake gone in the end | 8 of 9 | 9 of 9 |
| False alarms | 0 | 0 |

**On real work the own look spoiled two right answers.** The task was to replace the keys in a repository with placeholders, and to leave every other file alone. The agent did that in three files. Then we asked it to look again for "a part of the task that isn't done". Now it rewrote all 108 commits of the repository, deleted the copies Git keeps of the old ones, and called that complete. Nobody had asked for it, and nobody could have taken it back.

These runs ask nothing. In a session Blink Code asks you before a command like that. But the words that led there were ours, and a question that looks for more to do finds more to do.

**And we could show no gain.** In 60 runs of five public tasks the agent made its own mistakes. Hidden tests graded every answer twice, before the look and after it.

| Task | Runs | Right before the look | Turned to right | Turned to wrong |
|---|---:|---:|---:|---:|
| `cancel-async-tasks` | 12 | 11 | 0 | 0 |
| `extract-elf` | 12 | 7 | 1 | 0 |
| `large-scale-text-editing` | 12 | 7 | 1 | 0 |
| `model-extraction-relu-logits` | 12 | 9 | 1 | 0 |
| `sanitize-git-repo` | 12 | 12 | 0 | 2 |
| **All** | **60** | **46** | **3** | **2** |

**This test couldn't have shown a gain.** Only 14 answers were wrong, and nothing but those could be repaired. Before we compared anything we had written down that fewer than 20 would be too few. It doesn't prove that a look never helps.

**What it costs is certain.** The work itself took $0.016 a run. The fresh review added $0.023 and 102 seconds, the own look $0.005 and 35 seconds. So there is no second look unless you ask for one: `/review` starts it once, and `"review": {"when": "always"}` in the settings after every change.

*Limits: one model, DeepSeek V4.1 Flash with effort `low`. One of the three turned to right is an answer that never came to an end in the grader. We decided to count that as wrong when we first saw it, not before. Without it the count is 2 to 2.*

## DeepSeek V4.1 Flash works with effort `low`

The public [Harness Leaderboard](https://huggingface.co/buckets/harness-hub/harness-leaderboard) ran our 70 development tasks with `low` and with `high`, in 29 programs. That is about 12,000 trials, far more than we could pay for.

| | `high` | `low` |
|---|---:|---:|
| Solved | 63.3% | 62.1% |
| Dollars, `high` = 1 | 1 | 0.74 |
| Seconds, `high` = 1 | 1 | 0.78 |

The difference in solved tasks is −1.2 points. Drawing the tasks again and again, 95% of the draws lie between −2.8 and +0.4 points.

*Limits: most of these trials are older than the model's version of December 14, 2026, and Blink Code isn't among the 29 programs.* The 1,278 trials since that day, in seven programs, say the same: `low` solves 1.4 points more there, with a range from −3.0 to +5.5. `/effort high` is there for hard work, and the scores we publish are measured with `high`.

DeepSeek has no `medium`. Blink Code sends `high` in its place and says so.

## Three ideas for fewer calls: none was worth it

Each call to a model costs time before its first word. So we tried three changes of our own words that ask for fewer, larger steps, each against the program as it was. One real bug, 25 runs each, always side by side; all 100 runs solved it.

| | Calls | Seconds |
|---|---:|---:|
| All edits together, in a list | −9% (−20 to +4) | −8% (−21 to +7) |
| Larger parts of a file at once | −7% (−18 to +6) | −3% (−17 to +14) |
| An edit and its check in one answer | −5% (−16 to +8) | +2% (−11 to +17) |

In brackets is the range that holds 95% of the draws. Each of them holds zero, so all three stayed out.

**This is why we don't decide on three runs.** The same program, unchanged, needed between 12 and 32 calls for the same job. After 10 runs "larger parts" looked 20% faster. After 25 it was 3%. For this job it takes about 25 runs a side to see a difference of 15% in seconds, and about 50 to see it in calls.

## How it was measured

The numbers on effort are the leaderboard's. This is about all others.

- **The jobs:** five tasks of Terminal-Bench 2.1 that we tune on, a real bug of [tomlkit](https://github.com/python-poetry/tomlkit/pull/759), whose fix was three days old and so unknown to every model, and a few small ones of our own.
- **Solved** means that hidden tests pass. They ran under another user, in a folder the agent couldn't read.
- **The program** was the real one, headless. It worked in its own sandbox, without internet for commands. The five tasks are the exception: they ran in their benchmark's containers, with the internet, and nothing was asked.
- **Our seconds are too high, for every side alike.** They include the way between our test machine and the model. In the runs about fewer calls that was 18.6 of 88.6 seconds. So the comparisons hold, and your own runs should be quicker.
- **Dollars** are the list price for the tokens the provider counted.
- **The planted mistakes** came from a script that spoke in place of the model until the review began. The reviewer and the repair were the real model.
