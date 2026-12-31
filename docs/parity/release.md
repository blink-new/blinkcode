# Features of `release`

How to read this list: [parity.md](../parity.md).

## Installing

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0675 | Install with one line on macOS, Linux and Windows, without Node or a password | On a clean machine of each kind the line, then `blinkcode --version` works | core | CC-948 CX-231 OC-159 |
| F-0676 | Install with Homebrew, npm, WinGet, and the package managers of Linux | Each gives the same program on its own clean machine | core | CC-949 |
| F-0677 | One program for macOS, Windows and Linux, on x64 and ARM, on Alpine and in WSL | On each one it starts and answers a prompt of the scripted model; on x64 also without AVX2 | core | CC-950 OC-162 |
| F-0678 | The download is under 22 MB | The size of the largest packed program is checked at every pull request, and that of every one before it is published | common | CX-233 OC-161 |
| F-0679 | You can check that a download is ours | The checksum and the signature of each file are checked by the installer, and a changed byte stops it | common | CC-953 |
| F-0680 | A version is made by CI from a tag, the same way each time | The files of a release come from one run, with their notes, and none was made by hand | core | ours |

## New versions

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0681 | Be told about a new version, and nothing installs itself | With a newer one on a scripted server one line says so; the program on disk is the same, and nothing is asked with the check off | core | CC-951 CC-1326 CC-1345 CX-232 OC-160 |
| F-0682 | Install it with `blinkcode update`, through the package manager that was used | Installed by npm it calls npm, and else it replaces itself; the new version answers afterwards, a running session goes on with the old one, and a broken download changes nothing | core | CC-008 CC-1223 CX-036 |
| F-0683 | Install a certain version, follow a channel, or stay on one | `blinkcode update --to 0.4.2` installs that one, `stable` skips a version that is only `latest`, and a pin in the settings keeps the one you have | common | CC-009 CC-343 CC-429 CC-952 |
| F-0684 | Go back to the version before in one step | After `blinkcode update --back` the old one answers, with all settings and sessions | core | ours |
| F-0685 | Start again into the new version and go on with the session | The new process has the same session, with its draft | common | CC-235 |
| F-0686 | A company sets the oldest and the newest version that may be used | Below the oldest and above the newest one the start is refused, with what to do | common | CC-467 CC-468 CC-943 |

## In other people's CI

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0687 | Use it in GitHub Actions, where the project's own code can't read the key | A run answers a comment, and a step of the project finds no key in its environment | common | CC-243 CC-973 CX-058 |
| F-0688 | Use it in GitLab | The published example runs against the scripted model | common | CC-974 |
