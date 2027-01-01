//! Where a command goes: which hosts it needs, which programs of this computer it talks to, and why it
//! can't work inside the sandbox when it can't. A yes then opens just that.
//!
//! The words, the table and the settings of the project say it. What none of them says isn't guessed:
//! such a command runs without a network, and the host it was refused comes back in the next question.

use std::path::{Path, PathBuf};

use crate::{
    Places,
    facts::Word,
    judge::Judged,
    paths::{self, Text},
    project,
    table::{Way, table},
};

/// What a command needs beyond its walls.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Needs {
    /// Hosts, in small letters and each once.
    pub hosts: Vec<String>,
    /// Those of them that a file of the project chose. A rule for the command says nothing about them.
    pub by_project: Vec<String>,
    /// Ports of programs on this computer.
    pub ports: Vec<u16>,
    /// It goes to other computers, and at least one of them isn't known.
    pub elsewhere: bool,
    /// It fetches packages, and what is in them can run.
    pub installs: bool,
    /// Why it can't work inside.
    pub outside: Option<Outside>,
}

/// Why a command only works outside the sandbox.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Outside {
    /// It needs this login, which the sandbox hides.
    Login(&'static str),
    /// It speaks something else than HTTP.
    Direct,
    /// To a computer of the person's own network.
    Near(String),
    /// What it installs is for the whole computer.
    Wide,
    /// Cargo's folder, which all projects share.
    Crates,
    /// It works through a program that runs outside, such as Docker, or needs rights that nobody has inside.
    Other,
}

impl Outside {
    /// As a sentence that begins with "it", without its end.
    pub(crate) fn why(&self) -> String {
        match self {
            Self::Login(what) => format!("it needs {what}, which the sandbox hides"),
            Self::Direct => {
                "it goes to another computer without HTTP, and the sandbox opens nothing else".into()
            }
            Self::Near(host) => {
                format!("it wants to reach {host} in your own network, and the sandbox opens nothing there")
            }
            Self::Wide => "it installs something for your whole computer".into(),
            Self::Crates => {
                "it fetches crates. Cargo keeps them in ~/.cargo, which all your projects share".into()
            }
            Self::Other => "it can't do its work inside the sandbox".into(),
        }
    }
}

/// Fills in what each command of a line needs.
pub(crate) fn look(all: &mut [Judged], places: &Places) {
    for part in all.iter_mut().filter(|part| part.network || part.outside) {
        part.needs = needs(part, places);
    }
}

fn needs(part: &Judged, places: &Places) -> Needs {
    let mut needs = Needs::default();
    if !part.network {
        needs.outside = Some(Outside::Other);
        return needs;
    }
    let folder = match part.cwds.0.as_deref() {
        Some([folder]) => Some(folder.as_path()),
        _ => None,
    };
    let path: Vec<&str> = part.path.iter().map(String::as_str).collect();
    let program = path.first().map_or("", |program| program.rsplit('/').next().unwrap_or(program));
    // It needs no login, and the walls hold the hooks of that repository, too.
    if path.starts_with(&["git", "push"]) && project::pushes_only_here(&part.path[1..], folder, places) {
        return needs;
    }
    let way = table().way(&path);
    let is_wide = matches!(program, "npm" | "pnpm" | "bun") && has(part, &["-g", "--global"])
        || path.starts_with(&["yarn", "global"]);
    match way {
        _ if part.outside => needs.outside = Some(Outside::Other),
        _ if is_wide => needs.outside = Some(Outside::Wide),
        // A service of the system checks certificates there, and the sandbox closes it.
        Some(Way::Hosts(_)) if program == "go" && cfg!(target_os = "macos") => {
            needs.outside = Some(Outside::Other);
        }
        Some(Way::Hosts(usual)) => {
            const LOOKS: [&str; 12] = [
                "view", "info", "show", "search", "outdated", "audit", "ping", "index", "why", "fund",
                "doctor", "diff",
            ];
            needs.installs = !path.get(1).is_some_and(|command| LOOKS.contains(command));
            needs.packages(part, usual, folder, places);
        }
        Some(Way::Address) if program == "git" => {
            for address in project::addresses(&part.path[1..], folder, places) {
                match address {
                    Some(address) => needs.remote(&address),
                    None => needs.elsewhere = true,
                }
            }
        }
        // `http POST example.com name=x`
        Some(Way::Address) if matches!(program, "http" | "https" | "xh" | "httpie") => {
            let is_method = |word: &&String| word.chars().all(|c| c.is_ascii_uppercase());
            match part.path.iter().skip(1).find(|word| !is_method(word)) {
                Some(address) => needs.address(address),
                None => needs.elsewhere = true,
            }
        }
        Some(Way::Address) => {
            // A number alone is the value of an option that isn't in the table.
            let is_number = |text: &&String| text.chars().all(|c| c.is_ascii_digit());
            part.path.iter().skip(1).filter(|text| !is_number(text)).for_each(|text| needs.address(text));
            needs.elsewhere |= part.words.iter().any(|word| word.unknown().is_some());
        }
        Some(Way::Database(port)) => needs.database(part, *port),
        Some(Way::Login(what)) => needs.outside = Some(Outside::Login(what)),
        Some(Way::Direct) => needs.outside = Some(Outside::Direct),
        Some(Way::Wide) => needs.outside = Some(Outside::Wide),
        Some(Way::Crates) => needs.outside = Some(Outside::Crates),
        None => needs.elsewhere = true,
    }
    needs.elsewhere |= needs.hosts.is_empty() && needs.ports.is_empty() && needs.outside.is_none();
    needs
}

