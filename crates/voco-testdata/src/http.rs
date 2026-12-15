use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;

use http_body_util::{BodyExt, Empty};
use hyper::body::Bytes;
use hyper::header::{AUTHORIZATION, CONTENT_LENGTH, LOCATION, USER_AGENT};
use hyper::{Method, Request, Uri};
use hyper_rustls::{HttpsConnector, HttpsConnectorBuilder};
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::TokioExecutor;
use rustls::crypto::aws_lc_rs::default_provider;
use rustls::{ClientConfig, RootCertStore};

use crate::{Clip, Dataset, Error, Fetcher};

const DEFAULT_BASE_URL: &str = "https://huggingface.co";
const DEFAULT_MAX_BYTES: u64 = 64 * 1024 * 1024;
const DEFAULT_MAX_REDIRECTS: usize = 5;
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(60);
const REDIRECTS: [u16; 5] = [301, 302, 303, 307, 308];

type HttpClient = Client<HttpsConnector<HttpConnector>, Empty<Bytes>>;

#[derive(Debug, Clone)]
pub struct HttpFetcher {
    base_url: String,
    token: Option<String>,
    max_bytes: u64,
    max_redirects: usize,
    timeout: Duration,
}

impl Default for HttpFetcher {
    fn default() -> Self {
        Self {
            base_url: DEFAULT_BASE_URL.into(),
            token: None,
            max_bytes: DEFAULT_MAX_BYTES,
            max_redirects: DEFAULT_MAX_REDIRECTS,
            timeout: DEFAULT_TIMEOUT,
        }
    }
}

impl HttpFetcher {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn from_env() -> Self {
        let fetcher = Self::new();
        match std::env::var("HF_TOKEN") {
            Ok(token) if !token.trim().is_empty() => fetcher.with_token(token.trim()),
            _ => fetcher,
        }
    }

    pub fn with_base_url(mut self, base_url: impl Into<String>) -> Self {
        self.base_url = base_url.into().trim_end_matches('/').to_string();
        self
    }

    pub fn with_token(mut self, token: impl Into<String>) -> Self {
        self.token = Some(token.into());
        self
    }

    pub fn with_max_bytes(mut self, max_bytes: u64) -> Self {
        self.max_bytes = max_bytes;
        self
    }

