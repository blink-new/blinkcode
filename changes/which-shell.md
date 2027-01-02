### Fixed

- On a computer without Bash, such as a slim container, the model knows now that its commands run in `sh`. Before, it wrote them for Bash, and you were asked about each one that `sh` reads in another way.
