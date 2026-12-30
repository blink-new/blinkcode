# Performance limits

Measured on the release build, in CI, against a scripted model on the same machine. A limit goes down when we get faster, and never up without a reason in the pull request.

| What | Limit |
|---|---|
| Start to first frame | 50 ms ([benchmark](benchmarks.md)) |
| `--version` | 10 ms ([benchmark](benchmarks.md)) |
| Key press to screen | 16 ms, also while an answer streams and in a session of 10,000 messages ([benchmark](benchmarks.md)) |
| Memory, idle in a new session | 40 MB ([benchmark](benchmarks.md)) |
| Memory, session of 10,000 messages | 150 MB ([benchmark](benchmarks.md)) |
| CPU, idle | 0.1% of one core ([benchmark](benchmarks.md)) |
| Binary, compressed download | 20 MB ([benchmark](benchmarks.md)) |
| Time our own code adds to each model call | 5 ms ([benchmark](benchmarks.md)) |
| Reading 1,000 events of an answer | 5 ms ([benchmark](../crates/models/benches/decode.rs)) |

These are targets until the benchmark that checks them lands. Each row then links its benchmark.
