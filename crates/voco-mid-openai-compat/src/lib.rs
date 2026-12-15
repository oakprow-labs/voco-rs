//! OpenAI-compatible chat completions streaming as a voco `Mid`.

use futures::StreamExt;
use voco_core::{CancelToken, Capabilities, Error, Event, EventStream, Mid, MidInput, MidOutput};

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct OpenAiCompatConfig {
    pub base_url: String,
    pub model: String,
    pub api_key: Option<String>,
    pub system: Option<String>,
}

impl OpenAiCompatConfig {
    pub fn new(base_url: impl Into<String>, model: impl Into<String>) -> Self {
        Self {
            base_url: base_url.into(),
            model: model.into(),
            api_key: None,
            system: None,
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
}

pub struct OpenAiCompatMid {
    config: OpenAiCompatConfig,
}

impl OpenAiCompatMid {
    pub fn new(config: OpenAiCompatConfig) -> Result<Self, Error> {
        Ok(Self { config })
    }

    pub fn config(&self) -> &OpenAiCompatConfig {
        &self.config
    }
}

impl Mid for OpenAiCompatMid {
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
