//! OpenAI-compatible chat completions streaming as a voco `Mid`.

mod hidden;
mod run;
mod sse;

use std::fmt;

use futures::stream::BoxStream;
use hyper::Uri;
use serde_json::{Value, json};
use voco_core::{
    CancelToken, Capabilities, Error, Event, EventStream, History, HistoryEntry, Mid, MidInput,
    MidOutput, Role, Usage,
};

use hidden::HIDDEN;
use run::{Client, Item, Protocol, Request};

/// The `max_event_bytes` value used unless [`OpenAiCompatConfig::max_event_bytes`] sets another: 1 MiB.
pub const DEFAULT_MAX_EVENT_BYTES: usize = 1 << 20;

/// Settings for an [`OpenAiCompatMid`]. Start from [`OpenAiCompatConfig::new`] and chain the setters.
///
/// `Debug` shows whether there is an [`api_key`](Self::api_key), but not the key. In [`base_url`](Self::base_url) it hides what stands before an `@` and after a `?`.
#[derive(Clone)]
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
    /// Earlier turns sent before the user text and before any [`MidInput::History`], in order. Entries with no text are left out.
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

impl fmt::Debug for OpenAiCompatConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            base_url,
            model,
            api_key,
            system,
            can_speculate,
            history,
            tools,
            max_event_bytes,
        } = self;
        f.debug_struct("OpenAiCompatConfig")
            .field("base_url", &hidden::address(base_url))
            .field("model", model)
            .field("api_key", &api_key.as_ref().map(|_| HIDDEN))
            .field("system", system)
            .field("can_speculate", can_speculate)
            .field("history", history)
            .field("tools", tools)
            .field("max_event_bytes", max_event_bytes)
            .finish()
    }
}

/// A [`Mid`] that sends each user text to an OpenAI-compatible chat completions endpoint as a streaming request and yields the reply as text deltas and a final usage count.
///
/// A [`MidInput::History`] before the text is sent as messages before it. Neighbours of one role in it are joined with a newline, also with the text to answer, because some models refuse two messages of one role in a row.
///
/// A run has no time limit of its own, because a model may think for long: it waits for as long as the server keeps the connection open. The caller must set a limit, and end the run with its [`CancelToken`] or drop the stream. Only the body of an answer with an error status is read for no longer than 1 s.
pub struct OpenAiCompatMid {
    config: OpenAiCompatConfig,
    client: Client,
}

impl OpenAiCompatMid {
    /// Builds a mid for `config`. Fails with [`Error::Unsupported`] if no request can be sent to its `base_url`, and with [`Error::Backend`] if the HTTP client cannot be set up, such as when the system root certificates cannot be loaded for an `https://` address.
    pub fn new(config: OpenAiCompatConfig) -> Result<Self, Error> {
        check_address(&endpoint(&config))?;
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
            move |history, text| build_request(&config, &history, text),
            Chunks::default(),
        )
    }
}

fn endpoint(config: &OpenAiCompatConfig) -> String {
    format!("{}/chat/completions", config.base_url.trim_end_matches('/'))
}

/// Checks that a request can be sent to `address`. The error does not repeat it, because it may hold a password.
fn check_address(address: &str) -> Result<(), Error> {
    let refuse = |why: &str| Error::Unsupported(format!("the server address is not valid: {why}"));
    let uri = Uri::try_from(address).map_err(|e| refuse(&e.to_string()))?;
    let (Some("http" | "https"), Some(authority)) = (uri.scheme_str(), uri.authority()) else {
        return Err(refuse("it does not start with http:// or https://"));
    };
    let host = authority.host();
    if host.is_empty() {
        return Err(refuse("it names no server"));
    }
    let server = authority.as_str().rsplit('@').next().unwrap_or_default();
    let port = server.strip_prefix(host).unwrap_or_default();
    // The client would use port 80 or 443 instead.
    if !matches!(port, "" | ":") && authority.port().is_none() {
        return Err(refuse("its port is not a number up to 65535"));
    }
    Ok(())
}

fn build_request(config: &OpenAiCompatConfig, history: &History, text: String) -> Request {
    let history = history.entries();
    let nothing_before = config.history.is_empty() && spoken(history).next().is_none();
    let body = if config.tools.is_empty() && nothing_before {
        plain_body(config, text)
    } else {
        prefix_body(config, history, &text)
    };
    let mut headers = vec![("content-type", "application/json".to_owned())];
    if let Some(key) = &config.api_key {
        headers.push(("authorization", format!("Bearer {key}")));
    }
    Request {
        uri: endpoint(config),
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

/// Lays the body out as options, tools, system, the config's history, `history`, then the user text, so a speculative and a final request share every byte before it.
fn prefix_body(config: &OpenAiCompatConfig, history: &[HistoryEntry], text: &str) -> String {
    let mut messages = Vec::new();
    if let Some(system) = &config.system {
        messages.push(message("system", system));
    }
    messages.extend(spoken(&config.history).map(|(role, text)| message(role, text)));
    let mut turns: Vec<(&str, String)> = Vec::new();
    for (role, text) in spoken(history).chain([("user", text)]) {
        match turns.last_mut() {
            Some((last, joined)) if *last == role => {
                joined.push('\n');
                joined.push_str(text);
            }
            _ => turns.push((role, text.to_owned())),
        }
    }
    messages.extend(turns.iter().map(|(role, text)| message(role, text)));
    // Some servers refuse an empty list.
    let tools = if config.tools.is_empty() {
        String::new()
    } else {
        format!(r#""tools":{},"#, Value::Array(config.tools.clone()))
    };
    format!(
        r#"{{"model":{},"stream":true,"stream_options":{{"include_usage":true}},{tools}"messages":[{}]}}"#,
        json!(config.model),
        messages.join(",")
    )
}

/// The role and text of each entry that has text.
fn spoken(entries: &[HistoryEntry]) -> impl Iterator<Item = (&'static str, &str)> {
    let spoken = entries.iter().filter(|entry| !entry.text.is_empty());
    spoken.map(|entry| {
        let role = match entry.role {
            Role::User => "user",
            _ => "assistant",
        };
        (role, entry.text.as_str())
    })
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
