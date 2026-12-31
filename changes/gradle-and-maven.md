### Added

- Gradle, and Maven from version 3.9 on, work in the sandbox: they read the packages you have already and write new ones into a cache of the project. Before, Gradle didn't start there and `mvn install` failed. A package that you don't have yet still has to be fetched outside the sandbox. [Details](docs/sandbox.md).
