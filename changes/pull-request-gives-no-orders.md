### Security

- In the build of a pull request or a merge queue, `blinkcode -p` takes instructions, settings, skills and hooks from the base branch, and says which files of the pull request it did not use. The documents promised that, but until now it read them from the pull request, so its author could give the agent orders. Where the base branch is not there, nothing of the project counts.