    pub fn with_max_redirects(mut self, max_redirects: usize) -> Self {
        self.max_redirects = max_redirects;
        self
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    fn clip_url(&self, dataset: &Dataset, clip: &Clip) -> String {
        format!(
            "{}/datasets/{}/resolve/{}/{}",
            self.base_url,
            dataset.repo,
            dataset.revision,
            percent_encode(&clip.path)
        )
    }

    async fn get(&self, url: &str) -> Result<Vec<u8>, Error> {
        let origin = parse(url)?;
        let client = client()?;
        let mut current = origin.clone();
        for hop in 0..=self.max_redirects {
            let response = client
                .request(self.request(&current, &origin)?)
                .await
                .map_err(|e| fetch_error(format!("GET {current}: {}", describe(&e))))?;
            let status = response.status().as_u16();
            if REDIRECTS.contains(&status) {
                if hop == self.max_redirects {
                    return Err(fetch_error(format!(
                        "GET {url}: more than {} redirects",
                        self.max_redirects
                    )));
                }
                let location = response
                    .headers()
                    .get(LOCATION)
                    .and_then(|v| v.to_str().ok())
                    .ok_or_else(|| {
                        fetch_error(format!("GET {current}: redirect without Location"))
                    })?;
                current = resolve(&current, location)?;
                continue;
            }
            if status != 200 {
                return Err(fetch_error(format!("GET {current}: status {status}")));
            }
            return self.read_body(response).await;
        }
        Err(fetch_error(format!("GET {url}: too many redirects")))
    }

    fn request(&self, uri: &Uri, origin: &Uri) -> Result<Request<Empty<Bytes>>, Error> {
        let mut builder = Request::builder()
            .method(Method::GET)
            .uri(uri.clone())
            .header(
                USER_AGENT,
                concat!("voco-testdata/", env!("CARGO_PKG_VERSION")),
            );
        if let Some(token) = self.token.as_ref().filter(|_| same_origin(uri, origin)) {
            builder = builder.header(AUTHORIZATION, format!("Bearer {token}"));
        }
        builder
            .body(Empty::new())
            .map_err(|e| fetch_error(format!("building request: {e}")))
    }

    async fn read_body(
        &self,
        response: hyper::Response<hyper::body::Incoming>,
    ) -> Result<Vec<u8>, Error> {
        let limit_error = || fetch_error(format!("body exceeds the {} byte limit", self.max_bytes));
        let declared = response
            .headers()
            .get(CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<u64>().ok());
        if declared.is_some_and(|n| n > self.max_bytes) {
            return Err(limit_error());
        }
        let mut body = response.into_body();
        let mut bytes = Vec::new();
        while let Some(frame) = body.frame().await {
            let frame =
                frame.map_err(|e| fetch_error(format!("reading body: {}", describe(&e))))?;
            if let Some(data) = frame.data_ref() {
                if (bytes.len() + data.len()) as u64 > self.max_bytes {
                    return Err(limit_error());
                }
                bytes.extend_from_slice(data);
            }
        }
        Ok(bytes)
    }
}

impl Fetcher for HttpFetcher {
    fn fetch(&self, dataset: &Dataset, clip: &Clip) -> Result<Vec<u8>, Error> {
        let url = self.clip_url(dataset, clip);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        runtime.block_on(async {
            tokio::time::timeout(self.timeout, self.get(&url))
                .await
                .unwrap_or_else(|_| Err(fetch_error(format!("GET {url}: timed out"))))
        })
    }
}

fn fetch_error(message: String) -> Error {
    Error::Fetch(message)
}

fn describe(error: &dyn std::error::Error) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(inner) = source {
        text.push_str(": ");
        text.push_str(&inner.to_string());
        source = inner.source();
    }
    text
}

fn client() -> Result<HttpClient, Error> {
    let builder = HttpsConnectorBuilder::new();
    let connector = match builder.with_native_roots() {
        Ok(builder) => builder,
        Err(_) => {
            let config = ClientConfig::builder_with_provider(Arc::new(default_provider()))
                .with_safe_default_protocol_versions()
                .map_err(|e| fetch_error(format!("building TLS configuration: {e}")))?
                .with_root_certificates(RootCertStore::empty())
                .with_no_client_auth();
            HttpsConnectorBuilder::new().with_tls_config(config)
        }
    }
    .https_or_http()
    .enable_http1()
    .build();
    Ok(Client::builder(TokioExecutor::new()).build(connector))
}

fn parse(url: &str) -> Result<Uri, Error> {
    let uri: Uri = url
        .parse()
        .map_err(|e| fetch_error(format!("bad URL {url:?}: {e}")))?;
    let host = uri
        .host()
        .ok_or_else(|| fetch_error(format!("bad URL {url:?}: no host")))?;
    match uri.scheme_str() {
        Some("https") => Ok(uri),
        Some("http") if is_loopback(host) => Ok(uri),
        Some("http") => Err(fetch_error(format!(
            "refusing plain http to {host}: only loopback may use http"
        ))),
        _ => Err(fetch_error(format!("unsupported URL scheme in {url:?}"))),
    }
}

fn is_loopback(host: &str) -> bool {
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    bare.eq_ignore_ascii_case("localhost")
        || bare.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

fn same_origin(a: &Uri, b: &Uri) -> bool {
    a.scheme_str() == b.scheme_str() && a.authority() == b.authority()
}

fn resolve(current: &Uri, location: &str) -> Result<Uri, Error> {
    if location.contains("://") {
        return parse(location);
    }
    if !location.starts_with('/') {
        return Err(fetch_error(format!(
            "unsupported relative redirect {location:?}"
        )));
    }
    let (Some(scheme), Some(authority)) = (current.scheme_str(), current.authority()) else {
        return Err(fetch_error(format!("bad redirect base {current}")));
    };
    parse(&format!("{scheme}://{authority}{location}"))
}

fn percent_encode(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'/') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}
