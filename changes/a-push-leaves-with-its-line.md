### Fixed

- In full access `npm test && git push` reaches the server. Before, the push stayed in the sandbox and failed when something beside it ran code or changed a file. Now the whole line leaves as soon as one command in it has to. Your refusals and those of your company hold as before, and `rm -rf ~/photos; git push` still removes nothing there.