fn has(part: &Judged, options: &[&str]) -> bool {
    part.words.iter().filter_map(Word::literal).any(|word| options.contains(&word))
}

impl Needs {
    fn host(&mut self, host: String) {
        if !self.hosts.contains(&host) {
            self.hosts.push(host);
        }
    }

    /// `https://example.com/x`, `example.com/x` and `localhost:3000`, as `curl` reads them.
    fn address(&mut self, text: &str) {
        if text.starts_with("file:") {
            return;
        }
        let Some(address) = Address::read(text) else {
            self.elsewhere = true;
            return;
        };
        if address.is_here() {
            if !self.ports.contains(&address.port) {
                self.ports.push(address.port);
            }
        } else if is_near(&address.host) {
            self.outside.get_or_insert(Outside::Near(address.host));
        } else if matches!(address.scheme, "http" | "https") {
            self.host(address.host);
        } else {
            self.outside.get_or_insert(Outside::Direct);
        }
    }

    /// What Git fetches from: `https://…`, `git@host:path`, or a folder here.
    fn remote(&mut self, address: &str) {
        if address.contains("://") {
            if !address.starts_with("file://") {
                self.address(address);
            }
        } else if address.split_once(':').is_some_and(|(place, _)| !place.contains(['/', '\\'])) {
            self.outside.get_or_insert(Outside::Direct);
        }
    }

    /// `psql -h localhost -p 5433`, `psql postgres://me@localhost/x`. Without a computer most of them look for a
    /// socket, which nobody finds inside.
    fn database(&mut self, part: &Judged, usual: u16) {
        let mut place: Option<(String, u16)> = None;
        let (mut host, mut port) = (None, None);
        let mut words = part.words.iter().skip(1);
        while let Some(word) = words.next() {
            let Some(text) = word.literal() else {
                self.elsewhere = true;
                continue;
            };
            if text.contains("://") {
                // Its scheme is `postgres` or `mongodb`, so the usual port isn't that of HTTP.
                let address = Address::read(text);
                let has_port = text.split_once("://").is_some_and(|(_, rest)| {
                    rest.split('/')
                        .next()
                        .unwrap_or_default()
                        .rsplit('@')
                        .next()
                        .is_some_and(|at| at.contains(':'))
                });
                place = address.map(|address| (address.host, if has_port { address.port } else { usual }));
                continue;
            }
            let value = |names: [&str; 2]| {
                let (short, long) = (names[0], names[1]);
                let joined = text.strip_prefix(long).and_then(|rest| rest.strip_prefix('='));
                joined.or_else(|| {
                    text.strip_prefix(short).filter(|rest| !rest.is_empty() && !text.starts_with("--"))
                })
            };
            if matches!(text, "-h" | "--host") {
                host = words.next().and_then(Word::literal).map(str::to_lowercase);
            } else if matches!(text, "-p" | "-P" | "--port") {
                port = words.next().and_then(Word::literal).and_then(|text| text.parse().ok());
            } else if let Some(value) = value(["-h", "--host"]) {
                host = Some(value.to_lowercase());
            } else if let Some(value) = value(["-p", "--port"]).or_else(|| value(["-P", "--port"])) {
                port = value.parse().ok().or(port);
            }
        }
        match place.or_else(|| host.map(|host| (host, port.unwrap_or(usual)))) {
            Some((host, port)) if is_here(&host) => self.ports.push(port),
            Some((host, _)) if is_near(&host) => self.outside = Some(Outside::Near(host)),
            Some(_) => self.outside = Some(Outside::Direct),
            // These two look at this computer, and the others for a socket.
            None if matches!(usual, 6379 | 27017) => self.ports.push(usual),
            None => self.elsewhere = true,
        }
    }

