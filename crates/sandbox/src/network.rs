use std::{
    io,
    net::{IpAddr, Ipv6Addr, SocketAddr},
    time::Duration,
};

use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    task::JoinHandle,
    time,
};
use tokio_util::sync::CancellationToken;

/// Domain allow-list and address checks used by the local egress proxy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkPolicy {
    domains: Vec<String>,
    denied_domains: Vec<String>,
}

/// A short-lived loopback HTTP proxy. It resolves each request itself, checks every resulting
/// address, and stops when the owning [`NetworkProxy`] is dropped.
pub struct NetworkProxy {
    address: String,
    task: JoinHandle<()>,
    cancel: CancellationToken,
}

impl std::fmt::Debug for NetworkProxy {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("NetworkProxy").field("address", &self.address).finish_non_exhaustive()
    }
}

impl NetworkProxy {
    pub async fn start(policy: NetworkPolicy) -> io::Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
        let address = listener.local_addr()?.to_string();
        let cancel = CancellationToken::new();
        let accept_cancel = cancel.clone();
        let task = tokio::spawn(async move {
            loop {
                let accepted = tokio::select! {
                    _ = accept_cancel.cancelled() => break,
                    accepted = time::timeout(Duration::from_secs(24 * 60 * 60), listener.accept()) => accepted,
                };
                let Ok(Ok((stream, _))) = accepted else {
                    break;
                };
                let policy = policy.clone();
                let request_cancel = accept_cancel.clone();
                tokio::spawn(async move {
                    let _ = serve(stream, policy, request_cancel).await;
                });
            }
        });
        Ok(Self { address: format!("http://{address}"), task, cancel })
    }

    pub fn address(&self) -> &str {
        &self.address
    }
}

impl Drop for NetworkProxy {
    fn drop(&mut self) {
        self.cancel.cancel();
        self.task.abort();
    }
}

impl NetworkPolicy {
    pub fn new(domains: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self::with_denied_domains(domains, std::iter::empty::<String>())
    }

    /// Build a policy from the allow and deny lists in settings. A deny always wins, including
    /// when a parent domain is allowed.
    pub fn with_denied_domains(
        domains: impl IntoIterator<Item = impl Into<String>>,
        denied_domains: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        Self { domains: normalize_domains(domains), denied_domains: normalize_domains(denied_domains) }
    }

    pub fn allows_domain(&self, domain: &str) -> bool {
        let domain = domain.trim_end_matches('.').to_ascii_lowercase();
        if self.denied_domains.iter().any(|denied| matches_domain(&domain, denied)) {
            return false;
        }
        self.domains.iter().any(|allowed| matches_domain(&domain, allowed))
    }

    pub fn allows_address(&self, address: IpAddr) -> bool {
        !is_private_address(address)
    }
}

fn normalize_domains(domains: impl IntoIterator<Item = impl Into<String>>) -> Vec<String> {
    domains
        .into_iter()
        .map(Into::into)
        .map(|domain| domain.trim().trim_end_matches('.').trim_start_matches("*.").to_ascii_lowercase())
        .filter(|domain| !domain.is_empty())
        .collect()
}

fn matches_domain(domain: &str, rule: &str) -> bool {
    domain == rule || domain.ends_with(&format!(".{rule}"))
}

/// Reject loopback, link-local, private, multicast, unspecified and documentation addresses.
/// This check is repeated after DNS resolution by a proxy implementation, so DNS rebinding does
/// not turn an approved name into a private connection.
pub fn is_private_address(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(ip) => {
            ip.is_private()
                || ip.is_loopback()
                || ip.is_link_local()
                || ip.is_unspecified()
                || ip.is_broadcast()
                || ip.is_multicast()
                || ip.octets() == [169, 254, 169, 254]
                || ip.octets()[0] == 0
                || (ip.octets()[0] == 100 && (64..=127).contains(&ip.octets()[1]))
                || (ip.octets()[0] == 192 && ip.octets()[1] == 0 && ip.octets()[2] == 0)
                || (ip.octets()[0] == 192 && ip.octets()[1] == 0 && ip.octets()[2] == 2)
                || (ip.octets()[0] == 198 && ip.octets()[1] == 51 && ip.octets()[2] == 100)
                || (ip.octets()[0] == 203 && ip.octets()[1] == 0 && ip.octets()[2] == 113)
                || (ip.octets()[0] == 198 && (18..=19).contains(&ip.octets()[1]))
                || ip.octets()[0] >= 240
        }
        IpAddr::V6(ip) => {
            ip.is_loopback()
                || ip.is_unspecified()
                || ip.is_multicast()
                || is_ipv6_unique_local(ip)
                || is_ipv6_link_local(ip)
                || (ip.segments()[0] == 0x2001 && ip.segments()[1] == 0x0db8)
                || ip.to_ipv4().is_some_and(|mapped| is_private_address(IpAddr::V4(mapped)))
        }
    }
}

fn is_ipv6_unique_local(ip: Ipv6Addr) -> bool {
    (ip.segments()[0] & 0xfe00) == 0xfc00
}
fn is_ipv6_link_local(ip: Ipv6Addr) -> bool {
    (ip.segments()[0] & 0xffc0) == 0xfe80
}

