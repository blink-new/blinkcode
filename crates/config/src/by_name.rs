//! Programs that look around in the folder they start in: for another program or a module by its name, or for
//! settings that name code to run. In a project that is what the project has put there.
//!
//! Each of them was tried with the real program. `uvx`, `deno`, Ruby and Perl take nothing from there that the line
//! doesn't name with its place.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::files::{self, Unread};

/// A larger `package.json` is none that somebody wrote.
const LARGEST: u64 = 512 * 1024;

/// One of them, and what it may look for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ByName {
    pub folder: PathBuf,
    pub looks: Looks,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Looks {
    /// `npx thing` and the like, with their arguments.
    ForPackage { runner: String, args: Vec<String> },
    /// Python that runs code, and no script with a folder of its own. `None` when nobody knows what it imports.
    ForPython(Option<Vec<String>>),
    /// The packages that code for Node names. `None` when nobody knows the code.
    ForNode(Option<Vec<String>>),
    /// The same for Lua, which looks there last.
    ForLua(Vec<String>),
    /// R runs the file with its settings at every start, and may go on with what an earlier session left.
    ForR { restores: bool },
    /// The folder with the packages of a project, where Python runs code at every start, and the project itself. A
    /// script that names its own packages is in no project.
    ForUv { in_project: bool },
    /// Files of settings, here or above, that lead a program to other code.
    ForSettings(&'static [&'static str]),
}

/// The package managers of Node and Python that do so.
pub(crate) const MANAGERS: &[&str] = &["npx", "npm", "pnpx", "pnpm", "yarn", "bunx", "bun", "pipx", "uv"];

/// Bun loads them by itself, and a variable such as `NODE_OPTIONS` runs code in what it starts.
const OF_BUN: [&str; 8] = [
    ".env",
    ".env.local",
    ".env.development",
    ".env.development.local",
    ".env.production",
    ".env.production.local",
    ".env.test",
    ".env.test.local",
];

impl ByName {
    /// What is there. Above the `project` everything is the person's. Without one it starts where nobody but they
    /// put things, and only what a folder above has for packages is looked at, where an agent may work.
    ///
    /// The variables of a project change often, and in a folder that `is_trusted` nobody is asked about them.
    pub fn taken(&self, project: Option<&Path>, is_trusted: bool) -> Vec<PathBuf> {
        let Self { folder, looks } = self;
        let here = project.is_some_and(|root| folder.starts_with(root)).then_some(folder);
        let found: Vec<PathBuf> = match looks {
            Looks::ForPackage { runner, args } => {
                let mut found = for_package(folder, runner, args, project);
                if matches!(runner.as_str(), "bun" | "bunx") && !is_trusted {
                    found.extend(here.iter().flat_map(|folder| OF_BUN.map(|name| folder.join(name))));
                }
                found
            }
            Looks::ForPython(names) => {
                let wants = |name: &str| match names {
                    Some(names) => is_of_python(name) || names.iter().any(|own| own == name),
                    None => true,
                };
                here.map(|folder| modules_of_python(folder, wants)).unwrap_or_default()
            }
            Looks::ForNode(Some(names)) => {
                let names = names.iter().filter(|name| is_name(name));
                let itself = project.and_then(|root| itself(folder, root));
                names
                    .flat_map(|name| {
                        let own = itself
                            .iter()
                            .filter(|(own, _)| own.as_ref().is_none_or(|own| package_of(name) == *own));
                        let own: Vec<PathBuf> = own.map(|(_, file)| file.clone()).collect();
                        [for_node(folder, name), own].concat()
                    })
                    .collect()
            }
            Looks::ForNode(None) => {
                let itself = project.and_then(|root| itself(folder, root)).map(|(_, file)| file);
                let any = here.map(|folder| any_package(folder, project)).unwrap_or_default();
                any.into_iter().chain(itself).collect()
            }
            Looks::ForLua(names) => {
                let file = |name: &String| {
                    let path = name.replace('.', "/");
                    ["lua", "so"]
                        .map(|end| format!("{path}.{end}"))
                        .into_iter()
                        .chain([format!("{path}/init.lua")])
                };
                let names = names.iter().filter(|name| is_name(name));
                let all = here.map(|folder| names.flat_map(file).map(|file| folder.join(file)));
                all.into_iter().flatten().collect()
            }
            Looks::ForR { restores } => {
                let names = [".Rprofile", ".Renviron"].into_iter().chain(restores.then_some(".RData"));
                here.map(|folder| names.map(|name| folder.join(name)).collect()).unwrap_or_default()
            }
            Looks::ForUv { in_project } => {
                let names = [".venv/pyvenv.cfg", "pyproject.toml", "uv.toml"];
                let names = &names[..if *in_project { 3 } else { 1 }];
                folder
                    .ancestors()
                    .flat_map(|folder| names.iter().map(move |name| folder.join(name)))
                    .collect()
            }
            Looks::ForSettings(names) => {
                let inside = folder
                    .ancestors()
                    .take_while(|folder| project.is_some_and(|root| folder.starts_with(root)));
                inside.flat_map(|folder| names.iter().map(move |name| folder.join(name))).collect()
            }
        };
        found.into_iter().filter(|file| files::may_be_file(file)).collect()
    }
}

