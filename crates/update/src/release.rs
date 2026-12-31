use std::sync::Arc;

use blinkcode_net::{Net, reqwest::Response};
use semver::Version;
use serde_json::Value;
use sha2::{Digest, Sha256};
use url::Url;

use crate::{Channel, Name, UpdateError};

const LARGEST_DOWNLOAD: u64 = 200 * 1024 * 1024;
const LARGEST_LIST: u64 = 4 * 1024 * 1024;
/// GitHub keeps the files of a release on these hosts and sends every download there.
const FILE_HOSTS: [&str; 2] = ["release-assets.githubusercontent.com", "objects.githubusercontent.com"];

/// Where the releases are: GitHub, or a company's own copy with the same paths.
#[derive(Clone)]
pub struct Releases {
    net: Net,
    /// Ends in `/releases/`.
    pages: Arc<Url>,
    list: Arc<Url>,
    file_hosts: &'static [&'static str],
    /// The versions on npm count, not those of the releases.
    is_npm: bool,
}

/// What npm's registry says about a package: `{"latest": "0.1.0", "next": "0.2.0-rc.1"}`
const NPM: &str = "https://registry.npmjs.org/";

impl Releases {
    pub fn on_github(net: Net) -> Self {
        let address =
            |text: &str| Arc::new(Url::parse(text).unwrap_or_else(|_| unreachable!("a fixed address")));
        Self {
            net,
            pages: address("https://github.com/blink-new/blinkcode/releases/"),
            list: address("https://api.github.com/repos/blink-new/blinkcode/releases?per_page=20"),
            file_hosts: &FILE_HOSTS,
            is_npm: false,
        }
    }

    /// For a copy that came from npm, whose next version comes from there too, under the same name.
    /// `registry` is a company's own, from the person's settings of npm.
    pub fn on_npm(net: Net, name: Name, registry: Option<&Url>) -> Option<Self> {
        let base = registry.map_or(NPM, Url::as_str).trim_end_matches('/');
        let name = name.on_npm().replace('/', "%2f");
        let list = Url::parse(&format!("{base}/-/package/{name}/dist-tags")).ok()?;
        let pages = Url::parse(&format!("{base}/")).ok()?;
        Some(Self { net, pages: Arc::new(pages), list: Arc::new(list), file_hosts: &[], is_npm: true })
    }

    /// A copy at `base`, which holds `latest`, `download/v1.2.3/…` and, for previews, `list`.
    /// Take it from the person's or the company's settings, never from a project.
    pub fn at(net: Net, base: &Url) -> Option<Self> {
        let text = format!("{}/", base.as_str().trim_end_matches('/'));
        let pages = Url::parse(&text).ok()?;
        let list = pages.join("list").ok()?;
        Some(Self { net, pages: Arc::new(pages), list: Arc::new(list), file_hosts: &[], is_npm: false })
    }

    /// The newest version. For stable ones this reads where GitHub's page of the latest release
    /// leads, which has no limit of requests, unlike the API.
    pub async fn newest(&self, channel: Channel) -> Result<Version, UpdateError> {
        if self.is_npm {
            return self.newest_on_npm(channel).await;
        }
        match channel {
            Channel::Stable => {
                let address = self.page("latest")?;
                let answer = self.ask(&address).await?;
                let location = answer.headers().get("location").and_then(|value| value.to_str().ok());
                let tag = location.and_then(|to| to.trim_end_matches('/').rsplit('/').next());
                tag.and_then(version_of_tag)
                    .ok_or_else(|| UpdateError::Unreadable("there is no release yet".into()))
            }
            Channel::Latest => {
                let bytes = self.read(self.ask(&self.list).await?, LARGEST_LIST, |_, _| {}).await?;
                let list: Value = serde_json::from_slice(&bytes)
                    .map_err(|_| UpdateError::Unreadable("the list is not what we expect".into()))?;
                let listed = list.as_array().into_iter().flatten();
                listed
                    .filter(|release| release["draft"] != true)
                    .filter_map(|release| version_of_tag(release["tag_name"].as_str()?))
                    .max()
                    .ok_or_else(|| UpdateError::Unreadable("there is no release yet".into()))
            }
        }
    }

