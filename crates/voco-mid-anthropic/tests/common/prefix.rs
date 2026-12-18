use serde_json::Value;
use voco_mid_anthropic::{AnthropicConfig, AnthropicMid};

use super::spec::*;

pub async fn bodies(config: AnthropicConfig, texts: [(&str, bool); 2]) -> [String; 2] {
    let server = serve_each(vec![answer(), answer()]).await;
    let mut config = config;
    config.base_url = server.url();
    let mid = AnthropicMid::new(config).expect("build");
    for (turn, (text, speculative_run)) in texts.into_iter().enumerate() {
        let event = if speculative_run {
            speculative(turn as u64, text)
        } else {
            final_text(turn as u64, text)
        };
        run_one(&mid, event).await;
    }
    [
        server.request_nth(0).await.expect("first").body,
        server.request_nth(1).await.expect("second").body,
    ]
}

pub fn split_at_user_text<'a>(body: &'a str, text: &str) -> (&'a str, &'a str) {
    let needle = json_string(text);
    let at = body.rfind(&needle).expect("user text in body");
    (&body[..at], &body[at + needle.len()..])
}

pub fn json_string(text: &str) -> String {
    Value::String(text.into()).to_string()
}
