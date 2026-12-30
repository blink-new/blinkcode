# Features of `tools`

How to read this list: [parity.md](../parity.md).

## Commands

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0522 | The agent runs shell commands, with a time limit you can set and it can ask to change | The output and the exit code reach the model; a command over its limit isn't lost but goes on in the background | core | CC-250 CC-388 CC-1027 CC-1029 CX-124 OC-067 |
| F-0523 | A folder a command changes to stays for the next one, and never leads out of the project unnoticed | `cd sub`, then `pwd` prints `sub`; after `cd /`, the model is told where it is | core | CC-251 CC-1042 |
| F-0524 | Long output is shortened to its start and end, and kept whole in a file the model can read | 40,000 characters give a short text with a path, and the file has every byte | core | CC-252 CC-351 CC-1028 OC-079 |
| F-0525 | Long commands run in the background and report when they end, so that nobody has to ask again and again | A server returns at once; the end of a second command starts the next answer by itself | core | CC-253 CC-1037 CC-1056 CC-1086 CC-1089 CC-1309 CC-1399 |
| F-0526 | Look at a background command's output and stop it | The process and its children are gone, and the model gets the last lines | core | CC-276 |
| F-0527 | The agent can answer a program that asks something | A program that waits for `y` gets it, after a permission question, and its new output comes back | core | CX-125 |
| F-0528 | An exit code that only means "nothing found" isn't shown as a failure | `grep nomatch f` isn't marked as an error, and `false` is | common | CC-254 |
| F-0529 | Wake the agent when a command prints a certain line or a connection sends something | Two lines a second apart, and two messages of a connection, each give one event, and nothing is asked in between | common | CC-279 |
| F-0530 | The agent uses PowerShell on Windows, and elsewhere when you want it | `Get-Date` runs, with the same limits and rules | niche | CC-291 CC-364 CC-1175 CC-1232 CC-1300 |

## Files

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0531 | The agent reads files with line numbers, page by page | A file of 10,000 lines gives its first page and says how to go on; one of 1 GB is read without loading it whole | core | CC-256 CC-1165 OC-061 |
| F-0532 | The agent can look at pictures | A PNG arrives as a picture, made smaller when it is too large; a model that can't see says so | core | CC-257 CX-129 |
| F-0533 | The agent can read PDFs, all or some pages | Pages 1 to 5 of 12 arrive; a long one without pages gives its first ten and says how to go on | common | CC-258 |
| F-0534 | The agent reads notebooks with their outputs | Cells and results are in the text | common | CC-259 |
| F-0535 | A file that isn't text is named instead of printed | A `.zip` gives an error with a hint, and no bytes | common | CC-260 |
| F-0536 | The agent changes an exact piece of a file, and an unclear change fails without touching it | The named piece changes and no other byte does; two places that fit without `replace_all` change nothing, and the error says what would make it clear | core | CC-261 OC-062 |
| F-0537 | A file that changed since the agent read it isn't overwritten blindly | After an edit from outside the agent's edit fails, and works after reading again | core | CC-262 |
| F-0538 | Encoding, line ends and file rights stay as they were, and a file we can't keep intact isn't changed | A file with a mark, CRLF and the right to run keeps all three; one in an unknown encoding is refused with its bytes unchanged | common | CC-263 |
| F-0539 | The agent makes and replaces files, with the folders they need | `a/b/c.txt` is there with the exact bytes | core | CC-264 OC-063 |
| F-0540 | Models trained on patches can change several files with one | One patch adds, changes, moves and deletes four files, or none when a part doesn't fit | core | CX-127 OC-064 |
| F-0541 | The agent changes, adds and deletes cells of a notebook | Each of the three leaves a valid notebook, and a new cell is first when no place is named | common | CC-265 |
| F-0542 | After an edit the agent sees the new errors a language server finds | An edit with a wrong type brings the error back without a build, and old errors aren't repeated | common | CX-213 OC-137 |
| F-0543 | Files are formatted after an edit, with the project's formatter or one you name | A `.go` file is as `gofmt` leaves it before the model reads it again; another ending isn't touched | common | CX-214 OC-138 OC-139 |
| F-0544 | In a project under Perforce, the agent asks for a file to be opened instead of forcing a change | A write-protected file gives an error that names the command, and the file stays as it is | niche | CC-1224 |
| F-0545 | The agent finds files by name | `**/*.ts` gives a sorted list, leaves out what Git ignores and stops at a limit it names | core | CC-266 CC-1176 CC-1177 OC-065 |
| F-0546 | The agent searches in files without needing another program | Text with special signs is found as written; counts, context and file kinds work. How long a million files take is a limit in [performance.md](../performance.md) | core | CC-267 CC-268 CC-511 CC-1178 CC-1391 OC-066 |

## Code intelligence

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0547 | The agent asks a language server for definitions, uses, types and symbols | With a scripted server, the places of a definition and of its uses, a type and the symbols of a file come back | common | CC-285 |
| F-0700 | Name a language server of your own in the settings, for the endings of the files it is for | An error that only this server finds is in the result of an edit; one from a project starts only after your yes | common | ours |
| F-0548 | Get the plugin for a language offered when its server is installed | With a `gopls` in the path, editing a `.go` file shows one offer | common | CC-891 CC-914 |

