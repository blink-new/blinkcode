//! Which server is for which files.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

/// A language server that talks over its input and output.
#[derive(Debug, Clone)]
pub struct Server {
    pub name: String,
    /// The program and its arguments. The program is looked for on `PATH`.
    pub command: Vec<String>,
    /// File endings and the name the protocol has for their language.
    pub endings: Vec<(String, String)>,
    /// Files that mark the folder a server should look at.
    pub markers: Vec<String>,
    /// Take the outermost folder with a marker, as for a Cargo workspace.
    pub outermost: bool,
    pub settings: Value,
}

impl Server {
    pub(crate) fn language(&self, ending: &str) -> Option<&str> {
        self.endings.iter().find(|(known, _)| known == ending).map(|(_, language)| language.as_str())
    }

    pub(crate) fn is_installed(&self) -> bool {
        self.command.first().is_some_and(|program| on_path(program))
    }

    pub(crate) fn root(&self, file: &Path, project: &Path) -> PathBuf {
        let folders = file.ancestors().skip(1).take_while(|folder| folder.starts_with(project));
        let mut marked =
            folders.filter(|folder| self.markers.iter().any(|marker| folder.join(marker).exists()));
        let found = if self.outermost { marked.last() } else { marked.next() };
        found.unwrap_or(project).to_owned()
    }
}

fn on_path(program: &str) -> bool {
    let is_program = |path: PathBuf| {
        if cfg!(windows) {
            ["exe", "cmd", "bat"].iter().any(|ending| path.with_extension(ending).is_file())
        } else {
            path.is_file()
        }
    };
    if program.contains(['/', '\\']) {
        return Path::new(program).is_file();
    }
    std::env::var_os("PATH")
        .is_some_and(|path| std::env::split_paths(&path).any(|folder| is_program(folder.join(program))))
}

/// The first one that is installed wins, so the better one of a language comes first.
pub fn common() -> Vec<Server> {
    let server = |name: &str, command: &[&str], endings: &[(&str, &str)], markers: &[&str]| Server {
        name: name.to_owned(),
        command: command.iter().map(|part| (*part).to_owned()).collect(),
        endings: endings
            .iter()
            .map(|(ending, language)| ((*ending).to_owned(), (*language).to_owned()))
            .collect(),
        markers: markers.iter().map(|marker| (*marker).to_owned()).collect(),
        outermost: false,
        settings: Value::Null,
    };
    let python: &[(&str, &str)] = &[("py", "python"), ("pyi", "python")];
    let python_markers: &[&str] = &["pyproject.toml", "pyrightconfig.json", "setup.py", "requirements.txt"];
    let c: &[(&str, &str)] = &[
        ("c", "c"),
        ("h", "c"),
        ("cc", "cpp"),
        ("cpp", "cpp"),
        ("cxx", "cpp"),
        ("hpp", "cpp"),
        ("hh", "cpp"),
    ];
    vec![
        Server {
            outermost: true,
            // Its own build folder, or it would hold up every `cargo` the agent runs.
            settings: json!({"cargo": {"targetDir": true}}),
            ..server("rust-analyzer", &["rust-analyzer"], &[("rs", "rust")], &["Cargo.toml"])
        },
        server(
            "typescript-language-server",
            &["typescript-language-server", "--stdio"],
            &[
                ("ts", "typescript"),
                ("mts", "typescript"),
                ("cts", "typescript"),
                ("tsx", "typescriptreact"),
                ("js", "javascript"),
                ("mjs", "javascript"),
                ("cjs", "javascript"),
                ("jsx", "javascriptreact"),
            ],
            &["tsconfig.json", "jsconfig.json", "package.json"],
        ),
        server("basedpyright", &["basedpyright-langserver", "--stdio"], python, python_markers),
        server("pyright", &["pyright-langserver", "--stdio"], python, python_markers),
        server("pylsp", &["pylsp"], python, python_markers),
        server("gopls", &["gopls"], &[("go", "go")], &["go.work", "go.mod"]),
        server("clangd", &["clangd"], c, &["compile_commands.json", ".clangd", "CMakeLists.txt"]),
        server("zls", &["zls"], &[("zig", "zig")], &["build.zig"]),
        server("lua-language-server", &["lua-language-server"], &[("lua", "lua")], &[".luarc.json"]),
        server("ruby-lsp", &["ruby-lsp"], &[("rb", "ruby")], &["Gemfile"]),
        server("intelephense", &["intelephense", "--stdio"], &[("php", "php")], &["composer.json"]),
        server("jdtls", &["jdtls"], &[("java", "java")], &["pom.xml", "build.gradle", "build.gradle.kts"]),
        server("csharp-ls", &["csharp-ls"], &[("cs", "csharp")], &["global.json"]),
        server("sourcekit-lsp", &["sourcekit-lsp"], &[("swift", "swift")], &["Package.swift"]),
        server("elixir-ls", &["elixir-ls"], &[("ex", "elixir"), ("exs", "elixir")], &["mix.exs"]),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_workspace_is_looked_at_from_its_top() {
        let project = std::env::temp_dir().join(format!("blinkcode-lsp-{}", std::process::id()));
        std::fs::create_dir_all(project.join("crates/a/src")).unwrap();
        for file in ["Cargo.toml", "crates/a/Cargo.toml", "crates/a/go.mod", "go.mod"] {
            std::fs::write(project.join(file), "").unwrap();
        }
        let file = project.join("crates/a/src/lib.rs");
        let root =
            |name: &str| common().iter().find(|server| server.name == name).unwrap().root(&file, &project);
        assert_eq!(root("rust-analyzer"), project);
        assert_eq!(root("gopls"), project.join("crates/a"));
        assert_eq!(root("clangd"), project);
        std::fs::remove_dir_all(&project).unwrap();
    }

    #[test]
    fn what_is_not_installed_is_not_used() {
        let mut server = common().remove(0);
        server.command = vec!["surely-not-installed-anywhere".into()];
        assert!(!server.is_installed());
        assert_eq!(server.language("rs"), Some("rust"));
    }
}
