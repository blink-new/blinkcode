//! From whatever a provider says when it refuses to a [`ModelError`] a person can act on.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use blinkcode_api::ModelError;
use blinkcode_net::{FailureKind, NetError};
use blinkcode_protocol::Masker;
use serde_json::Value;

use crate::json::Read;

/// Longer texts of a provider are cut. The start says what is wrong.
const LONGEST_MESSAGE: usize = 600;

/// Longer than what a conversation without pictures ever has.
const LARGE_REQUEST: usize = 4_000_000;

/// Where a request went, for messages. Holds no key: `masker` knows it to take it out.
#[derive(Debug, Clone)]
pub(crate) struct Place {
    pub provider: String,
    pub url: String,
    pub model: String,
    /// How to sign in there, as a whole sentence.
    pub sign_in: String,
    /// How to start the server, for the ones people have on their own computer.
    pub start: Option<&'static str>,
    pub masker: Masker,
}

/// What came with an answer that is not one.
#[derive(Debug, Clone, Default)]
pub(crate) struct Refusal {
    pub status: Option<u16>,
    pub request_id: Option<String>,
    pub retry_after: Option<Duration>,
    pub body: Vec<u8>,
    /// How many bytes were sent.
    pub sent: usize,
}

/// What the provider said, taken out of any of the shapes providers use.
#[derive(Debug, Default, PartialEq)]
struct Said {
    message: String,
    /// Code and type, in small letters.
    codes: Vec<String>,
    status: Option<u16>,
}

fn said(value: &Value) -> Said {
    let error = value.at("error").or_else(|| value.at("response.error")).unwrap_or(value);
    let base = value.at("base_resp");
    let mut codes = Vec::new();
    let mut status = None;
    for source in [error, value] {
        for name in ["code", "type", "status", "error_code"] {
            match source.at(name) {
                Some(Value::String(code)) if code != "error" => codes.push(code.to_lowercase()),
                Some(number) => {
                    let number = number.count().and_then(|n| u16::try_from(n).ok());
                    status = status.or(number.filter(|n| (400..600).contains(n)));
                }
                None => {}
            }
        }
    }
    // Some send the status as text: "code": "503".
    status = status.or_else(|| codes.iter().find_map(|c| c.parse().ok().filter(|n| (400..600).contains(n))));
    let message = error
        .as_str()
        .or_else(|| ["message", "msg", "detail"].iter().find_map(|name| error.text(name)))
        .or_else(|| ["message", "detail", "msg"].iter().find_map(|name| value.text(name)))
        .or_else(|| value.list("detail")?.first()?.text("msg"))
        .or_else(|| base?.text("status_msg"))
        // Google answers with a list of one.
        .or_else(|| value.as_array()?.first()?.text("error.message"))
        .unwrap_or_default();
    Said { message: message.to_owned(), codes, status }
}

/// Whether this event of a stream, or this whole answer, is an error in disguise.
pub(crate) fn is_failure(name: &str, value: &Value) -> bool {
    name == "error"
        || value.text("type") == Some("error")
        || value.at("error").is_some_and(|error| match error {
            Value::Object(fields) => !fields.is_empty(),
            Value::String(text) => !text.is_empty(),
            _ => false,
        })
        || value.at("base_resp.status_code").and_then(Read::count).is_some_and(|code| code != 0)
}

/// What the model wrote when the server could not read its tool call and failed on that. Ollama
/// and llama.cpp do so. The same request would only bring the same again.
pub(crate) fn unreadable_call(refusal: &Refusal) -> Option<String> {
    if refusal.status.is_none_or(|status| status < 500) {
        return None;
    }
    let message = said(&serde_json::from_slice(&refusal.body).ok()?).message;
    let lower = message.to_lowercase();
    let is_that = ["error parsing tool call", "failed to parse tool call", "failed to parse input at pos"];
    if !is_that.iter().any(|words| lower.contains(words)) {
        return None;
    }
    let raw =
        message.split_once("raw='").map(|(_, raw)| raw.rsplit_once("', err=").map_or(raw, |(raw, _)| raw));
    Some(raw.map_or(message.clone(), str::to_owned))
}

/// Whether the refusal says that this model can't call tools.
pub(crate) fn is_without_tools(refusal: &Refusal) -> bool {
    let text = String::from_utf8_lossy(&refusal.body).to_lowercase();
    matches!(refusal.status, Some(400 | 404 | 422))
        && [
            "does not support tools",
            "doesn't support tools",
            "support tool use",
            "does not support function calling",
            "tool use is not supported",
            "tools are not supported",
        ]
        .iter()
        .any(|words| text.contains(words))
}

