use std::{
    collections::VecDeque,
    io::Read as _,
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use flate2::read::GzDecoder;
use serde_json::{Value, json};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::Barrier,
    task::JoinHandle,
};

/// One answer. Build it from the constructors, then bend it with the `with_` methods.
#[derive(Debug, Clone)]
pub struct Reply {
    status: u16,
    headers: Vec<(String, String)>,
    /// Pieces are written, and flushed, one at a time.
    pieces: Vec<Vec<u8>>,
    pause: Duration,
    gate: Option<Arc<Barrier>>,
    cut_off: bool,
    hangs: bool,
    content_type: &'static str,
}

impl Reply {
    fn sse(chunks: Vec<Value>) -> Self {
        let mut pieces: Vec<Vec<u8>> =
            chunks.iter().map(|chunk| format!("data: {chunk}\n\n").into_bytes()).collect();
        pieces.push(b"data: [DONE]\n\n".to_vec());
        Self {
            status: 200,
            headers: Vec::new(),
            pieces,
            pause: Duration::ZERO,
            gate: None,
            cut_off: false,
            hangs: false,
            content_type: "text/event-stream",
        }
    }

    /// A streamed text answer in Chat Completions form, one word at a time.
    pub fn text(text: &str) -> Self {
        let mut chunks: Vec<Value> =
            text.split_inclusive(' ').map(|word| delta(json!({"content": word}))).collect();
        chunks.push(finish("stop"));
        chunks.push(usage(100, 10));
        Self::sse(chunks)
    }

    /// A streamed answer that calls tools: `(id, name, arguments)`. The arguments are sent
    /// in two pieces, because that is what breaks naive readers.
    pub fn tool_calls(calls: &[(&str, &str, Value)]) -> Self {
        let raw: Vec<_> = calls.iter().map(|(id, name, args)| (*id, *name, args.to_string())).collect();
        let borrowed: Vec<_> = raw.iter().map(|(id, name, args)| (*id, *name, args.as_str())).collect();
        Self::raw_tool_calls(&borrowed)
    }

    /// Like [`Reply::tool_calls`], with arguments that need not be valid JSON.
    pub fn raw_tool_calls(calls: &[(&str, &str, &str)]) -> Self {
        let mut chunks = Vec::new();
        for (index, (id, name, args)) in calls.iter().enumerate() {
            let middle = (0..=args.len() / 2).rev().find(|at| args.is_char_boundary(*at)).unwrap_or(0);
            let (first, second) = args.split_at(middle);
            chunks.push(delta(json!({"tool_calls": [{
                "index": index, "id": id, "type": "function",
                "function": {"name": name, "arguments": first}
            }]})));
            chunks.push(delta(json!({"tool_calls": [{
                "index": index, "function": {"arguments": second}
            }]})));
        }
        chunks.push(finish("tool_calls"));
        chunks.push(usage(100, 10));
        Self::sse(chunks)
    }

    /// The exact chunks given, for provider quirks and other API formats.
    pub fn chunks(chunks: Vec<Value>) -> Self {
        Self::sse(chunks)
    }

    /// The exact bytes of a recorded stream.
    pub fn recorded(bytes: impl Into<Vec<u8>>) -> Self {
        Self { pieces: vec![bytes.into()], ..Self::sse(Vec::new()) }
    }

    /// These bytes of a stream, each piece written by itself.
    pub fn raw_pieces(pieces: Vec<String>) -> Self {
        Self { pieces: pieces.into_iter().map(String::into_bytes).collect(), ..Self::sse(Vec::new()) }
    }

    /// A whole JSON body, such as a model list.
    pub fn json(body: Value) -> Self {
        Self::error(200, body)
    }

    pub fn error(status: u16, body: Value) -> Self {
        Self {
            status,
            pieces: vec![body.to_string().into_bytes()],
            content_type: "application/json",
            ..Self::sse(Vec::new())
        }
    }

