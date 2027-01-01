# The sandbox

How it works, and what it doesn't hold: [docs/sandbox.md](../../docs/sandbox.md).

**Before you call a change ready, run the tests in the static build too.** What we publish for Linux is a static program, and the tests of a pull request only run the normal one. The two can differ without a word from the compiler: `File::options().custom_flags(libc::O_PATH)` opens with `O_PATH` in the normal one and without it in the static one.

```sh
sudo apt-get install musl-tools
rustup target add x86_64-unknown-linux-musl
scripts/dev/allow-sandbox.sh
cargo nextest run -p blinkcode-sandbox
cargo nextest run -p blinkcode-sandbox --target x86_64-unknown-linux-musl
```

Don't let two checkouts share a target folder. Cargo can take the library of the one for that of the other, and then you test the wrong code.

**What can't be protected stops the command.** After an error, never go on because a command surely can't do it either. Ask the system, and go on only after a clear no.
