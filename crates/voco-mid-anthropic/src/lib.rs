//! Anthropic Messages SSE streaming as a voco `Mid`.

mod address;
mod hidden;
mod run;
mod sse;

use std::fmt;

use futures::stream::BoxStream;
use serde_json::{Value, json};
use voco_core::{
    CancelToken, Capabilities, Error, Event, EventStream, History, HistoryEntry, Mid, MidInput,
    MidOutput, Role, Usage,
};

use hidden::HIDDEN;
use run::{Client, Item, Protocol, Request};

/// The `anthropic-version` header value sent unless [`AnthropicConfig::api_version`] sets another.
pub const DEFAULT_API_VERSION: &str = "2026-10-21";
/// The `max_tokens` value sent unless [`AnthropicConfig::max_tokens`] sets another.
pub const DEFAULT_MAX_TOKENS: u32 = 1024;
/// The `max_event_bytes` value used unless [`AnthropicConfig::max_event_bytes`] sets another: 1 MiB.
pub const DEFAULT_MAX_EVENT_BYTES: usize = 1 << 20;

/// Settings for an [`AnthropicMid`]. Start from [`AnthropicConfig::new`] and chain the setters.
///
/// `Debug` shows whether there is an [`api_key`](Self::api_key), but not the key. In [`base_url`](Self::base_url) it hides what stands before an `@` and after a `?`.
#[derive(Clone)]
#[non_exhaustive]
pub struct AnthropicConfig {
    /// The server address without the `/v1/messages` path, such as `https://api.anthropic.com`. An `http://` address skips TLS.
    pub base_url: String,
    /// The model name sent in the request body.
    pub model: String,
    /// The API key, sent in the `x-api-key` header. No header is sent when it is `None`.
    pub api_key: Option<String>,
    /// The system prompt sent with each request. None is sent when it is `None`.
    pub system: Option<String>,
    /// The `max_tokens` value sent with each request. The model cuts off a reply that would be longer, and the run does not tell.
    pub max_tokens: u32,
    /// The `anthropic-version` header value.
    pub api_version: String,
    /// Whether the [`Mid`] reports that it can handle speculative input, in its [`Capabilities`].
    pub can_speculate: bool,
    /// Earlier turns sent before the user text and before any [`MidInput::History`], in order. Entries with no text are left out.
    pub history: Vec<HistoryEntry>,
    /// Tool definitions sent as given, in this order, before the system prompt. Each is a Messages API `tools` entry.
    pub tools: Vec<Value>,
    /// The longest SSE line and the longest SSE event (its `data` values joined with `\n`) accepted, in bytes. A stream past either ends the run with [`MidOutput::Error`].
    pub max_event_bytes: usize,
}

impl AnthropicConfig {
    /// Settings for `model` at `base_url`, with no key or system prompt, [`DEFAULT_MAX_TOKENS`], [`DEFAULT_API_VERSION`] and no speculation.
    pub fn new(base_url: impl Into<String>, model: impl Into<String>) -> Self {
        Self {
            base_url: base_url.into(),
            model: model.into(),
            api_key: None,
            system: None,
            max_tokens: DEFAULT_MAX_TOKENS,
            api_version: DEFAULT_API_VERSION.into(),
            can_speculate: false,
            history: Vec::new(),
            tools: Vec::new(),
            max_event_bytes: DEFAULT_MAX_EVENT_BYTES,
        }
    }

    /// Sets the API key sent in the `x-api-key` header.
    pub fn api_key(mut self, key: impl Into<String>) -> Self {
        self.api_key = Some(key.into());
        self
    }

    /// Sets the `max_tokens` value sent with each request.
    pub fn max_tokens(mut self, max_tokens: u32) -> Self {
        self.max_tokens = max_tokens;
        self
    }

    /// Sets the `anthropic-version` header value.
    pub fn api_version(mut self, version: impl Into<String>) -> Self {
        self.api_version = version.into();
        self
    }

    /// Sets the system prompt sent with each request.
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

impl AnthropicConfig {
    /// Sets the earlier turns sent before the user text. With history or tools, the request carries one cache breakpoint on the last block before the user text.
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

impl fmt::Debug for AnthropicConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            base_url,
            model,
            api_key,
            system,
            max_tokens,
            api_version,
            can_speculate,
            history,
            tools,
            max_event_bytes,
        } = self;
        f.debug_struct("AnthropicConfig")
            .field("base_url", &hidden::address(base_url))
            .field("model", model)
            .field("api_key", &api_key.as_ref().map(|_| HIDDEN))
            .field("system", system)
            .field("max_tokens", max_tokens)
            .field("api_version", api_version)
            .field("can_speculate", can_speculate)
            .field("history", history)
            .field("tools", tools)
            .field("max_event_bytes", max_event_bytes)
            .finish()
    }
}

/// A [`Mid`] that sends each user text to the Anthropic Messages API as a streaming request and yields the reply as text deltas and a final usage count.
///
/// A [`MidInput::History`] before the text is sent as messages before it. Neighbours of one role in it stay apart, as the API combines them itself.
///
/// A reply that the model refused (`stop_reason` `refusal`) ends in [`MidOutput::Error`], which names the reason. Text that came before it is not an answer. A reply that was cut off, at [`max_tokens`](AnthropicConfig::max_tokens) or because the context window is full, ends in [`MidOutput::Done`] like a whole one.
///
/// A run has no time limit of its own, because a model may think for long: it waits for as long as the server keeps the connection open. The caller must set a limit, and end the run with its [`CancelToken`] or drop the stream. Only the body of an answer with an error status is read for no longer than 1 s.
pub struct AnthropicMid {
    config: AnthropicConfig,
    client: Client,
}

