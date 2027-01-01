# Features of `tui`

How to read this list: [parity.md](../parity.md).

## First start

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0574 | The first start asks as little as possible: sign in, trust this folder, begin | From an empty home folder, three key presses lead to the prompt | core | CC-954 |
| F-0575 | Type before the program is ready: nothing is lost | Text typed in the first 200 ms is in the prompt, and nothing was sent | core | CX-090 |
| F-0576 | The first screen is there in 50 ms, and a key shows within 16 ms | The limits hold in CI, also while an answer streams and in a session of 10,000 messages | core | ours |
| F-0577 | Leave with `/exit`, Ctrl+D or Ctrl+C twice; the terminal is as before, with a line on how to go on | One press doesn't end it; afterwards the terminal's modes, title and cursor are the old ones, and the line opens the session | core | CC-138 CC-139 CC-192 CX-121 |
| F-0578 | Put the program aside with Ctrl+Z | `fg` brings the same screen back, with the draft | niche | CC-150 |

## Writing a prompt

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0579 | Add a line with Shift+Enter, Alt+Enter, Ctrl+J, or `\` and Enter | Each adds a line and sends nothing, in each terminal we list | core | CC-125 CX-062 OC-031 |
| F-0580 | Get Shift+Enter to work in terminals that don't send it | `/terminal-setup` changes the terminal's file once, after a copy, or says that nothing is needed | common | CC-173 CC-209 |
| F-0581 | Paste a long text as one block that stays whole | 200 lines show as one mark, nothing is sent early, and the request has the exact text | core | CC-126 CX-081 OC-048 |
| F-0582 | Paste a picture, or drag a file in, a PDF too | A picture from the clipboard is in the request; a PDF with spaces in its path that was dragged in is attached, and its pages reach the model | core | CC-127 CX-082 |
| F-0583 | See what is attached, as a real picture where the terminal can, and take it away | A removed one isn't in the request; a model that can't read the kind says so before sending | core | ours |
| F-0584 | Name a file or folder with `@` and find it by typing some letters | `@mai` offers `src/main.rs`; its text is in the request without a tool call; ignored files aren't offered | core | CC-128 CC-408 CC-469 CC-1083 CC-1105 CX-065 OC-032 |
| F-0585 | Name some lines with `@file#20-45` | Only those lines are in the request | common | CC-129 |
| F-0586 | The list for `@` stays quick in a repository of a million files | Each key shows within its limit while the folder is still being read | core | ours |
| F-0587 | Run a command yourself with `!`; its output is there for the agent | It runs without a question, and the next request has command and output | core | CC-130 CC-470 CX-068 OC-033 |
| F-0588 | Complete such a command with Tab, from earlier ones and paths | `! ech` becomes the earlier `! echo hi` | common | CC-131 |
| F-0589 | Type `/` and see the commands that fit, with what they do | `/adddir` marks `/add-dir`; a word that fits nothing runs nothing | core | CC-132 CC-175 |
| F-0590 | Complete what comes after a command with Tab | `/effort h` becomes `/effort high`, and names of servers complete too | common | CC-1406 CX-122 |
| F-0591 | Use a skill in the middle of a prompt | `run the tests, then /com` and Tab puts the first match in | common | CC-133 CX-067 |
| F-0592 | Find every action in one list with Ctrl+P | Each command and setting can be reached from it | core | OC-034 |
| F-0593 | Get earlier prompts back with Up, for this folder, also after a restart | The last prompt is back, and the draft you had isn't lost | core | CC-134 CX-069 CX-203 OC-042 |
| F-0594 | Search earlier prompts with Ctrl+R | Some letters of an old prompt find it, and Enter puts it in the editor without sending it | core | CC-135 |
| F-0595 | Put a draft aside with Ctrl+S and get it back | Text, cursor and attachments return, also after a restart | common | CC-147 OC-041 |
| F-0596 | Write the prompt in your own editor with Ctrl+G | What you saved is the draft, and pasted blocks are still attached | core | CC-146 CC-401 CX-070 OC-035 |
| F-0597 | Undo and redo while writing | A deleted block of pasted text comes back whole | common | CX-080 |
| F-0598 | The usual keys of a shell work: by word, to the ends of a line, cut and put back | Ctrl+K and Ctrl+Y bring the text back, and a word is one in every script | core | CC-153 CC-1066 CX-078 |
| F-0599 | Edit with the keys of Vim | A table of key sequences gives the text Vim gives, with counts, operators and `.` | common | CC-155 CC-390 CX-079 |
| F-0600 | Leave insert mode with two letters of your own | `jj` typed quickly leaves it, and slowly it is text | niche | CC-156 CC-552 |
| F-0601 | Esc twice empties the draft; with an empty one it lets you go back to an earlier prompt | The emptied text is in the history, and the list of prompts opens | core | CC-137 |
| F-0602 | Keep ten prompts or commands under the numbers | The first one runs its command | niche | CX-113 |
| F-0603 | See misspelled words underlined, with a checker you have installed | `teh` is underlined, and nothing is without one | niche | CC-165 CC-522 |
| F-0604 | Write `:heart:` for a sign | It becomes the sign at the second colon | niche | CC-164 CC-392 |
| F-0605 | Speak a prompt | With a scripted service, held keys put the words in the draft, and nothing is sent by itself | niche | CC-168 CC-553 CC-554 AG-071 |

