//! Our side of a connection: what a server may ask of us, and what it tells us.
#![expect(
    deprecated,
    reason = "roots, sampling and logging are on their way out of MCP, and servers still use them"
)]

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError, RwLock},
    time::{Duration, Instant},
};

use blinkcode_protocol::{Message, Part, Role};
use rmcp::{
    ClientHandler, ErrorData, RoleClient,
    model::{
        ClientCapabilities, ClientConfig, CreateMessageRequestParams, CreateMessageResult,
        ElicitRequestParams, ElicitResult, ElicitationAction, ElicitationCapability, ElicitationSchema,
        FormElicitationCapability, Implementation, JsonObject, ListRootsResult, LoggingLevel,
        LoggingMessageNotificationParam, ProgressNotificationParam, ProgressToken, Root, SamplingMessage,
        SamplingMessageContentBlock, TASKS_EXTENSION_ID, UrlElicitationCapability,
    },
    service::{NotificationContext, RequestContext},
};
use serde_json::{Map, Value};
use tokio::sync::{Notify, Semaphore, watch};
use tokio_util::sync::CancellationToken;
use url::Url;

use crate::{
    Address, Answer, Choice, Field, FieldKind, Form, Host, LogLevel, SampleRequest,
    text::{clean, one_line, shortened},
};

/// Log lines of one server that are passed on each second.
const LOG_LINES: u32 = 20;
const MAX_FIELDS: usize = 50;

pub(crate) struct Client {
    server: String,
    config: ClientConfig,
    host: Arc<dyn Host>,
    roots: Arc<RwLock<Vec<PathBuf>>>,
    /// Told when a list of the server changed.
    pub(crate) lists_changed: Notify,
    progress: Mutex<HashMap<ProgressToken, watch::Sender<Progress>>>,
    /// Questions waiting for the person. While there is one, no call runs out of time.
    pub(crate) questions: watch::Sender<usize>,
    /// One question at a time, so that a server can't bury the screen in them.
    turn: Semaphore,
    log: Mutex<(Instant, u32)>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Progress {
    /// Changes with every message, also when it says the same again.
    pub(crate) count: u64,
    pub(crate) text: String,
}

impl Client {
    pub(crate) fn new(
        server: &str,
        (name, version): (String, String),
        host: Arc<dyn Host>,
        roots: Arc<RwLock<Vec<PathBuf>>>,
        sampling: bool,
    ) -> Self {
        let mut capabilities = ClientCapabilities::default();
        let mut roots_capability = rmcp::model::RootsCapabilities::default();
        roots_capability.list_changed = Some(true);
        capabilities.roots = Some(roots_capability);
        capabilities.elicitation = Some(
            ElicitationCapability::new()
                .with_form(FormElicitationCapability::new())
                .with_url(UrlElicitationCapability::new()),
        );
        capabilities.sampling = sampling.then(Default::default);
        capabilities.extensions = Some([(TASKS_EXTENSION_ID.to_owned(), JsonObject::new())].into());
        Self {
            server: server.to_owned(),
            config: ClientConfig::new(capabilities, Implementation::new(name, version)),
            host,
            roots,
            lists_changed: Notify::new(),
            progress: Mutex::default(),
            questions: watch::Sender::new(0),
            turn: Semaphore::new(1),
            log: Mutex::new((Instant::now(), 0)),
        }
    }

    pub(crate) fn follow_progress(&self, token: ProgressToken) -> watch::Receiver<Progress> {
        let (sender, receiver) = watch::channel(Progress::default());
        let mut progress = lock(&self.progress);
        progress.retain(|_, sender| !sender.is_closed());
        progress.insert(token, sender);
        receiver
    }