/// No option, and nothing that says itself where it is: that is no name, and was looked at as a file.
fn is_name(word: &str) -> bool {
    !word.starts_with(['-', '/', '\\', '.', '~', '$'])
        && Path::new(word).is_relative()
        && !word.contains("..")
}

/// `npx thing` runs `node_modules/.bin/thing` of its folder or of any above, whatever `package.json` lies between, or
/// the very package that lies there. `pipx run thing` runs the file `thing`, and `uv run` takes the nearest
/// `pyproject.toml`. A whole package counts, too, as far up as nothing says that a package begins: a folder of ours
/// says so itself. And settings can name where a package comes from, or code to run with everything.
fn for_package(folder: &Path, runner: &str, args: &[String], project: Option<&Path>) -> Vec<PathBuf> {
    let words = args.iter().filter(|word| is_name(word));
    let inside =
        || folder.ancestors().take_while(|folder| project.is_some_and(|root| folder.starts_with(root)));
    let mut found: Vec<PathBuf> = Vec::new();
    let names: Vec<PathBuf> = match runner {
        "pipx" => {
            found.extend(words.filter(|_| project.is_some()).map(|word| folder.join(word)));
            Vec::new()
        }
        _ => {
            let own = inside().map(|folder| folder.join("package.json"));
            found.extend(own.filter(|file| words.clone().any(|word| has_program(file, word))));
            // `@scope/name@1.2` is the package `@scope/name`.
            let name = |word: &String| match word.rfind('@') {
                Some(at) if at > 0 => word[..at].to_owned(),
                _ => word.clone(),
            };
            let packages = words
                .clone()
                .filter(|_| project.is_some())
                .map(|word| format!("{}/package.json", name(word)));
            let packages = packages.map(|package| Path::new("node_modules").join(package));
            let files = words
                .flat_map(|word| ["", ".cmd", ".ps1", ".exe", ".bunx"].map(|end| format!("{word}{end}")));
            files.map(|file| Path::new("node_modules").join(".bin").join(file)).chain(packages).collect()
        }
    };
    let settings: &[&str] = match runner {
        "npx" | "npm" => &[".npmrc"],
        "pnpx" | "pnpm" => &[".npmrc", "pnpm-workspace.yaml", ".pnpmfile.cjs", ".pnpmfile.mjs"],
        "yarn" => &[".npmrc", ".yarnrc", ".yarnrc.yml"],
        "bunx" | "bun" => &[".npmrc", "bunfig.toml"],
        _ => &[],
    };
    found.extend(inside().flat_map(|folder| settings.iter().map(move |name| folder.join(name))));
    let above = folder.ancestors().flat_map(|folder| names.iter().map(move |name| folder.join(name)));
    above.chain(found).collect()
}