## Reading the work

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0606 | Answers are easy to read while they are written: headings, lists, tables, code with colors | A table with wide characters lines up at 40 and 200 columns, and no line jumps while text arrives | core | CC-540 CC-877 CC-1167 |
| F-0607 | Diagrams and formulas are drawn, with their source one key away | A flow chart and a formula are drawn, and one with a mistake shows its source | common | CX-083 OC-049 AG-047 |
| F-0608 | Open links and files from the text, at the right line of your editor | `src/a.rs:12` opens there; an address shows where it really leads | common | CC-163 CC-172 CC-409 CC-1353 CX-084 |
| F-0609 | Read everything that happened with Ctrl+O: each call with its whole output, time and model | One key opens the result that is cut short on a page, complete, and the arrows lead to the other calls | core | CC-080 CC-143 CC-550 CX-073 OC-057 |
| F-0610 | Move through the conversation with the keyboard: by prompt, by block, to the ends | Every block can be reached, opened and copied without the mouse | core | CC-144 OC-040 |
| F-0611 | Search the conversation, folded output and all | A word from the first turn is found and marked, in a session of 100,000 events within the limit | core | ours |
| F-0612 | Copy an answer, one block of code, or a quote with `/copy` or a key, over SSH too | The clipboard has the Markdown, without signs at the edge or breaks at the end of a line | core | CC-212 CC-360 CC-747 CX-071 |
| F-0613 | Select text with the mouse or the keys and copy it as it was written | A sentence over three lines is one line in the clipboard | common | CC-171 CC-361 CX-074 |
| F-0614 | Show plain text for selecting it with the terminal itself | No sign of ours is in what the terminal copies | common | CX-085 |
| F-0615 | See pictures in the terminal where it can show them | In such a terminal the picture is drawn, and elsewhere its name and size are shown | common | CC-1169 CC-1187 |
| F-0616 | Choose how much you see: normal, everything, or only prompts and results | With `verbose` the output of each call is whole; with `focus`, a turn of 30 calls is three blocks | common | CC-211 CC-551 CC-873 |
| F-0617 | Read what the model thought, when you want it | It is there while the model thinks, goes when the answer comes, and `/view verbose` shows all of it | common | CC-515 CC-764 |
| F-0618 | See with `/diff` what changed: in this session, in the last turn, since the last commit, in the branch, new files too | The view for turn 3 has only its changes, the one for the branch those of all its commits, and a file Git doesn't know yet is there | core | CC-161 CC-193 CC-1287 CX-105 OC-039 AG-048 |
| F-0619 | Write a remark on a line of a diff or a plan, and send them together | The request has the line and the remark | common | AG-042 |
| F-0620 | Read, change and approve the plan, and find it again later | A change made in the editor is in the next request, and the file stays | core | CC-181 CC-513 CC-569 CC-573 |
| F-0700 | Choose the folder where plans are kept, such as one in the project | With the setting the next plan is a file there, and without it nothing is written into the project | niche | CC-448 |
| F-0621 | Keep the plan beside the conversation on a wide screen | At 110 columns it is there, and below that it isn't | niche | CC-572 |
| F-0622 | Characters nobody can see are made visible in answers and in the output of commands | A zero-width sign and one that turns the direction of text are shown as their numbers | common | CC-1259 |
| F-0623 | On a wide screen, changes, files and agents can stand beside the conversation | At 200 columns the changes do, and at 80 they fill the screen | common | CX-086 |
| F-0624 | A line of 10 MB and a file of 1 GB don't slow the screen | A key shows within its limit while they are open | core | ours |
| F-0625 | The screen is usable at 20 columns, while its size changes, and over a slow line | At 20 columns nothing is cut that must be read, and 100 changes of size in a second leave one right picture | core | ours |

