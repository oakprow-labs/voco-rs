//! OpenAI-compatible chat completions streaming as a voco `Mid`.

mod run;
mod sse;

use futures::stream::BoxStream;
use serde_json::{Value, json};
use voco_core::{
    CancelToken, Capabilities, Error, Event, EventStream, HistoryEntry, Mid, MidInput, MidOutput,
    Role, Usage,
};

use run::{Client, Item, Protocol, Request};

/// The `max_event_bytes` value used unless [`OpenAiCompatConfig::max_event_bytes`] sets another: 1 MiB.
pub const DEFAULT_MAX_EVENT_BYTES: usize = 1 << 20;

/// Settings for an [`OpenAiCompatMid`]. Start from [`OpenAiCompatConfig::new`] and chain the setters.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct OpenAiCompatConfig {
    /// The server address without the `/chat/completions` path, such as `https://api.openai.com/v1`. An `http://` address skips TLS.
    pub base_url: String,
    /// The model name sent in the request body.
    pub model: String,
    /// The API key, sent as a bearer token in the `authorization` header. No header is sent when it is `None`.
    pub api_key: Option<String>,
    /// The system prompt, sent as a `system` message before the user text. None is sent when it is `None`.
    pub system: Option<String>,
    /// Whether the [`Mid`] reports that it can handle speculative input, in its [`Capabilities`].
    pub can_speculate: bool,
    /// Earlier turns sent before the user text, in order. Entries with no text are left out.
    pub history: Vec<HistoryEntry>,
    /// Tool definitions sent as given, in this order, before everything else in the prompt. Each is a chat completions `tools` entry.
    pub tools: Vec<Value>,
    /// The longest SSE line and the longest SSE event (its `data` values joined with `\n`) accepted, in bytes. A stream past either ends the run with [`MidOutput::Error`].
    pub max_event_bytes: usize,
}

impl OpenAiCompatConfig {
    /// Settings for `model` at `base_url`, with no key or system prompt and no speculation.
    pub fn new(base_url: impl Into<String>, model: impl Into<String>) -> Self {
        Self {
            base_url: base_url.into(),
            model: model.into(),
            api_key: None,
            system: None,
            can_speculate: false,
            history: Vec::new(),
            tools: Vec::new(),
            max_event_bytes: DEFAULT_MAX_EVENT_BYTES,
        }
    }

    /// Sets the API key sent as a bearer token.
    pub fn api_key(mut self, key: impl Into<String>) -> Self {
        self.api_key = Some(key.into());
        self
    }

    /// Sets the system prompt sent before the user text.
    pub fn system(mut self, system: impl Into<String>) -> Self {
        self.system = Some(system.into());
        self
    }

    /// Sets whether the [`Mid`] reports that it can handle speculative input.
    pub fn can_speculate(mut self, value: bool) -> Self {
        self.can_speculate = value;
        self
    }
}

impl OpenAiCompatConfig {
    /// Sets the earlier turns sent before the user text.
    pub fn history(mut self, history: impl IntoIterator<Item = HistoryEntry>) -> Self {
        self.history = history.into_iter().collect();
        self
    }

    /// Sets the longest SSE line and event accepted, in bytes ([`DEFAULT_MAX_EVENT_BYTES`] by default). Zero ends every run that sends any `data`.
    pub fn max_event_bytes(mut self, bytes: usize) -> Self {
        self.max_event_bytes = bytes;
        self
    }

    /// Sets the tool definitions. Their order is kept: a request that lists the same tools in another order is a different prompt prefix.
    pub fn tools(mut self, tools: impl IntoIterator<Item = Value>) -> Self {
        self.tools = tools.into_iter().collect();
        self
    }
}

/// A [`Mid`] that sends each user text to an OpenAI-compatible chat completions endpoint as a streaming request and yields the reply as text deltas and a final usage count.
pub struct OpenAiCompatMid {
    config: OpenAiCompatConfig,
    client: Client,
}

