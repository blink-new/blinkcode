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
    pub asked: Asked,
    /// It gets them with the greeting, and again when it asks for its settings.
    pub settings: Value,
    /// Variables it gets besides those of every command.
    pub env: Vec<(String, String)>,
}

/// Whether a server is asked for the errors, or tells them by itself.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Asked {
    Never,
    Always,
    /// When it says in its answer to the greeting that it can be.
    #[default]
    IfItOffers,
}

impl Server {
    pub(crate) fn language(&self, ending: &str) -> Option<&str> {
        self.endings.iter().find(|(known, _)| known == ending).map(|(_, language)| language.as_str())
    }

    /// Where the program is: on `PATH`, or installed for this project.
    pub(crate) fn program(&self, root: &Path, project: &Path) -> Option<PathBuf> {
        let name = self.command.first()?;
        if name.contains(['/', '\\']) {
            return is_program(name.into());
        }
        let path = std::env::var_os("PATH").unwrap_or_default();
        let inside = root.ancestors().take_while(|folder| folder.starts_with(project)).flat_map(|folder| {
            ["node_modules/.bin", ".venv/bin", ".venv/Scripts"].map(|place| folder.join(place))
        });
        std::env::split_paths(&path).chain(inside).find_map(|folder| is_program(folder.join(name)))
    }

    pub(crate) fn root(&self, file: &Path, project: &Path) -> PathBuf {
        let folders = file.ancestors().skip(1).take_while(|folder| folder.starts_with(project));
        let mut marked =
            folders.filter(|folder| self.markers.iter().any(|marker| folder.join(marker).exists()));
        let found = if self.outermost { marked.last() } else { marked.next() };
        found.unwrap_or(project).to_owned()
    }
}

fn is_program(path: PathBuf) -> Option<PathBuf> {
    if cfg!(windows) && path.extension().is_none() {
        return ["exe", "cmd", "bat"]
            .iter()
            .map(|ending| path.with_extension(ending))
            .find(|path| path.is_file());
    }
    path.is_file().then_some(path)
}

/// Those we know. The first one that is installed and works wins, so the better one of a language comes first.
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
        asked: Asked::Never,
        settings: Value::Null,
        env: Vec::new(),
    };
    let python: &[(&str, &str)] = &[("py", "python"), ("pyi", "python")];
    let python_markers: &[&str] = &["pyproject.toml", "pyrightconfig.json", "setup.py", "requirements.txt"];
    let script: &[(&str, &str)] = &[
        ("ts", "typescript"),
        ("mts", "typescript"),
        ("cts", "typescript"),
        ("tsx", "typescriptreact"),
        ("js", "javascript"),
        ("mjs", "javascript"),
        ("cjs", "javascript"),
        ("jsx", "javascriptreact"),
    ];
    let script_markers: &[&str] = &["tsconfig.json", "jsconfig.json", "package.json"];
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
            script,
            script_markers,
        ),
        // From version 7 on, TypeScript brings its own and the one above doesn't work.
        Server {
            asked: Asked::Always,
            ..server("tsc", &["tsc", "--lsp", "--stdio"], script, script_markers)
        },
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
        assert_eq!(server.program(Path::new("."), Path::new(".")), None);
        assert_eq!(server.language("rs"), Some("rust"));
    }
}
