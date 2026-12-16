//! Anthropic Messages SSE streaming as a voco `Mid`.

mod run;
mod sse;

use futures::stream::BoxStream;
use serde_json::{Value, json};
use voco_core::{
    CancelToken, Capabilities, Error, Event, EventStream, Mid, MidInput, MidOutput, Usage,
};

use run::{Client, Item, Protocol, Request};

pub const DEFAULT_API_VERSION: &str = "2026-10-21";
pub const DEFAULT_MAX_TOKENS: u32 = 1024;

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct AnthropicConfig {
    pub base_url: String,
    pub model: String,
    pub api_key: Option<String>,
    pub system: Option<String>,
    pub max_tokens: u32,
    pub api_version: String,
    pub can_speculate: bool,
}

impl AnthropicConfig {
    pub fn new(base_url: impl Into<String>, model: impl Into<String>) -> Self {
        Self {
            base_url: base_url.into(),
            model: model.into(),
            api_key: None,
            system: None,
            max_tokens: DEFAULT_MAX_TOKENS,
            api_version: DEFAULT_API_VERSION.into(),
            can_speculate: false,
        }
    }

    pub fn api_key(mut self, key: impl Into<String>) -> Self {
        self.api_key = Some(key.into());
        self
    }

    pub fn max_tokens(mut self, max_tokens: u32) -> Self {
        self.max_tokens = max_tokens;
        self
    }

    pub fn api_version(mut self, version: impl Into<String>) -> Self {
        self.api_version = version.into();
        self
    }

    pub fn system(mut self, system: impl Into<String>) -> Self {
        self.system = Some(system.into());
        self
    }

    pub fn can_speculate(mut self, value: bool) -> Self {
        self.can_speculate = value;
        self
    }
}

pub struct AnthropicMid {
    config: AnthropicConfig,
    client: Client,
}

impl AnthropicMid {
    pub fn new(config: AnthropicConfig) -> Result<Self, Error> {
        let client = run::client(&config.base_url)?;
        Ok(Self { config, client })
    }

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
            move |text| build_request(&config, text),
            Events::default(),
        )
    }
}

fn build_request(config: &AnthropicConfig, text: String) -> Request {
    let mut body = json!({
        "model": config.model,
        "max_tokens": config.max_tokens,
        "stream": true,
        "messages": [{"role": "user", "content": text}],
    });
    if let Some(system) = &config.system {
        body["system"] = json!(system);
    }
    let mut headers = vec![
        ("content-type", "application/json".to_owned()),
        ("anthropic-version", config.api_version.clone()),
    ];
    if let Some(key) = &config.api_key {
        headers.push(("x-api-key", key.clone()));
    }
    Request {
        uri: format!("{}/v1/messages", config.base_url.trim_end_matches('/')),
        headers,
        body: body.to_string(),
    }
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

fn error_message(error: &Value) -> String {
    match (error["type"].as_str(), error["message"].as_str()) {
        (Some(kind), Some(message)) => format!("{kind}: {message}"),
        (None, Some(message)) => message.to_owned(),
        _ => error.to_string(),
    }
}
