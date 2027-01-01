# How a release is made

**Merging a new version to `main` publishes it on npm.** `cargo run -p xtask -- release 0.1.3 2027-01-01` prepares it: it joins the files in [changes](../changes/README.md) into a section of [CHANGELOG.md](../CHANGELOG.md), removes them, and sets `version` in `Cargo.toml`. Run `cargo metadata` for `Cargo.lock`, read the section, and make it one pull request. Without that section nothing is published.

[publish.yml](../.github/workflows/publish.yml) then builds the program for six systems, packs the packages, proves the packed files on six kinds of machines, and only then publishes them. It sends the programs first and the command last: [npm-release.sh](../scripts/npm-release.sh) waits until npm gives out all six programs, and five minutes more, because a server of npm may repeat an old answer for so long. Otherwise `npm install` ends well and finds no program. No token is stored anywhere: npm trusts this repository, this file and the environment `npm`, which only `main` can use.

**Before each release,** start [Real MCP servers](../.github/workflows/real-servers.yml) and [Real skills](../.github/workflows/real-skills.yml) by hand and read their summaries. Nothing starts them by itself, because a run that nobody reads is noise.

- The one for the servers begins with "What changed". If something did, commit the page below it as [mcp-servers.md](mcp-servers.md). The run is green whatever a server does.
- The one for the skills names what doesn't work, and fails for anything new. Repair it, or write its reason into [known.tsv](../scripts/real-skills/known.tsv).

**To rehearse all of it,** push a branch named `rehearse/…`. It does everything but publish. Do this for a change to the packages or to the workflow, and not for others: it takes the few machines with macOS. A branch named `rehearse/without-mac/…` leaves those out. Started by hand on `main` with `dry_run`, the workflow also asks npm whether it is trusted.

**When a run breaks off** in the middle, start its failed jobs again. What npm has already is left out. This is also what to do when npm doesn't show a program within ten minutes.

## The packages

| Package | What is in it |
|---|---|
| `blinkcode` | The command `blinkcode`: a small [starter](../packaging/npm/blinkcode/bin/blinkcode) for Node.js |
| `@blinkdotnew/blinkcode-<system>` | The program for one system. npm installs only the one that fits |
| `@blinkdotnew/blinkcode` | The same as `blinkcode`, for those who have it under the name of 0.1.0 |

- **A copy keeps its name.** The starter tells the program which package it is from, and `blinkcode update`, `uninstall` and `doctor` go by that. npm lets only one of the two have the command, and the README says how to change.
- **Nothing runs during the installation.** npm 12, pnpm and Bun allow no install scripts by default, and an agent with access to your files shouldn't need one.
- **Node.js stands in front of each start,** which costs about 30 ms. The program can't take the place of the starter at the first start: another start at that moment would read a program as a script. `measure.mjs` says what it costs on a machine.
- **The program for Linux is static.** It needs no libraries of the system.
- **A download may have 20 MB at most.** `pack.mjs` refuses more, and warns above 19.5 MB. The job `release` packs the largest one, for Linux on Intel, at every pull request.

`node packaging/npm/prove.mjs` installs the packed files with npm, pnpm, Yarn and Bun from a registry on this computer, starts them, has one turn with a scripted model, updates with the line that `blinkcode update` says, and uninstalls with the one of `blinkcode uninstall`. It does so for both names, and from 0.1.0 as npm has it. The job `release` runs it for Linux on Intel at every pull request.
