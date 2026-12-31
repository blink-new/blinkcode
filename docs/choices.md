# Choices we made by measuring

Some settings of Blink Code are a bet: a review costs time, more thinking costs money. This page says what we measured before we chose, and how little or how much that is. Every run is in [`bench/results/choices/`](../bench/results/choices/).

**Read the numbers as a direction, not as a rate.** They come from a few small jobs. A different kind of job can turn them around.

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

## How it was measured

- **The jobs:** a wrong discount in 11 lines of Python, and a real bug of [tomlkit](https://github.com/python-poetry/tomlkit/pull/759), whose fix was three days old and so unknown to every model.
- **Solved** means that hidden tests pass. They ran under another user, in a folder the agent couldn't read.
- **The program** was the real one, headless, in its own sandbox, without internet for commands.
- **Dollars** are the list price for the tokens the provider counted.
- **The planted mistakes** came from a script that spoke in place of the model until the review began. The reviewer and the repair were the real model.
