//! OpenAI-compatible chat completions streaming as a voco `Mid`.

mod run;
mod sse;

use futures::stream::BoxStream;
use serde_json::{Value, json};
use voco_core::{
    CancelToken, Capabilities, Error, Event, EventStream, Mid, MidInput, MidOutput, Usage,
};

use run::{Client, Item, Protocol, Request};

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct OpenAiCompatConfig {
    pub base_url: String,
    pub model: String,
    pub api_key: Option<String>,
    pub system: Option<String>,
    pub can_speculate: bool,
}

impl OpenAiCompatConfig {
    pub fn new(base_url: impl Into<String>, model: impl Into<String>) -> Self {
        Self {
            base_url: base_url.into(),
            model: model.into(),
            api_key: None,
            system: None,
            can_speculate: false,
        }
    }

    pub fn api_key(mut self, key: impl Into<String>) -> Self {
        self.api_key = Some(key.into());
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

pub struct OpenAiCompatMid {
    config: OpenAiCompatConfig,
    client: Client,
}

impl OpenAiCompatMid {
    pub fn new(config: OpenAiCompatConfig) -> Result<Self, Error> {
        let client = run::client(&config.base_url)?;
        Ok(Self { config, client })
    }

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
            move |text| build_request(&config, text),
            Chunks::default(),
        )
    }
}

fn build_request(config: &OpenAiCompatConfig, text: String) -> Request {
    let mut messages = Vec::new();
    if let Some(system) = &config.system {
        messages.push(json!({"role": "system", "content": system}));
    }
    messages.push(json!({"role": "user", "content": text}));
    let body = json!({
        "model": config.model,
        "messages": messages,
        "stream": true,
        "stream_options": {"include_usage": true},
    });
    let mut headers = vec![("content-type", "application/json".to_owned())];
    if let Some(key) = &config.api_key {
        headers.push(("authorization", format!("Bearer {key}")));
    }
    Request {
        uri: format!("{}/chat/completions", config.base_url.trim_end_matches('/')),
        headers,
        body: body.to_string(),
    }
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
