# How a release is made

**Merging a new version to `main` publishes it on npm.** In one pull request, change `version` in `Cargo.toml` (then run `cargo metadata` for `Cargo.lock`) and give the version its section in [CHANGELOG.md](../CHANGELOG.md). Without that section nothing is published.

[publish.yml](../.github/workflows/publish.yml) then builds the program for six systems, packs the packages, proves the packed files on five kinds of machines, and only then publishes them. No token is stored anywhere: npm trusts this repository, this file and the environment `npm`, which only `main` can use.

**To rehearse all of it,** push a branch named `rehearse/…`. It does everything but publish. Do this for a change to the packages or to the workflow, and not for others: it takes the few machines with macOS. A branch named `rehearse/without-mac/…` leaves those out. Started by hand on `main` with `dry_run`, the workflow also asks npm whether it is trusted.

**When a run breaks off** in the middle, start its failed jobs again. What npm has already is left out.

## The packages

| Package | What is in it |
|---|---|
| `@blinkdotnew/blinkcode` | The command `blinkcode`: a small [starter](../packaging/npm/blinkcode/bin/blinkcode) for Node.js |
| `@blinkdotnew/blinkcode-<system>` | The program for one system. npm installs only the one that fits |
| `blinkcode` | Only the name, so that nobody else can take it |

- **Nothing runs during the installation.** npm 12, pnpm and Bun allow no install scripts by default, and an agent with access to your files shouldn't need one.
- **Node.js stands in front of each start,** which costs about 30 ms. The program can't take the place of the starter at the first start: another start at that moment would read a program as a script. `measure.mjs` says what it costs on a machine.
- **The program for Linux is static.** It needs no libraries of the system.
- **A download may have 20 MB at most.** `pack.mjs` refuses more.

`node packaging/npm/prove.mjs` installs the packed files with npm, pnpm, Yarn and Bun from a registry on this computer, starts them, has one turn with a scripted model, updates with the line that `blinkcode update` says, and uninstalls with the one of `blinkcode uninstall`.