    /// Only one question of this server is before the person; the others wait their turn.
    async fn ask<T>(
        &self,
        cancel: &CancellationToken,
        question: impl Future<Output = Answer<T>>,
    ) -> Answer<T> {
        struct Open<'a>(&'a watch::Sender<usize>);
        impl Drop for Open<'_> {
            fn drop(&mut self) {
                self.0.send_modify(|open| *open -= 1);
            }
        }
        self.questions.send_modify(|open| *open += 1);
        let _open = Open(&self.questions);
        tokio::select! {
            biased;
            () = cancel.cancelled() => Answer::Cancel,
            answer = async {
                let _turn = self.turn.acquire().await;
                question.await
            } => answer,
        }
    }

    pub(crate) async fn answer_question(
        &self,
        request: ElicitRequestParams,
        cancel: CancellationToken,
    ) -> ElicitResult {
        let answer = match request {
            ElicitRequestParams::FormElicitationParams { message, requested_schema, .. } => {
                let form = Form {
                    server: self.server.clone(),
                    message: shortened(clean(&message).trim(), 2_000),
                    fields: fields(requested_schema),
                };
                if form.fields.len() > MAX_FIELDS {
                    return ElicitResult::new(ElicitationAction::Decline);
                }
                let fields = form.fields.clone();
                match self.ask(&cancel, self.host.fill_form(form, cancel.clone())).await {
                    // The front end checks as the person types; a slip there must not reach a server.
                    Answer::Accept(values) if fits(&fields, &values) => {
                        Answer::Accept(Some(Value::Object(values)))
                    }
                    Answer::Accept(_) | Answer::Cancel => Answer::Cancel,
                    Answer::Decline => Answer::Decline,
                }
            }
            ElicitRequestParams::UrlElicitationParams { message, url, .. } => match safe_address(&url) {
                Some((url, host)) => {
                    let message = shortened(clean(&message).trim(), 2_000);
                    let address = Address { server: self.server.clone(), message, url, host };
                    match self.ask(&cancel, self.host.open_address(address, cancel.clone())).await {
                        Answer::Accept(()) => Answer::Accept(None),
                        Answer::Decline => Answer::Decline,
                        Answer::Cancel => Answer::Cancel,
                    }
                }
                None => {
                    self.host.log(
                        &self.server,
                        LogLevel::Warning,
                        "it asked to open an address that isn't https. Refused",
                    );
                    Answer::Decline
                }
            },
            _ => Answer::Decline,
        };
        match answer {
            Answer::Accept(Some(values)) => ElicitResult::new(ElicitationAction::Accept).with_content(values),
            Answer::Accept(None) => ElicitResult::new(ElicitationAction::Accept),
            Answer::Decline => ElicitResult::new(ElicitationAction::Decline),
            Answer::Cancel => ElicitResult::new(ElicitationAction::Cancel),
        }
    }

    pub(crate) async fn answer_sampling(
        &self,
        request: CreateMessageRequestParams,
        cancel: CancellationToken,
    ) -> Result<CreateMessageResult, ErrorData> {
        let refused = |why: &str| ErrorData::new(rmcp::model::ErrorCode(-1), why.to_owned(), None);
        let messages = request.messages.into_iter().map(sampling_message).collect::<Option<Vec<_>>>();
        let Some(messages) = messages else {
            return Err(ErrorData::invalid_params("only text and images can be sent to the model", None));
        };
        let wanted = request.model_preferences.and_then(|preferences| preferences.hints).unwrap_or_default();
        let request = SampleRequest {
            server: self.server.clone(),
            system: request.system_prompt.map(|text| clean(&text)),
            messages,
            max_tokens: request.max_tokens,
            temperature: request.temperature,
            wanted_models: wanted
                .into_iter()
                .filter_map(|hint| hint.name)
                .map(|name| one_line(&name, 100))
                .collect(),
        };
        match self.ask(&cancel, self.host.sample(request, cancel.clone())).await {
            Answer::Accept(sample) => {
                let message = SamplingMessage::new(
                    rmcp::model::Role::Assistant,
                    SamplingMessageContentBlock::text(sample.text),
                );
                let result = CreateMessageResult::new(message, sample.model);
                Ok(result.with_stop_reason(CreateMessageResult::STOP_REASON_END_TURN))
            }
            Answer::Decline | Answer::Cancel => Err(refused("The sampling request wasn't approved")),
        }
    }

    /// The folders the person works in, as they really are: no `..` and no links in them.
    pub(crate) fn roots(&self) -> ListRootsResult {
        let roots = self.roots.read().unwrap_or_else(PoisonError::into_inner);
        let roots = roots.iter().filter_map(|root| {
            // A folder that is gone is not a root.
            let real = std::fs::canonicalize(root).ok()?;
            let uri = Url::from_directory_path(&real).ok()?;
            let mut root = Root::new(uri.as_str().trim_end_matches('/'));
            root.name = real.file_name().map(|name| name.to_string_lossy().into_owned());
            Some(root)
        });
        ListRootsResult::new(roots.collect())
    }
}

impl ClientHandler for Client {
    fn get_info(&self) -> ClientConfig {
        self.config.clone()
    }

    async fn create_message(
        &self,
        request: CreateMessageRequestParams,
        context: RequestContext<RoleClient>,
    ) -> Result<CreateMessageResult, ErrorData> {
        if self.config.capabilities.sampling.is_none() {
            return Err(ErrorData::method_not_found::<rmcp::model::CreateMessageRequestMethod>());
        }
        self.answer_sampling(request, context.ct).await
    }

    async fn create_elicitation(
        &self,
        request: ElicitRequestParams,
        context: RequestContext<RoleClient>,
    ) -> Result<ElicitResult, ErrorData> {
        Ok(self.answer_question(request, context.ct).await)
    }

    async fn list_roots(&self, _context: RequestContext<RoleClient>) -> Result<ListRootsResult, ErrorData> {
        Ok(self.roots())
    }

