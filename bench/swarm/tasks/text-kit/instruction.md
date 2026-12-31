# Write the text kit

`textkit` has five modules that are only declared. Write all of them. They don't use each other. They are ES modules for Node 24, and nothing but what comes with Node may be used.

## `textkit/cases.js`

`words(text)` splits a name into its words: at everything that is no letter or digit (of any script), before a capital letter that follows a small letter or digit, and before the last capital of a row that is followed by a small letter (`parseHTTPResponse2` gives `parse`, `HTTP`, `Response2`). `camel`, `pascal`, `snake`, `kebab` and `constant` write the words of a text as `someName`, `SomeName`, `some_name`, `some-name` and `SOME_NAME`; a word in capitals counts as a normal one. `title(text)` makes the first letter of each word separated by white space large and leaves everything else as it is, but the words a, an, and, at, by, for, in, of, on, or, the, to stay (or become) small unless they are first or last.

## `textkit/html.js`

`escapeHtml(text)` turns `&`, `<`, `>`, `"` and `'` into `&amp;`, `&lt;`, `&gt;`, `&quot;` and `&#39;`. `unescapeHtml(text)` is the way back, once and not twice (`&amp;lt;` gives `&lt;`); it also reads `&nbsp;`, `&copy;`, `&hellip;` and numbers such as `&#8364;` and `&#x20AC;`; what it doesn't know, and numbers that are no character, stay. `html` is a tag for template texts: values are escaped, arrays are joined without anything between, `null`, `undefined` and `false` are empty, and what `html` or `raw(text)` made goes in as it is; the result has a `toString()`. `stripTags(text)` removes tags and comments, and whole `<script>` and `<style>` elements, takes a comment that is never closed out up to the end, puts a line break for `<br>` and at the end of `p`, `div`, `li` and `h1` to `h6`, then unescapes, and cuts white space at both ends.

## `textkit/templates.js`

`compile(source)` gives a function that takes data and fills in a text: `{{name}}` with HTML escaped (the five signs `&<>"'`), `{{{name}}}` as it is; names may be paths such as `user.name` or `items.0`; missing values, and `null`, are empty; the data itself may be missing. `{{#if x}}…{{else}}…{{/if}}` (else may be missing; an empty array is false as well), `{{#each list}}…{{/each}}` with `this`, `@index`, `@first` and `@last` inside and names looked up in the item first, then outside; an `{{else}}` there is used when the list is empty or missing. Blocks can be inside each other. Spaces inside the braces don't matter. A block that isn't closed, is closed by another name, has nothing behind its `#if` or `#each`, or is unknown, and an `else` outside of a block or a second one in it, are errors that name the line: `line 3: …`, thrown by `compile`. Only own properties count, so `constructor` is empty.

## `textkit/shorten.js`

Lengths count what a person sees as one sign (use `Intl.Segmenter`), so an emoji or a letter with an accent is 1. `truncate(text, most, end = '…')` cuts a text to at most `most` signs with `end` included, at the last white space that fits if there is one after the first half of `most`, and never leaves white space before `end`; a text that fits stays; when `end` alone doesn't fit, it is cut without it. `middle(text, most)` keeps both ends and puts `…` between them; the start gets the extra sign. `initials(name, most = 2)` gives the capital first letters of the first and the last word, and of those between if there is room, in order: `most` of 3 for `Ann Mary Lou Smith` is `AMS`, and `most` of 1 is the last word's. `pad(text, width, side = 'end')` fills with spaces at the `end`, `start` or on `both` sides (the extra one at the end).

## `textkit/diffs.js`

`diffLines(before, after)` compares two texts line by line and gives an array of `{ kind, text }` with `kind` `'same'`, `'gone'` or `'new'`: as many `same` lines as possible, and where lines were exchanged, those that are gone come before the new ones. `unified(before, after, around = 3)` writes them as `diff -u` does, without the two file names: parts begin with `@@ -a,b +c,d @@` (the count is left out when it is 1; with a count of 0 the line number is the one before), then lines with ` `, `-` or `+` in front; parts whose surroundings touch or overlap are one. Equal texts give `''`. Lines are joined with `\n`, one break at the end of a text doesn't count as a line. `patch(before, changes)` applies such a text and gives the new one, with a line break at the end if `before` has one (or is empty and something comes in); when a line isn't as it says, it throws an `Error`.

Run all tests with `node --test`, and those of one module with, for example, `node --test tests/cases.test.js`. The tests that are there cover only a part of what is described here, so add your own. Use only the standard library. Don't change names, arguments or the place of a file.