/// Whether the refusal is about the model itself, so that another one may do. A wrong address
/// is a 404 too, and says nothing about a model.
pub(crate) fn is_no_model(refusal: &Refusal) -> bool {
    let Ok(value) = serde_json::from_slice::<Value>(&refusal.body) else { return false };
    let said = said(&value);
    let is_code = |code: &String| {
        ["model_not_found", "model_not_callable", "no_eligible_provider", "model_tier_restricted"]
            .contains(&code.as_str())
    };
    said.codes.iter().any(is_code)
        || (refusal.status == Some(404) && said.message.to_lowercase().contains("model"))
}

impl Place {
    /// An error event inside an answer that began well.
    pub fn failed_inside(&self, value: &Value) -> ModelError {
        self.sort(said(value), None, None, None)
    }

    pub fn refused(&self, refusal: &Refusal) -> ModelError {
        let error = self.judge(refusal);
        // The server did not wait for all of it.
        if refusal.status == Some(408) && refusal.sent > LARGE_REQUEST {
            let hint = format!(
                "{error} The request has {} MB, which can be too much for a slow connection. /compact makes it \
                 smaller.",
                refusal.sent / 1_000_000
            );
            return ModelError::Unavailable {
                message: hint,
                retry_after: refusal.retry_after,
                status: refusal.status,
            };
        }
        error
    }

    fn judge(&self, refusal: &Refusal) -> ModelError {
        let status = refusal.status;
        let text = String::from_utf8_lossy(&refusal.body);
        match serde_json::from_slice::<Value>(&refusal.body) {
            Ok(value) => {
                let mut said = said(&value);
                if said.message.is_empty() && !matches!(value, Value::Null) {
                    said.message = value.as_str().map_or_else(|| value.to_string(), str::to_owned);
                }
                self.sort(said, status, refusal.retry_after, refusal.request_id.as_deref())
            }
            Err(_) if looks_like_html(&text) || matches!(status, Some(401 | 403 | 407)) => {
                self.not_the_provider(refusal)
            }
            Err(_) => {
                let said = Said { message: text.trim().to_owned(), ..Said::default() };
                self.sort(said, status, refusal.retry_after, refusal.request_id.as_deref())
            }
        }
    }

    /// A page for people came back: a firewall, a proxy, a network that wants a sign-in.
    fn not_the_provider(&self, refusal: &Refusal) -> ModelError {
        let status = refusal.status.unwrap_or(200);
        let id = refusal.request_id.as_ref().map(|id| format!(", request {id}")).unwrap_or_default();
        let message = self.clean(&if status >= 500 {
            format!(
                "{} didn't answer, a web page came instead ({status}{id}). This usually ends soon. If it doesn't, \
                 check whether a proxy or firewall blocks {}.",
                self.provider, self.url
            )
        } else {
            format!(
                "A proxy or firewall answered instead of {} ({status}{id}). Check whether it requires sign-in or \
                 blocks {}.",
                self.provider, self.url
            )
        });
        match status {
            // The saved key may be fine, so nobody is asked to sign in again.
            401 | 500.. => {
                ModelError::Unavailable { message, retry_after: refusal.retry_after, status: Some(status) }
            }
            // A firewall may have taken offence at what a tool had read.
            _ => ModelError::Refused { message, about_content: true },
        }
    }

    pub fn unreachable(&self, error: NetError) -> ModelError {
        let message = self.clean(&error.message);
        match error.kind {
            FailureKind::Network | FailureKind::Unreachable | FailureKind::UnknownName => {
                ModelError::Unavailable { message, retry_after: None, status: None }
            }
            FailureKind::Offline => ModelError::Offline { message },
            FailureKind::NotRunning => ModelError::NotRunning {
                message: self.start.map_or(message, |start| {
                    let place = self.url.split('/').take(3).collect::<Vec<_>>().join("/");
                    self.clean(&format!("{} isn't running at {place}. {start}", self.provider))
                }),
            },
            _ => ModelError::BadRequest { message },
        }
    }

    pub fn interrupted(&self, why: &str) -> ModelError {
        let message = self.clean(&format!("{} stopped before finishing the answer: {why}", self.provider));
        ModelError::Unavailable { message, retry_after: None, status: None }
    }

