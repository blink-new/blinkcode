# Features of `account`

How to read this list: [parity.md](../parity.md).

## Signing in

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0001 | Sign in with the browser from `blinkcode login`, `/login` or the first start | With a scripted sign-in server each of the three ways stores the key; `blinkcode auth status` then exits 0 and the next request carries it | core | CC-010 CC-191 CC-955 |
| F-0002 | Sign in on a machine without a browser, or over SSH, by pasting an address | Without a display, the address pasted from a browser on another computer ends the sign-in, and the key is on no screen | core | CC-1172 |
| F-0003 | Sign in with a key read from standard input, so that it isn't in the shell's history | `printenv KEY` piped into `blinkcode login --with-key` stores it and prints no part of it | core | CX-027 |
| F-0004 | See who is signed in, how, and which key is used, with `blinkcode auth status` | With only a key in a variable it names the variable and exits 0; signed out it exits 3 and says how to sign in | core | CC-012 CX-028 |
| F-0005 | Forget a sign-in with `blinkcode logout` or `/logout` | Afterwards the key is in no file and no keychain, and the next prompt offers to sign in | core | CC-011 |
| F-0006 | Make a key for automation that is shown once and not saved | It is printed once, and no file changes | common | CC-013 CC-1213 CC-1214 |
| F-0007 | Keep several sign-ins and switch between them by name, for one run or for good | Two accounts at one scripted server: `--profile work` uses the second key once, and after switching it is the one for every start | common | CC-094 CC-1019 CC-1403 OC-010 |
| F-0008 | Keys are kept in the system's keychain, or in a file only you can read | On Linux without a keychain the file has mode 0600; with a keychain no file holds the key | core | CC-956 CC-997 CX-229 |
| F-0009 | One documented order decides which key is used, and `/status` names the winner | For each pair of places a table test finds the documented one in the request, and `/status` names the same one | core | CC-957 CC-986 CC-987 CC-1215 |
| F-0010 | Get the key from a command of your own, asked again when it is refused or too old | After a 401, and after the time you set, the command runs once more, and the new key is in the next request | common | CC-324 CC-958 CC-1049 |
| F-0011 | Save the key of another provider and use it next to Blink | A key saved for a second provider reaches only that provider's address | core | OC-054 |
| F-0012 | A sign-in that ended says so and offers to renew it, without losing what was typed | After a 401 in the middle of a session the draft and the conversation are still there, and signing in goes on with the turn | core | ours |

## Plan and money

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0013 | See plan, balance, limits and when they reset with `/usage` or `blinkcode usage --json` | The numbers equal those of the scripted account service; without a network it says so and shows the session's own numbers | core | CC-821 CX-108 OC-151 |
| F-0014 | Get one warning before the balance or a limit runs out | Crossing the first mark shows one line, once, and the turn goes on | common | CX-223 |
| F-0015 | With no balance left, the program says what happened and opens the page where to add some, and goes on afterwards | A 402 gives the message with a link; after the balance is there, the same turn ends without typing it again | core | CC-244 CC-826 |
| F-0697 | Blink is a provider that needs no setup: who is signed in with the `blink` command has every model at once | With only the sign-in of that command on the computer, the first start asks for nothing but the trust, and the first answer comes from the gateway | core | ours |
| F-0698 | At Blink you pay what its router charges: price for each model, balance and workspace are on the screen before you choose | The prices in the list and on the receipt equal those the scripted gateway sends, also after it changed one, and a plan that lacks a model says so before the first request | core | ours |
| F-0016 | Sign in from CI with the identity of the job, without a stored secret | A token of a test issuer gets a key that ends with the job | niche | CC-1008 CC-1018 CC-1023 CX-230 OC-157 |
| F-0017 | Set up a company's gateway and policy by signing in to the company's address | One sign-in at a scripted company address brings its models and its policy, and both are named in `/status` | common | CC-410 CC-411 CC-412 CC-414 CC-420 OC-156 |
