//! A person, a project and a company, all in one temporary folder.
#![allow(dead_code, clippy::unwrap_used)]

use std::{fs, path::PathBuf};

use blinkcode_config::{Config, Extensions, Level, Options, Paths, PolicyError, Skill};

pub struct World {
    _temp: tempfile::TempDir,
    pub top: PathBuf,
}

impl World {
    pub fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let top = fs::canonicalize(temp.path()).unwrap();
        let top = top.to_str().unwrap().trim_start_matches(r"\\?\").into();
        let world = Self { _temp: temp, top };
        world.write("project/.git/HEAD", "ref: refs/heads/main\n");
        world.write("home/.keep", "");
        world
    }

    pub fn at(&self, path: &str) -> PathBuf {
        path.split('/').fold(self.top.clone(), |at, part| at.join(part))
    }

    pub fn write(&self, path: &str, text: impl AsRef<[u8]>) -> PathBuf {
        let path = self.at(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        path
    }

    pub fn read(&self, path: &str) -> String {
        fs::read_to_string(self.at(path)).unwrap()
    }

    pub fn user(&self, text: &str) -> &Self {
        self.write("config/settings.json", text);
        self
    }

    pub fn project(&self, text: &str) -> &Self {
        self.write("project/.blinkcode/settings.json", text);
        self
    }

    pub fn local(&self, text: &str) -> &Self {
        self.write("project/.blinkcode/settings.local.json", text);
        self
    }

    pub fn company(&self, text: &str) -> &Self {
        self.write("company/managed.json", text);
        self
    }

    pub fn options(&self) -> Options {
        self.options_in("project")
    }

    pub fn options_in(&self, cwd: &str) -> Options {
        let paths = Paths {
            config: self.at("config"),
            data: self.at("data"),
            home: Some(self.at("home")),
            company: vec![self.at("company")],
            managed: Vec::new(),
        };
        let mut options = Options::new(paths, self.at(cwd));
        options.environment.clear();
        options
    }

    pub fn try_load(&self) -> Result<Config, PolicyError> {
        Config::load(self.options())
    }

    pub fn load(&self) -> Config {
        self.try_load().unwrap()
    }

    /// Loads after the person said yes to the project.
    pub fn trusted(&self) -> Config {
        self.load().trust_project(true).unwrap()
    }
}

/// The skills that somebody brought, without the one that comes with the program.
pub fn brought(found: &Extensions) -> Vec<&Skill> {
    found.skills().iter().filter(|skill| skill.entry.origin.level != Level::BuiltIn).collect()
}

pub fn messages(config: &Config) -> String {
    config.problems().iter().map(|problem| format!("{:?} {problem}\n", problem.severity)).collect()
}

#[cfg(unix)]
pub fn link(target: impl AsRef<std::path::Path>, link: PathBuf) {
    fs::create_dir_all(link.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(target, link).unwrap();
}
