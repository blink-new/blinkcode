# Performance limits

Measured on the release build, in CI, against a scripted model on the same machine. A limit goes down when we get faster, and never up without a reason in the pull request.

| What | Limit |
|---|---|
| Start to first frame | 50 ms |
| `--version` | 10 ms |
| Key press to screen | 16 ms, also while an answer streams and in a session of 10,000 messages |
| Memory, idle in a new session | 40 MB |
| Memory, session of 10,000 messages | 150 MB |
| CPU, idle | 0.1% of one core |
| Binary, compressed download | 20 MB |
| Time our own code adds to each model call | 5 ms |
| Reading 1,000 events of an answer | 5 ms ([benchmark](../crates/models/benches/decode.rs)) |

These are targets until the benchmark that checks them lands. Each row then links its benchmark.
