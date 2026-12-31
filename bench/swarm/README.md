# Jobs for a swarm

- [`tasks/`](tasks) holds thirty small jobs of five to eight parts. One agent does each in a few minutes.
- [`large/`](large) holds jobs of twenty parts and more, as people give them. Their check gives the share of the parts that are right.
- [`make/`](make) writes the large ones: `python bench/swarm/make/<name>.py`, then `python -m blinkcode_bench.swarm_tasks write`.

All of them are ours and public, checks included.

What we expect of a job is written down before it runs for the first time.
