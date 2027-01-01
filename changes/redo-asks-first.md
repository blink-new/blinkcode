### Changed

- A program that sends `rewind` to redo a step back has to add `"new_work": true` when that takes away what came after the step. Without it nothing is changed, and the notice says what would go.

### Fixed

- `/redo` took away the files and prompts that came after the step back, without a word. Now it names them and asks first, and Enter alone leaves everything as it is. When nothing came after the step, it goes at once as before.
- The line `/redo returns to where you were` stands there after every step, also after a redo.
