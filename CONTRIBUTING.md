# Contributing

Thank you for helping. This page takes you from nothing to your first merged change. You don't need an account or an API key for any of it.

## Find something to do

- [Good first issues](https://github.com/blink-new/blinkcode/issues?q=is%3Aopen+is%3Aissue+label%3A%22good+first+issue%22) are small, and say where in the code to begin.
- [Help wanted](https://github.com/blink-new/blinkcode/issues?q=is%3Aopen+is%3Aissue+label%3A%22help+wanted%22) are larger.
- A typo or a small bug can go straight to a pull request.
- For a new feature, [open an issue](https://github.com/blink-new/blinkcode/issues/new/choose) first, so that nobody writes code we can't take.

Write a comment on the issue you take. You don't have to wait for an answer.

## Set up

You need Git, a C compiler, [Rust](https://rustup.rs) and [cargo-nextest](https://nexte.st/docs/installation/pre-built-binaries/), which runs the tests.

| System | The C compiler |
|---|---|
| Ubuntu, Debian | `sudo apt install build-essential` |
| Fedora | `sudo dnf install gcc` |
| macOS | `xcode-select --install` |
| Windows | The installer of Rust offers it. You also need [Git for Windows](https://git-scm.com/download/win) |

Then:

```sh
git clone https://github.com/blink-new/blinkcode
cd blinkcode
cargo run
```

The first build takes about five minutes. After that, only what you changed is built again. All tests together need 20 GB of free disk space.

On Linux, run `scripts/dev/allow-sandbox.sh` once. It is for Ubuntu and Debian, and installs [bubblewrap](https://github.com/containers/bubblewrap), which the sandbox needs. On other systems install the package `bubblewrap`. Without it many tests fail.

`cargo run` starts your own Blink Code. Words after `--` go to it: `cargo run -- doctor`. To talk to a model, connect a provider you have a key for, with `cargo run -- login anthropic`, or use [Ollama](https://ollama.com) on your computer, with `cargo run -- --model ollama:<model>`.

## Find your way

| Crate | What it does |
|---|---|
| `tui` | The screen |
| `cli` | The program and its commands |
| `engine` | The loop: ask the model, run its tools, ask again |
| `models` | Talks to the providers |
| `tools`, `mcp` | What the model can use |
| `permissions`, `sandbox` | What may run, and what holds it to that |
| `store` | Sessions and undo |
| `config` | Settings, skills, plugins, instructions |
| `testkit` | The pretend model and the pretend terminal of the tests |

[How Blink Code works](docs/architecture.md) follows one prompt through all of them, and says which file to open for what.

## Test

```sh
cargo nextest run -p blinkcode status_says   # one test, by words in its name
cargo nextest run -p blinkcode-tui           # one crate
cargo nextest run --workspace                # all
```

The tests start the real program against a pretend model, so they cost nothing and never touch your own settings.

Before you push:

```sh
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
```

## Send it

1. [Fork the repository](https://github.com/blink-new/blinkcode/fork), and make a branch named after the change: `fix/paste-on-windows`.
2. Keep it to one thing, with a test that fails without your change.
3. If people will notice it, describe it in a [small file in `changes/`](changes/README.md).
4. Open a pull request. Say what changed and how you know that it works. If it changes the screen, add a picture.

GitHub then tests it on Linux, macOS and Windows, which takes about 20 minutes. For your first pull request a maintainer has to start that.

We try to answer within three working days. If you hear nothing, write a comment: we missed it. A maintainer reads the change, may ask for something, and merges it. It is in the next release, usually within a week.

## With an AI agent

Pull requests written with an agent are welcome, and [AGENTS.md](AGENTS.md) tells it the rules. You answer for the code: read it, run it, and be ready to explain it. Please write the description yourself, and keep it short.

## Good to know

- [AGENTS.md](AGENTS.md) has the rules for the code. They hold for people, too.
- `area:` labels say which part an issue is about. Please wait with code while an issue has `state: needs decision`.
- Questions go to [Discussions](https://github.com/blink-new/blinkcode/discussions/categories/q-a). [SUPPORT.md](SUPPORT.md) has the other places.
- Be kind. Our [code of conduct](CODE_OF_CONDUCT.md) holds everywhere here.
- Your work is licensed under [Apache-2.0](LICENSE), like everything here. There is nothing to sign.