## Following and steering

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0626 | See what it is doing, for how long, and how many tokens came | The line changes with the text that arrives, and names the command that runs | common | CC-523 CC-524 CC-823 |
| F-0627 | See how long a turn took | It is on the receipt, and gone when switched off | niche | CC-516 CC-824 |
| F-0628 | The receipt of a turn is a few short lines you can open, with `u` to undo | `3 files changed` and `/undo` are there after a turn that did that, and opening it shows each check | core | ours |
| F-0629 | Show and hide the list of steps with a key | The steps are there with their state, and the list folds on a small screen | common | CC-148 |
| F-0630 | Send a running command or agent to the background with Ctrl+B | The turn goes on, and it is in the list | core | CC-145 OC-046 |
| F-0631 | See with `/tasks` everything that runs, and stop it | A server the agent started is listed, and gone after stopping it | core | CC-197 CC-850 CX-111 |
| F-0632 | See all agents of a session, open one, tell it something, stop it, and come back to the same place | Opening and closing one doesn't stop it; the draft and the place are the same afterwards | core | CC-705 CC-1079 CC-1277 CX-110 OC-113 |
| F-0633 | With 200 agents, group and filter the list and jump to the one that needs you | A key goes to each one that waits, in turn, and the list stays within its limit | core | AG-017 |
| F-0634 | Stop all agents with one shortcut, pressed twice | All of them end, and the session goes on | common | CC-154 |
| F-0635 | See all your sessions in one place: which ones need you, work or are done | One that needs an answer moves to the top within two seconds; you can answer from there | core | CC-365 CC-424 CC-839 CX-026 AG-029 |
| F-0636 | Look into a session from that list without opening it, and answer it | The last turn is shown without a request, and an answer given there reaches the session | common | AG-030 |
| F-0637 | Filter that list by state, name, folder or pull request | `s:working` leaves only those | niche | CC-842 |
| F-0638 | Keep several sessions open and switch between them, with a key, in the list, and by clicking | One that ended while you were away has a mark | core | OC-037 |
| F-0639 | Get a notice when a turn ends or a question waits, only while you look elsewhere | One notice for each, by the way your terminal knows, and none while the window is in front | core | CC-174 CC-457 CC-514 CX-087 OC-047 AG-034 |
| F-0640 | Read messages again that went by | The list has each with its time | niche | CC-242 |
| F-0641 | See the pull request of the branch and how its checks stand | With a scripted `gh`, `#1` appears, and is gone after the merge | common | CC-162 CC-463 CC-464 |
| F-0642 | See with `/status` version, model, sign-in, mode, folders, rules and where each setting comes from, also during an answer | Each fact is there, and none waits for the network | core | CC-190 CX-107 |