    fn sort(
        &self,
        said: Said,
        status: Option<u16>,
        retry_after: Option<Duration>,
        request_id: Option<&str>,
    ) -> ModelError {
        // Inside an answer that began well the status is 200, and the real one is in the body.
        let status = status.filter(|status| *status >= 400).or(said.status);
        let mut kind = kind(status, &said);
        // Who names a time is waited for or not by that time.
        if kind == Kind::RateLimited && retry_after.is_none() && is_for_long(&said.message.to_lowercase()) {
            kind = Kind::DayLimit;
        }
        let about_content = is_about_content(&said);
        let message = self.compose(&said, status, request_id, kind);
        match kind {
            Kind::SignIn => ModelError::SignIn { message },
            Kind::Payment => ModelError::Payment { url: first_link(&message), message },
            // Only an owner can raise it, so a link to buy would mislead.
            Kind::Limit | Kind::DayLimit => ModelError::Payment { message, url: None },
            Kind::RateLimited => ModelError::RateLimited { message, retry_after, status },
            Kind::TooLong => ModelError::ContextTooLong { message },
            Kind::Refused => ModelError::Refused { message, about_content },
            Kind::BadRequest => ModelError::BadRequest { message },
            Kind::Unavailable => ModelError::Unavailable { message, retry_after, status },
        }
    }

    fn compose(&self, said: &Said, status: Option<u16>, request_id: Option<&str>, kind: Kind) -> String {
        // A gateway hands on the page of whoever stands behind it, in its own error.
        let mut text = self.clean(before_page(&said.message));
        if text.is_empty() {
            text = match kind {
                Kind::SignIn => format!("{} rejected the key", self.provider),
                Kind::Payment | Kind::Limit => format!("{} requires payment", self.provider),
                Kind::DayLimit | Kind::RateLimited => {
                    format!("{} is rate-limiting you right now", self.provider)
                }
                Kind::Unavailable => format!("{} is unavailable right now", self.provider),
                _ => format!("{} rejected the request without giving a reason", self.provider),
            };
        }
        if status == Some(404) {
            text.push_str(&format!(" (address {}, model {})", self.url, self.model));
        }
        let mut facts = vec![self.provider.clone()];
        facts.extend(status.map(|status| status.to_string()));
        facts.extend(said.codes.iter().find(|code| code.parse::<u16>().is_err()).cloned());
        facts.extend(request_id.map(|id| format!("request {id}")));
        let told = self.clean(&format!("{} ({}).", text.trim_end_matches('.'), facts.join(", ")));
        match self.next_step(said, status, kind, &text) {
            // Behind the cut, so that a long text never takes it away.
            Some(step) => format!("{told} {step}"),
            None => told.trim_end_matches('.').to_owned(),
        }
    }

    /// What the person can do about it, where the provider's own words don't end in a link.
    fn next_step(&self, said: &Said, status: Option<u16>, kind: Kind, text: &str) -> Option<String> {
        let is = |code: &str| said.codes.iter().any(|known| known == code);
        let step = match kind {
            _ if first_link(text).is_some() => return None,
            Kind::SignIn => self.sign_in.as_str(),
            Kind::Payment => {
                return Some(format!("Add funds at {}, or choose another model.", self.provider));
            }
            Kind::Limit => "Only a workspace owner can raise this limit.",
            Kind::DayLimit => "Choose another model or wait until the limit resets.",
            Kind::RateLimited => "Wait a moment or choose another model.",
            Kind::TooLong => "Use /compact to free up context or start a new session.",
            Kind::Refused if is("content_policy_blocked") || is("content_policy_violation") => {
                "The same request will be rejected again, so rephrase it or use /undo."
            }
            Kind::Refused => "This key doesn't allow that. Ask whoever issued it, or choose another model.",
            Kind::BadRequest if status == Some(404) => "Choose another model with /model or --model.",
            Kind::BadRequest => {
                "Try another model or report this as a Blink Code bug if you haven't changed this model's settings."
            }
            Kind::Unavailable => {
                return Some(format!(
                    "The problem is at {}, not on your side. Another model may work now.",
                    self.provider
                ));
            }
        };
        Some(step.to_owned())
    }

    /// Fit for a screen: no key, no control codes, one paragraph, not too long.
    pub fn clean(&self, text: &str) -> String {
        // Cut first, so that a text of megabytes costs nothing. A key at the cut is masked
        // with what is left of it, because the cut is made far behind the length shown.
        let start: String = text.chars().take(LONGEST_MESSAGE * 4).collect();
        let masked = self.masker.mask(&start);
        let mut out = String::new();
        let mut length = 0;
        for word in
            masked.split(|c: char| c.is_whitespace() || c == '\u{2028}').filter(|word| !word.is_empty())
        {
            let word: String = word.chars().filter(|c| !is_invisible(*c)).collect();
            length += word.chars().count() + 1;
            if length > LONGEST_MESSAGE {
                out.push_str(" …");
                break;
            }
            if !out.is_empty() && !word.is_empty() {
                out.push(' ');
            }
            out.push_str(&word);
        }
        out
    }
}

