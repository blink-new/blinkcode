### Fixed

- `ctrl+z`, the editor behind `ctrl+g`, and leaving the program no longer leave signs such as `^[[122;1:3u` in your shell, also over a slow connection.
- `ctrl+_` takes back what you typed in Ghostty and other modern terminals too.
- Cuts in a row (`ctrl+w`, `ctrl+u`, `ctrl+k`) come back together with `ctrl+y`.
- No key that you press on a page such as `?` or `/status` ends up in the prompt. `q` closes the page, and `j` and `k` scroll.
- `ctrl+g` opens nvim, vim, vi or nano when the editor that you set isn't on this computer.
- The answer to a command such as `/trust` stays until your next key.
- `blinkcode dare` says that the sandbox kept Git's settings and hooks, in place of errors.
