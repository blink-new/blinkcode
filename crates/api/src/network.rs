//! Which hosts a command may reach. The sandbox goes by it, and whoever says so to a person asks the same.

/// The hosts a command may reach once it may use the network. A refusal beats a permission,
/// also when only a parent of the domain is refused.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NetworkPolicy {
    allowed: Vec<String>,
    denied: Vec<String>,
    /// Each of these by itself, without what is below it.
    denied_alone: Vec<String>,
}

impl NetworkPolicy {
    /// `example.com` stands for the domain and everything below it, as does `*.example.com`.
    /// `*` stands for every domain, but not for addresses: by its number any host could be
    /// reached, also a refused one. An address counts when it is named itself. In a refusal `*` is
    /// everything, addresses too.
    pub fn new(allowed: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self::with_denied_domains(allowed, std::iter::empty::<String>())
    }

    pub fn with_denied_domains(
        allowed: impl IntoIterator<Item = impl Into<String>>,
        denied: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        Self { allowed: domains(allowed), denied: domains(denied), denied_alone: Vec::new() }
    }

    /// Refuses these too. Here a name means that host alone, as in a rule, and `*.example.com` the domain with all
    /// below it.
    pub fn refusing(mut self, hosts: impl IntoIterator<Item = String>) -> Self {
        let (wide, alone): (Vec<_>, Vec<_>) = hosts.into_iter().partition(|name| is_wide(name));
        self.denied.extend(domains(wide));
        self.denied_alone.extend(domains(alone));
        self
    }

    pub fn allows_domain(&self, domain: &str) -> bool {
        let domain = plain(domain);
        !domain.is_empty() && self.allowed.iter().any(|rule| covers(rule, &domain)) && !self.denies(&domain)
    }

    /// Whether a rule closes it. Then no yes opens it.
    pub fn denies(&self, domain: &str) -> bool {
        let domain = plain(domain);
        self.denied.iter().any(|rule| rule == "*" || covers(rule, &domain))
            || self.denied_alone.contains(&domain)
    }

    /// Whether `*` can be meant to allow it, or a rule of its own does. A single word, and an
    /// ending that the internet doesn't have, belong to the network of a company or a home.
    pub fn means(&self, domain: &str) -> bool {
        const INSIDE: &[&str] =
            &["corp", "home", "home.arpa", "internal", "intranet", "lan", "local", "localdomain", "private"];
        let domain = plain(domain);
        let is_outside = domain.contains('.') && !INSIDE.iter().any(|ending| covers(ending, &domain));
        is_outside || self.allowed.iter().any(|rule| rule != "*" && covers(rule, &domain))
    }
}

/// The hosts of one command. A name means that host alone: who gives a key to `github.io` doesn't
/// mean every page below it. `*.example.com` says that all of them are meant.
#[derive(Debug, Default)]
pub struct OnlyHosts {
    hosts: Vec<String>,
    domains: NetworkPolicy,
}

impl OnlyHosts {
    pub fn new(named: &[String]) -> Self {
        let (domains, hosts): (Vec<_>, Vec<_>) = named.iter().partition(|name| is_wide(name));
        let hosts = hosts.into_iter().map(|host| plain(host)).filter(|host| !host.is_empty()).collect();
        Self { hosts, domains: NetworkPolicy::new(domains) }
    }

    pub fn allows(&self, host: &str) -> bool {
        self.hosts.contains(&plain(host)) || self.domains.allows_domain(host)
    }

    /// Whether a name that nobody thought of gets through. Then this list says nothing about where something
    /// can go, whatever it was written as.
    pub fn lets_everything_through(&self) -> bool {
        self.allows("a-name-that-nobody-thought-of.invalid")
    }
}

fn domains(domains: impl IntoIterator<Item = impl Into<String>>) -> Vec<String> {
    domains.into_iter().map(|domain| plain(&domain.into())).filter(|domain| !domain.is_empty()).collect()
}

/// It means more than one host.
fn is_wide(name: &str) -> bool {
    name.trim() == "*" || name.trim().starts_with("*.")
}

fn plain(domain: &str) -> String {
    let domain = domain.trim().trim_end_matches('.').to_ascii_lowercase();
    domain.strip_prefix("*.").map(str::to_owned).unwrap_or(domain)
}

fn covers(rule: &str, domain: &str) -> bool {
    let is_inside = || domain.strip_suffix(rule).is_some_and(|before| before.ends_with('.'));
    domain == rule || !is_address(domain) && (rule == "*" || is_inside())
}