/// Codes that steer a terminal, and marks that turn the direction of text around.
fn is_invisible(c: char) -> bool {
    c.is_control() || matches!(c, '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

fn looks_like_html(text: &str) -> bool {
    !text.trim().is_empty() && before_page(text).is_empty()
}

/// What stands before a web page. Nobody wants to read the page itself. A sentence can speak of `<html>` too, so one
/// tag alone is no page: the next one follows right behind it, or its end comes.
fn before_page(text: &str) -> &str {
    let small = text.to_ascii_lowercase();
    let is_page = |at: usize| {
        let rest = &small[at..];
        let begins = |tag: &str| {
            let after = rest.strip_prefix(tag)?;
            after.starts_with(|next: char| next.is_whitespace() || next == '>').then_some(after)
        };
        let has_more = |after: &str| {
            let inside = after.split_once('>').map_or("", |(_, inside)| inside);
            inside.trim_start().starts_with('<') || inside.contains("</html>") || inside.contains("</head>")
        };
        begins("<!doctype").is_some()
            || ["<html", "<head"].iter().any(|tag| begins(tag).is_some_and(has_more))
    };
    let page = text.match_indices('<').map(|(at, _)| at).find(|at| is_page(*at));
    page.map_or(text, |at| text[..at].trim().trim_end_matches([':', '-', ',']).trim_end())
}

fn first_link(text: &str) -> Option<String> {
    let start = text.find("https://")?;
    let end = text[start..].find(|c: char| c.is_whitespace() || "\"'<>()".contains(c));
    let link = end.map_or(&text[start..], |end| &text[start..start + end]);
    Some(link.trim_end_matches(['.', ',', ';', ':']).to_owned())
}

/// Whether a refusal is about what stands in the request, by its code or by its words.
fn is_about_content(said: &Said) -> bool {
    const CODES: [&str; 3] = ["content_policy_blocked", "content_policy_violation", "content_filter"];
    const WORDS: [&str; 4] = ["content policy", "content_policy", "flagged", "moderation"];
    let words = said.message.to_lowercase();
    said.codes.iter().any(|code| CODES.contains(&code.as_str()))
        || WORDS.iter().any(|word| words.contains(word))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    SignIn,
    Payment,
    Limit,
    /// For the rest of the day, the week or the month. Waiting a little can't cure it.
    DayLimit,
    RateLimited,
    TooLong,
    Refused,
    BadRequest,
    Unavailable,
}

/// Codes with one meaning, whatever the status is.
const CODES: &[(&str, Kind)] = &[
    ("credential_pending_approval", Kind::Refused),
    ("key_paused", Kind::Refused),
    ("key_model_not_allowed", Kind::Refused),
    ("key_network_not_allowed", Kind::Refused),
    ("key_creator_not_permitted", Kind::Refused),
    ("management_key_not_allowed", Kind::Refused),
    ("key_limit_reached", Kind::Limit),
    ("workspace_budget_reached", Kind::Limit),
    ("insufficient_quota", Kind::Payment),
    ("insufficient_balance", Kind::Payment),
    ("exceeded_current_quota_error", Kind::Payment),
    ("billing_error", Kind::Payment),
    ("free_tier_blocked", Kind::Payment),
    ("model_tier_restricted", Kind::Payment),
    // Z.ai: no balance, and a plan that ran out.
    ("1113", Kind::Payment),
    ("context_length_exceeded", Kind::TooLong),
    ("model_context_window_exceeded", Kind::TooLong),
    ("payload_too_large", Kind::TooLong),
    ("request_too_large", Kind::TooLong),
    ("content_policy_blocked", Kind::Refused),
    ("content_policy_violation", Kind::Refused),
    ("content_filter", Kind::Refused),
    ("api_key_required", Kind::SignIn),
    ("invalid_api_key", Kind::SignIn),
    ("key_expired", Kind::SignIn),
    ("app_access_ended", Kind::SignIn),
    ("authentication_error", Kind::SignIn),
    ("credits_on_hold", Kind::RateLimited),
    ("key_limit_on_hold", Kind::RateLimited),
    ("workspace_budget_on_hold", Kind::RateLimited),
    ("rate_limited", Kind::RateLimited),
    ("rate_limit_exceeded", Kind::RateLimited),
    ("rate_limit_error", Kind::RateLimited),
    ("overloaded_error", Kind::Unavailable),
    ("server_error", Kind::Unavailable),
    ("api_error", Kind::Unavailable),
    ("timeout_error", Kind::Unavailable),
    ("stream_interrupted", Kind::Unavailable),
    ("empty_answer", Kind::Unavailable),
    ("provider_unavailable", Kind::Unavailable),
    ("model_unavailable", Kind::Unavailable),
    ("admission_unavailable", Kind::Unavailable),
    ("server_busy", Kind::Unavailable),
    ("server_is_overloaded", Kind::Unavailable),
    ("invalid_request_error", Kind::BadRequest),
];

fn kind(status: Option<u16>, said: &Said) -> Kind {
    let message = said.message.to_lowercase();
    let could_be_length = matches!(status, None | Some(400 | 413 | 422 | 500));
    if could_be_length && is_too_long(&message) {
        return Kind::TooLong;
    }
    let coded = said.codes.iter().find_map(|code| CODES.iter().find(|(known, _)| known == code));
    if let Some((_, kind)) = coded {
        // OpenAI and others call every refusal an invalid request; the status knows better.
        if *kind != Kind::BadRequest || matches!(status, None | Some(400 | 404 | 422)) {
            return *kind;
        }
    }
    match status {
        Some(401) => Kind::SignIn,
        Some(402) => Kind::Payment,
        Some(403) => Kind::Refused,
        Some(413) => Kind::TooLong,
        Some(429) if message.contains("insufficient balance") => Kind::Payment,
        Some(429) => Kind::RateLimited,
        // Without a status the failure came in the middle of an answer. If it had been the
        // request, there would have been no answer.
        Some(408 | 409 | 425 | 500..) | None => Kind::Unavailable,
        Some(_) => Kind::BadRequest,
    }
}

/// Whether a limit counts by the day or longer, as makers say it.
fn is_for_long(message: &str) -> bool {
    !message.contains("try again in")
        && ["per day", "daily", "(rpd)", "(tpd)", "for today", "per week", "weekly", "per month", "monthly"]
            .iter()
            .any(|words| message.contains(words))
}

/// How makers say that a prompt is too long. The test has the whole sentences.
fn is_too_long(message: &str) -> bool {
    const SAYINGS: &[&str] = &[
        "prompt is too long",
        "input is too long",
        "maximum context length",
        "context length exceeded",
        "context window",
        "exceeds the available context size",
        "exceed context limit",
        "input length should be",
        "input length and `max_tokens` exceed",
        "exceeds the maximum number of tokens",
        "maximum number of tokens allowed",
        "exceeded model token limit",
        "too many tokens in the prompt",
        "prompt exceeds max length",
        "request exceeds the maximum size",
        "reduce the length of the messages",
        "max_total_tokens",
    ];
    // "The context window must be a number" is about a parameter.
    SAYINGS.iter().any(|saying| message.contains(saying)) && !message.contains("must be a")
}

/// The real size of the window, when an error names it: the smallest number behind words such
/// as "maximum context length is".
pub(crate) fn window_in(message: &str) -> Option<u64> {
    const BEFORE: &[&str] = &[
        "maximum context length is ",
        "maximum context length of ",
        "available context size (",
        "tokens > ",
        "context window of ",
        "token limit: ",
        "maximum number of tokens allowed (",
        "input length should be [1, ",
    ];
    let lower = message.to_lowercase();
    let number = |at: usize| {
        let digits: String = lower[at..]
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == ',')
            .filter(|c| *c != ',')
            .collect();
        digits.parse::<u64>().ok().filter(|window| *window >= 1_000)
    };
    BEFORE.iter().filter_map(|before| number(lower.find(before)? + before.len())).min()
}

/// How long the server asks us to wait. A date counts from the server's own clock, because
/// ours may be wrong. What can't be read is as if nothing was said.
pub(crate) fn retry_after(header: impl Fn(&str) -> Option<String>) -> Option<Duration> {
    let seconds = |text: &str| {
        let number: f64 = text.trim().parse().ok()?;
        (0.0..1e9).contains(&number).then(|| Duration::from_secs_f64(number))
    };
    if let Some(wait) = header("retry-after-ms").and_then(|ms| seconds(&ms)) {
        return Some(wait / 1000);
    }
    let text = header("retry-after")?;
    seconds(&text).or_else(|| {
        let until = http_date(&text)?;
        let now = header("date")
            .and_then(|date| http_date(&date))
            .unwrap_or_else(|| SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs());
        Some(Duration::from_secs(until.saturating_sub(now)))
    })
}

/// Seconds since 1970 of `Wed, 30 Dec 2026 23:59:59 GMT`.
fn http_date(text: &str) -> Option<u64> {
    const MONTHS: [&str; 12] =
        ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let mut parts = text.trim().split_once(", ")?.1.split(' ');
    let day: u64 = parts.next()?.parse().ok().filter(|day| (1..=31).contains(day))?;
    let month = parts.next()?;
    let month = MONTHS.iter().position(|name| *name == month)? as u64 + 1;
    let year: u64 = parts.next()?.parse().ok().filter(|year| (1970..=9999).contains(year))?;
    let mut clock = parts.next()?.split(':').map(|part| part.parse::<u64>().ok());
    let (hours, minutes, seconds) = (clock.next()??, clock.next()??, clock.next()??);
    // Days in the calendar that starts in March, so that the leap day comes last.
    let (y, m) = if month > 2 { (year, month - 3) } else { (year - 1, month + 9) };
    let days = y * 365 + y / 4 - y / 100 + y / 400 + (m * 153 + 2) / 5 + day - 1;
    let since_1970 = days.checked_sub(719_468)?;
    Some(since_1970 * 86_400 + hours * 3_600 + minutes * 60 + seconds)
}

#[cfg(test)]
mod tests {
    use blinkcode_protocol::Secret;
    use serde_json::json;

    use super::*;

    const KEY: &str = "blnk_ak_TESTTESTTESTTESTTEST";

    fn place() -> Place {
        Place {
            provider: "Blink".into(),
            url: "https://host/v1/chat/completions".into(),
            model: "zai/glm-5.4".into(),
            sign_in: "Sign in again.".into(),
            start: None,
            masker: Masker::new([Secret::new("sk-other-provider")]),
        }
    }

    fn refused(status: u16, body: impl Into<Vec<u8>>) -> ModelError {
        let refusal = Refusal { status: Some(status), body: body.into(), ..Refusal::default() };
        place().refused(&refusal)
    }

    fn coded(status: u16, code: &str) -> ModelError {
        refused(status, json!({"error": {"message": "It says so.", "code": code, "type": "x"}}).to_string())
    }

    fn name(error: &ModelError) -> &'static str {
        match error {
            ModelError::SignIn { .. } => "sign in",
            ModelError::Payment { .. } => "payment",
            ModelError::RateLimited { .. } => "rate",
            ModelError::ContextTooLong { .. } => "too long",
            ModelError::Refused { .. } => "refused",
            ModelError::BadRequest { .. } => "bad request",
            ModelError::Unavailable { .. } => "unavailable",
            ModelError::Offline { .. } => "offline",
            ModelError::NotRunning { .. } => "not running",
            ModelError::Limit { .. } => "limit",
        }
    }

    /// A limit for the day can't be waited for, and the person hears so at once. One with a time in it
    /// can, whatever it counts.
    #[test]
    fn a_limit_for_the_day_is_told_from_a_busy_minute() {
        let limited = |message: &str, retry_after: Option<Duration>| {
            let body = json!({"error": {"message": message, "code": "rate_limit_exceeded"}}).to_string();
            place().refused(&Refusal {
                status: Some(429),
                retry_after,
                body: body.into(),
                ..Refusal::default()
            })
        };
        for message in ["Limit of 50 requests per day reached.", "Your weekly quota is used up."] {
            let error = limited(message, None);
            assert!(
                name(&error) == "payment" && error.to_string().contains("wait until the limit resets"),
                "{error}"
            );
            assert_eq!(name(&limited(message, Some(Duration::from_secs(5)))), "rate");
        }
        for message in ["Too many requests per minute.", "10,000 requests per day. Please try again in 8.6s."]
        {
            assert_eq!(name(&limited(message, None)), "rate", "{message}");
        }
    }

    /// MODEL-227, MODEL-242, MODEL-243, MODEL-249, MODEL-286: the table of the gateway's codes.
    #[test]
    fn every_code_of_the_gateway_leads_to_the_right_next_step() {
        for (status, code, expected) in [
            (400, "invalid_request_error", "bad request"),
            (400, "context_length_exceeded", "too long"),
            (401, "api_key_required", "sign in"),
            (401, "invalid_api_key", "sign in"),
            (401, "key_expired", "sign in"),
            (401, "app_access_ended", "sign in"),
            (401, "credential_pending_approval", "refused"),
            (402, "insufficient_quota", "payment"),
            (402, "key_limit_reached", "payment"),
            (402, "workspace_budget_reached", "payment"),
            (403, "free_tier_blocked", "payment"),
            (403, "model_tier_restricted", "payment"),
            (403, "CONTENT_POLICY_BLOCKED", "refused"),
            (403, "key_paused", "refused"),
            (403, "KEY_CREATOR_NOT_PERMITTED", "refused"),
            (404, "model_not_found", "bad request"),
            (404, "no_eligible_provider", "bad request"),
            (408, "REQUEST_TIMEOUT", "unavailable"),
            (413, "PAYLOAD_TOO_LARGE", "too long"),
            (429, "credits_on_hold", "rate"),
            (429, "key_limit_on_hold", "rate"),
            (429, "RATE_LIMIT_EXCEEDED", "rate"),
            (429, "something_new", "rate"),
            (502, "empty_answer", "unavailable"),
            (503, "SERVER_BUSY", "unavailable"),
            (503, "something_new", "unavailable"),
        ] {
            assert_eq!(name(&coded(status, code)), expected, "{status} {code}");
        }
        for status in [409, 500, 502, 503, 504, 520, 522, 524, 529] {
            assert!(refused(status, "{}").may_retry(), "{status}");
        }
        for status in [400, 401, 402, 403, 404, 413, 422] {
            assert!(!refused(status, "{}").may_retry(), "{status}");
        }
    }

    /// MODEL-266
    #[test]
    fn money_errors_link_to_where_money_helps() {
        let link = "https://cloud.blink.new/ai/balance?workspace=wsp_1";
        let error = |code: &str| {
            let body = json!({"error": {"message": format!("Add money at {link}."), "code": code}});
            match refused(402, body.to_string()) {
                ModelError::Payment { url, .. } => url,
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(error("insufficient_quota").as_deref(), Some(link));
        assert_eq!(error("key_limit_reached"), None);
    }

    /// MODEL-192, MODEL-171: real sentences of real providers.
    #[test]
    fn a_prompt_that_is_too_long_is_known_in_every_wording() {
        for (message, window) in [
            ("prompt is too long: 213462 tokens > 200000 maximum", Some(200_000)),
            ("Range of input length should be [1, 1048576]", Some(1_048_576)),
            ("Input is too long.", None),
            ("the request exceeds the available context size (4096 tokens), try increasing it", Some(4_096)),
            (
                "This model's maximum context length is 262144 tokens. However, you requested 32000 output tokens and your prompt contains at least 250000 input tokens",
                Some(262_144),
            ),
            (
                "This endpoint's maximum context length is 1,048,576 tokens. However, you requested about 1200000 tokens",
                Some(1_048_576),
            ),
            (
                "Invalid request: Your request exceeded model token limit: 262144 (requested: 300000)",
                Some(262_144),
            ),
            (
                "The input token count (1200000) exceeds the maximum number of tokens allowed (1048576).",
                Some(1_048_576),
            ),
            ("input length and `max_tokens` exceed context limit: 190000 + 32000 > 200000", None),
            (
                "Your input exceeds the context window of this model. Please adjust your input and try again.",
                None,
            ),
        ] {
            let error = refused(400, json!({"error": {"message": message}}).to_string());
            assert_eq!(name(&error), "too long", "{message}");
            assert_eq!(window_in(message), window, "{message}");
        }
        let other =
            refused(400, json!({"error": {"message": "context window must be a number"}}).to_string());
        assert_eq!(name(&other), "bad request");
    }

    /// MODEL-045, MODEL-046, MODEL-044
    #[test]
    fn every_shape_of_an_error_is_read() {
        for body in [
            r#"{"error":"boom"}"#,
            r#"{"detail":[{"msg":"boom"}]}"#,
            r#"{"detail":"boom"}"#,
            r#"{"message":"boom"}"#,
            r#"{"error":{"message":"boom","code":503}}"#,
            r#"{"type":"error","error":{"type":"overloaded_error","message":"boom"}}"#,
            r#"[{"error":{"message":"boom","code":503}}]"#,
            "boom",
            "\"boom\"",
        ] {
            let error = refused(503, body);
            assert!(error.to_string().starts_with("boom (Blink, 503"), "{body}: {error}");
            assert!(error.may_retry());
        }
        for body in [r#"{"error":null}"#, "[]", "", "null", "\"\""] {
            assert!(refused(500, body).to_string().contains("500"), "{body}");
        }
        assert!(!is_failure("", &json!({"error": ""})) && !is_failure("", &json!({"error": {}})));
        let hidden = json!({"base_resp": {"status_code": 1008, "status_msg": "insufficient balance"}, "choices": null});
        assert!(
            is_failure("", &hidden)
                && !is_failure("", &json!({"error": null, "base_resp": {"status_code": 0}}))
        );
        assert!(place().failed_inside(&hidden).to_string().starts_with("insufficient balance"));
        let inside = json!({"error": {"message": "The request queue is full", "code": 503}});
        assert!(place().failed_inside(&inside).may_retry());
    }

    /// MODEL-050, MODEL-076, MODEL-287
    #[test]
    fn a_web_page_is_never_shown_and_never_ends_a_sign_in() {
        let page = format!("<!DOCTYPE html><title>Just a moment...</title>{}", "x".repeat(30_000));
        for (status, expected) in
            [(403, "refused"), (502, "unavailable"), (200, "refused"), (401, "unavailable")]
        {
            let refusal = Refusal {
                status: Some(status),
                request_id: Some("req-7".into()),
                body: page.clone().into(),
                ..Refusal::default()
            };
            let error = place().refused(&refusal);
            assert_eq!(name(&error), expected, "{status}");
            let text = error.to_string();
            assert!(
                text.contains("proxy or firewall") && text.contains("req-7") && !text.contains("moment"),
                "{text}"
            );
        }
    }

    /// MODEL-050: a gateway puts the page of the server behind it into its own error.
    #[test]
    fn a_web_page_inside_an_error_is_not_shown_either() {
        let page = "<html><head><title>502</title></head><body>bad gateway</body></html>";
        for (message, start) in [
            (page.to_owned(), "Blink is unavailable right now (Blink, 502"),
            (format!("Upstream failed: {page}"), "Upstream failed (Blink, 502"),
            (format!("<!DOCTYPE HTML>{page}"), "Blink is unavailable right now (Blink, 502"),
        ] {
            let body = json!({"error": {"message": message, "type": "api_error"}});
            for error in [refused(502, body.to_string()), refused(502, message.clone())] {
                let text = error.to_string();
                assert!(!text.contains('<') && !text.contains("bad gateway"), "{text}");
                assert!(text.contains("502") && error.may_retry(), "{text}");
            }
            let text = refused(502, body.to_string()).to_string();
            assert!(text.starts_with(start), "{text}");
            assert!(!place().failed_inside(&body).to_string().contains('<'));
        }
        // A tag in a sentence is no page.
        let sentence = "Your prompt contains <html>, which isn't allowed. Nor is <head> or <b>";
        let text = refused(400, json!({"error": {"message": sentence}}).to_string()).to_string();
        assert!(text.contains(sentence), "{text}");
        let text = refused(400, json!({"error": {"message": "unexpected <head_x> in a < b"}}).to_string());
        assert!(text.to_string().contains("a < b"), "{text}");
    }

    /// MODEL-051, MODEL-052
    #[test]
    fn a_message_is_safe_to_show() {
        let nasty = format!(
            "Bad key {KEY} or sk-other-provider\u{1b}]52;c;aGk=\u{7}\u{1b}[2J\u{202e} {}",
            "word ".repeat(1_000_000)
        );
        let text = refused(401, json!({"error": {"message": nasty}}).to_string()).to_string();
        assert!(!text.contains("TESTTEST") && !text.contains("sk-other"), "{text}");
        assert!(!text.chars().any(is_invisible) && text.chars().count() < 700, "{}", text.len());
    }

    /// MODEL-240, MODEL-241
    #[test]
    fn the_wait_is_read_in_every_form() {
        let wait = |headers: &[(&str, &str)]| {
            retry_after(|name| headers.iter().find(|(n, _)| *n == name).map(|(_, v)| (*v).to_owned()))
        };
        let of = |text: &str| wait(&[("retry-after", text)]);
        assert_eq!(of("7"), Some(Duration::from_secs(7)));
        assert_eq!(of("0"), Some(Duration::ZERO));
        assert_eq!(of("1.5"), Some(Duration::from_millis(1500)));
        assert_eq!(of("86400"), Some(Duration::from_secs(86_400)));
        for unreadable in ["-5", "abc", "", "NaN", "inf", "1e99"] {
            assert_eq!(of(unreadable), None, "{unreadable}");
        }
        assert_eq!(wait(&[]), None);
        assert_eq!(
            wait(&[("retry-after-ms", "1500"), ("retry-after", "9")]),
            Some(Duration::from_millis(1500))
        );
        // Our own clock plays no part in this.
        let dates =
            [("retry-after", "Wed, 01 Jan 2020 00:00:10 GMT"), ("date", "Wed, 01 Jan 2020 00:00:00 GMT")];
        assert_eq!(wait(&dates), Some(Duration::from_secs(10)));
        assert_eq!(of("Wed, 01 Jan 2020 00:00:10 GMT"), Some(Duration::ZERO));
        assert_eq!(http_date("Wed, 30 Dec 2026 23:59:59 GMT"), Some(1_798_675_199));
        assert_eq!(http_date("Thu, 29 Feb 2024 00:00:00 GMT"), Some(1_709_164_800));
    }
}
