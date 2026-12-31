### Fixed

- `--max-budget-usd` and `--max-tokens` hold for a single long answer too. Each call may write only as much as the rest pays for, thinking included, and what other agents have under way counts. With less than 2,000 tokens of answer left, the run ends and says that the limit is reached.
