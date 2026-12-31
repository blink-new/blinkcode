//! The small web server the browser comes back to. It answers one address, to this computer only.

use std::{io, net::Ipv4Addr, net::Ipv6Addr, sync::Arc, time::Duration};

use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    task::JoinSet,
    time::timeout,
};

use crate::{
    SignInError,
    sign_in::{Callback, Flow},
};

const LARGEST_REQUEST: usize = 16 * 1024;
const SLOWEST_BROWSER: Duration = Duration::from_secs(5);
const MOST_CONNECTIONS: usize = 64;

/// One free port on both loopback addresses, because browsers disagree on what `localhost` is.
/// A port that somebody else has on either of them is not used: they would get the code.
pub(crate) async fn listen() -> io::Result<(Vec<TcpListener>, u16)> {
    // Zero lets the system choose, each time anew.
    listen_on(std::iter::repeat_n(0, 50)).await
}

async fn listen_on(wanted: impl Iterator<Item = u16>) -> io::Result<(Vec<TcpListener>, u16)> {
    let taken = |error: &io::Error| {
        matches!(error.kind(), io::ErrorKind::AddrInUse | io::ErrorKind::PermissionDenied)
    };
    let mut last = io::Error::from(io::ErrorKind::AddrInUse);
    for port in wanted {
        let four = match TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await {
            Ok(listener) => listener,
            Err(error) if taken(&error) => {
                last = error;
                continue;
            }
            Err(error) => {
                // A machine that speaks only IPv6.
                let six = TcpListener::bind((Ipv6Addr::LOCALHOST, port)).await.map_err(|_| error)?;
                let port = six.local_addr()?.port();
                return Ok((vec![six], port));
            }
        };
        let port = four.local_addr()?.port();
        match TcpListener::bind((Ipv6Addr::LOCALHOST, port)).await {
            Ok(six) => return Ok((vec![four, six], port)),
            Err(error) if taken(&error) => last = error,
            // A machine without IPv6.
            Err(_) => return Ok((vec![four], port)),
        }
    }
    Err(last)
}

pub(crate) async fn serve(listener: TcpListener, port: u16, flow: Arc<Flow>) {
    let mut open = JoinSet::new();
    loop {
        while open.try_join_next().is_some() {}
        if open.len() >= MOST_CONNECTIONS {
            open.join_next().await;
        }
        match listener.accept().await {
            Ok((stream, _)) => {
                let flow = Arc::clone(&flow);
                open.spawn(async move { answer(stream, port, &flow).await });
            }
            // Out of file handles, most likely. Give others a moment to close theirs.
            Err(_) => tokio::time::sleep(Duration::from_millis(50)).await,
        }
    }
}

async fn answer(mut stream: TcpStream, port: u16, flow: &Flow) {
    let Ok(Some(head)) = timeout(SLOWEST_BROWSER, read_head(&mut stream)).await else { return };
    let (page, result) = match route(&head, port) {
        Route::Callback(query) => match flow.take_callback(query).await {
            Callback::Finished(result) => (finished(&result), Some(*result)),
            Callback::AlreadyUsed => {
                (page("200 OK", "You can close this page", "This sign-in attempt has ended"), None)
            }
            Callback::WrongState => {
                (page("403 Forbidden", "Invalid sign-in link", "Return to the terminal and try again"), None)
            }
            Callback::NoCode => {
                (page("400 Bad Request", "Missing sign-in code", "Return to the terminal"), None)
            }
        },
        Route::Refused => (page("403 Forbidden", "Not allowed", "Return to the terminal"), None),
        Route::Nothing => (page("404 Not Found", "Page not found", "Return to the terminal"), None),
    };
    // The page first: reporting ends the sign-in, and with it this server.
    let _ = timeout(SLOWEST_BROWSER, async {
        stream.write_all(page.as_bytes()).await?;
        stream.shutdown().await
    })
    .await;
    if let Some(result) = result {
        flow.report(result).await;
    }
}

async fn read_head(stream: &mut TcpStream) -> Option<String> {
    let mut buffer = Vec::new();
    while !buffer.windows(4).any(|window| window == b"\r\n\r\n") {
        if buffer.len() > LARGEST_REQUEST || stream.read_buf(&mut buffer).await.ok()? == 0 {
            return None;
        }
    }
    String::from_utf8(buffer).ok()
}

#[derive(Debug, PartialEq)]
enum Route<'a> {
    Callback(&'a str),
    Refused,
    Nothing,
}