/// Whether `npx name` runs what this `package.json` is for: one of its programs, or its only one, which has the
/// name of the package. Yes also when that can't be told, because then nobody knows what would run.
fn has_program(package: &Path, name: &str) -> bool {
    if files::away(package).is_some() {
        return true;
    }
    let content = match files::read(package, LARGEST) {
        Err(Unread::Missing) => return false,
        Ok(content) if !content.is_cut() => content,
        _ => return true,
    };
    // Read as npm reads it: of two keys with one name the last counts.
    let Ok(root) = serde_json::from_slice::<Value>(&content.bytes) else { return true };
    let whole = root["name"].as_str().unwrap_or_default();
    !root["directories"]["bin"].is_null()
        || match &root["bin"] {
            Value::Null => false,
            Value::Object(all) => all.contains_key(name),
            _ => whole.rsplit('/').next() == Some(name),
        }
}

/// `@scope/name` of `@scope/name/part`.
fn package_of(name: &str) -> String {
    let parts = if name.starts_with('@') { 2 } else { 1 };
    name.split('/').take(parts).collect::<Vec<_>>().join("/")
}

/// The package that Node is in, which its code can name like any other when it says what it gives out. Its name, or
/// none when nobody can read it.
fn itself(folder: &Path, root: &Path) -> Option<(Option<String>, PathBuf)> {
    let file =
        folder.ancestors().map(|folder| folder.join("package.json")).find(|file| files::may_be_file(file))?;
    if !file.starts_with(root) {
        return None;
    }
    if files::away(&file).is_some() {
        return Some((None, file));
    }
    let content = files::read(&file, LARGEST).ok().filter(|content| !content.is_cut());
    let whole = content.and_then(|content| serde_json::from_slice::<Value>(&content.bytes).ok());
    match whole {
        None => Some((None, file)),
        Some(whole) if whole["exports"].is_null() => None,
        Some(whole) => Some((Some(whole["name"].as_str()?.to_owned()), file)),
    }
}

/// Node looks for a package in the `node_modules` of its folder and of every one above.
fn for_node(folder: &Path, name: &str) -> Vec<PathBuf> {
    let package = PathBuf::from(package_of(name));
    let in_one = |folder: &Path| {
        let all = folder.join("node_modules");
        let (whole, package) = (all.join(name), all.join(&package));
        let ends = ["js", "cjs", "mjs", "json", "node"];
        let with_end = |path: &Path, end: &str| PathBuf::from(format!("{}.{end}", path.display()));
        let mut files = vec![package.join("package.json"), package.join("index.js"), whole.clone()];
        files.extend(ends.iter().flat_map(|end| {
            [with_end(&whole, end), with_end(&package, end), whole.join("index").with_extension(end)]
        }));
        files.into_iter().find(|file| files::may_be_file(file))
    };
    folder.ancestors().filter_map(in_one).collect()
}

/// One package that the project has, to show what could be meant.
fn any_package(folder: &Path, project: Option<&Path>) -> Vec<PathBuf> {
    let inside = folder.ancestors().take_while(|folder| project.is_some_and(|root| folder.starts_with(root)));
    let all = inside.map(|folder| folder.join("node_modules"));
    let (near, far): (Vec<_>, Vec<_>) = all.partition(|all| files::away(all).is_none());
    if let Some(all) = far.into_iter().next() {
        return vec![all];
    }
    let all = near.into_iter().flat_map(|all| std::fs::read_dir(all).into_iter().flatten());
    all.flatten()
        .map(|package| package.path().join("package.json"))
        .find(|file| files::may_be_file(file))
        .into_iter()
        .collect()
}