impl AnthropicMid {
    /// Builds a mid for `config`. Fails with [`Error::Unsupported`] if no request can be sent to its `base_url`, such as without the name of a server or with a port above 65535, and if that address has a user name, a password, a query or a fragment in it. The error does not repeat the address. Fails with [`Error::Backend`] if the HTTP client cannot be set up, such as when the system root certificates cannot be loaded for an `https://` address.
    pub fn new(config: AnthropicConfig) -> Result<Self, Error> {
        address::check(&endpoint(&config))?;
        let client = run::client(&config.base_url)?;
        Ok(Self { config, client })
    }

    /// The settings this mid was built with.
    pub fn config(&self) -> &AnthropicConfig {
        &self.config
    }
}

impl Mid for AnthropicMid {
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
            Events::default(),
        )
    }
}

fn endpoint(config: &AnthropicConfig) -> String {
    format!("{}/v1/messages", config.base_url.trim_end_matches('/'))
}

fn build_request(config: &AnthropicConfig, history: &History, text: String) -> Request {
    let history = history.entries();
    let nothing_before = config.history.is_empty() && spoken(history).next().is_none();
    let body = if config.tools.is_empty() && nothing_before {
        plain_body(config, text)
    } else {
        prefix_body(config, history, &text)
    };
    let mut headers = vec![
        ("content-type", "application/json".to_owned()),
        ("anthropic-version", config.api_version.clone()),
    ];
    if let Some(key) = &config.api_key {
        headers.push(("x-api-key", key.clone()));
    }
    Request {
        uri: endpoint(config),
        headers,
        body,
    }
}

fn plain_body(config: &AnthropicConfig, text: String) -> String {
    let mut body = json!({
        "model": config.model,
        "max_tokens": config.max_tokens,
        "stream": true,
        "messages": [{"role": "user", "content": text}],
    });
    if let Some(system) = &config.system {
        body["system"] = json!(system);
    }
    body.to_string()
}

/// Lays the body out as options, tools, system, the config's history, `history`, then the user text, with the cache breakpoint on the last block before the text.
fn prefix_body(config: &AnthropicConfig, history: &[HistoryEntry], text: &str) -> String {
    let breakpoint = json!({"type": "ephemeral"});
    let mut tools = config.tools.clone();
    let mut system = config
        .system
        .as_ref()
        .map(|s| json!({"type": "text", "text": s}));
    let mut turns: Vec<(&str, Value)> = spoken(&config.history)
        .chain(spoken(history))
        .map(|(role, text)| (role, json!(text)))
        .collect();
    if let Some((_, content)) = turns.last_mut() {
        *content = json!([{"type": "text", "text": content.take(), "cache_control": breakpoint}]);
    } else if let Some(block) = system.as_mut() {
        block["cache_control"] = breakpoint;
    } else if let Some(tool) = tools.last_mut().and_then(Value::as_object_mut) {
        tool.insert("cache_control".into(), breakpoint);
    }
    turns.push(("user", json!(text)));
    let messages: Vec<String> = turns
        .iter()
        .map(|(role, content)| format!(r#"{{"role":{},"content":{}}}"#, json!(role), content))
        .collect();
    let system = system.map_or_else(String::new, |block| format!(r#""system":[{block}],"#));
    let tools = if tools.is_empty() {
        String::new()
    } else {
        format!(r#""tools":{},"#, Value::Array(tools))
    };
    format!(
        r#"{{"model":{},"max_tokens":{},"stream":true,{tools}{system}"messages":[{}]}}"#,
        json!(config.model),
        config.max_tokens,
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

#[derive(Default)]
struct Events {
    usage: Usage,
}

impl Protocol for Events {
    fn handle(&mut self, payload: &str) -> Item {
        let event: Value = match serde_json::from_str(payload) {
            Ok(event) => event,
            Err(e) => return Item::Fail(format!("malformed stream event: {e}")),
        };
        match event["type"].as_str() {
            Some("message_start") => {
                self.usage.input_tokens = event["message"]["usage"]["input_tokens"]
                    .as_u64()
                    .unwrap_or(0);
                Item::Skip
            }
            Some("content_block_delta") if event["delta"]["type"] == "text_delta" => {
                match event["delta"]["text"].as_str() {
                    Some(text) if !text.is_empty() => Item::Text(text.to_owned()),
                    _ => Item::Skip,
                }
            }
            Some("message_delta") => {
                let delta = &event["delta"];
                if delta["stop_reason"] == "refusal" {
                    return Item::Fail(refusal(&delta["stop_details"]));
                }
                if let Some(tokens) = event["usage"]["output_tokens"].as_u64() {
                    self.usage.output_tokens = tokens;
                }
                Item::Skip
            }
            Some("message_stop") => Item::Done(self.usage),
            Some("error") => Item::Fail(error_message(&event["error"])),
            _ => Item::Skip,
        }
    }
}

/// Says that the model refused, with the category and the explanation if the API gives them.
fn refusal(details: &Value) -> String {
    let mut message = "the model refused to answer (stop_reason refusal)".to_owned();
    for given in [&details["category"], &details["explanation"]] {
        if let Some(text) = given.as_str() {
            message.push_str(": ");
            message.push_str(text);
        }
    }
    message
}

fn error_message(error: &Value) -> String {
    match (error["type"].as_str(), error["message"].as_str()) {
        (Some(kind), Some(message)) => format!("{kind}: {message}"),
        (None, Some(message)) => message.to_owned(),
        _ => error.to_string(),
    }
}