## Look and keys

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0643 | Colors for dark and light screens, chosen by themselves, with a preview in `/theme` | On a light screen each text has enough contrast; a choice is seen at once and kept | core | CC-206 CC-544 CC-868 CC-1076 CC-1290 CX-171 |
| F-0644 | Make colors of your own in a file | A changed color is on screen without a restart | common | CC-869 OC-097 |
| F-0645 | Nothing is said by color alone | With `NO_COLOR` every state still has its word or sign | core | ours |
| F-0646 | Change every shortcut in a file, or in a list that shows them | A changed one works at once; two that collide are refused with a message | core | CC-208 CC-870 CC-871 CX-077 OC-044 |
| F-0647 | Shortcuts of several keys, with the next ones shown | After the first key the possible ones are listed until one is pressed | common | CC-872 CX-076 OC-043 |
| F-0699 | The key files of Claude Code and OpenCode work as they are | A copy of either file, or a link to it, gives the keys you know; what only the other program has is named, and nothing is written into it | common | ours |
| F-0648 | `?` shows the shortcuts that work here | The list is right for the screen you are on | core | CC-157 |
| F-0649 | Change model, effort, thinking or agent with a key, without losing the draft | The line under the prompt changes with each press, and the draft stays | core | CC-151 CC-152 CX-072 OC-036 |
| F-0650 | Every menu and list works with the keyboard alone | A test walks through every screen without a mouse, and comes back | core | ours |
| F-0651 | Build a line of your own under the prompt with a command, or from ready parts | The script gets JSON and its text is shown; the ready parts are chosen from a list; `/statusline` can write a script for you | core | CC-205 CC-529 CC-864 CX-170 |
| F-0652 | That command gets model, folder, cost, context, limits, session and branch | The input fits the published schema, and several lines with colors and links are shown | common | CC-865 CC-866 CC-867 |
| F-0653 | The window's title names the session and says when it needs you | The title changes after the first turn and while a question waits, and is put back at the end | common | CC-542 CC-543 CC-874 CC-1134 |
| F-0654 | Use the whole window, or keep to the terminal's own scrollback with `--inline` | After the end of an inline session the whole conversation is in the scrollback | core | CC-170 CC-210 CC-547 CC-1081 CC-1212 CX-014 OC-007 |
| F-0655 | Scroll with keys and the wheel, sideways in wide tables too, at your speed | Reading above while text arrives doesn't jump; a sideways wheel moves only the table | common | CC-342 CC-555 CC-1254 CC-1401 |
| F-0656 | Click whatever the keys can choose: the cursor, a block, a link, an answer, a row of a list, an agent, a session; it can be switched off | A test clicks through every screen the way another one walks through it with the keyboard; a permission needs a second click on the marked answer; with the mouse off the terminal gets the clicks | core | CC-1114 CC-1115 |
| F-0657 | Keep the terminal's own cursor, for screen magnifiers and for a cursor you set up | The cursor stands where the next letter goes | niche | CC-1205 |
| F-0658 | Draw the screen anew with Ctrl+L | After foreign text on the screen it is right again, and the draft is there | common | CC-149 CC-1168 |
| F-0659 | Use it with a screen reader: `--plain` says everything in words and only adds lines | The output has no frames, no moving signs and nothing that is written over | common | CC-084 CC-349 CC-875 CC-1038 CC-1039 CC-1040 CC-1041 CC-1045 CX-089 |
| F-0660 | Switch all motion off | With it, nothing is written to the screen while nothing happens | common | CC-458 CC-876 CX-172 |
| F-0661 | Small moments please, such as a light over a proved turn, and never stand in the way | Each is over within 0.6 s, takes no key press and is gone with reduced motion | common | ours |
| F-0662 | Set the width of text, the time format and your own words for "working" | With a width of 60 the text breaks there and code doesn't; the time has the form you set, and your words are shown | niche | CC-428 CC-525 CC-545 CC-546 CC-878 |
| F-0663 | Hide the account and the folder while you record the screen | Neither is on any screen or in the window's title | niche | CC-1182 CC-1357 |
| F-0664 | Give a session a color to tell it from others | The line under the prompt has it, and the list too | niche | ours |