impl OpenAiCompatMid {
    /// Builds a mid for `config`. Fails with [`Error::Backend`] if the HTTP client cannot be set up, such as when the system root certificates cannot be loaded for an `https://` address.
    pub fn new(config: OpenAiCompatConfig) -> Result<Self, Error> {
        let client = run::client(&config.base_url)?;
        Ok(Self { config, client })
    }

    /// The settings this mid was built with.
    pub fn config(&self) -> &OpenAiCompatConfig {
        &self.config
    }
}

impl Mid for OpenAiCompatMid {
    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
            .takes_text(true)
            .emits_text(true)
            .can_speculate(self.config.can_speculate)
    }

    fn run(
        &self,
        input: BoxStream<'static, Event<MidInput>>,
        cancel: CancelToken,
    ) -> EventStream<MidOutput> {
        let config = self.config.clone();
        run::run(
            self.client.clone(),
            input,
            cancel,
            self.config.can_speculate,
            self.config.max_event_bytes,
            move |text| build_request(&config, text),
            Chunks::default(),
        )
    }
}

fn build_request(config: &OpenAiCompatConfig, text: String) -> Request {
    let body = if config.tools.is_empty() && config.history.is_empty() {
        plain_body(config, text)
    } else {
        prefix_body(config, &text)
    };
    let mut headers = vec![("content-type", "application/json".to_owned())];
    if let Some(key) = &config.api_key {
        headers.push(("authorization", format!("Bearer {key}")));
    }
    Request {
        uri: format!("{}/chat/completions", config.base_url.trim_end_matches('/')),
        headers,
        body,
    }
}

fn plain_body(config: &OpenAiCompatConfig, text: String) -> String {
    let mut messages = Vec::new();
    if let Some(system) = &config.system {
        messages.push(json!({"role": "system", "content": system}));
    }
    messages.push(json!({"role": "user", "content": text}));
    json!({
        "model": config.model,
        "messages": messages,
        "stream": true,
        "stream_options": {"include_usage": true},
    })
    .to_string()
}

/// Lays the body out as options, tools, system, history, then the user text, so a speculative and a final request share every byte before it.
fn prefix_body(config: &OpenAiCompatConfig, text: &str) -> String {
    let mut messages = Vec::new();
    if let Some(system) = &config.system {
        messages.push(message("system", system));
    }
    for entry in config.history.iter().filter(|e| !e.text.is_empty()) {
        let role = match entry.role {
            Role::User => "user",
            _ => "assistant",
        };
        messages.push(message(role, &entry.text));
    }
    messages.push(message("user", text));
    format!(
        r#"{{"model":{},"stream":true,"stream_options":{{"include_usage":true}},"tools":{},"messages":[{}]}}"#,
        json!(config.model),
        Value::Array(config.tools.clone()),
        messages.join(",")
    )
}

fn message(role: &str, text: &str) -> String {
    format!(r#"{{"role":{},"content":{}}}"#, json!(role), json!(text))
}

#[derive(Default)]
struct Chunks {
    usage: Usage,
}

impl Protocol for Chunks {
    fn handle(&mut self, payload: &str) -> Item {
        if payload.trim() == "[DONE]" {
            return Item::Done(self.usage);
        }
        let chunk: Value = match serde_json::from_str(payload) {
            Ok(chunk) => chunk,
            Err(e) => return Item::Fail(format!("malformed stream chunk: {e}")),
        };
        if let Some(error) = chunk.get("error").filter(|e| !e.is_null()) {
            return Item::Fail(error_message(error));
        }
        if let Some(usage) = chunk.get("usage").filter(|u| u.is_object()) {
            self.usage = Usage::new(
                usage["prompt_tokens"].as_u64().unwrap_or(0),
                usage["completion_tokens"].as_u64().unwrap_or(0),
            );
        }
        match chunk["choices"][0]["delta"]["content"].as_str() {
            Some(text) if !text.is_empty() => Item::Text(text.to_owned()),
            _ => Item::Skip,
        }
    }
}

fn error_message(error: &Value) -> String {
    match (error["type"].as_str(), error["message"].as_str()) {
        (Some(kind), Some(message)) => format!("{kind}: {message}"),
        (None, Some(message)) => message.to_owned(),
        _ => error.to_string(),
    }
}
