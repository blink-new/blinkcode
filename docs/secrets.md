# Secrets for the agent

An agent can need a key or a password, and never needs to see it. It asks with `RequestSecret`, or a script names a variable with `--secret-env`. One command gets the value, and the model reads `[hidden]` wherever it is printed.

## In a script

```sh
read -rs STRIPE_KEY; export STRIPE_KEY
blinkcode -p "list our Stripe plans" --secret-env STRIPE_KEY
```

`read -rs` takes what you type or paste and shows nothing. Don't write the value on the line itself: the shell keeps its lines in a file. In PowerShell:

```powershell
$env:STRIPE_KEY = [Net.NetworkCredential]::new('', (Read-Host STRIPE_KEY -AsSecureString)).Password
blinkcode -p "list our Stripe plans" --secret-env STRIPE_KEY
```

In a CI the variable is there already, so the second line is enough.

- The agent learns that `STRIPE_KEY` is there. A command that names it in `secrets` has the variable, and no other one does.
- We take the variable out of our own environment at the start, so no hook, MCP server or other command inherits it. That also means that a provider can't take its key from a variable you name here.
- When the agent needs one you didn't name, the run ends with its name. It doesn't guess.
- Without a person, naming it is your yes for this run. With one, on the screen or with `--attended`, every command that gets it is a question, also in `full-access`.
- The yes is for the secret only. What a command may do otherwise is decided as always.

## What holds

- **The value is in nothing that is sent, saved or shown:** no request to a model, session file, saved output, `--debug` file, hook input or screen.
- **It is found in these forms too:**
  - **Base64,** also as a part of something longer, and then to the end of that Base64. Both alphabets count.
  - **In an address** (`%2F`, with capital or small letters, and `+` for a space) **and in JSON** (`\n`, `\"`).
  - **Hexadecimal,** with capital or small letters, as `xxd -p`, `xxd` and `od -tx1` write it.
  - **With other line ends:** `\n`, `\r\n`, and broken into lines, as `base64` does.
- **In the output of the command that has it** any 8 characters in a row are hidden as well, so cutting it in two doesn't help, and each line of a value with several lines.
- **A short one** (fewer than 8 characters) is hidden only in the output of its own command. Elsewhere it is an ordinary word, such as `admin`.
- **A yes is for one command:** its words, its folder and the walls it was shown with. The same command outside the sandbox, or with more places to write to, is asked about again. A yes for a secret never answers another question, such as one of your rules. No rule, no hook and no mode gives it for you, `full-access` included.
- **Beside it:** no command that could look into the one that has it runs at the same time. On Linux that is every command outside the sandbox, on macOS every command.
- **Commands that outlive us** never have one: a command with a secret ends when the session does.

## What doesn't

- **A command that gets a secret can pass it on.** It can send it to a host it can reach, or write it to a file in a form we don't know: reversed, encrypted, compressed, as Base32 or in octal (`od` alone), coded twice, one letter in each line. Say yes only to commands you understand.
- **A rest that stands alone** can be seen: fewer than 8 characters, such as the last row of `xxd`, and elsewhere than in the output of that command a single line of a value with several lines, when it has fewer than 32 characters.
- **Undo keeps the old contents of files** that commands and edits change, in our own folder, which no command can read. A value that a command has written into a file of the project gets there with it.
- **A yes is for the scripts of a command as they were.** When `./deploy.sh` has changed since, also while you looked at the question, the same words are asked about again. Shell scripts and those of `package.json` are followed to the scripts they start. What a program in another language loads isn't: after a yes for `python deploy.py`, a module that it imports can change unseen. Where nobody can tell what a command runs, such as `cargo run`, a yes counts once.
- **Other programs of the same person** can read the variables of a command that runs: a second session, an MCP server, on macOS also a language server. No sandbox of macOS prevents that. The arguments of every program are visible to everybody on the computer. So a command should take its secret from the variable (`curl -H @-`, `--password-stdin`) and not put it into its arguments.
- **A shell that has `export`ed it** still has it, and other programs of the person can read it there. We wipe it only in our own environment, before we do anything else. Written in front of `blinkcode` on the same line it isn't exported, but the line stays in the shell's history.
- **A recording of the keys themselves** (`script -I`) has the value, and no program can prevent that.
- **What the agent knew before:** a key it has read in a file, or that you have typed into the prompt, was already sent.
