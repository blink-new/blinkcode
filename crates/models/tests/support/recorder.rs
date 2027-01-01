//! Records one small conversation in each of the three forms: a picture, a thought, a call and
//! an answer. The real client asks through a listener on this machine, which keeps the bytes.

use std::{
    path::Path,
    sync::{Arc, Mutex, PoisonError},
};

use blinkcode_api::ModelClient;
use blinkcode_models::{Client, ClientOptions, Endpoint, Format, decode, decode_pieces};
use blinkcode_net::{Net, Settings};
use blinkcode_protocol::{
    Effort, FinishReason, Message, ModelRequest, Part, Role, Secret, ToolResult, ToolSpec,
};
use futures_util::StreamExt;
use serde_json::{Value, json};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};

use super::{Answer, scrub::Scrubber};

/// Two turns for each form, and not one call more.
const MOST_CALLS: usize = 6;
pub const FORMS: [(&str, Format, &str); 3] = [
    ("chat", Format::Chat, "deepseek/deepseek-v4.1-flash-1214"),
    ("responses", Format::Responses, "openai/gpt-6-luna"),
    ("messages", Format::Messages, "anthropic/claude-haiku-5.5"),
];
/// 64 by 64 points, all of them red.
const PICTURE: &str = "iVBORw0KGgoAAAANSUhEUgAAAEAAAABACAIAAAAlC+aJAAAAT0lEQVR42u3PQQkAAAgEsItw/VMZyQi+hcEKLNO+FgEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQGBywJmTwDiulNVfwAAAABJRU5ErkJggg==";
const TASK: &str = "Read note.txt with the tool. When you have its text, answer in one short sentence with \
     the colour of the picture and the word in the file.";
pub const NOTE: &str = "The word is heron.";

#[derive(Default)]
struct Kept {
    calls: usize,
    answer: Vec<u8>,
}

/// Writes `chat-1.sse` to `messages-2.sse` into `folder`, each only after it was cleaned.
/// `gateway` has to speak all three forms under one address.
pub async fn record(gateway: &Endpoint, key: &str, folder: &Path, say: &dyn Fn(&str)) -> Result<(), String> {
    let kept = Arc::new(Mutex::new(Kept::default()));
    let (scheme, rest) = gateway.base_url.split_once("://").ok_or("the gateway has no address")?;
    let host = rest.find('/').ok_or("the address of the gateway has no path")?;
    let (origin, path) = gateway.base_url.split_at(scheme.len() + "://".len() + host);
    let here = listen(origin.to_owned(), Arc::clone(&kept)).await?;
    for (name, format, model) in FORMS {
        let mut endpoint = gateway.clone().with_key(Secret::new(key));
        endpoint.base_url = format!("{here}{path}");
        endpoint.formats = vec![format];
        let client = Client::new(endpoint, Net::new(Settings::default()), ClientOptions::default());
        let picture = Part::Image { media_type: "image/png".into(), data: PICTURE.into() };
        let question = Message { role: Role::User, parts: vec![Part::Text { text: TASK.into() }, picture] };
        let mut messages = vec![question];
        let mut scrubber = Scrubber::default();
        for turn in 1..=2 {
            let mut stream = client.stream(request(model, &messages)).await.map_err(|e| e.to_string())?;
            let mut answer = Answer::default();
            while let Some(event) = stream.next().await {
                answer.push(&event.map_err(|error| error.to_string())?);
            }
            let bytes = std::mem::take(&mut lock(&kept).answer);
            let clean = scrubber.clean(&bytes, key).map_err(|why| format!("{name}, turn {turn}: {why}"))?;
            std::fs::create_dir_all(folder).map_err(|error| error.to_string())?;
            let file = folder.join(format!("{name}-{turn}.sse"));
            std::fs::write(&file, clean).map_err(|error| error.to_string())?;
            let cost = answer.cost().map_or("no price".into(), |cost| format!("${:.4}", cost.usd));
            let message = answer.into_message();
            let calls: Vec<String> = message.tool_calls().map(|call| call.id.clone()).collect();
            say(&format!(
                "{name} {turn}: {model}, {} calls of tools, {cost}, {}",
                calls.len(),
                file.display()
            ));
            if (turn == 1) == calls.is_empty() {
                return Err(format!("{name}: turn {turn} went another way than planned, look at the file"));
            }
            messages.push(message);
            messages.extend(calls.iter().map(|id| Message {
                role: Role::Tool,
                parts: vec![Part::ToolResult(ToolResult::ok(id, NOTE))],
            }));
        }
    }
    Ok(())
}