    /// Where a package manager fetches from: the usual hosts, another one from its options or from the
    /// settings of the project, and any address among its packages.
    fn packages(&mut self, part: &Judged, usual: &[&str], folder: Option<&Path>, places: &Places) {
        let mut in_place_of_the_usual = false;
        let mut words = part.words.iter().skip(1);
        while let Some(word) = words.next() {
            let Some(text) = word.literal() else {
                self.elsewhere = true;
                continue;
            };
            let (option, joined) = match text.split_once('=') {
                Some((option, value)) if option.starts_with("--") => (option, Some(value)),
                _ => (text, None),
            };
            let replaces = matches!(option, "--registry" | "--index-url" | "-i" | "--default-index");
            let adds = matches!(option, "--extra-index-url" | "--index" | "--find-links" | "-f");
            if replaces || adds {
                let value = joined.or_else(|| words.next().and_then(Word::literal)).unwrap_or_default();
                // `npm i` and `pip install -f folder` have other meanings for these.
                if value.contains("://") {
                    self.address(value);
                    in_place_of_the_usual |= replaces;
                }
            } else if let Some(at) = text.find("://").filter(|_| !text.starts_with('-')) {
                let start = text[..at].rfind('+').map_or(0, |plus| plus + 1);
                self.remote(&text[start..]);
            }
        }
        for (address, replaces) in registries(folder, places) {
            let before = self.hosts.len();
            self.address(&address);
            self.by_project.extend(self.hosts[before..].iter().cloned());
            in_place_of_the_usual |= replaces;
        }
        // The project's own stands before that of the person.
        if !in_place_of_the_usual {
            let program =
                part.path.first().map_or("", |program| program.rsplit('/').next().unwrap_or(program));
            for (address, replaces) in registries_of_the_person(program, places.home.as_deref()) {
                self.address(&address);
                in_place_of_the_usual |= replaces;
            }
        }
        if !in_place_of_the_usual {
            usual.iter().for_each(|host| self.host((*host).to_owned()));
        }
    }
}

/// Another place for packages, from the settings of the project: its address, and whether it stands in place
/// of the usual one.
fn registries(folder: Option<&Path>, places: &Places) -> Vec<(String, bool)> {
    let Some(folder) = folder else { return Vec::new() };
    let mut found = Vec::new();
    for folder in folder.ancestors().take_while(|folder| places.in_project(&paths::real(folder))) {
        for (name, keys) in SETTINGS {
            found.extend(named_in(&folder.join(name), keys));
        }
    }
    found
}

/// The same from one file.
fn named_in(file: &Path, keys: &[&str]) -> Vec<(String, bool)> {
    let Text::Is(text) = paths::small_text(file) else { return Vec::new() };
    let name = file.file_name().and_then(|name| name.to_str()).unwrap_or_default();
    let mut found = Vec::new();
    for line in text.lines().map(str::trim).filter(|line| !line.starts_with(['#', ';'])) {
        let Some((key, value)) = line.split_once(['=', ':']) else { continue };
        let (key, value) = (key.trim().trim_matches('"'), value.trim());
        let is_own = keys.contains(&key);
        // `@scope:registry=https://…` is for some packages only.
        let is_for_some = name == ".npmrc" && key.starts_with('@') && value.starts_with("registry");
        if let Some(at) = value.find("http").filter(|_| is_own || is_for_some) {
            let address = value[at..].split(['"', '\'', ' ', ',']).next().unwrap_or_default();
            let replaces =
                is_own && matches!(name, ".npmrc" | ".yarnrc.yml" | "pip.conf") && key != "extra-index-url";
            found.push((address.to_owned(), replaces));
        }
    }
    found
}

