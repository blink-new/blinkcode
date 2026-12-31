### Fixed

- In a project that lies below a folder named `target`, `.cache`, `node_modules` or the like, the agent's changes were taken for output of programs: a test that ran before a change by a command still counted as proof, and no review started. Now only the part of the path inside the project is looked at.