    pub fn with_header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }

    /// What the server says it has counted, instead of a hundred tokens for whatever it was sent.
    /// `cached` is the part of `input` it had read before.
    pub fn with_usage(mut self, input: u64, cached: u64, output: u64) -> Self {
        // A refusal counts nothing.
        if self.status != 200 {
            return self;
        }
        self.pieces.retain(|piece| !String::from_utf8_lossy(piece).contains("\"prompt_tokens\""));
        let mut chunk = usage(input, output);
        chunk["usage"]["prompt_tokens_details"] = json!({"cached_tokens": cached});
        let end = self.pieces.len().saturating_sub(1);
        self.pieces.insert(end, format!("data: {chunk}\n\n").into_bytes());
        self
    }

    /// The bytes of the words and calls in this answer, for a server that counts them.
    pub fn written(&self) -> usize {
        let chunks = self.pieces.iter().filter_map(|piece| {
            let text = std::str::from_utf8(piece).ok()?.strip_prefix("data: ")?;
            serde_json::from_str::<Value>(text).ok()
        });
        let of = |value: &Value| value.as_str().map_or(0, str::len);
        chunks
            .map(|chunk| {
                let delta = &chunk["choices"][0]["delta"];
                let calls = delta["tool_calls"].as_array().into_iter().flatten();
                let calls: usize = calls.map(|call| of(&call["function"]["arguments"])).sum();
                of(&delta["content"]) + of(&delta["reasoning_content"]) + calls
            })
            .sum()
    }

    /// Why the answer ended, in place of what this form of answer would say.
    pub fn with_finish(mut self, reason: &str) -> Self {
        for piece in &mut self.pieces {
            let text = String::from_utf8_lossy(piece);
            if text.contains("\"finish_reason\":\"") {
                *piece = format!("data: {}\n\n", finish(reason)).into_bytes();
            }
        }
        self
    }

    /// Wait this long before each piece.
    pub fn with_pause(mut self, pause: Duration) -> Self {
        self.pause = pause;
        self
    }

    /// Say nothing until as many wait at this gate as it was made for: other replies, or the test
    /// itself with `gate.wait()`. Proves an order, or that things run side by side, on a machine
    /// of any speed.
    pub fn waits_at(mut self, gate: &Arc<Barrier>) -> Self {
        self.gate = Some(Arc::clone(gate));
        self
    }

    /// Send the stream in pieces of `size` bytes, ignoring event and character boundaries.
    pub fn split_every(mut self, size: usize) -> Self {
        let all = self.pieces.concat();
        self.pieces = all.chunks(size.max(1)).map(<[u8]>::to_vec).collect();
        self
    }

    /// Drop the connection after this many pieces, as a failing network does.
    pub fn cut_after(mut self, pieces: usize) -> Self {
        self.pieces.truncate(pieces);
        self.cut_off = true;
        self
    }

    /// Say nothing more after this many pieces, and keep the line open until the other side
    /// hangs up.
    pub fn hangs_after(mut self, pieces: usize) -> Self {
        self.pieces.truncate(pieces);
        self.hangs = true;
        self
    }
}

fn delta(delta: Value) -> Value {
    json!({"id": "x", "object": "chat.completion.chunk", "choices": [{"index": 0, "delta": delta, "finish_reason": null}]})
}

fn finish(reason: &str) -> Value {
    json!({"id": "x", "object": "chat.completion.chunk", "choices": [{"index": 0, "delta": {}, "finish_reason": reason}]})
}

fn usage(input: u64, output: u64) -> Value {
    json!({"id": "x", "object": "chat.completion.chunk", "choices": [], "usage": {
        "prompt_tokens": input, "completion_tokens": output, "total_tokens": input + output
    }})
}

#[derive(Debug, Clone)]
pub struct RecordedRequest {
    /// When it had arrived whole.
    pub at: Instant,
    pub method: String,
    pub path: String,
    pub headers: Vec<(String, String)>,
    /// `Null` when there was no JSON body.
    pub body: Value,
}

impl RecordedRequest {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(key, _)| key.eq_ignore_ascii_case(name)).map(|(_, value)| value.as_str())
    }
}

#[derive(Default)]
struct State {
    replies: VecDeque<Reply>,
    routes: Vec<(String, Reply)>,
    /// Answers for requests whose last message holds this text.
    texts: Vec<(String, Reply)>,
    conversations: Vec<(String, VecDeque<Reply>)>,
    requests: Vec<RecordedRequest>,
    thinks: Option<Arc<Thinks>>,
}