/// Another place for packages from the person's own settings for this program, or from a variable that they have set.
fn registries_of_the_person(program: &str, home: Option<&Path>) -> Vec<(String, bool)> {
    type Named = &'static [(&'static str, &'static [&'static str])];
    const NPM: (&str, &[&str]) = (".npmrc", &["registry"]);
    const PIP: &[&str] = &["index-url", "extra-index-url"];
    let (files, variables): (Named, &[(&str, bool)]) = match program {
        "npm" | "npx" | "pnpm" | "pnpx" => {
            (&[NPM], &[("npm_config_registry", true), ("NPM_CONFIG_REGISTRY", true)])
        }
        "bun" | "bunx" => (&[NPM, (".bunfig.toml", &["registry"])], &[("NPM_CONFIG_REGISTRY", true)]),
        "yarn" => (&[(".yarnrc.yml", &["npmRegistryServer"]), NPM], &[("YARN_NPM_REGISTRY_SERVER", true)]),
        "pip" | "pip3" | "pipx" => (
            &[(".config/pip/pip.conf", PIP), (".pip/pip.conf", PIP)],
            &[("PIP_INDEX_URL", true), ("PIP_EXTRA_INDEX_URL", false)],
        ),
        "uv" | "uvx" => (
            &[(".config/uv/uv.toml", &["index-url", "extra-index-url", "url"])],
            &[("UV_INDEX_URL", true), ("UV_DEFAULT_INDEX", true), ("UV_EXTRA_INDEX_URL", false)],
        ),
        _ => return Vec::new(),
    };
    let of_variables = variables.iter().filter_map(|(name, replaces)| {
        Some((std::env::var(name).ok().filter(|value| value.starts_with("http"))?, *replaces))
    });
    let of_files = files.iter().filter_map(|(name, keys)| Some(named_in(&home?.join(name), keys))).flatten();
    of_variables.chain(of_files).collect()
}

/// Whether a file of the project names another place for crates than crates.io. Fetching runs outside the sandbox, and
/// nothing holds it to one host there.
pub(crate) fn names_other_crates(folder: &Path, places: &Places) -> bool {
    const USUAL: [&str; 2] =
        ["registry+https://github.com/rust-lang/crates.io-index", "sparse+https://index.crates.io"];
    let sets = |line: &str, key: &str| {
        line.match_indices(key).any(|(at, _)| line[at + key.len()..].trim_start().starts_with('='))
    };
    let in_settings =
        |line: &str| ["source", "registr", "index", "git"].iter().any(|word| line.contains(word));
    let in_manifest = |line: &str| {
        line.starts_with("[patch") || ["git", "registry", "registry-index"].iter().any(|key| sets(line, key))
    };
    // It lists every crate, also those of the members of a workspace.
    let in_lock = |line: &str| {
        let source = line.strip_prefix("source = \"");
        source.is_some_and(|source| !USUAL.iter().any(|usual| source.starts_with(usual)))
    };
    let names_one = |file: PathBuf, is_one: &dyn Fn(&str) -> bool| match paths::small_text(&file) {
        Text::Is(text) => text.lines().map(str::trim).any(|line| !line.starts_with('#') && is_one(line)),
        Text::Missing => false,
        Text::Unreadable => true,
    };
    let around: Vec<&Path> =
        folder.ancestors().take_while(|folder| places.in_project(&paths::real(folder))).collect();
    let has_lock = around.iter().any(|folder| folder.join("Cargo.lock").is_file());
    around.iter().any(|folder| {
        names_one(folder.join(".cargo/config.toml"), &in_settings)
            || names_one(folder.join(".cargo/config"), &in_settings)
            || names_one(folder.join("Cargo.toml"), &in_manifest)
            || names_one(folder.join("Cargo.lock"), &in_lock)
            // Nobody looks into the members.
            || !has_lock && names_one(folder.join("Cargo.toml"), &|line| line.starts_with("[workspace"))
    })
}

/// Files that can name another place for packages, and the keys that do.
const SETTINGS: &[(&str, &[&str])] = &[
    (".npmrc", &["registry"]),
    (".yarnrc.yml", &["npmRegistryServer"]),
    ("bunfig.toml", &["registry"]),
    ("uv.toml", &["index-url", "extra-index-url", "url"]),
    ("pyproject.toml", &["index-url", "extra-index-url", "url"]),
];

/// The computer in an address, and the port there.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Address {
    pub scheme: &'static str,
    /// In small letters, without brackets and a dot at the end.
    pub host: String,
    pub port: u16,
}

