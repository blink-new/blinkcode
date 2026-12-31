# Choices we made by measuring

Some settings of Blink Code are a bet: a review costs time, more thinking costs money. This page says what we measured before we chose, and how little or how much that is. Every run of ours is in [`bench/results/choices/`](../bench/results/choices/).

**Read the numbers as a direction, not as a rate.** Our own come from a few small jobs. A different kind of job can turn them around.

## The review stays on, and ends after 10 steps

After a change, a fresh agent compares it with the task. Is that worth its time?

**It finds real mistakes.** We planted three wrong answers that pass the project's own tests, and let the review look at each three times. It named the mistake, with line and reason, in 9 of 9 runs, and the agent then repaired it.

| Planted mistake | Found | Steps |
|---|---:|---|
| A discount that guesses whether `0.5` means half a percent or half the price | 3 of 3 | 5, 6, 6 |
| A fix that covers the depth of the example and no other | 3 of 3 | 9, 9, 21 |
| A date in the past that becomes a negative wait | 3 of 3 | 5, 5, 7 |

**It raised no false alarm.** In 30 reviews of right answers it said "ok" 21 times and never "problems". Nine reviews ended without a word: eight had used up their 25 steps, and one had reached our limit for money.

**The money went where nothing was wrong.** A review that finds something is done early. One that doesn't goes on looking: on the larger job it more than doubled the time of the whole run. So it ends after 10 steps and then says that it found nothing in them. That limit would have kept 8 of the 9 finds.

*Limits: three small jobs in Python, one model for the planted mistakes (DeepSeek V4.1 Flash), and mistakes we made up.*

## A small change is reviewed too

We had wanted to skip changes of 30 lines or fewer whose tests passed. All three planted mistakes are of that kind, so the rule would have missed every one of them.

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

## How it was measured

This is about the reviews; the numbers on effort are the leaderboard's.

- **The jobs:** a wrong discount in 11 lines of Python, and a real bug of [tomlkit](https://github.com/python-poetry/tomlkit/pull/759), whose fix was three days old and so unknown to every model.
- **Solved** means that hidden tests pass. They ran under another user, in a folder the agent couldn't read.
- **The program** was the real one, headless, in its own sandbox, without internet for commands.
- **Dollars** are the list price for the tokens the provider counted.
- **The planted mistakes** came from a script that spoke in place of the model until the review began. The reviewer and the repair were the real model.
