use url::Url;

use crate::{AccountError, Environment};

/// Where the service lives. A Blink key is only ever sent to these addresses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hosts {
    app: Url,
    core: Url,
    console: Url,
}

impl Hosts {
    /// The real addresses, or the ones the `blink` CLI also honours: `BLINK_APP_URL` and
    /// `BLINK_APIS_URL`. `BLINKCODE_CONSOLE_URL` moves the pages that are opened for a person.
    pub fn from_environment(environment: &Environment) -> Result<Self, AccountError> {
        let read = |variable: &str, usual: &str| {
            let text = environment.get(variable).unwrap_or(usual);
            base_address(text)
                .ok_or_else(|| AccountError::Address { variable: variable.into(), value: text.into() })
        };
        Ok(Self {
            app: read("BLINK_APP_URL", "https://blink.new")?,
            core: read("BLINK_APIS_URL", "https://core.blink.new")?,
            console: read("BLINKCODE_CONSOLE_URL", "https://developers.blink.new")?,
        })
    }

    /// Sign-in, workspaces and usage.
    pub fn app(&self, path: &str) -> Url {
        at(&self.app, path)
    }

    /// The AI gateway, such as `ai("/key")` or `ai("/chat/completions")`.
    pub fn ai(&self, path: &str) -> Url {
        at(&self.core, &format!("/api/v1/ai{path}"))
    }

    /// Pages for a person.
    pub fn console(&self, path: &str) -> Url {
        at(&self.console, path)
    }

    /// Whether a Blink key may be sent there. Check it before every request that isn't built from
    /// [`Hosts::app`] or [`Hosts::ai`].
    pub fn may_receive_key(&self, address: &Url) -> bool {
        [&self.app, &self.core].iter().any(|host| host.origin() == address.origin())
    }

    /// Where a person deletes a key.
    pub fn keys_page(&self) -> Url {
        self.console("/api-keys")
    }

    pub fn plans_page(&self) -> Url {
        self.app("/pricing")
    }

    pub fn add_money_page(&self, workspace_id: Option<&str>) -> Url {
        let mut page = self.console("/ai/balance");
        if let Some(id) = workspace_id {
            page.query_pairs_mut().append_pair("workspace", id);
        }
        page
    }
}

fn at(base: &Url, path: &str) -> Url {
    let mut address = base.clone();
    address.set_path(path);
    address
}

/// An origin, over https unless it is this computer.
fn base_address(text: &str) -> Option<Url> {
    let address = Url::parse(text).ok()?;
    let local = match address.host()? {
        url::Host::Domain(name) => name == "localhost" || name.ends_with(".localhost"),
        url::Host::Ipv4(ip) => ip.is_loopback(),
        url::Host::Ipv6(ip) => ip.is_loopback(),
    };
    let plain = address.username().is_empty() && address.password().is_none();
    (plain && (address.scheme() == "https" || (address.scheme() == "http" && local))).then_some(address)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hosts(pairs: &[(&str, &str)]) -> Result<Hosts, AccountError> {
        Hosts::from_environment(&pairs.iter().copied().collect())
    }

    #[test]
    fn the_usual_addresses() {
        let hosts = hosts(&[("BLINK_APP_URL", " ")]).unwrap();
        assert_eq!(hosts.ai("/key").as_str(), "https://core.blink.new/api/v1/ai/key");
        assert_eq!(hosts.app("/api/workspaces").as_str(), "https://blink.new/api/workspaces");
        assert_eq!(
            hosts.add_money_page(Some("wsp_1&x=")).as_str(),
            "https://developers.blink.new/ai/balance?workspace=wsp_1%26x%3D"
        );
        assert_eq!(hosts.keys_page().as_str(), "https://developers.blink.new/api-keys");
    }

    /// MODEL-300
    #[test]
    fn a_key_goes_to_its_own_host_only() {
        let hosts = hosts(&[]).unwrap();
        let may = |address: &str| hosts.may_receive_key(&Url::parse(address).unwrap());
        assert!(may("https://core.blink.new/api/v1/ai/models"));
        for other in [
            "http://core.blink.new/",
            "https://core.blink.new:444/",
            "https://core.blink.new.evil.example/",
            "https://evil.example/core.blink.new",
            "https://developers.blink.new/",
        ] {
            assert!(!may(other), "{other}");
        }
    }

    #[test]
    fn a_base_address_is_https_or_this_computer() {
        assert!(hosts(&[("BLINK_APIS_URL", "http://127.0.0.1:9/")]).is_ok());
        assert!(hosts(&[("BLINK_APIS_URL", "http://[::1]:9")]).is_ok());
        for bad in ["http://core.example", "ftp://x", "core.blink.new", "https://a:b@core.example"] {
            let error = hosts(&[("BLINK_APIS_URL", bad)]).unwrap_err().to_string();
            assert!(error.contains("BLINK_APIS_URL"), "{error}");
        }
    }
}
