use serde_json::Value;
use voco_mid_openai_compat::{OpenAiCompatConfig, OpenAiCompatMid};

use super::spec::*;
use super::*;

pub async fn bodies(config: OpenAiCompatConfig, texts: [(&str, bool); 2]) -> [String; 2] {
    let server = serve_each(vec![answer(), answer()]).await;
    let mut config = config;
    config.base_url = format!("{}/v1", server.url());
    let mid = OpenAiCompatMid::new(config).expect("build");
    for (turn, (text, is_speculative)) in texts.into_iter().enumerate() {
        let event = if is_speculative {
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

pub async fn body_of(config: OpenAiCompatConfig) -> String {
    let server = serve(answer()).await;
    let mut config = config;
    config.base_url = format!("{}/v1", server.url());
    let mid = OpenAiCompatMid::new(config).expect("build");
    run_one(&mid, final_text(7, QUESTION)).await;
    server.request().await.expect("request").body
}

pub fn json_string(text: &str) -> String {
    Value::String(text.into()).to_string()
}
