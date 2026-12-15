#![allow(clippy::expect_used)]

mod common;

use std::process::Command;

use common::*;
use voco_core::Error;
use voco_mid_openai_compat::{OpenAiCompatConfig, OpenAiCompatMid};

const CHILD: &str = "VOCO_NO_ROOTS_CHILD";

fn without_roots(test: &str) -> bool {
    if std::env::var_os(CHILD).is_some() {
        return true;
    }
    let empty = std::env::temp_dir().join(format!("voco-no-roots-{}-{test}", std::process::id()));
    std::fs::write(&empty, "").expect("empty cert file");
    let output = Command::new(std::env::current_exe().expect("test exe"))
        .args(["--exact", test, "--nocapture"])
        .env(CHILD, "1")
        .env("SSL_CERT_FILE", &empty)
        .env_remove("SSL_CERT_DIR")
        .output()
        .expect("spawn test");
    std::fs::remove_file(&empty).expect("remove cert file");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.contains("1 passed"),
        "{stdout}{}",
        String::from_utf8_lossy(&output.stderr)
    );
    false
}

#[tokio::test]
async fn http_base_url_works_without_root_certificates() {
    if !without_roots("http_base_url_works_without_root_certificates") {
        return;
    }
    let server = serve(vec![chunk("ok"), done()]).await;
    let out = collect(&mid(&server), "hi").await;
    assert_eq!(texts(&out), ["ok"]);
}

#[tokio::test]
async fn https_base_url_without_root_certificates_is_a_backend_error() {
    if !without_roots("https_base_url_without_root_certificates_is_a_backend_error") {
        return;
    }
    let config = OpenAiCompatConfig::new("https://api.example.com/v1", "m");
    match OpenAiCompatMid::new(config).err() {
        Some(Error::Backend(message)) => {
            assert!(message.contains("root certificates"), "{message}")
        }
        other => panic!("expected Error::Backend, got {other:?}"),
    }
}