    async fn newest_on_npm(&self, channel: Channel) -> Result<Version, UpdateError> {
        let answer = self.ask(&self.list).await?;
        if answer.status().as_u16() == 404 {
            return Err(UpdateError::Unreadable("there is no release on npm yet".into()));
        }
        let bytes = self.read(answer, LARGEST_LIST, |_, _| {}).await?;
        let tags: Value = serde_json::from_slice(&bytes)
            .map_err(|_| UpdateError::Unreadable("npm's answer is not what we expect".into()))?;
        let names: &[&str] = if channel == Channel::Latest { &["latest", "next"] } else { &["latest"] };
        let versions = names.iter().filter_map(|name| Version::parse(tags[*name].as_str()?).ok());
        versions.max().ok_or_else(|| UpdateError::Unreadable("npm names no version".into()))
    }

    /// The packed program, checked against the checksum of its release.
    pub(crate) async fn download(
        &self,
        version: &Version,
        target: &str,
        progress: impl Fn(u64, Option<u64>),
    ) -> Result<Vec<u8>, UpdateError> {
        let name = format!("blinkcode-{target}.tar.gz");
        let sums = self.file(version, "SHA256SUMS", LARGEST_LIST, |_, _| {}).await?;
        let sums = String::from_utf8_lossy(&sums);
        let expected = sums
            .lines()
            .filter_map(|line| line.split_once(char::is_whitespace))
            .find(|(_, file)| file.trim_start().trim_start_matches('*') == name)
            .map(|(sum, _)| sum.to_ascii_lowercase())
            .ok_or_else(|| UpdateError::NoSuchVersion(version.to_string()))?;
        let bytes = self.file(version, &name, LARGEST_DOWNLOAD, progress).await?;
        let found: String = Sha256::digest(&bytes).iter().map(|byte| format!("{byte:02x}")).collect();
        if found == expected { Ok(bytes) } else { Err(UpdateError::Checksum) }
    }

    async fn file(
        &self,
        version: &Version,
        name: &str,
        most: u64,
        progress: impl Fn(u64, Option<u64>),
    ) -> Result<Vec<u8>, UpdateError> {
        let mut address = self.page(&format!("download/v{version}/{name}"))?;
        for _ in 0..4 {
            let answer = self.ask(&address).await?;
            match answer.status().as_u16() {
                200 => return self.read(answer, most, progress).await,
                404 => return Err(UpdateError::NoSuchVersion(version.to_string())),
                301 | 302 | 303 | 307 | 308 => {
                    let to = answer.headers().get("location").and_then(|value| value.to_str().ok());
                    let to = to.and_then(|to| address.join(to).ok());
                    address = to.ok_or_else(|| UpdateError::Unreadable("a file leads nowhere".into()))?;
                    if !self.may_come_from(&address) {
                        return Err(UpdateError::WrongHost(address.host_str().unwrap_or_default().into()));
                    }
                }
                status => return Err(UpdateError::Unreadable(format!("the server answered with {status}"))),
            }
        }
        Err(UpdateError::Unreadable("a file leads from one place to the next".into()))
    }

    fn may_come_from(&self, address: &Url) -> bool {
        address.origin() == self.pages.origin()
            || (address.scheme() == "https"
                && address.port().is_none()
                && address.host_str().is_some_and(|host| self.file_hosts.contains(&host)))
    }

    fn page(&self, path: &str) -> Result<Url, UpdateError> {
        self.pages.join(path).map_err(|error| UpdateError::Unreadable(error.to_string()))
    }

    async fn ask(&self, address: &Url) -> Result<Response, UpdateError> {
        let mut again = true;
        loop {
            let request = self.net.client(address.as_str()).await?.get(address.clone());
            let error = match request.header("accept", "application/octet-stream, */*").send().await {
                Ok(answer) => return Ok(answer),
                Err(error) => self.net.explain(address.as_str(), &error),
            };
            if !(std::mem::take(&mut again) && error.may_retry()) {
                return Err(error.into());
            }
        }
    }

    async fn read(
        &self,
        mut answer: Response,
        most: u64,
        progress: impl Fn(u64, Option<u64>),
    ) -> Result<Vec<u8>, UpdateError> {
        let address = answer.url().to_string();
        if !answer.status().is_success() {
            return Err(UpdateError::Unreadable(format!(
                "the server answered with {}",
                answer.status().as_u16()
            )));
        }
        let size = answer.content_length();
        let mut bytes = Vec::new();
        while let Some(piece) = answer.chunk().await.map_err(|error| self.net.explain(&address, &error))? {
            bytes.extend_from_slice(&piece);
            if bytes.len() as u64 > most {
                return Err(UpdateError::Unreadable("a file is far larger than it can be".into()));
            }
            progress(bytes.len() as u64, size);
        }
        Ok(bytes)
    }
}

fn version_of_tag(tag: &str) -> Option<Version> {
    Version::parse(tag.strip_prefix('v')?).ok()
}