/// A page elsewhere can point a name of its own at this computer; the Host header gives it away.
fn route(head: &str, port: u16) -> Route<'_> {
    let mut lines = head.split("\r\n");
    let mut first = lines.next().unwrap_or_default().split(' ');
    let (method, target) = (first.next().unwrap_or_default(), first.next().unwrap_or_default());
    let host = lines
        .filter_map(|line| line.split_once(':'))
        .find(|(name, _)| name.eq_ignore_ascii_case("host"))
        .map(|(_, value)| value.trim().to_ascii_lowercase());
    let ours = ["localhost", "127.0.0.1", "[::1]"].map(|name| format!("{name}:{port}"));
    if !host.is_some_and(|host| ours.contains(&host)) {
        return Route::Refused;
    }
    match target.split_once('?') {
        Some(("/callback", query)) if method == "GET" => Route::Callback(query),
        _ => Route::Nothing,
    }
}

fn finished(result: &Result<crate::SignedIn, SignInError>) -> String {
    match result {
        Ok(_) => page("200 OK", "You're signed in", "You can close this page and go back to the terminal."),
        Err(SignInError::Cancelled) => page("200 OK", "Sign-in canceled", "You can close this page."),
        Err(_) => page("200 OK", "Sign-in failed", "Return to the terminal to see the error and try again"),
    }
}

/// Every word on it is ours: nothing from the request is ever repeated.
fn page(status: &str, title: &str, text: &str) -> String {
    let body = format!(
        "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\"><title>{title} · Blink Code</title>\
         <meta name=\"viewport\" content=\"width=device-width\"><meta name=\"color-scheme\" content=\"light dark\">\
         <style>body{{font:16px/1.5 system-ui,sans-serif;display:grid;place-content:center;min-height:90vh;\
         margin:0;padding:16px;text-align:center}}h1{{font-size:22px;margin:0 0 4px}}p{{margin:0;opacity:.7}}</style>\
         <h1>{title}</h1><p>{text}</p>"
    );
    format!(
        "HTTP/1.1 {status}\r\ncontent-type: text/html; charset=utf-8\r\ncontent-length: {}\r\n\
         cache-control: no-store\r\nreferrer-policy: no-referrer\r\nx-frame-options: DENY\r\n\
         content-security-policy: default-src 'none'; style-src 'unsafe-inline'\r\nconnection: close\r\n\r\n{body}",
        body.len()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// MODEL-273
    #[tokio::test]
    async fn a_port_that_somebody_holds_on_either_address_is_not_used() {
        let holders = [("127.0.0.1", "[::1]"), ("[::1]", "127.0.0.1")];
        for (held_on, free_on) in holders {
            let Ok(holder) = TcpListener::bind(format!("{held_on}:0")).await else {
                continue; // This machine has no IPv6.
            };
            let held = holder.local_addr().unwrap().port();
            assert!(TcpListener::bind(format!("{free_on}:{held}")).await.is_ok(), "only one address is held");

            let error = listen_on([held].into_iter()).await.unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::AddrInUse, "{held_on}");
            let (listeners, port) = listen_on([held, held, 0].into_iter()).await.unwrap();
            assert_ne!(port, held);
            for listener in &listeners {
                assert_eq!(listener.local_addr().unwrap().port(), port);
            }
            // Nobody was sent to the holder.
            assert!(timeout(Duration::from_millis(50), holder.accept()).await.is_err());
        }
    }

    /// MODEL-279
    #[test]
    fn only_this_computer_by_its_own_name_reaches_the_callback() {
        let ask = |line: &str, host: &str| {
            let head = format!("{line} HTTP/1.1\r\nHost: {host}\r\n\r\n");
            match route(&head, 9) {
                Route::Callback(query) => format!("callback {query}"),
                Route::Refused => "refused".into(),
                Route::Nothing => "nothing".into(),
            }
        };
        for host in ["localhost:9", "LOCALHOST:9", "127.0.0.1:9", "[::1]:9"] {
            assert_eq!(ask("GET /callback?a=1", host), "callback a=1");
        }
        for host in ["evil.example:9", "localhost", "localhost:10", "localhost:9.evil.example"] {
            assert_eq!(ask("GET /callback?a=1", host), "refused");
        }
        assert_eq!(route("GET /callback?a=1 HTTP/1.1\r\n\r\n", 9), Route::Refused);
        for line in ["POST /callback?a=1", "GET /callback", "GET /favicon.ico", "GET /callback/x?a=1", ""] {
            assert_eq!(ask(line, "localhost:9"), "nothing", "{line}");
        }
    }
}