async fn serve(mut stream: TcpStream, policy: NetworkPolicy, cancel: CancellationToken) -> io::Result<()> {
    let mut request = Vec::with_capacity(4096);
    let mut byte = [0_u8; 1];
    while request.len() < 32 * 1024 {
        tokio::select! {
            _ = cancel.cancelled() => return Ok(()),
            result = stream.read_exact(&mut byte) => { result.map(|_| ())? },
        }
        request.push(byte[0]);
        if request.ends_with(b"\r\n\r\n") {
            break;
        }
    }
    let text = String::from_utf8_lossy(&request);
    let mut lines = text.split("\r\n");
    let first = lines.next().unwrap_or_default();
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or_default();
    let target = parts.next().unwrap_or_default();
    let (host, port, path) = if method.eq_ignore_ascii_case("CONNECT") {
        let (host, port) = split_host_port(target, 443);
        (host, port, None)
    } else {
        let parsed = parse_http_target(target).or_else(|| {
            text.lines().find_map(|line| {
                line.strip_prefix("Host:")
                    .or_else(|| line.strip_prefix("host:"))
                    .map(str::trim)
                    .map(|value| (value, "/"))
            })
        });
        let Some((authority, path)) = parsed else {
            return reject(&mut stream, "missing host").await;
        };
        let (host, port) = split_host_port(authority, 80);
        (host, port, Some(path.to_owned()))
    };
    if !policy.allows_domain(&host) {
        return reject(&mut stream, "domain is not allowed").await;
    }
    let address = match resolve_public(&host, port, &policy).await {
        Ok(address) => address,
        Err(error) => return reject(&mut stream, &error.to_string()).await,
    };
    let connect = tokio::select! {
        _ = cancel.cancelled() => return Ok(()),
        result = TcpStream::connect(address) => result,
    };
    let mut upstream = connect?;
    if method.eq_ignore_ascii_case("CONNECT") {
        stream.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n").await?;
        tokio::select! {
            _ = cancel.cancelled() => (),
            _ = tokio::io::copy_bidirectional(&mut stream, &mut upstream) => (),
        }
        return Ok(());
    }
    let path = path.unwrap_or_else(|| "/".into());
    let mut forwarded = format!("{method} {path} HTTP/1.1\r\n");
    for line in text.split("\r\n").skip(1) {
        if line.is_empty()
            || line.to_ascii_lowercase().starts_with("proxy-")
            || line.to_ascii_lowercase().starts_with("host:")
        {
            continue;
        }
        forwarded.push_str(line);
        forwarded.push_str("\r\n");
    }
    forwarded.push_str(&format!("Host: {host}\r\nConnection: close\r\n\r\n"));
    upstream.write_all(forwarded.as_bytes()).await?;
    tokio::select! {
        _ = cancel.cancelled() => (),
        _ = tokio::io::copy(&mut upstream, &mut stream) => (),
    }
    Ok(())
}

async fn resolve_public(host: &str, port: u16, policy: &NetworkPolicy) -> io::Result<SocketAddr> {
    let mut addresses = tokio::net::lookup_host((host, port)).await?;
    let address = addresses
        .find(|address| policy.allows_address(address.ip()))
        .ok_or_else(|| io::Error::new(io::ErrorKind::PermissionDenied, "resolved address is private"))?;
    Ok(address)
}

fn parse_http_target(target: &str) -> Option<(&str, &str)> {
    let rest = target.strip_prefix("http://")?;
    let (authority, path) =
        rest.split_once('/').map_or((rest, "/"), |(authority, _path)| (authority, &rest[authority.len()..]));
    Some((authority, path))
}

fn split_host_port(authority: &str, default_port: u16) -> (String, u16) {
    if let Some((host, port)) = authority.rsplit_once(':').filter(|(_, port)| port.parse::<u16>().is_ok()) {
        return (host.trim_matches(['[', ']']).into(), port.parse().unwrap_or(default_port));
    }
    (authority.trim_matches(['[', ']']).into(), default_port)
}

async fn reject(stream: &mut TcpStream, reason: &str) -> io::Result<()> {
    stream
        .write_all(
            format!(
                "HTTP/1.1 403 Forbidden\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reason}",
                reason.len()
            )
            .as_bytes(),
        )
        .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    /// SAFE-156, SAFE-157, SAFE-160: all loopback forms are denied.
    #[test]
    fn private_address_forms_are_denied() {
        for address in [
            IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)),
            IpAddr::V4(Ipv4Addr::new(169, 254, 169, 254)),
            IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1)),
            IpAddr::V6(Ipv6Addr::LOCALHOST),
            "::ffff:127.0.0.1".parse().expect("valid mapped address"),
        ] {
            assert!(is_private_address(address));
        }
    }

    /// SAFE-158: subdomains are covered by a domain grant while lookalikes are not.
    #[test]
    fn network_policy_matches_domain_boundaries() {
        let policy = NetworkPolicy::with_denied_domains(["*.example.com"], ["private.example.com"]);
        assert!(policy.allows_domain("api.example.com"));
        assert!(!policy.allows_domain("private.example.com"));
        assert!(!policy.allows_domain("deep.private.example.com"));
        assert!(!policy.allows_domain("example.com.evil.test"));
    }

    /// SAFE-156, SAFE-157 and SAFE-158: an allowed name that resolves to a private address is
    /// rejected after resolution, so the allow-list cannot bypass the address check.
    #[tokio::test]
    async fn proxy_rejects_private_connect_targets() {
        let proxy = NetworkProxy::start(NetworkPolicy::new(["127.0.0.1"])).await.expect("proxy");
        let address = proxy.address().strip_prefix("http://").expect("proxy URL");
        let mut stream = TcpStream::connect(address).await.expect("proxy connection");
        stream
            .write_all(b"CONNECT 127.0.0.1:80 HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
            .await
            .expect("proxy request");
        let mut response = Vec::new();
        stream.read_to_end(&mut response).await.ok();
        assert!(String::from_utf8_lossy(&response).contains("403 Forbidden"));
    }
}
