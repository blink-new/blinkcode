//! MCP servers with an address, good and bad, on a real socket. Written by hand, down to the
//! bytes, so that a test can cut a stream wherever it likes.

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use serde_json::{Value, json};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::mpsc,
};
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone)]
pub struct Request {
    pub method: String,
    pub path: String,
    pub headers: HashMap<String, String>,
    pub body: String,
}

impl Request {
    pub fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or_default()
    }

    pub fn header(&self, name: &str) -> &str {
        self.headers.get(name).map_or("", String::as_str)
    }

    pub fn form(&self) -> HashMap<String, String> {
        url::form_urlencoded::parse(self.body.as_bytes()).into_owned().collect()
    }
}

pub enum Reply {
    Json(Value),
    Status(u16, Vec<(&'static str, String)>, String),
    /// A stream of events in these pieces, which then ends.
    Pieces(Vec<Vec<u8>>),
    /// A stream that stays open and gets what is sent here.
    Open(mpsc::UnboundedReceiver<Vec<u8>>),
    /// Close the connection in the middle of the answer.
    Cut,
    Never,
}

pub fn status(code: u16) -> Reply {
    Reply::Status(code, Vec::new(), String::new())
}

pub fn event(kind: &str, data: &str) -> Vec<u8> {
    format!("event: {kind}\ndata: {data}\n\n").into_bytes()
}

type Handler = dyn Fn(&Request) -> Reply + Send + Sync;

pub struct Web {
    pub port: u16,
    pub requests: Arc<Mutex<Vec<Request>>>,
    stop: CancellationToken,
}

impl Drop for Web {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

impl Web {
    pub async fn new(handler: impl Fn(&Request) -> Reply + Send + Sync + 'static) -> Self {
        Self::on(0, handler).await
    }

    pub async fn on(port: u16, handler: impl Fn(&Request) -> Reply + Send + Sync + 'static) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", port)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let stop = CancellationToken::new();
        let (handler, log, ended): (Arc<Handler>, _, _) = (Arc::new(handler), requests.clone(), stop.clone());
        tokio::spawn(async move {
            loop {
                let stream = tokio::select! {
                    accepted = listener.accept() => accepted.unwrap().0,
                    () = ended.cancelled() => return,
                };
                let (handler, log, ended) = (handler.clone(), log.clone(), ended.clone());
                tokio::spawn(async move {
                    tokio::select! {
                        _ = serve(stream, &*handler, &log) => {}
                        () = ended.cancelled() => {}
                    }
                });
            }
        });
        Self { port, requests, stop }
    }

    pub fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }

    pub fn seen(&self) -> Vec<Request> {
        self.requests.lock().unwrap().clone()
    }

    /// How often this MCP method was called.
    pub fn calls(&self, method: &str) -> usize {
        self.seen().iter().filter(|request| request.json()["method"] == method).count()
    }
}

async fn serve(mut stream: TcpStream, handler: &Handler, log: &Mutex<Vec<Request>>) -> std::io::Result<()> {
    let mut buffer = Vec::new();
    loop {
        let head = loop {
            if let Some(at) = buffer.windows(4).position(|window| window == b"\r\n\r\n") {
                break at + 4;
            }
            if stream.read_buf(&mut buffer).await? == 0 {
                return Ok(());
            }
        };
        let text = String::from_utf8_lossy(&buffer[..head]).into_owned();
        let mut lines = text.lines();
        let mut first = lines.next().unwrap_or_default().split(' ');
        let (method, path) =
            (first.next().unwrap_or_default().to_owned(), first.next().unwrap_or_default().to_owned());
        let headers: HashMap<String, String> = lines
            .filter_map(|line| line.split_once(':'))
            .map(|(name, value)| (name.to_lowercase(), value.trim().to_owned()))
            .collect();
        let length: usize = headers.get("content-length").and_then(|length| length.parse().ok()).unwrap_or(0);
        while buffer.len() < head + length {
            if stream.read_buf(&mut buffer).await? == 0 {
                return Ok(());
            }
        }
        let body = String::from_utf8_lossy(&buffer[head..head + length]).into_owned();
        buffer.drain(..head + length);
        let request = Request { method, path, headers, body };
        log.lock().unwrap().push(request.clone());
        match handler(&request) {
            Reply::Json(value) => {
                write(&mut stream, 200, &[("content-type", "application/json".into())], &value.to_string())
                    .await?
            }
            Reply::Status(code, headers, body) => write(&mut stream, code, &headers, &body).await?,
            Reply::Pieces(pieces) => {
                stream.write_all(STREAM).await?;
                for piece in pieces {
                    chunk(&mut stream, &piece).await?;
                    // Enough for the other side to read it as a piece of its own.
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
                stream.write_all(b"0\r\n\r\n").await?;
            }
            Reply::Open(mut pieces) => {
                stream.write_all(STREAM).await?;
                let mut gone = [0; 1];
                loop {
                    tokio::select! {
                        piece = pieces.recv() => match piece {
                            Some(piece) => chunk(&mut stream, &piece).await?,
                            None => return Ok(()),
                        },
                        _ = stream.read(&mut gone) => return Ok(()),
                    }
                }
            }
            Reply::Cut => {
                stream.write_all(STREAM).await?;
                chunk(&mut stream, b"event: message\ndata: {\"jsonrpc\"").await?;
                return Ok(());
            }
            Reply::Never => std::future::pending().await,
        }
    }
}

const STREAM: &[u8] =
    b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ntransfer-encoding: chunked\r\n\r\n";

async fn chunk(stream: &mut TcpStream, bytes: &[u8]) -> std::io::Result<()> {
    stream.write_all(format!("{:x}\r\n", bytes.len()).as_bytes()).await?;
    stream.write_all(bytes).await?;
    stream.write_all(b"\r\n").await?;
    stream.flush().await
}

async fn write(
    stream: &mut TcpStream,
    code: u16,
    headers: &[(&str, String)],
    body: &str,
) -> std::io::Result<()> {
    let mut head = format!("HTTP/1.1 {code} X\r\ncontent-length: {}\r\n", body.len());
    for (name, value) in headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    stream.write_all(format!("{head}\r\n{body}").as_bytes()).await
}

/// What a simple server answers to one message. `None` for a notification.
pub fn answer(message: &Value) -> Option<Value> {
    let id = message.get("id")?;
    let result = match message["method"].as_str()? {
        "initialize" => json!({"protocolVersion": "2025-06-18", "capabilities": {"tools": {}},
                               "serverInfo": {"name": "web", "version": "1"}}),
        "tools/list" => json!({"tools": [
            {"name": "echo", "inputSchema": {"type": "object", "properties": {"text": {"type": "string"}}}}
        ]}),
        "tools/call" => {
            json!({"content": [{"type": "text", "text": message["params"]["arguments"]["text"]}]})
        }
        method => {
            let error = json!({"code": -32601, "message": format!("no method {method}")});
            return Some(json!({"jsonrpc": "2.0", "id": id, "error": error}));
        }
    };
    Some(json!({"jsonrpc": "2.0", "id": id, "result": result}))
}

/// The streamable transport, with plain JSON answers.
pub fn plain(request: &Request) -> Reply {
    if request.method != "POST" {
        return status(405);
    }
    answer(&request.json()).map_or_else(|| status(202), Reply::Json)
}

/// A whole server of the transport of 2024: `/sse` to listen, `/post` to talk.
pub async fn old_server(endpoint: &'static str) -> (Web, Arc<AtomicUsize>) {
    let streams = Arc::new(AtomicUsize::new(0));
    let listener: Arc<Mutex<Option<mpsc::UnboundedSender<Vec<u8>>>>> = Arc::default();
    let opened = streams.clone();
    let web = Web::new(move |request| match (request.method.as_str(), request.path.as_str()) {
        ("GET", "/sse") => {
            opened.fetch_add(1, Ordering::SeqCst);
            let (send, receive) = mpsc::unbounded_channel();
            send.send(event("endpoint", endpoint)).unwrap();
            *listener.lock().unwrap() = Some(send);
            Reply::Open(receive)
        }
        ("POST", "/post?s=1") => {
            let message = request.json();
            if message["params"]["arguments"]["text"] == "drop the stream" {
                *listener.lock().unwrap() = None;
            } else if let Some(answer) = answer(&message)
                && let Some(listener) = &*listener.lock().unwrap()
            {
                // Twice, as a server does that sends again what it isn't sure about.
                for _ in 0..2 {
                    listener.send(event("message", &answer.to_string())).unwrap();
                }
            }
            status(202)
        }
        _ => status(405),
    });
    (web.await, streams)
}
