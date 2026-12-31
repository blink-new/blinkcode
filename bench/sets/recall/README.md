# What a summary must still know

Twenty long sessions with ten questions each. `python -m blinkcode_bench.recall` puts each into a session
file, lets the program make room with `/compact`, and asks the questions with no tool at hand.

| Line | Meaning |
|---|---|
| `= name` | A new session |
| `P text` | The person writes |
| `M text` | The model answers, or says something before its next call |
| `T Tool argument @code 2500` | A call whose result is about 2,500 tokens of this repository's own `code`, `prose` or `log` |
| `T Tool argument := text` | A call with this result; `\n` is a new line |
| `T! Tool argument := text` | A call that failed |
| `? question \| answer \| other answer` | What must still be known: regular expressions, one of which has to be found |

The sessions are made up. Names, addresses and numbers belong to nobody.
