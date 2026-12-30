# Edge cases that don't apply

A case moves here, with the reason, when it can't happen in this program or asks for something we decided against.

| ID | What is unusual | Why not | What we do instead |
|---|---|---|---|
| SAFE-107 | A permission question is left unanswered for 60 seconds | A time limit would throw away work while somebody is at lunch | The question waits as long as it takes, and nothing runs before a yes; without a person it is refused at once |