type Thinks = dyn Fn(&RecordedRequest) -> Reply + Send + Sync;

/// A model server on a free local port. Replies are given out in order; a request with no
/// reply left gets a 500 that says so, so a test never hangs.
pub struct FakeModel {
    address: String,
    state: Arc<Mutex<State>>,
    server: JoinHandle<()>,
}

impl FakeModel {
    pub async fn start(replies: impl IntoIterator<Item = Reply>) -> Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let address = format!("http://{}", listener.local_addr()?);
        let state =
            Arc::new(Mutex::new(State { replies: replies.into_iter().collect(), ..State::default() }));
        let shared = Arc::clone(&state);
        let server = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let shared = Arc::clone(&shared);
                // A client that hangs up early is part of what is tested.
                tokio::spawn(async move { serve(stream, &shared).await.ok() });
            }
        });
        Ok(Self { address, state, server })
    }

    /// A server that looks at each request and answers it, for conversations too long to write
    /// down. It keeps no requests, because all of them together can be gigabytes. Routes count
    /// first.
    pub async fn start_with(
        answer: impl Fn(&RecordedRequest) -> Reply + Send + Sync + 'static,
    ) -> Result<Self> {
        let server = Self::start([]).await?;
        lock(&server.state).thinks = Some(Arc::new(answer));
        Ok(server)
    }

    pub fn url(&self) -> &str {
        &self.address
    }

    pub fn push(&self, reply: Reply) {
        lock(&self.state).replies.push_back(reply);
    }

    /// Always answer this path the same way, without using up the scripted replies. The last
    /// answer given for a path counts.
    pub fn route(&self, path: &str, reply: Reply) {
        let routes = &mut lock(&self.state).routes;
        routes.retain(|(known, _)| known != path);
        routes.push((path.into(), reply));
    }

    /// Always answer like this when the last message holds `text`, for conversations that go on
    /// side by side.
    pub fn answer_to(&self, text: &str, reply: Reply) {
        lock(&self.state).texts.push((text.into(), reply));
    }

    /// Answers a conversation that holds `text` anywhere with these replies, one after the other,
    /// for agents that take several steps side by side.
    pub fn answer_conversation(&self, text: &str, replies: impl IntoIterator<Item = Reply>) {
        // As it stands in the body of a request, without the quotes around it.
        let quoted = Value::from(text).to_string();
        let text = quoted[1..quoted.len() - 1].to_owned();
        lock(&self.state).conversations.push((text, replies.into_iter().collect()));
    }

    pub fn requests(&self) -> Vec<RecordedRequest> {
        lock(&self.state).requests.clone()
    }

    pub fn replies_left(&self) -> usize {
        lock(&self.state).replies.len()
    }
}