impl Address {
    /// `None` when that isn't known, as in `https://$HOST/`.
    pub(crate) fn read(text: &str) -> Option<Self> {
        let (scheme, rest) = match text.split_once("://") {
            Some((scheme, rest)) => (scheme.to_lowercase(), rest),
            None => ("http".to_owned(), text),
        };
        let scheme = match scheme.as_str() {
            "http" | "ws" => "http",
            "https" | "wss" => "https",
            _ => "",
        };
        let place = rest.split(['/', '?', '#', '\\', '"', '\'']).next()?;
        let place = place.rsplit('@').next()?;
        let (host, port) = match place.strip_prefix('[') {
            Some(rest) => {
                let (host, port) = rest.split_once(']')?;
                (host, port.strip_prefix(':'))
            }
            None => place.split_once(':').map_or((place, None), |(host, port)| (host, Some(port))),
        };
        let usual = if scheme == "https" { 443 } else { 80 };
        let port = port.filter(|port| !port.is_empty()).map_or(Some(usual), |port| port.parse().ok())?;
        let host = host.trim_end_matches('.').to_lowercase();
        // A name with anything else in it is none, or a pattern of `curl`.
        let is_name = |c: char| c.is_alphanumeric() || "-._:".contains(c);
        (!host.is_empty() && host.chars().all(is_name)).then_some(Self { scheme, host, port })
    }

    /// A program on this computer.
    fn is_here(&self) -> bool {
        is_here(&self.host)
    }
}

pub(crate) fn is_here(host: &str) -> bool {
    use std::net::IpAddr;
    match host.parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => ip.is_loopback() || ip.is_unspecified(),
        Ok(IpAddr::V6(ip)) => {
            ip.is_loopback() || ip.is_unspecified() || ip.to_ipv4_mapped().is_some_and(|ip| ip.is_loopback())
        }
        Err(_) => host == "localhost" || host.ends_with(".localhost"),
    }
}

/// In the person's own network, which our way out never reaches.
fn is_near(host: &str) -> bool {
    !is_here(host) && crate::engine::is_private(host)
}

/// The names in an answer that nobody chose but a command: only what can be a host or `localhost:5432`.
pub(crate) fn is_host(text: &str) -> bool {
    let (host, port) = text.split_once(':').map_or((text, None), |(host, port)| (host, Some(port)));
    let is_name = !host.is_empty()
        && host.len() <= 253
        && host.chars().all(|c| c.is_ascii_alphanumeric() || "-.".contains(c))
        && !host.starts_with(['-', '.']);
    is_name && port.is_none_or(|port| port.parse::<u16>().is_ok_and(|port| port > 0))
}

/// Whether a rule for hosts means this one: a name that host alone, `*.example.com` the domain with all
/// below it, and `*` every host.
pub(crate) fn covers(rule: &str, host: &str) -> bool {
    match rule.strip_prefix("*.") {
        Some(domain) => host == domain || host.strip_suffix(domain).is_some_and(|rest| rest.ends_with('.')),
        None => rule == "*" && !is_here(host.split(':').next().unwrap_or(host)) || rule == host,
    }
}

