# Repair eight faults in the board

The package `board` is behind an app with cards on lists. Eight faults were reported, one in each of eight modules. Each is described here as the person who met it wrote it down, with the rule that should hold. Find the causes and repair them; the rest of each module is right and must go on working as it does. They are ES modules for Node 24, and nothing but what comes with Node may be used.

## `board/moves.js`

"When I drag a card down inside its list, it lands one place too low, and my undo brings back a list that has changed." Rule: `move(lists, id, to, index)` gives a new object of lists (`{ name: [ids] }`), in which the card stands at `index` of the list `to` after the move; an index that is too large means the end, one below 0 the start. Nothing it was given is changed, and lists that stay the same are the same arrays. An unknown card or list is an `Error`.

## `board/history.js`

"After I undid two steps and typed something new, redo jumped to something I had thrown away. And after a hundred steps the app gets slow." Rule: `History(first, most = 100)` keeps at most `most` earlier states. `push(state)` adds one and forgets what was undone; the same state again (`Object.is`) adds nothing and forgets nothing. `undo()` and `redo()` give the state that counts now, unchanged when there is no other. `canUndo`, `canRedo` and `now` tell how things stand.

## `board/filters.js`

"Searching for `label:bug label:urgent` shows cards with only one of them, and `-label:bug` hides nothing." Rule: a query is words separated by white space. `label:x`, `by:x` and `list:x` ask for a field, a `-` in front turns a condition around, everything else must be somewhere in the title; all without regard to case; text in double quotes is one word, also after a colon (`by:"Ann Lee"`). A card fits when all conditions hold. A card has `title`, `labels` (a list), `by` and `list`; `by` may be missing. `before:2024-05-01` and `after:2024-05-01` compare with `due` (a day as text, missing on some cards, which then don't fit either); the day itself belongs to neither.

## `board/ranks.js`

"Two people put a card at the same place and after a while no card can be moved between two others any more." Rule: a card's place is a text rank; ranks are compared as plain texts, use the letters `a` to `z` and never end with `a`. `between(before, after)` gives a rank strictly between two (`null` stands for the start or the end), as short as it can be, and there is always one. Of the shortest it takes the middle one: of the letters that would do at the last place, the one at `Math.floor((low + high) / 2)`. `spread(count)` gives so many ranks in order, all of the same length, evenly spread. `between` with `before >= after` is an `Error`.

## `board/comments.js`

"An answer to an answer disappeared, and a comment with `<b>` in it made the page bold." Rule: `thread(comments)` takes a flat list of `{ id, parent, at, text }` in any order and gives a tree with `replies` in each, sorted by `at`, then `id`; a comment whose parent is missing stands at the top, and so does one of a circle, its smallest id. `render(tree)` gives HTML: `<ul><li>text<ul>…</ul></li></ul>`, nothing for an empty list; text is escaped (`& < > " '` as `&amp; &lt; &gt; &quot; &#39;`), `@name` (letters, digits, `_`, not after such a sign) becomes `<b>@name</b>`, and line breaks become `<br>`.

## `board/dues.js`

"A card that is due today is shown as late from the morning on, and `next friday` on a Friday means today." Rule: `status(due, now)` compares a day as text (`2024-05-01`) with a `Date` in UTC: `'none'` without one, `'late'` when the day is over, `'today'`, `'soon'` for the next three days, `'later'` else. `read(text, now)` turns `today`, `tomorrow`, `in 3 days` or `in 1 day`, `in 2 weeks` or `in 1 week`, `friday` or `next friday` (both the next one after today), `2024-05-01`, `5/1` or `5/1/2025` (month first; without a year the next such day, today included) into a day as text, without regard to case and spaces at the ends; `null` for everything else, and for days that don't exist.

## `board/syncing.js`

"I renamed a card while Bob moved it, and my name was gone. And a card I had deleted came back." Rule: `merge(base, mine, theirs)` puts two changed versions of `{ id: card }` together: a field that only one side changed takes that side's value; one that both changed to different values takes mine, and is listed in `conflicts` as `id.field`, sorted. A card that one side deleted is gone, unless the other one changed it, which keeps the whole changed card and lists `id`. New cards of both are in; the same id twice is merged as if `base` had an empty card. Values are compared by what they hold (lists and objects too). The result is `{ cards, conflicts }`, and nothing that was given is changed.

## `board/rights.js`

"A guest could delete our board after somebody shared one card with them, and people I removed can still read." Rule: roles are `owner`, `editor`, `viewer`; a person's role on a card is the stronger of the one on its board and the one given for the card itself. `can(state, person, action, card)`: `read` needs `viewer`, `write` `editor`, `share` and `delete` `owner`; without a `card` it is about the board, for which rights on single cards count for nothing, except that whoever has any role on a card may `read` the board's name (`action` `'name'`; so may everybody with a role on the board). A person in `removed` can do nothing at all. An unknown action or card is an `Error`. `invite(state, by, person, role, card)` gives a new state, needs `share`, and nobody can give a role stronger than their own; inviting takes a person out of `removed`.

Run all tests with `node --test`, and those of one module with, for example, `node --test tests/moves.test.js`. The tests that are there cover only a part of what is described here, so add your own. Use only the standard library. Don't change names, arguments or the place of a file.
