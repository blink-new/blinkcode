### Security

- The list after `@` offers a file with keys or passwords, such as `.env`, only when you type its whole name.

### Changed

- The list after `@` begins with the files you worked on last and their folders. All others follow by name. Names that begin with a dot come after `@.`, except `.github/` and examples such as `.env.example`.

### Fixed

- In the home folder, `@projects/ex` finds `projects/express`. A folder there is looked into once you type its name with `/`, and never before, so a Mac doesn't ask about your documents.