## The web

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0549 | The agent reads a web page as clean text | An HTML page arrives as readable Markdown; a second look within minutes makes no new request; an address on this computer is refused | core | CC-269 CC-1141 CC-1304 CC-1305 CC-1306 OC-068 |
| F-0550 | The agent searches the web and names its sources | With a scripted search service, titles and addresses come back, and none from a domain that was left out; when one service is at its limit the next one answers | core | CC-271 CC-1197 CC-1307 CC-1308 CX-130 OC-069 |
| F-0551 | Pages can be read in a context of their own, so that they don't fill the main one | The main conversation has only the answer and the address | niche | CC-270 |
| F-0552 | The agent opens a page in a real browser, clicks, and reads errors | It clicks through a local page and finds a planted error in its console | common | CC-089 CC-978 CC-1150 OC-078 AG-050 |
| F-0553 | That browser starts empty, without your sign-ins | No cookie of your own browser reaches the page | common | AG-051 |
| F-0554 | A task on a screen ends with a picture as evidence | The report names the picture, and it is shown where the terminal can | common | AG-045 |
| F-0555 | The agent uses other programs on the screen, each after your yes | A click in a program you didn't allow asks | niche | CC-979 |

## Working together with you

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0556 | The agent keeps a list of steps you can follow | The list on screen follows each change of a step | core | CC-274 CC-275 CC-1156 CC-1158 CC-1288 CX-128 OC-076 |
| F-0557 | The agent asks you with choices, and you can always type your own answer | Choosing the second one, several ones and typing an answer all reach the model | core | CC-273 CC-325 CX-131 OC-070 |
| F-0689 | Several questions in a row are one form: go back and forth, choose one or several, write your own answer, and send them together | Of three questions the second is answered first, the first one is changed afterwards, and the model gets all three answers in one piece; Esc sends none | core | ours |
| F-0690 | The agent can ask for a key or a password and never sees it | What was typed into the hidden field is in the variable of the one command that needed it; it is in no request, session file, log, export or output, also when that command prints it or its Base64 form | core | ours |
| F-0691 | Before you give a secret you see which command gets it and which hosts it may reach, and you choose how long it counts: this command, this session, or this project | Another command doesn't have it; one kept for the project is in the keychain and in no file; the next session asks nothing, and `/secrets` takes it away | core | ours |
| F-0692 | A run without a person takes such a secret from a variable you named, or says which one is missing | With `--secret-env STRIPE_KEY` the command has it, and without it the run ends with the name and never with a guess | common | ours |
| F-0558 | The agent shows its plan and waits for your yes | The plan is on screen, and the mode changes only after the yes | core | CC-277 |
| F-0559 | The agent uses a skill by its name | The text is in the next request, and a wrong name gives the names there are | core | CC-280 OC-071 |
| F-0560 | Tools that are rarely needed are found by searching for them, so that their descriptions don't cost tokens | With 200 tools of servers, the first request has only the search; the right one is found and then works | common | CC-281 CX-134 OC-116 |
| F-0561 | The agent can make a worktree for its work and remove it | Its next command runs in the new folder; removing one with changes fails until it says so | common | CC-278 OC-075 |
| F-0562 | The agent finds an earlier session by its text, and you can name one with `@` | A word from an old session leads to it, and only from the same project; one named with `@` can be read | common | CX-066 OC-074 |
| F-0563 | The agent can wait for a time without spending tokens, and your message wakes it | During the wait no request is sent, and a prompt ends it | niche | CC-287 CX-138 |
| F-0564 | The agent can ask how much room is left | The number equals the one on screen | niche | CX-137 |
| F-0565 | The agent can call several tools with one small script and get only its result back | A script that reads two files side by side returns one value, and each call was judged by the rules | niche | CC-292 CC-1162 CX-140 OC-073 |
| F-0566 | Findings of a review are a list with file, line and weight, not only text | Each finding is a line you can open | niche | CC-290 |
| F-0567 | The agent can end a conversation that was closed on purpose | After it a new prompt is refused until a new session | niche | CC-295 |
| F-0568 | The agent can send you a notice on this computer | One notice appears when the window isn't in front | niche | CC-296 CC-1120 |
| F-0569 | The agent makes pictures with a model that can, and saves them where you say | The file is there, and its price is on the receipt | niche | CX-139 OC-077 |
| F-0570 | Publish a page the agent made to your Blink account and get a link | With a scripted account service the link shows the page; without a sign-in it says so | niche | CC-297 |
| F-0701 | A tool of your own is one file in any language, for you or the project; those of OpenCode work | A script in `.blinkcode/tools/` is offered after your yes, gets its arguments as JSON, runs in the sandbox and is refused by a rule with its name; a changed one asks again; one from `.opencode/tool/` gives the same answer as there | core | ours |

## For open models

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0571 | Small mistakes in a call are repaired, and nothing is guessed | `{"limit":"20"}` runs as the number 20 and `path` counts as `file_path`; a missing argument gives an error that shows the right form | core | OC-145 |
| F-0572 | Each model gets the tools and the form of edits it is best at | A model trained on patches sees only `Patch`, another one only `Edit` and `Write` | core | ours |
| F-0573 | Calls that only read run side by side | Three reads of 1 s end in under 2 s, and their results are in the order of the calls | core | CC-1195 CX-141 |
