/// The hosts a command may reach once it may use the network. A refusal beats a permission,
/// also when only a parent of the domain is refused.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NetworkPolicy {
    allowed: Vec<String>,
    denied: Vec<String>,
}

impl NetworkPolicy {
    /// `example.com` stands for the domain and everything below it, as does `*.example.com`.
    /// `*` stands for every domain.
    pub fn new(allowed: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self::with_denied_domains(allowed, std::iter::empty::<String>())
    }

    pub fn with_denied_domains(
        allowed: impl IntoIterator<Item = impl Into<String>>,
        denied: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        Self { allowed: domains(allowed), denied: domains(denied) }
    }

    pub fn allows_domain(&self, domain: &str) -> bool {
        let domain = plain(domain);
        let any = |rules: &[String]| rules.iter().any(|rule| covers(rule, &domain));
        !domain.is_empty() && any(&self.allowed) && !any(&self.denied)
    }
}

fn domains(domains: impl IntoIterator<Item = impl Into<String>>) -> Vec<String> {
    domains.into_iter().map(|domain| plain(&domain.into())).filter(|domain| !domain.is_empty()).collect()
}

fn plain(domain: &str) -> String {
    let domain = domain.trim().trim_end_matches('.').to_ascii_lowercase();
    domain.strip_prefix("*.").map(str::to_owned).unwrap_or(domain)
}

fn covers(rule: &str, domain: &str) -> bool {
    rule == "*" || domain == rule || domain.strip_suffix(rule).is_some_and(|before| before.ends_with('.'))
}

#[cfg(test)]
mod tests {
    use super::*;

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
    }
}
