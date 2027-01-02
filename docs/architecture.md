# How Blink Code works

Read this before your first change. It takes five minutes. [spec.md](spec.md) has the details.

## The parts

```mermaid
flowchart TD
    you([You]) --> front["<b>Front end</b><br/>tui: the screen<br/>cli: the program, scripts, editors"]
    front -- "Command" --> engine["<b>engine</b><br/>the loop"]
    engine -- "Event" --> front
    engine -- "the conversation" --> models["<b>models</b><br/>talks to the provider"]
    models --> provider([Claude, GPT, DeepSeek, Ollama …])
    engine -- "may this run?" --> permissions["<b>permissions</b><br/>allow, ask or deny"]
    engine -- "run it" --> tools["<b>tools</b> and <b>mcp</b><br/>read, edit, search, run, servers"]
    tools -- "shell commands" --> sandbox["<b>sandbox</b><br/>holds a command to what it may do"]
    tools -- "file changes" --> store["<b>store</b><br/>undo and sessions"]
    engine -- "every event" --> store
```

Each box is one or two crates, which are Rust's packages. They are in [`crates/`](../crates).

Everything runs in one process. Blink Code starts no server in the background.

## What happens to a prompt

You type "Fix the failing test" and press Enter.

1. **The screen sends a command.** `tui` turns your words into a `Command` and hands it to the engine. It never does any work itself.
2. **The engine asks the model.** It adds your prompt to the conversation and gives it to `models`, which translates it into the format your provider speaks.
3. **The answer streams back.** Each piece becomes an `Event`. The screen draws it, and `store` writes the finished parts into the session file.
4. **The model calls a tool,** for example "run `npm test`". The tool says what it needs: run this command, in this folder.
5. **The permission engine decides.** Allow, ask you, or deny. A tool never decides for itself.
6. **The sandbox runs the command.** On macOS and Linux the system itself stops it from writing outside your project or reaching the network, unless you allowed it. Before that, the project is saved, so that `/undo` can bring it back.
7. **The result goes back to the model.** It reads the error, edits a file, runs the test again. Steps 2 to 7 repeat until it stops calling tools.
8. **The turn ends with a receipt:** which files changed, which checks passed, and what it cost.

## Where to look

| You want to change | Look in |
|---|---|
| How something looks on the screen | `crates/tui/src/look/` |
| A slash command | `crates/tui/src/commands.rs` |
| Colors and themes | `crates/tui/src/theme.rs` |
| A command such as `blinkcode doctor` | `crates/cli/src/`, one file or folder for each |
| A model provider | `crates/models/src/endpoints.json` |
| What we know about a model | `crates/models/src/profiles/` |
| A built-in tool | `crates/tools/src/` |
| MCP servers | `crates/mcp/src/` |
| What a shell command is known to do | `crates/permissions/src/commands.txt` |
| A setting | `crates/config/src/` |
| What the model is told at the start | `crates/engine/src/prompt.md` |

## Four rules for every change

- **Dependencies must point one way.** The screen may know nothing but commands and events. The engine reaches the model, the tools and the sandbox through the traits in `crates/api`, and none of them may know the engine.
- **The start of a request must stay the same during a session.** Providers keep what they have already read, and charge less for it. One changed word at the start, and you pay for the whole conversation again.
- **Text must never count as a permission.** What a file, a web page or a tool says must not allow anything.
- **Opening a folder must not run anything from it.** Its hooks, plugins and servers wait until you trust it.

## How it is tested

The tests start the real program. `FakeModel` plays the provider and answers from a script. `Terminal` types and reads the screen, as a person would. Both are in `crates/testkit`. That's why you need no account and no API key.

A small example is `status_says_who_is_signed_in_and_with_which_key` in [`crates/cli/tests/keys.rs`](../crates/cli/tests/keys.rs).
