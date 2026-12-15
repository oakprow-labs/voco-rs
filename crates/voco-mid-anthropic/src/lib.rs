//! Anthropic Messages SSE streaming as a voco `Mid`.

use futures::StreamExt;
use voco_core::{CancelToken, Capabilities, Error, Event, EventStream, Mid, MidInput, MidOutput};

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
}

pub struct AnthropicMid {
    config: AnthropicConfig,
}

impl AnthropicMid {
    pub fn new(config: AnthropicConfig) -> Result<Self, Error> {
        Ok(Self { config })
    }

    pub fn config(&self) -> &AnthropicConfig {
        &self.config
    }
}

impl Mid for AnthropicMid {
    fn capabilities(&self) -> Capabilities {
        Capabilities::default().takes_text(true).emits_text(true)
    }

    fn run(
        &self,
        _input: futures::stream::BoxStream<'static, Event<MidInput>>,
        _cancel: CancelToken,
    ) -> EventStream<MidOutput> {
        futures::stream::once(async {
            Err::<Event<MidOutput>, _>(Error::Unsupported("not implemented".into()))
        })
        .boxed()
    }
}
