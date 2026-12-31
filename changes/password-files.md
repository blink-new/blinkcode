### Security

- **Commands no longer see the passwords in `~/.m2/settings.xml` and `~/.gradle/gradle.properties`.** Maven and Gradle get a copy in which each password reads `[hidden]`, so builds go on working. Reading either file with a tool is refused too. When a build needs the real file, `sandbox.readable` opens it, and the result of the command says so. On macOS Maven before 3.9 can't start with a `settings.xml` until you do that.
