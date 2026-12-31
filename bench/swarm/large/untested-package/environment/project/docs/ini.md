# `everyday.ini`

`parse(text)` reads settings into a dict of dicts. `[name]` begins a section; keys before the first one are in the section `""`, which is there only if it has keys. `key = value` or `key: value`, whichever sign comes first; spaces around both are dropped; keys are made small, section names are kept. Lines that begin with `#` or `;` and empty lines are skipped. A line that begins with a space or tab goes on with the value before it, joined with one `\n`, without its spaces at both ends. A value in double quotes loses them and keeps its spaces; inside, `\"`, `\\` and `\n` mean a quote, a backslash and a line break. The same section twice is one section. The same key twice in it, a line without a sign, an empty key and a section without `]` are errors that name the line, such as `line 3`.

What can't be read is a `ValueError`, unless something else is said, and its message names the line where there are lines.