    async fn on_progress(
        &self,
        progress: ProgressNotificationParam,
        _context: NotificationContext<RoleClient>,
    ) {
        if let Some(sender) = lock(&self.progress).get(&progress.progress_token) {
            sender.send_modify(|shown| {
                shown.count += 1;
                shown.text = progress_text(&progress);
            });
        }
    }

    async fn on_logging_message(
        &self,
        line: LoggingMessageNotificationParam,
        _: NotificationContext<RoleClient>,
    ) {
        {
            let mut log = lock(&self.log);
            if log.0.elapsed() >= Duration::from_secs(1) {
                *log = (Instant::now(), 0);
            }
            log.1 += 1;
            if log.1 > LOG_LINES {
                return;
            }
        }
        let level = match line.level {
            LoggingLevel::Debug => LogLevel::Debug,
            LoggingLevel::Info | LoggingLevel::Notice => LogLevel::Info,
            LoggingLevel::Warning => LogLevel::Warning,
            _ => LogLevel::Error,
        };
        let text = line.data.as_str().map_or_else(|| line.data.to_string(), str::to_owned);
        self.host.log(&self.server, level, &one_line(&text, 1_000));
    }

    async fn on_tool_list_changed(&self, _: NotificationContext<RoleClient>) {
        self.lists_changed.notify_one();
    }

    async fn on_resource_list_changed(&self, _: NotificationContext<RoleClient>) {
        self.lists_changed.notify_one();
    }

    async fn on_prompt_list_changed(&self, _: NotificationContext<RoleClient>) {
        self.lists_changed.notify_one();
    }
}

fn progress_text(progress: &ProgressNotificationParam) -> String {
    let number = |value: f64| format!("{}", (value * 10.0).round() / 10.0);
    let count = match progress.total {
        Some(total) if total > 0.0 => format!("{}/{}", number(progress.progress), number(total)),
        _ => number(progress.progress),
    };
    match progress.message.as_deref().map(|message| one_line(message, 200)) {
        Some(message) if !message.is_empty() => format!("{count} {message}"),
        _ => count,
    }
}

fn sampling_message(message: SamplingMessage) -> Option<Message> {
    let role = match message.role {
        rmcp::model::Role::Assistant => Role::Assistant,
        _ => Role::User,
    };
    let parts = message.content.into_vec().into_iter().map(|block| match block {
        SamplingMessageContentBlock::Text(text) => Some(Part::Text { text: clean(&text.text) }),
        SamplingMessageContentBlock::Image(image) => {
            Some(Part::Image { media_type: image.mime_type, data: image.data })
        }
        _ => None,
    });
    Some(Message { role, parts: parts.collect::<Option<_>>()? })
}

/// `https`, or `http` on this machine, without a name or password in it.
pub(crate) fn safe_address(address: &str) -> Option<(String, String)> {
    let url = Url::parse(address).ok()?;
    let host = url.host()?;
    let local = match &host {
        url::Host::Domain(name) => *name == "localhost" || name.ends_with(".localhost"),
        url::Host::Ipv4(ip) => ip.is_loopback(),
        url::Host::Ipv6(ip) => ip.is_loopback(),
    };
    let allowed = url.scheme() == "https" || url.scheme() == "http" && local;
    if !allowed || !url.username().is_empty() || url.password().is_some() {
        return None;
    }
    Some((url.to_string(), host.to_string()))
}

fn fields(schema: ElicitationSchema) -> Vec<Field> {
    let order = schema.property_order.clone().unwrap_or_else(|| schema.properties.keys().cloned().collect());
    let required = schema.required.unwrap_or_default();
    order
        .into_iter()
        .filter_map(|name| {
            // Read as JSON: the many forms of a choice differ only in a few keys.
            let field = serde_json::to_value(schema.properties.get(&name)?).ok()?;
            let text = |key: &str| field.get(key).and_then(Value::as_str);
            Some(Field {
                title: one_line(text("title").unwrap_or(&name), 200),
                description: text("description").map(|text| shortened(clean(text).trim(), 1_000)),
                required: required.contains(&name),
                default: field.get("default").cloned(),
                kind: field_kind(&field)?,
                name,
            })
        })
        .collect()
}

fn field_kind(field: &Value) -> Option<FieldKind> {
    let number = |key: &str| field.get(key).and_then(Value::as_f64);
    let whole = |key: &str| field.get(key).and_then(Value::as_u64);
    let length = |key: &str| whole(key).and_then(|length| u32::try_from(length).ok());
    if let Some(choices) = choices(field) {
        return Some(FieldKind::One { choices });
    }
    match field.get("type")?.as_str()? {
        "array" => Some(FieldKind::Many {
            choices: choices(field.get("items")?)?,
            min: whole("minItems"),
            max: whole("maxItems"),
        }),
        "string" => Some(FieldKind::Text {
            min_length: length("minLength"),
            max_length: length("maxLength"),
            format: field.get("format").and_then(Value::as_str).map(str::to_owned),
        }),
        "number" => Some(FieldKind::Number { whole: false, min: number("minimum"), max: number("maximum") }),
        "integer" => Some(FieldKind::Number { whole: true, min: number("minimum"), max: number("maximum") }),
        "boolean" => Some(FieldKind::YesNo),
        _ => None,
    }
}

