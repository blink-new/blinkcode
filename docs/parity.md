# Parity ledger summary
Generated from `docs/parity/*.md` by `cargo run -p xtask -- ledger check`.

| Owner crate | Total | Done | Partial | Missing | Not planned | Core | Common | Niche |
|---|---|---|---|---|---|---|---|---|
| account | 3 | 0 | 0 | 3 | 0 | 3 | 0 | 0 |
| cli | 113 | 0 | 0 | 113 | 0 | 43 | 40 | 30 |
| config | 13 | 0 | 0 | 13 | 0 | 12 | 1 | 0 |
| engine | 494 | 0 | 0 | 493 | 1 | 186 | 220 | 88 |
| mcp | 15 | 0 | 0 | 15 | 0 | 5 | 5 | 5 |
| models | 8 | 0 | 0 | 8 | 0 | 8 | 0 | 0 |
| permissions | 6 | 0 | 0 | 6 | 0 | 6 | 0 | 0 |
| sandbox | 2 | 0 | 0 | 2 | 0 | 2 | 0 | 0 |
| store | 9 | 0 | 0 | 9 | 0 | 8 | 1 | 0 |
| tools | 22 | 0 | 0 | 22 | 0 | 12 | 7 | 3 |
| tui | 9 | 0 | 0 | 9 | 0 | 7 | 2 | 0 |

Feature rows are merged by judged behaviour. The adversarial pass read [Claude CLI reference](https://code.claude.com/docs/en/cli-reference), [Claude MCP](https://code.claude.com/docs/en/mcp), [Codex noninteractive](https://developers.openai.com/codex/noninteractive/), and [OpenCode permissions](https://opencode.ai/docs/permissions/), adding 12 rows. It also added 6 explicit rows for brief points 12–17.