impl Drop for FakeModel {
    fn drop(&mut self) {
        self.server.abort();
    }
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

async fn serve(mut stream: TcpStream, state: &Mutex<State>) -> Result<()> {
    let request = read_request(&mut stream).await?;
    let path = request.path.split('?').next().unwrap_or_default().to_owned();
    let (routed, thinks) = {
        let state = lock(state);
        let routed = state.routes.iter().find(|(route, _)| *route == path).map(|(_, reply)| reply.clone());
        (routed, state.thinks.clone())
    };
    let reply = if let Some(thinks) = thinks {
        routed.unwrap_or_else(|| thinks(&request))
    } else {
        let mut state = lock(state);
        let last = request.body["messages"].as_array().and_then(|all| all.last()).map(Value::to_string);
        let to_text = last.and_then(|last| {
            state.texts.iter().find(|(text, _)| last.contains(text.as_str())).map(|(_, reply)| reply.clone())
        });
        let all = request.body["messages"].to_string();
        let own = state.conversations.iter_mut().find(|(text, _)| all.contains(text.as_str()));
        let own = own.and_then(|(_, replies)| replies.pop_front());
        state.requests.push(request);
        routed.or(own).or(to_text).or_else(|| state.replies.pop_front()).unwrap_or_else(|| {
            Reply::error(500, json!({"error": {"message": "the fake model has no reply left"}}))
        })
    };
    if let Some(gate) = &reply.gate {
        gate.wait().await;
    }
    let mut head = format!(
        "HTTP/1.1 {} X\r\ncontent-type: {}\r\nconnection: close\r\n",
        reply.status, reply.content_type
    );
    for (name, value) in &reply.headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    // Chunked, so that a dropped connection is an error and not a quiet end.
    head.push_str("transfer-encoding: chunked\r\n\r\n");
    stream.write_all(head.as_bytes()).await?;
    for piece in reply.pieces.iter().filter(|piece| !piece.is_empty()) {
        if !reply.pause.is_zero() {
            tokio::time::sleep(reply.pause).await;
        }
        stream.write_all(format!("{:x}\r\n", piece.len()).as_bytes()).await?;
        stream.write_all(piece).await?;
        stream.write_all(b"\r\n").await?;
        stream.flush().await?;
    }
    if reply.hangs {
        while stream.read(&mut [0; 1_024]).await? > 0 {}
    }
    if !reply.cut_off {
        stream.write_all(b"0\r\n\r\n").await?;
    }
    stream.shutdown().await?;
    Ok(())
}

async fn read_request(stream: &mut TcpStream) -> Result<RecordedRequest> {
    let mut buffer = Vec::new();
    let head_end = loop {
        if let Some(at) = buffer.windows(4).position(|window| window == b"\r\n\r\n") {
            break at;
        }
        if stream.read_buf(&mut buffer).await? == 0 {
            bail!("the client hung up before it finished its request");
        }
    };
    let head = String::from_utf8_lossy(&buffer[..head_end]).into_owned();
    let mut lines = head.split("\r\n");
    let mut first = lines.next().context("empty request")?.split(' ');
    let method = first.next().unwrap_or_default().to_owned();
    let path = first.next().unwrap_or_default().to_owned();
    let headers: Vec<(String, String)> = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.trim().to_owned(), value.trim().to_owned()))
        .collect();
    let length = headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, value)| value.parse::<usize>().ok())
        .unwrap_or(0);
    let mut body = buffer.split_off(head_end + 4);
    while body.len() < length {
        if stream.read_buf(&mut body).await? == 0 {
            bail!("the client hung up in the middle of its body");
        }
    }
    let at = Instant::now();
    if headers.iter().any(|(name, how)| name.eq_ignore_ascii_case("content-encoding") && how == "gzip") {
        let mut whole = Vec::new();
        GzDecoder::new(&body[..]).read_to_end(&mut whole)?;
        body = whole;
    }
    Ok(RecordedRequest {
        at,
        method,
        path,
        headers,
        body: serde_json::from_slice(&body).unwrap_or(Value::Null),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn ask(url: &str, body: &str) -> String {
        let mut stream = TcpStream::connect(url.trim_start_matches("http://")).await.unwrap();
        let request =
            format!("POST /v1/chat HTTP/1.1\r\nX-Test: yes\r\nContent-Length: {}\r\n\r\n{body}", body.len());
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).await.unwrap();
        answer
    }

    #[tokio::test]
    async fn answers_in_order_and_records_what_it_was_asked() {
        let model = FakeModel::start([Reply::text("hello there")]).await.unwrap();
        let first = ask(model.url(), r#"{"model":"m"}"#).await;
        assert!(first.contains(r#""content":"hello ""#) && first.contains("[DONE]"));
        let second = ask(model.url(), "{}").await;
        assert!(second.starts_with("HTTP/1.1 500") && second.contains("no reply left"));
        let requests = model.requests();
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[0].path, "/v1/chat");
        assert_eq!(requests[0].header("x-test"), Some("yes"));
        assert_eq!(requests[0].body["model"], "m");
    }

    #[tokio::test]
    async fn a_cut_stream_has_no_proper_end() {
        let model = FakeModel::start([Reply::text("a b c d").cut_after(2)]).await.unwrap();
        let answer = ask(model.url(), "{}").await;
        assert!(!answer.contains("[DONE]") && !answer.ends_with("0\r\n\r\n"));
    }
}
