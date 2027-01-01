# How a release is made

**Merging a new version to `main` publishes it on npm.** `cargo run -p xtask -- release 0.1.3 2027-01-01` prepares it: it joins the files in [changes](../changes/README.md) into a section of [CHANGELOG.md](../CHANGELOG.md), removes them, and sets `version` in `Cargo.toml`. Run `cargo metadata` for `Cargo.lock`, read the section, and make it one pull request. Without that section nothing is published.

[publish.yml](../.github/workflows/publish.yml) then builds the program for six systems, packs the packages, proves the packed files on six kinds of machines, and only then publishes them. It sends the programs first and the command last: [npm-release.sh](../scripts/npm-release.sh) waits until npm gives out all six programs, and five minutes more, because a server of npm may repeat an old answer for so long. Otherwise `npm install` ends well and finds no program. No token is stored anywhere: npm trusts this repository, this file and the environment `npm`, which only `main` can use.

**Before each release,** start [Real MCP servers](../.github/workflows/real-servers.yml) and [Real skills](../.github/workflows/real-skills.yml) by hand and read their summaries. Nothing starts them by itself, because a run that nobody reads is noise.

- The one for the servers begins with "What changed". If something did, commit the page below it as [mcp-servers.md](mcp-servers.md). The run is green whatever a server does.
- The one for the skills names what doesn't work, and fails for anything new. Repair it, or write its reason into [known.tsv](../scripts/real-skills/known.tsv).

**To rehearse all of it,** push a branch named `rehearse/…`. It does everything but publish. Do this for a change to the packages or to the workflow, and not for others: it takes the few machines with macOS. A branch named `rehearse/without-mac/…` leaves those out. Started by hand on `main` with `dry_run`, the workflow also asks npm whether it is trusted.

**Before each release, try the new program with what the version before has left,** and the version before with what the new one leaves:

```
scripts/try-upgrade/run.sh <program> 0.1.3
```

It installs that version from npm, has sessions with a scripted model, kills one in the middle, and goes on with each in the other program. Nothing may be lost or damaged. Somebody who goes back with `blinkcode update` may lack what is new. It needs npm, Python and tmux, and a fresh user on a machine to throw away. Tests with files of an earlier version stay in the repository, so a pull request shows most of it. This trial finds what nobody has thought of: 0.1.4 would have refused every session that 0.1.3 had with somebody's own provider.

**And run all tests once as the static program that is published for Linux.** Rust's library does less there, and says so nowhere: it leaves out a flag, or has no answer for when a file was made. A pull request runs only the tests of the sandbox that way. On a Linux machine with `musl-tools`, about 20 minutes:

```
rustup target add x86_64-unknown-linux-musl
cargo build -p blinkcode-mcp --example mcp_test_server --locked --target x86_64-unknown-linux-musl
cargo nextest run --workspace --locked --no-fail-fast --target x86_64-unknown-linux-musl
```

Write `secure` for `secure_checked` in the line `libmimalloc-sys` of `Cargo.toml` for this run. Then a write past the end of a block ends the program, also one in a C library.

**After npm, the same run makes the release on GitHub:** the tag with its message, the programs for all six systems, `SHA256SUMS`, a list of everything that is built in (`blinkcode.cdx.json`, CycloneDX), and a signed record of the commit and the workflow for each file. [github-release.sh](../scripts/github-release.sh) fills a draft, loads it back, compares it, and only then makes it public. **Nobody can change a public release, us included.** So what is wrong in one is repaired with the next version.

**What people read there first is the beginning of the section in CHANGELOG.md:** one or two sentences and up to three points, before its first heading. Write what matters most to somebody who decides whether to update.

**When a run breaks off** in the middle, start its failed jobs again. What npm has already is left out. This is also what to do when npm doesn't show a program within 30 minutes.

## The packages

| Package | What is in it |
|---|---|
| `blinkcode` | The command `blinkcode`: a small [starter](../packaging/npm/blinkcode/bin/blinkcode) for Node.js |
| `@blinkdotnew/blinkcode-<system>` | The program for one system. npm installs only the one that fits |
| `@blinkdotnew/blinkcode` | The same as `blinkcode`, for those who have it under the name of 0.1.0 |

- **A copy keeps its name.** The starter tells the program which package it is from, and `blinkcode update`, `uninstall` and `doctor` go by that. npm lets only one of the two have the command, and the README says how to change.
- **Nothing runs during the installation.** npm 12, pnpm and Bun allow no install scripts by default, and an agent with access to your files shouldn't need one.
- **Node.js stands in front of each start,** which costs about 30 ms. The program can't take the place of the starter at the first start: another start at that moment would read a program as a script. `measure.mjs` says what it costs on a machine.
- **The program for Linux is static.** It needs no libraries of the system. Its memory comes from mimalloc, because what musl has for that serves one thread after the other: 50 agents took more than twice as long with it.
- **`start.mjs` says how long a start takes on every system,** from the packages, beside the version that npm has. The limits in [performance.md](performance.md) are measured with a program that is built in another way. Its numbers stand in the summary of the run. They stop no release.
- **A download may have 20 MB at most.** `pack.mjs` refuses more, and warns above 19.5 MB. The job `release` packs the largest one, for Linux on Intel, at every pull request.

`node packaging/npm/prove.mjs` installs the packed files with npm, pnpm, Yarn and Bun from a registry on this computer, starts them, has one turn with a scripted model, updates with the line that `blinkcode update` says, and uninstalls with the one of `blinkcode uninstall`. It does so for both names, and from 0.1.0 as npm has it. The job `release` runs it for Linux on Intel at every pull request.