/// `a`, `a and b`, `a, b and c`.
pub(crate) fn listed(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

/// A project with these files.
#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a test may panic")]
fn project_with(files: &[(&str, &str)]) -> (tempfile::TempDir, PathBuf) {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().canonicalize().unwrap().join("app");
    std::fs::create_dir_all(&root).unwrap();
    for (name, text) in files {
        std::fs::write(root.join(name), text).unwrap();
    }
    (folder, root)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a test may panic")]
mod tests {
    use super::*;
    use crate::{ShellParser, judge::judge};

    fn of(line: &str, files: &[(&str, &str)]) -> Needs {
        let (_folder, root) = project_with(files);
        let places = Places::new(&root, None);
        let judged = judge(&ShellParser.parse(line, &root, &places).unwrap(), &places);
        judged.last().unwrap().needs.clone()
    }

    #[test]
    fn hosts_come_from_the_words_and_the_table() {
        for (line, hosts) in [
            ("npm install", &["registry.npmjs.org"][..]),
            ("npx not-there", &["registry.npmjs.org"]),
            ("pip install six", &["pypi.org", "files.pythonhosted.org"]),
            ("curl -sS https://api.example.com:8443/v1 -o x", &["api.example.com"]),
            ("curl -H 'Origin: https://other.example' Example.com/x", &["example.com"]),
            ("curl --silent --retry-delay 0 --user-agent me --new-option 3 example.com", &["example.com"]),
            ("wget --quiet --waitretry 1 --user-agent me example.com", &["example.com"]),
            ("wget https://a.example/x https://b.example/y", &["a.example", "b.example"]),
            ("git clone https://me:pw@github.com/a/b.git", &["github.com"]),
            ("npm install --registry https://npm.example/ x", &["npm.example"]),
            (
                "pip install --extra-index-url=https://wheels.example x",
                &["wheels.example", "pypi.org", "files.pythonhosted.org"],
            ),
            ("npm install https://tar.example/x.tgz", &["tar.example", "registry.npmjs.org"]),
            (
                "pip install git+https://code.example/a/b",
                &["code.example", "pypi.org", "files.pythonhosted.org"],
            ),
        ] {
            let found = of(line, &[]);
            assert_eq!(found.hosts, hosts, "{line}");
            assert!(
                found.outside.is_none() && found.by_project.is_empty() && !found.elsewhere,
                "{line}: {found:?}"
            );
        }
    }

    #[test]
    fn a_place_the_project_chose_is_told_apart() {
        let npm = of(
            "npm ci",
            &[(".npmrc", "# no\nregistry=https://npm.corp.example/x\n@us:registry=https://us.example\n")],
        );
        assert_eq!(npm.hosts, ["npm.corp.example", "us.example"]);
        assert_eq!(npm.by_project, npm.hosts);
        let some = of("npm ci", &[(".npmrc", "@us:registry=https://us.example\n")]);
        assert_eq!(
            (some.hosts, some.by_project),
            (vec!["us.example".into(), "registry.npmjs.org".into()], vec!["us.example".into()])
        );
        let uv = of(
            "uv sync",
            &[("pyproject.toml", "[[tool.uv.index]]\nurl = \"https://download.example/whl\"\n")],
        );
        assert_eq!(uv.hosts, ["download.example", "pypi.org", "files.pythonhosted.org"]);
    }

    #[test]
    fn a_program_on_this_computer_is_a_port() {
        for (line, port) in [
            ("curl http://127.0.0.1:7802/", 7802),
            ("curl localhost:3000/health", 3000),
            ("curl 'http://[::1]:8080'", 8080),
            ("wget -qO- http://app.localhost", 80),
            ("curl https://localhost", 443),
            ("psql -h localhost -U me -c 'select 1' x", 5432),
            ("psql postgres://me:pw@127.0.0.1/x -c 'select 1'", 5432),
            ("pg_dump --host=localhost --port=5433 x", 5433),
            ("mysql -h127.0.0.1 -P3307 x", 3307),
            ("redis-cli -h localhost -p 6380 get x", 6380),
            ("redis-cli get x", 6379),
        ] {
            let found = of(line, &[]);
            assert_eq!((found.ports, found.hosts, found.elsewhere), (vec![port], vec![], false), "{line}");
        }
    }

    #[test]
    fn what_cannot_work_inside_says_why() {
        for (line, outside) in [
            ("git push origin main", Outside::Login("your Git login")),
            ("gh pr create --fill", Outside::Login("your GitHub login")),
            ("git clone git@github.com:a/b.git", Outside::Direct),
            ("git clone ssh://git@github.com/a/b.git", Outside::Direct),
            ("ssh me@example.com ls", Outside::Direct),
            ("rsync -a . me@example.com:x", Outside::Direct),
            ("psql -h db.example.com x", Outside::Direct),
            ("cargo fetch", Outside::Crates),
            ("cargo add serde", Outside::Crates),
            ("npm install -g x", Outside::Wide),
            ("docker ps", Outside::Other),
            ("curl http://192.168.1.4/x", Outside::Near("192.168.1.4".into())),
        ] {
            assert_eq!(of(line, &[]).outside, Some(outside), "{line}");
        }
    }

    #[test]
    fn what_nobody_knows_is_not_guessed() {
        for line in ["curl \"$URL\"", "curl https://$HOST/x", "git fetch upstream", "git submodule update"] {
            let found = of(line, &[]);
            assert!(
                found.elsewhere && found.hosts.is_empty() && found.outside.is_none(),
                "{line}: {found:?}"
            );
        }
    }

    #[test]
    fn a_name_alone_means_that_host() {
        assert!(covers("example.com", "example.com") && !covers("example.com", "a.example.com"));
        assert!(covers("*.example.com", "example.com") && covers("*.example.com", "a.b.example.com"));
        assert!(!covers("*.example.com", "badexample.com") && covers("*", "example.com"));
        assert!(!covers("*", "localhost:5432") && covers("localhost:5432", "localhost:5432"));
        for wrong in ["", "a b", "x\n", "a/b", "-x", "a:0", "a:x", "a;rm"] {
            assert!(!is_host(wrong), "{wrong:?}");
        }
        assert!(is_host("registry.npmjs.org") && is_host("localhost:5432"));
    }
}