/// Also one written in a way that only the system understands, such as `0x7f.1`. No domain ends
/// with a part that begins with a digit.
fn is_address(host: &str) -> bool {
    let last = host.rsplit('.').next().unwrap_or(host);
    host.contains(':') || last.starts_with(|first: char| first.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_host_of_one_command_is_that_host_alone() {
        let only =
            |named: &[&str]| OnlyHosts::new(&named.iter().map(|&name| name.into()).collect::<Vec<_>>());
        let hosts = only(&["API.example.com.", "*.example.org", " github.io ", "1.1.1.1", ""]);
        for allowed in
            ["api.example.com", "Api.Example.Com.", "example.org", "a.b.example.org", "github.io", "1.1.1.1"]
        {
            assert!(hosts.allows(allowed), "{allowed}");
        }
        for refused in
            ["example.com", "x.api.example.com", "evil.github.io", "example.org.evil.test", "8.8.8.8", ""]
        {
            assert!(!hosts.allows(refused), "{refused}");
        }
        assert!(only(&["*"]).allows("a.test") && !only(&["*"]).allows("1.1.1.1"));
        assert!(!only(&[]).allows("a.test"));
        for everything in [&["*"][..], &[" * "], &["*."], &["api.example.com", "*"]] {
            assert!(only(everything).lets_everything_through(), "{everything:?}");
        }
        for some in [&[][..], &["*.com"], &["*:443"], &["1.1.1.1"], &["api.example.com"]] {
            assert!(!only(some).lets_everything_through(), "{some:?}");
        }
    }

    #[test]
    fn a_domain_covers_what_is_below_it_and_nothing_that_only_looks_like_it() {
        let policy =
            NetworkPolicy::with_denied_domains(["*.Example.com.", "crates.io"], ["private.example.com"]);
        for allowed in ["example.com", "api.example.com", "API.EXAMPLE.COM.", "static.crates.io"] {
            assert!(policy.allows_domain(allowed), "{allowed}");
        }
        for refused in [
            "private.example.com",
            "deep.private.example.com",
            "example.com.evil.test",
            "notexample.com",
            "io",
            "",
        ] {
            assert!(!policy.allows_domain(refused), "{refused}");
        }
        assert!(!NetworkPolicy::default().allows_domain("example.com"));
        assert!(!NetworkPolicy::with_denied_domains(["*"], ["evil.test"]).allows_domain("a.evil.test"));
        // Whoever refuses everything means addresses too, also one that is allowed by itself.
        let offline = NetworkPolicy::with_denied_domains(["*", "1.1.1.1", "a.test"], ["*"]);
        for refused in ["a.test", "1.1.1.1", "2606:4700::1111", "intranet"] {
            assert!(!offline.allows_domain(refused) && offline.denies(refused), "{refused}");
        }
        let alone = NetworkPolicy::new(["*", "1.1.1.1"])
            .refusing(["a.test", "*.b.test", "1.1.1.1"].map(str::to_owned));
        for (host, may) in [
            ("a.test", false),
            ("x.a.test", true),
            ("b.test", false),
            ("x.B.test.", false),
            ("1.1.1.1", false),
        ] {
            assert_eq!((alone.allows_domain(host), alone.denies(host)), (may, !may), "{host}");
        }
        let policy = NetworkPolicy::new(["*", "1.1.1.1", "2606:4700::1111", "0.1"]);
        for allowed in ["a.test", "1.1.1.1", "2606:4700::1111", "4.example.com", "3com.com"] {
            assert!(policy.allows_domain(allowed), "{allowed}");
        }
        {
            let policy = NetworkPolicy::new(["*", "wiki.corp", "printer"]);
            for meant in ["a.test", "corp.example.com", "wiki.corp", "de.wiki.corp.", "PRINTER"] {
                assert!(policy.means(meant), "{meant}");
            }
            for inside in
                ["intranet", "intranet.", "git.corp", "corp", "nas.local", "a.b.INTERNAL", "x.home.arpa"]
            {
                assert!(policy.allows_domain(inside) && !policy.means(inside), "{inside}");
            }
        }
        for address in ["8.8.8.8", "134744072", "0x8.0x8.0x8.0x8", "2001:4860:4860::8888", "10.0.0.1"] {
            assert!(!policy.allows_domain(address), "{address}");
        }
    }
}