/// Modules and packages of Python in a folder, each by the file that is run.
fn modules_of_python(folder: &Path, wants: impl Fn(&str) -> bool) -> Vec<PathBuf> {
    let is_code = |name: &str| {
        name.rsplit_once('.').is_some_and(|(_, end)| matches!(end, "py" | "pyw" | "pyc" | "so" | "pyd"))
    };
    let first = |name: &str| name.split('.').next().unwrap_or_default().to_owned();
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let mut found = Vec::new();
    for entry in entries {
        let Ok(name) = entry.file_name().into_string() else { continue };
        // `json.py`, and `json.cpython-312-x86_64-linux-gnu.so`.
        if is_code(&name) && wants(&first(&name)) {
            found.push(entry.path());
        } else if !name.contains('.') && wants(&name) {
            if files::away(&entry.path()).is_some() {
                found.push(entry.path());
                continue;
            }
            let inside = std::fs::read_dir(entry.path()).into_iter().flatten().flatten();
            let begins = |file: &std::fs::DirEntry| {
                file.file_name().to_str().is_some_and(|name| is_code(name) && first(name) == "__init__")
            };
            found.extend(inside.filter(begins).map(|file| file.path()));
        }
    }
    found.sort();
    found
}

/// Whether Python brings a module of this name. Code that imports one of them loads many others.
pub(crate) fn is_of_python(name: &str) -> bool {
    OF_PYTHON.split_whitespace().any(|known| known == name)
}

/// `sys.stdlib_module_names` of Python 3.9 to 3.14 together.
const OF_PYTHON: &str = "
    __future__ _abc _aix_support _ast _asyncio _bisect _blake2 _bz2 _codecs
    _codecs_cn _codecs_hk _codecs_iso2022 _codecs_jp _codecs_kr _codecs_tw _collections _collections_abc _compat_pickle
    _compression _contextvars _crypt _csv _ctypes _curses _curses_panel _datetime _dbm
    _decimal _elementtree _frozen_importlib _frozen_importlib_external _functools _gdbm _hashlib _heapq _imp
    _interpreters _io _json _locale _lsprof _lzma _markupbase _md5 _msi
    _multibytecodec _multiprocessing _opcode _operator _osx_support _overlapped _pickle _posixshmem _posixsubprocess
    _py_abc _pydatetime _pydecimal _pyio _pylong _queue _random _scproxy _sha1
    _sha2 _sha256 _sha3 _sha512 _signal _sitebuiltins _socket _sqlite3 _sre
    _ssl _stat _statistics _string _strptime _struct _symtable _sysconfig _thread
    _threading_local _tkinter _tokenize _tracemalloc _typing _uuid _warnings _weakref _weakrefset
    _winapi _zoneinfo abc aifc annotationlib antigravity argparse array ast
    asynchat asyncio asyncore atexit audioop base64 bdb binascii binhex
    bisect builtins bz2 cProfile calendar cgi cgitb chunk cmath
    cmd code codecs codeop collections colorsys compileall compression concurrent
    configparser contextlib contextvars copy copyreg crypt csv ctypes curses
    dataclasses datetime dbm decimal difflib dis distutils doctest email
    encodings ensurepip enum errno faulthandler fcntl filecmp fileinput fnmatch
    formatter fractions ftplib functools gc genericpath getopt getpass gettext
    glob graphlib grp gzip hashlib heapq hmac html http
    idlelib imaplib imghdr imp importlib inspect io ipaddress itertools
    json keyword lib2to3 linecache locale logging lzma macpath mailbox
    mailcap marshal math mimetypes mmap modulefinder msilib msvcrt multiprocessing
    netrc nis nntplib nt ntpath nturl2path numbers opcode operator
    optparse os ossaudiodev parser pathlib pdb pickle pickletools pipes
    pkgutil platform plistlib poplib posix posixpath pprint profile pstats
    pty pwd py_compile pyclbr pydoc pydoc_data pyexpat queue quopri
    random re readline reprlib resource rlcompleter runpy sched secrets
    select selectors shelve shlex shutil signal site smtpd smtplib
    sndhdr socket socketserver spwd sqlite3 sre_compile sre_constants sre_parse ssl
    stat statistics string stringprep struct subprocess sunau symbol symtable
    sys sysconfig syslog tabnanny tarfile telnetlib tempfile termios textwrap
    this threading time timeit tkinter token tokenize tomllib trace
    traceback tracemalloc tty turtle turtledemo types typing unicodedata unittest
    urllib uu uuid venv warnings wave weakref webbrowser winreg
    winsound wsgiref xdrlib xml xmlrpc zipapp zipfile zipimport zlib
    zoneinfo
";