/// F-0384: what every form has to give from its two files, whole and cut into single bytes: a call, an answer
/// that saw the picture and the file, and a thought before one of them. A model decides itself when it thinks.
pub fn check(folder: &Path) -> Result<(), String> {
    for (name, format, model) in FORMS {
        let mut has_thought = false;
        for turn in 1..=2 {
            let file = folder.join(format!("{name}-{turn}.sse"));
            let bytes = std::fs::read(&file).map_err(|error| format!("{}: {error}", file.display()))?;
            let wrong = |what: &str| Err(format!("{name}-{turn}: {what}"));
            let events = decode(format, model, None, &bytes);
            if format!("{events:?}") != format!("{:?}", decode_pieces(format, model, None, bytes.chunks(1))) {
                return wrong("cut into bytes it gives other events");
            }
            let mut answer = Answer::default();
            for event in events {
                answer.push(&event.map_err(|error| format!("{name}-{turn}: {error}"))?);
            }
            let reason = answer.finish_reason();
            let message = answer.into_message();
            let calls: Vec<_> = message.tool_calls().collect();
            has_thought |= message.parts.iter().any(|part| matches!(part, Part::Reasoning { .. }));
            if turn == 1 {
                let wanted = json!({"file_path": "note.txt"});
                let is_right =
                    |arguments: &str| serde_json::from_str::<Value>(arguments).ok() == Some(wanted);
                match calls.as_slice() {
                    [call] if call.name == "Read" && is_right(&call.arguments) => {}
                    _ => return wrong("it isn't the one call that was planned"),
                }
                if reason != Some(FinishReason::ToolCalls) {
                    return wrong("it doesn't end with a call");
                }
            } else {
                let text = message.plain_text().to_lowercase();
                if !calls.is_empty() || reason != Some(FinishReason::Stop) {
                    return wrong("it doesn't end with an answer");
                }
                if !text.contains("red") || !text.contains("heron") {
                    return wrong("the answer didn't see the picture and the file");
                }
            }
        }
        if !has_thought {
            return Err(format!("{name}: it holds no thought"));
        }
    }
    Ok(())
}

fn request(model: &str, messages: &[Message]) -> ModelRequest {
    ModelRequest {
        model: model.to_owned(),
        conversation: None,
        system: "You work with files.".into(),
        messages: messages.iter().cloned().map(Arc::new).collect(),
        tools: vec![ToolSpec {
            name: "Read".into(),
            description: "Reads one text file.".into(),
            input_schema: json!({"type": "object", "properties": {"file_path": {"type": "string"}},
                "required": ["file_path"], "additionalProperties": false}),
        }],
        // The files of Messages that are kept come from a round at low: at medium Claude Haiku didn't think.
        effort: Some(Effort::Medium),
        temperature: None,
        max_output_tokens: Some(2_000),
        output_schema: None,
    }
}

fn lock(kept: &Mutex<Kept>) -> std::sync::MutexGuard<'_, Kept> {
    kept.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Passes requests on to `origin` and keeps the last good answer, in memory only.
async fn listen(origin: String, kept: Arc<Mutex<Kept>>) -> Result<String, String> {
    let listener = TcpListener::bind("127.0.0.1:0").await.map_err(|error| error.to_string())?;
    let address = listener.local_addr().map_err(|error| error.to_string())?;
    tokio::spawn(async move {
        let net = Net::new(Settings::from_env());
        while let Ok((stream, _)) = listener.accept().await {
            // Whoever asked sees a connection that broke, and says so.
            pass_on(stream, &origin, &net, &kept).await.ok();
        }
    });
    Ok(format!("http://{address}"))
}

async fn pass_on(
    mut stream: TcpStream,
    origin: &str,
    net: &Net,
    kept: &Mutex<Kept>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let mut bytes = Vec::new();
    let end = loop {
        if let Some(at) = bytes.windows(4).position(|window| window == b"\r\n\r\n") {
            break at;
        }
        if stream.read_buf(&mut bytes).await? == 0 {
            return Ok(());
        }
    };
    let head = String::from_utf8(bytes[..end].to_vec())?;
    let mut body = bytes.split_off(end + 4);
    let mut lines = head.split("\r\n");
    let path = lines.next().and_then(|line| line.split(' ').nth(1)).unwrap_or_default().to_owned();
    let headers: Vec<(&str, &str)> = lines.filter_map(|line| line.split_once(": ")).collect();
    let length = headers.iter().find(|(name, _)| *name == "content-length").map_or("0", |(_, value)| value);
    while body.len() < length.parse::<usize>()? {
        if stream.read_buf(&mut body).await? == 0 {
            return Ok(());
        }
    }
    let is_allowed = {
        let mut kept = lock(kept);
        kept.calls += 1;
        kept.calls <= MOST_CALLS
    };
    let (status, kind, answer) = if is_allowed {
        let url = format!("{origin}{path}");
        let mut request = net.client(&url).await?.post(&url).body(body);
        for (name, value) in headers {
            if !["host", "content-length", "connection"].contains(&name) {
                request = request.header(name, value);
            }
        }
        let response = request.send().await?;
        let kind = response.headers().get("content-type").and_then(|kind| kind.to_str().ok());
        let (status, kind) = (response.status().as_u16(), kind.unwrap_or("text/plain").to_owned());
        (status, kind, response.bytes().await?.to_vec())
    } else {
        (400, "text/plain".to_owned(), b"No more than six calls were allowed.".to_vec())
    };
    if status == 200 {
        lock(kept).answer.clone_from(&answer);
    }
    let head = format!(
        "HTTP/1.1 {status} X\r\ncontent-type: {kind}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
        answer.len()
    );
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(&answer).await?;
    stream.shutdown().await?;
    Ok(())
}