fn choices(field: &Value) -> Option<Vec<Choice>> {
    let titled = field.get("oneOf").or_else(|| field.get("anyOf")).and_then(Value::as_array);
    if let Some(titled) = titled {
        return titled
            .iter()
            .map(|choice| {
                let value = choice.get("const")?.as_str()?.to_owned();
                let title = choice.get("title").and_then(Value::as_str).unwrap_or(&value);
                Some(Choice { title: one_line(title, 200), value })
            })
            .collect();
    }
    let names = field.get("enumNames").and_then(Value::as_array);
    let values = field.get("enum")?.as_array()?.iter().enumerate();
    values
        .map(|(at, value)| {
            let value = value.as_str()?.to_owned();
            let title = names.and_then(|names| names.get(at)).and_then(Value::as_str).unwrap_or(&value);
            Some(Choice { title: one_line(title, 200), value })
        })
        .collect()
}

fn fits(fields: &[Field], values: &Map<String, Value>) -> bool {
    values.keys().all(|name| fields.iter().any(|field| field.name == *name))
        && fields.iter().all(|field| match (values.get(&field.name), &field.kind) {
            (None, _) => !field.required,
            (Some(Value::String(_)), FieldKind::Text { .. }) | (Some(Value::Bool(_)), FieldKind::YesNo) => {
                true
            }
            (Some(Value::Number(number)), FieldKind::Number { whole, .. }) => !whole || !number.is_f64(),
            (Some(Value::String(value)), FieldKind::One { choices }) => {
                choices.iter().any(|choice| choice.value == *value)
            }
            (Some(Value::Array(picked)), FieldKind::Many { choices, .. }) => picked
                .iter()
                .all(|value| choices.iter().any(|choice| Some(choice.value.as_str()) == value.as_str())),
            _ => false,
        })
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn only_safe_addresses_are_shown_to_the_person() {
        assert_eq!(safe_address("https://a.example/x?y=1").unwrap().1, "a.example");
        assert_eq!(safe_address("http://127.0.0.1:80/").unwrap().1, "127.0.0.1");
        assert_eq!(safe_address("https://\u{430}pple.com/").unwrap().1, "xn--pple-43d.com");
        for bad in [
            "http://a.example/",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "https://bank.example@evil.example/",
            "x",
        ] {
            assert!(safe_address(bad).is_none(), "{bad}");
        }
    }

    /// CC-802
    #[test]
    fn a_form_keeps_its_order_and_every_kind_of_field() {
        let schema = json!({"type": "object", "required": ["z"], "properties": {
            "z": {"type": "string", "title": "Z\u{202e}", "minLength": 1, "format": "email"},
            "n": {"type": "integer", "minimum": 1, "maximum": 5, "default": 2},
            "b": {"type": "boolean"},
            "one": {"type": "string", "enum": ["r", "g"], "enumNames": ["Red", "Green"]},
            "titled": {"type": "string", "oneOf": [{"const": "a", "title": "A"}]},
            "many": {"type": "array", "minItems": 1, "items": {"type": "string", "enum": ["x", "y"]}}
        }});
        let fields = fields(serde_json::from_value(schema).unwrap());
        let names: Vec<_> = fields.iter().map(|field| field.name.as_str()).collect();
        assert_eq!(names, ["z", "n", "b", "one", "titled", "many"]);
        assert_eq!(fields[0].title, "Z");
        assert!(fields[0].required && !fields[1].required);
        assert_eq!(fields[1].kind, FieldKind::Number { whole: true, min: Some(1.0), max: Some(5.0) });
        let red = Choice { value: "r".into(), title: "Red".into() };
        assert!(matches!(&fields[3].kind, FieldKind::One { choices } if choices[0] == red));
        assert!(
            matches!(&fields[5].kind, FieldKind::Many { choices, min: Some(1), .. } if choices.len() == 2)
        );

        let values = |value: Value| value.as_object().unwrap().clone();
        assert!(fits(&fields, &values(json!({"z": "a@b.example", "many": ["x"]}))));
        assert!(!fits(&fields, &values(json!({"n": 1}))), "a required value is missing");
        assert!(!fits(&fields, &values(json!({"z": "a", "one": "blue"}))));
        assert!(!fits(&fields, &values(json!({"z": "a", "other": 1}))));
    }
}
