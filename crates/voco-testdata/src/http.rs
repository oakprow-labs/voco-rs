use std::fmt;
use std::future::Future;
use std::net::{IpAddr, Ipv6Addr};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use http_body_util::{BodyExt, Empty};
use hyper::body::{Body, Bytes};
use hyper::header::{
    AUTHORIZATION, CONTENT_LENGTH, CONTENT_RANGE, LOCATION, RANGE, RETRY_AFTER, USER_AGENT,
};
use hyper::{Method, Request, Uri};
use hyper_rustls::{HttpsConnector, HttpsConnectorBuilder};
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::TokioExecutor;
use rustls::crypto::aws_lc_rs::default_provider;
use rustls::{ClientConfig, RootCertStore};
use tokio::sync::{Mutex as AsyncMutex, OwnedMutexGuard};
use tokio::time::{Instant, timeout};

use crate::hidden::{self, HIDDEN};
use crate::{Clip, Dataset, Error, Fetcher, tar_gz};

const DEFAULT_BASE_URL: &str = "https://huggingface.co";
const DEFAULT_MAX_BYTES: u64 = 64 * 1024 * 1024;
const DEFAULT_MAX_REDIRECTS: usize = 5;
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(60);
const DEFAULT_IDLE_TIMEOUT: Duration = Duration::from_secs(15);
const ENV_RETRIES: u32 = 5;
const DEFAULT_RETRY_DELAY: Duration = Duration::from_secs(3);
const DEFAULT_MAX_RETRY_AFTER: Duration = Duration::from_secs(30);
const REDIRECTS: [u16; 5] = [301, 302, 303, 307, 308];
const TRANSIENT: [u16; 5] = [429, 500, 502, 503, 504];
const HONOURS_RETRY_AFTER: [u16; 2] = [429, 503];
const ARCHIVE_REQUEST_GAP: Duration = Duration::from_secs(5);

static ARCHIVE_HOSTS: Pacer = Pacer::new(ARCHIVE_REQUEST_GAP);

type HttpClient = Client<HttpsConnector<HttpConnector>, Empty<Bytes>>;

/// A [`Fetcher`] that downloads clips over HTTPS (feature `fetch`).
///
/// A clip with a `url` is fetched from it; otherwise from the Hugging Face
/// Hub path `<base>/datasets/<repo>/resolve/<revision>/<path>`. Only HTTPS is
/// used, except plain HTTP to a loopback host. The `Authorization: Bearer`
/// token, if any, goes only to the origin of the base URL, never to a clip URL
/// on another host. A body larger than the cap is refused. Each call to
/// [`fetch`](Fetcher::fetch) blocks the calling thread.
///
/// A clip with an archive member is fetched by requesting only the archive's
/// first bytes and extracting the member; requests to one archive host are
/// spaced at least 5 s apart within a process.
///
/// `Debug` shows whether there is a token, but not the token. It and the errors
/// hide what stands before an `@` and after a `?` or a `#` in an address, such as
/// a password or a signature. Of an address whose server is not written as `host`
/// or `host:port`, they show the scheme at most. Of a plain-http address to
/// another host than this one, which is always refused, they show no path.
#[derive(Clone)]
pub struct HttpFetcher {
    base_url: String,
    token: Option<String>,
    max_bytes: u64,
    max_redirects: usize,
    timeout: Duration,
    idle_timeout: Duration,
    header_timeout: Option<Duration>,
    retries: u32,
    retry_delay: Duration,
    max_retry_after: Duration,
}

impl fmt::Debug for HttpFetcher {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            base_url,
            token,
            max_bytes,
            max_redirects,
            timeout,
            idle_timeout,
            header_timeout,
            retries,
            retry_delay,
            max_retry_after,
        } = self;
        f.debug_struct("HttpFetcher")
            .field("base_url", &shown_address(base_url))
            .field("token", &token.as_ref().map(|_| HIDDEN))
            .field("max_bytes", max_bytes)
            .field("max_redirects", max_redirects)
            .field("timeout", timeout)
            .field("idle_timeout", idle_timeout)
            .field("header_timeout", header_timeout)
            .field("retries", retries)
            .field("retry_delay", retry_delay)
            .field("max_retry_after", max_retry_after)
            .finish()
    }
}

struct Failure {
    error: Error,
    transient: bool,
    retry_after: Option<Duration>,
}

impl Failure {
    fn permanent(message: String) -> Self {
        Self {
            error: fetch_error(message),
            transient: false,
            retry_after: None,
        }
    }

    fn transient(message: String) -> Self {
        Self {
            error: fetch_error(message),
            transient: true,
            retry_after: None,
        }
    }
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        Self {
            error,
            transient: false,
            retry_after: None,
        }
    }
}

impl Default for HttpFetcher {
    fn default() -> Self {
        Self {
            base_url: DEFAULT_BASE_URL.into(),
            token: None,
            max_bytes: DEFAULT_MAX_BYTES,
            max_redirects: DEFAULT_MAX_REDIRECTS,
            timeout: DEFAULT_TIMEOUT,
            idle_timeout: DEFAULT_IDLE_TIMEOUT,
            header_timeout: None,
            retries: 0,
            retry_delay: DEFAULT_RETRY_DELAY,
            max_retry_after: DEFAULT_MAX_RETRY_AFTER,
        }
    }
}

impl HttpFetcher {
    /// A fetcher with the Hub at `https://huggingface.co`, no token, one attempt
    /// (no retries), a 64 MiB cap, 5 redirects, a 60 s timeout per attempt, a 15 s
    /// idle timeout, no header timeout, a 3 s retry delay and a 30 s cap on `Retry-After`. Same as
    /// [`Default`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Like [`HttpFetcher::new`] with 5 retries, and the token from the `HF_TOKEN`
    /// environment variable when it is set and not blank (it is trimmed). This is
    /// what the `voco-fetch` tool uses.
    pub fn from_env() -> Self {
        let fetcher = Self::new().with_retries(ENV_RETRIES);
        match std::env::var("HF_TOKEN") {
            Ok(token) if !token.trim().is_empty() => fetcher.with_token(token.trim()),
            _ => fetcher,
        }
    }

    /// Sets the Hub's base URL, without a trailing `/` (any are removed). Used for
    /// clips with no `url`, and as the only origin that receives the token.
    pub fn with_base_url(mut self, base_url: impl Into<String>) -> Self {
        self.base_url = base_url.into().trim_end_matches('/').to_string();
        self
    }

    /// Sets the bearer token sent to the base URL's origin.
    pub fn with_token(mut self, token: impl Into<String>) -> Self {
        self.token = Some(token.into());
        self
    }

    /// Sets the most bytes a download, or an extracted archive member, may have.
    /// A larger one is refused, from its declared length or as it arrives. The
    /// default is 64 MiB.
    pub fn with_max_bytes(mut self, max_bytes: u64) -> Self {
        self.max_bytes = max_bytes;
        self
    }

    /// Sets how many redirects are followed before the fetch fails (default 5).
    pub fn with_max_redirects(mut self, max_redirects: usize) -> Self {
        self.max_redirects = max_redirects;
        self
    }

    /// Sets the time allowed for one attempt, from request to the end of the body
    /// (default 60 s). Each retry gets a fresh timeout.
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Sets how long a body may send no data before the attempt fails as stalled
    /// (default 15 s). The wait restarts on every received frame, and a gap of
    /// exactly `idle_timeout` counts as a stall.
    pub fn with_idle_timeout(mut self, idle_timeout: Duration) -> Self {
        self.idle_timeout = idle_timeout;
        self
    }

    /// Sets how long a request may wait for its response headers before the
    /// attempt fails as transient, so it can be retried (default: no limit
    /// beyond the attempt timeout). The wait counts from sending the request, each
    /// redirect hop gets its own, and headers that arrive exactly at
    /// `header_timeout` are too late. A request to an archive host keeps its
    /// turn in the 5 s spacing only for this wait; giving up stamps that time as
    /// the last request sent, so the next one goes 5 s after it. It does not
    /// limit the body, which the idle timeout watches. A value over the attempt
    /// timeout never fires; zero fails every request.
    pub fn with_header_timeout(mut self, header_timeout: Duration) -> Self {
        self.header_timeout = Some(header_timeout);
        self
    }

    /// Sets how many more attempts follow a transient failure: a 429, 500, 502,
    /// 503 or 504, a dropped connection, a cut-off or stalled body, or a timeout.
    /// Other failures are never retried. The default is 0.
    pub fn with_retries(mut self, retries: u32) -> Self {
        self.retries = retries;
        self
    }

    /// Sets the wait before the first retry (default 3 s); it doubles after each
    /// retry.
    pub fn with_retry_delay(mut self, delay: Duration) -> Self {
        self.retry_delay = delay;
        self
    }

    /// Sets the longest wait honoured from a `Retry-After` on a 429 or 503 (default
    /// 30 s), given as a whole number of seconds or as an IMF-fixdate (measured
    /// against the system clock; a date already past waits not at all); a longer
    /// one waits `max`. Without a usable `Retry-After` the doubling retry delay
    /// applies.
    pub fn with_max_retry_after(mut self, max: Duration) -> Self {
        self.max_retry_after = max;
        self
    }

    fn clip_url(&self, dataset: &Dataset, clip: &Clip) -> String {
        if let Some(url) = &clip.url {
            return url.clone();
        }
        format!(
            "{}/datasets/{}/resolve/{}/{}",
            self.base_url,
            dataset.repo,
            dataset.revision,
            percent_encode(&clip.path)
        )
    }

    async fn get(&self, url: &str, prefix: Option<u64>) -> Result<Vec<u8>, Failure> {
        let token_origin = parse(&self.base_url).ok();
        let client = client()?;
        let mut current = parse(url)?;
        // Not from `current`, which has lost what follows a `#`.
        let mut shown = shown_address(url);
        for hop in 0..=self.max_redirects {
            let turn = match prefix {
                Some(_) => Some(ARCHIVE_HOSTS.turn(&host_key(&current)).await),
                None => None,
            };
            let request = client.request(self.request(&current, token_origin.as_ref(), prefix)?);
            let answered = await_headers(self.header_timeout, request).await;
            drop(turn);
            let response = answered
                .ok_or_else(|| {
                    Failure::transient(format!(
                        "GET {shown}: no response headers within {} ms",
                        self.header_timeout.map_or(0, |wait| wait.as_millis())
                    ))
                })?
                .map_err(|e| Failure::transient(format!("GET {shown}: {}", describe(&e))))?;
            let status = response.status().as_u16();
            if REDIRECTS.contains(&status) {
                if hop == self.max_redirects {
                    return Err(Failure::permanent(format!(
                        "GET {}: more than {} redirects",
                        shown_address(url),
                        self.max_redirects
                    )));
                }
                let location = response
                    .headers()
                    .get(LOCATION)
                    .and_then(|v| v.to_str().ok())
                    .ok_or_else(|| {
                        Failure::permanent(format!("GET {shown}: redirect without Location"))
                    })?;
                current = resolve(&current, location)?;
                shown = shown_address(&current.to_string());
                continue;
            }
            let expected = match (prefix, status) {
                (None, 200) => None,
                (Some(prefix), 206) => {
                    Some(partial_length(&response, prefix).ok_or_else(|| {
                        Failure::permanent(format!(
                            "GET {shown}: bad Content-Range {:?} for bytes=0-{}",
                            response.headers().get(CONTENT_RANGE),
                            prefix - 1
                        ))
                    })?)
                }
                (Some(_), 200) => {
                    return Err(Failure::permanent(format!(
                        "GET {shown}: status 200 to a Range request; the whole file is not read"
                    )));
                }
                _ => return Err(self.status_failure(&shown, status, &response)),
            };
            let max = expected.map_or(self.max_bytes, |len| len.min(self.max_bytes));
            let bytes = self.read_body(response, max).await?;
            if let Some(len) = expected
                && bytes.len() as u64 != len
            {
                return Err(Failure::transient(format!(
                    "GET {shown}: body ended after {} of {len} bytes",
                    bytes.len()
                )));
            }
            return Ok(bytes);
        }
        let url = shown_address(url);
        Err(Failure::permanent(format!("GET {url}: too many redirects")))
    }

    fn status_failure(
        &self,
        shown: &str,
        status: u16,
        response: &hyper::Response<hyper::body::Incoming>,
    ) -> Failure {
        let message = format!("GET {shown}: status {status}");
        if !TRANSIENT.contains(&status) {
            return Failure::permanent(message);
        }
        let retry_after = HONOURS_RETRY_AFTER
            .contains(&status)
            .then(|| response.headers().get(RETRY_AFTER))
            .flatten()
            .and_then(|v| v.to_str().ok())
            .and_then(|v| retry_after_wait(v, self.max_retry_after));
        Failure {
            retry_after,
            ..Failure::transient(message)
        }
    }

    async fn attempt(&self, url: &str, prefix: Option<u64>) -> Result<Vec<u8>, Failure> {
        tokio::time::timeout(self.timeout, self.get(url, prefix))
            .await
            .unwrap_or_else(|_| {
                let url = shown_address(url);
                Err(Failure::transient(format!("GET {url}: timed out")))
            })
    }

    fn request(
        &self,
        uri: &Uri,
        token_origin: Option<&Uri>,
        prefix: Option<u64>,
    ) -> Result<Request<Empty<Bytes>>, Error> {
        let mut builder = Request::builder()
            .method(Method::GET)
            .uri(uri.clone())
            .header(
                USER_AGENT,
                concat!("voco-testdata/", env!("CARGO_PKG_VERSION")),
            );
        if let Some(token) = self
            .token
            .as_ref()
            .filter(|_| token_origin.is_some_and(|origin| same_origin(uri, origin)))
        {
            builder = builder.header(AUTHORIZATION, format!("Bearer {token}"));
        }
        if let Some(prefix) = prefix {
            builder = builder.header(RANGE, format!("bytes=0-{}", prefix - 1));
        }
        builder
            .body(Empty::new())
            .map_err(|e| fetch_error(format!("building request: {e}")))
    }

    async fn read_body(
        &self,
        response: hyper::Response<hyper::body::Incoming>,
        max_bytes: u64,
    ) -> Result<Vec<u8>, Failure> {
        let declared = response
            .headers()
            .get(CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<u64>().ok());
        if declared.is_some_and(|n| n > max_bytes) {
            return Err(limit_error(max_bytes));
        }
        read_frames(response.into_body(), max_bytes, self.idle_timeout).await
    }
}

async fn read_frames<B>(mut body: B, max_bytes: u64, idle: Duration) -> Result<Vec<u8>, Failure>
where
    B: Body<Data = Bytes> + Unpin,
    B::Error: std::error::Error,
{
    let stalled = || {
        Failure::transient(format!(
            "reading body: stalled, no data for {} ms",
            idle.as_millis()
        ))
    };
    let mut bytes = Vec::new();
    loop {
        let started = Instant::now();
        let frame = timeout(idle, body.frame()).await.map_err(|_| stalled())?;
        let Some(frame) = frame else {
            return Ok(bytes);
        };
        if started.elapsed() >= idle {
            return Err(stalled());
        }
        let frame =
            frame.map_err(|e| Failure::transient(format!("reading body: {}", describe(&e))))?;
        if let Some(data) = frame.data_ref() {
            if (bytes.len() + data.len()) as u64 > max_bytes {
                return Err(limit_error(max_bytes));
            }
            bytes.extend_from_slice(data);
        }
    }
}

impl Fetcher for HttpFetcher {
    fn fetch(&self, dataset: &Dataset, clip: &Clip) -> Result<Vec<u8>, Error> {
        let url = self.clip_url(dataset, clip);
        let prefix = clip.archive.as_ref().map(|archive| archive.prefix_bytes);
        if prefix == Some(0) {
            return Err(fetch_error(format!(
                "clip {}: prefix_bytes is zero",
                clip.id
            )));
        }
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let mut delay = self.retry_delay;
        for attempt in 0..=self.retries {
            match runtime.block_on(self.attempt(&url, prefix)) {
                Ok(bytes) => {
                    return match &clip.archive {
                        Some(archive) => {
                            tar_gz::extract_member(&bytes, &archive.path, self.max_bytes)
                        }
                        None => Ok(bytes),
                    };
                }
                Err(failure) if failure.transient && attempt < self.retries => {
                    std::thread::sleep(failure.retry_after.unwrap_or(delay));
                    delay = delay.saturating_mul(2);
                }
                Err(failure) => return Err(failure.error),
            }
        }
        let url = shown_address(&url);
        Err(fetch_error(format!("GET {url}: no attempt made")))
    }
}

async fn await_headers<T>(wait: Option<Duration>, request: impl Future<Output = T>) -> Option<T> {
    let Some(wait) = wait else {
        return Some(request.await);
    };
    let started = Instant::now();
    let answered = timeout(wait, request).await.ok()?;
    (started.elapsed() < wait).then_some(answered)
}

fn host_key(uri: &Uri) -> String {
    let (Some(scheme), Some(host)) = (uri.scheme_str(), uri.host()) else {
        return String::new();
    };
    let default_port = if scheme == "http" { 80 } else { 443 };
    let port = uri.port_u16().unwrap_or(default_port);
    format!("{scheme}://{}:{port}", host.to_ascii_lowercase())
}

type Gate = Arc<AsyncMutex<Option<Instant>>>;

struct Pacer {
    gap: Duration,
    hosts: Mutex<Vec<(String, Gate)>>,
}

struct Turn {
    last_sent: OwnedMutexGuard<Option<Instant>>,
}

impl Drop for Turn {
    fn drop(&mut self) {
        *self.last_sent = Some(Instant::now());
    }
}

impl Pacer {
    const fn new(gap: Duration) -> Self {
        Self {
            gap,
            hosts: Mutex::new(Vec::new()),
        }
    }

    fn gate(&self, host: &str) -> Gate {
        let mut hosts = self.hosts.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, gate)) = hosts.iter().find(|(h, _)| h == host) {
            return Arc::clone(gate);
        }
        let gate = Gate::default();
        hosts.push((host.to_string(), Arc::clone(&gate)));
        gate
    }

    async fn turn(&self, host: &str) -> Turn {
        let last_sent = self.gate(host).lock_owned().await;
        if let Some(last) = *last_sent {
            tokio::time::sleep_until(last + self.gap).await;
        }
        Turn { last_sent }
    }
}

fn partial_length(response: &hyper::Response<hyper::body::Incoming>, prefix: u64) -> Option<u64> {
    let value = response.headers().get(CONTENT_RANGE)?.to_str().ok()?;
    let (range, total) = value.strip_prefix("bytes ")?.split_once('/')?;
    let (start, end) = range.split_once('-')?;
    let (start, end) = (decimal(start)?, decimal(end)?);
    let total = match total {
        "*" => None,
        total => Some(decimal(total)?),
    };
    let length = end.checked_add(1)?;
    let whole_file = total == Some(length);
    let fits = start == 0 && end < prefix && (length == prefix || whole_file);
    (fits && total.is_none_or(|total| total > end)).then_some(length)
}

fn decimal(text: &str) -> Option<u64> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

fn limit_error(max_bytes: u64) -> Failure {
    Failure::permanent(format!("body exceeds the {max_bytes} byte limit"))
}

fn retry_after_wait(value: &str, max: Duration) -> Option<Duration> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or(Duration::ZERO);
    retry_after_wait_at(value, max, now)
}

fn retry_after_wait_at(value: &str, max: Duration, now: Duration) -> Option<Duration> {
    let value = value.trim();
    let wait = if !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()) {
        Duration::from_secs(value.parse().unwrap_or(u64::MAX))
    } else {
        Duration::from_secs(http_date_to_unix(value)?).saturating_sub(now)
    };
    Some(wait.min(max))
}

const WEEKDAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// Reads the IMF-fixdate form of RFC 9110 section 5.6.7, such as
/// `Sun, 06 Nov 1994 08:49:37 GMT`, and nothing else: names are case-sensitive,
/// every number has its full width, and the obsolete RFC 850 and asctime forms
/// are refused. The weekday name must be one of the seven but is not checked
/// against the date, and second 60 (a leap second) is refused.
fn http_date_to_unix(value: &str) -> Option<u64> {
    let b = value.as_bytes();
    if b.len() != 29
        || !WEEKDAYS.contains(&value.get(..3)?)
        || &b[3..5] != b", "
        || b[7] != b' '
        || b[11] != b' '
        || b[16] != b' '
        || b[19] != b':'
        || b[22] != b':'
        || &b[25..] != b" GMT"
    {
        return None;
    }
    let number = |range: std::ops::Range<usize>| -> Option<u64> { decimal(value.get(range)?) };
    let day = number(5..7)?;
    let month_name = value.get(8..11)?;
    let month = MONTHS.iter().position(|m| *m == month_name)? as u64 + 1;
    let year = number(12..16)?;
    let (hour, minute, second) = (number(17..19)?, number(20..22)?, number(23..25)?);
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let month_days = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    if year < 1970 || day < 1 || day > month_days || hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    let days = days_from_civil(year, month, day);
    Some(days * 86_400 + hour * 3_600 + minute * 60 + second)
}

/// Days from 1970-01-01 to the given date, for a year from 1970 on. Years are
/// counted from 1 March so the leap day falls at the end of each year.
fn days_from_civil(year: u64, month: u64, day: u64) -> u64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year / 400;
    let year_of_era = year % 400;
    let shifted_month = (month + 9) % 12;
    let day_of_year = (153 * shifted_month + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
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

/// `address` as it may be shown. What follows a `#` is hidden. If the server is not written as
/// one is, a user name and a password may stand anywhere. A plain-http address that is never
/// requested is shown up to its server.
fn shown_address(address: &str) -> String {
    let is_scheme = |text: &str| text.bytes().all(|b| b.is_ascii_alphanumeric());
    let (scheme, rest) = match address.find("://") {
        Some(end) if is_scheme(&address[..end]) => address.split_at(end + "://".len()),
        _ => ("", address),
    };
    let (rest, fragment) = match rest.split_once('#') {
        // The `@` may belong to the fragment, so what follows it is not the server.
        Some((_, fragment)) if fragment.contains('@') => return format!("{scheme}{HIDDEN}"),
        Some((rest, _)) => (rest, "#[hidden]"),
        None => (rest, ""),
    };
    let (server, has_at) = match rest.rsplit_once('@') {
        Some((_, server)) => (server, true),
        None => (rest, false),
    };
    let may_be_secret = match (scheme, has_at) {
        ("", false) => rest.contains(':'),
        _ => !names_a_server(server),
    };
    if may_be_secret {
        return format!("{scheme}{HIDDEN}");
    }
    let mut shown = hidden::address(&format!("{scheme}{rest}"));
    let host = server.split(['/', '?']).next().unwrap_or_default();
    if scheme.eq_ignore_ascii_case("http://") && !is_loopback(without_port(host)) {
        let path = shown[scheme.len()..].find(['/', '?']);
        shown.truncate(path.map_or(shown.len(), |at| scheme.len() + at));
        return shown;
    }
    shown + fragment
}

/// The host of `server`, which is `host`, `host:port` or a bracketed IPv6 address with or
/// without a port.
fn without_port(server: &str) -> &str {
    let end = match server.find(']') {
        Some(bracket) => Some(bracket + 1),
        None => server.find(':'),
    };
    end.and_then(|end| server.get(..end)).unwrap_or(server)
}

/// Whether `rest`, what follows `://`, begins with `host`, `host:port` or an IPv6 address.
fn names_a_server(rest: &str) -> bool {
    let server = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let port = match server.strip_prefix('[') {
        Some(bracketed) => bracketed
            .split_once(']')
            .filter(|(ip, _)| ip.parse::<Ipv6Addr>().is_ok())
            .map(|(_, port)| port),
        None => {
            let (host, port) = server.split_at(server.find(':').unwrap_or(server.len()));
            let in_a_name = |b: u8| b.is_ascii_alphanumeric() || b"-._".contains(&b);
            (!host.is_empty() && host.bytes().all(in_a_name)).then_some(port)
        }
    };
    port.is_some_and(|port| port.is_empty() || port.strip_prefix(':').and_then(decimal).is_some())
}

fn parse(url: &str) -> Result<Uri, Error> {
    let shown = shown_address(url);
    let uri: Uri = url
        .parse()
        .map_err(|e| fetch_error(format!("bad URL {shown:?}: {e}")))?;
    let host = uri
        .host()
        .ok_or_else(|| fetch_error(format!("bad URL {shown:?}: no host")))?;
    match uri.scheme_str() {
        Some("https") => Ok(uri),
        Some("http") if is_loopback(host) => Ok(uri),
        Some("http") => Err(fetch_error(format!(
            "refusing plain http to {shown}: only loopback may use http"
        ))),
        _ => Err(fetch_error(format!("unsupported URL scheme in {shown:?}"))),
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
            "unsupported relative redirect {:?}",
            shown_address(location)
        )));
    }
    let (Some(scheme), Some(authority)) = (current.scheme_str(), current.authority()) else {
        let current = shown_address(&current.to_string());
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

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::convert::Infallible;
    use std::future::Future;
    use std::pin::Pin;
    use std::task::{Context, Poll};

    use hyper::body::Frame;
    use tokio::time::Sleep;

    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    #[test]
    fn a_value_at_the_cap_is_kept_and_one_over_is_held_to_it() {
        assert_eq!(retry_after_wait("1", SECOND), Some(SECOND));
        assert_eq!(retry_after_wait("2", SECOND), Some(SECOND));
        assert_eq!(
            retry_after_wait("1", SECOND - Duration::from_nanos(1)),
            Some(SECOND - Duration::from_nanos(1))
        );
        assert_eq!(
            retry_after_wait("1", SECOND + Duration::from_nanos(1)),
            Some(SECOND)
        );
    }

    #[test]
    fn only_delta_seconds_are_read() {
        assert_eq!(retry_after_wait("0", SECOND), Some(Duration::ZERO));
        assert_eq!(retry_after_wait(" 1 ", SECOND), Some(SECOND));
        for value in [
            "",
            " ",
            "soon",
            "-1",
            "+1",
            "1.5",
            "1s",
            "Wednesday, 21-Oct-15 07:28:00 GMT",
        ] {
            assert_eq!(retry_after_wait(value, SECOND), None, "{value:?}");
        }
    }

    const RFC_EXAMPLE: &str = "Sun, 06 Nov 1994 08:49:37 GMT";
    const RFC_EXAMPLE_UNIX: u64 = 784_111_777;

    fn unix(value: &str) -> Option<u64> {
        http_date_to_unix(value)
    }

    #[test]
    fn the_rfc_example_date_is_its_known_unix_time() {
        assert_eq!(unix(RFC_EXAMPLE), Some(RFC_EXAMPLE_UNIX));
    }

    #[test]
    fn boundary_days_convert_exactly() {
        assert_eq!(unix("Thu, 01 Jan 1970 00:00:00 GMT"), Some(0));
        assert_eq!(unix("Thu, 01 Jan 1970 00:00:01 GMT"), Some(1));
        assert_eq!(unix("Thu, 29 Feb 2024 00:00:00 GMT"), Some(1_709_164_800));
        assert_eq!(unix("Fri, 01 Mar 2024 00:00:00 GMT"), Some(1_709_251_200));
        assert_eq!(unix("Tue, 31 Dec 2024 23:59:59 GMT"), Some(1_735_689_599));
        assert_eq!(unix("Wed, 31 Dec 1969 23:59:59 GMT"), None);
        assert_eq!(unix("Sat, 29 Feb 2000 12:00:00 GMT"), Some(951_825_600));
    }

    #[test]
    fn impossible_dates_and_times_are_refused() {
        for value in [
            "Thu, 29 Feb 2023 00:00:00 GMT",
            "Sat, 29 Feb 1900 00:00:00 GMT",
            "Mon, 31 Apr 2024 00:00:00 GMT",
            "Mon, 00 Jan 2024 00:00:00 GMT",
            "Mon, 32 Jan 2024 00:00:00 GMT",
            "Mon, 01 Jan 2024 24:00:00 GMT",
            "Mon, 01 Jan 2024 00:60:00 GMT",
            "Mon, 01 Jan 2024 00:00:60 GMT",
            "Mon, 01 Jan 2024 00:00:61 GMT",
        ] {
            assert_eq!(unix(value), None, "{value:?}");
        }
    }

    #[test]
    fn only_the_exact_imf_fixdate_form_is_read() {
        for value in [
            "sun, 06 Nov 1994 08:49:37 GMT",
            "SUN, 06 Nov 1994 08:49:37 GMT",
            "Xyz, 06 Nov 1994 08:49:37 GMT",
            "Sun, 06 nov 1994 08:49:37 GMT",
            "Sun, 06 NOV 1994 08:49:37 GMT",
            "Sun, 06 Nov 1994 08:49:37 gmt",
            "Sun, 06 Nov 1994 08:49:37",
            "Sun, 06 Nov 1994 08:49:37 UTC",
            "Sun, 06 Nov 1994 08:49:37 +0000",
            "Sun, 6 Nov 1994 08:49:37 GMT",
            "Sun, 06 Nov 94 08:49:37 GMT",
            "Sun, 06 Nov 1994 8:49:37 GMT",
            "Sun,06 Nov 1994 08:49:37 GMT",
            "Sun, 06  Nov 1994 08:49:37 GMT",
            "Sun, 06 Nov 1994 08:49:37 GMT ",
            "Sun, 06 Nov 1994 08:49:37 GMTX",
            "Sun, +6 Nov 1994 08:49:37 GMT",
            "Sunday, 06-Nov-94 08:49:37 GMT",
            "Sun Nov  6 08:49:37 1994",
            "",
        ] {
            assert_eq!(unix(value), None, "{value:?}");
        }
        assert_eq!(unix(&format!(" {RFC_EXAMPLE}\t")), None);
    }

    #[test]
    fn the_weekday_name_is_not_checked_against_the_date() {
        assert_eq!(
            unix("Mon, 06 Nov 1994 08:49:37 GMT"),
            Some(RFC_EXAMPLE_UNIX)
        );
    }

    fn wait_at(value: &str, max: Duration, now: u64) -> Option<Duration> {
        retry_after_wait_at(value, max, Duration::from_secs(now))
    }

    #[test]
    fn a_date_waits_until_it_and_is_clamped_at_both_ends() {
        let max = Duration::from_secs(30);
        let now = RFC_EXAMPLE_UNIX - 10;
        assert_eq!(
            wait_at(RFC_EXAMPLE, max, now),
            Some(Duration::from_secs(10))
        );
        assert_eq!(wait_at(RFC_EXAMPLE, max, now + 10), Some(Duration::ZERO));
        assert_eq!(wait_at(RFC_EXAMPLE, max, now + 11), Some(Duration::ZERO));
        assert_eq!(
            wait_at(RFC_EXAMPLE, max, u64::MAX / 2),
            Some(Duration::ZERO)
        );
        assert_eq!(wait_at(RFC_EXAMPLE, max, RFC_EXAMPLE_UNIX - 30), Some(max));
        assert_eq!(wait_at(RFC_EXAMPLE, max, RFC_EXAMPLE_UNIX - 31), Some(max));
        assert_eq!(
            wait_at(RFC_EXAMPLE, max, RFC_EXAMPLE_UNIX - 29),
            Some(Duration::from_secs(29))
        );
        assert_eq!(wait_at(RFC_EXAMPLE, max, 0), Some(max));
    }

    #[test]
    fn a_fractional_now_shortens_the_wait() {
        let now = Duration::from_millis(1_000 * (RFC_EXAMPLE_UNIX - 10) + 250);
        assert_eq!(
            retry_after_wait_at(RFC_EXAMPLE, Duration::from_secs(30), now),
            Some(Duration::from_millis(9_750))
        );
    }

    #[test]
    fn an_unreadable_date_has_no_wait() {
        assert_eq!(
            wait_at("Sunday, 06-Nov-94 08:49:37 GMT", Duration::from_secs(30), 0),
            None
        );
    }

    #[test]
    fn an_overflowing_value_is_held_to_the_cap() {
        assert_eq!(
            retry_after_wait("99999999999999999999999999", SECOND),
            Some(SECOND)
        );
    }

    struct Timed {
        frames: VecDeque<(Duration, Bytes)>,
        sleep: Option<Pin<Box<Sleep>>>,
    }

    impl Body for Timed {
        type Data = Bytes;
        type Error = Infallible;

        fn poll_frame(
            mut self: Pin<&mut Self>,
            cx: &mut Context<'_>,
        ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
            let this = &mut *self;
            let Some((gap, _)) = this.frames.front() else {
                return Poll::Ready(None);
            };
            let gap = *gap;
            let sleep = this
                .sleep
                .get_or_insert_with(|| Box::pin(tokio::time::sleep(gap)));
            if sleep.as_mut().poll(cx).is_pending() {
                return Poll::Pending;
            }
            this.sleep = None;
            Poll::Ready(this.frames.pop_front().map(|(_, b)| Ok(Frame::data(b))))
        }
    }

    const IDLE: Duration = Duration::from_secs(2);
    const MS: Duration = Duration::from_millis(1);

    fn read_paced(gaps: &[Duration]) -> (Result<Vec<u8>, Failure>, Duration) {
        read_paced_with(gaps, IDLE)
    }

    fn read_paced_with(gaps: &[Duration], idle: Duration) -> (Result<Vec<u8>, Failure>, Duration) {
        let body = Timed {
            frames: gaps
                .iter()
                .map(|g| (*g, Bytes::from_static(b"x")))
                .collect(),
            sleep: None,
        };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .start_paused(true)
            .build()
            .expect("runtime");
        runtime.block_on(async {
            let started = tokio::time::Instant::now();
            let got = read_frames(body, u64::MAX, idle).await;
            (got, started.elapsed())
        })
    }

    fn read_ok(got: Result<Vec<u8>, Failure>) -> Vec<u8> {
        match got {
            Ok(bytes) => bytes,
            Err(failure) => panic!("{:?}", failure.error),
        }
    }

    fn assert_stalled(got: Result<Vec<u8>, Failure>) {
        match got {
            Ok(bytes) => panic!("read {} bytes, expected a stall", bytes.len()),
            Err(failure) => {
                assert!(failure.transient);
                assert!(
                    matches!(&failure.error, Error::Fetch(m) if m.contains("stalled")),
                    "{:?}",
                    failure.error
                );
            }
        }
    }

    #[test]
    fn a_gap_just_under_the_idle_limit_is_kept() {
        let (got, took) = read_paced(&[IDLE - MS, IDLE - MS, IDLE - MS]);
        assert_eq!(read_ok(got), b"xxx");
        assert_eq!(took, (IDLE - MS) * 3);
    }

    #[test]
    fn a_gap_exactly_at_the_idle_limit_is_a_stall() {
        assert_stalled(read_paced(&[IDLE]).0);
        assert_stalled(read_paced(&[IDLE - MS, IDLE]).0);
    }

    #[test]
    fn a_gap_just_over_the_idle_limit_fails_at_the_limit() {
        let (got, took) = read_paced(&[IDLE + MS]);
        assert_stalled(got);
        assert_eq!(took, IDLE);
        let (got, took) = read_paced(&[MS, IDLE + MS]);
        assert_stalled(got);
        assert_eq!(took, MS + IDLE);
    }

    #[test]
    fn a_slow_steady_body_far_longer_than_the_idle_limit_is_read() {
        let gaps = vec![IDLE - MS; 100];
        let (got, took) = read_paced(&gaps);
        assert_eq!(read_ok(got).len(), 100);
        assert_eq!(took, (IDLE - MS) * 100);
    }

    #[test]
    fn the_longest_idle_timeout_does_not_overflow() {
        let (got, _) = read_paced_with(&[IDLE * 10], Duration::MAX);
        assert_eq!(read_ok(got), b"x");
    }

    #[test]
    fn an_empty_body_is_read_at_once() {
        let (got, took) = read_paced(&[]);
        assert!(read_ok(got).is_empty());
        assert_eq!(took, Duration::ZERO);
    }

    #[test]
    fn the_default_idle_timeout_is_fifteen_seconds_below_the_attempt_timeout() {
        let fetcher = HttpFetcher::default();
        assert_eq!(fetcher.idle_timeout, Duration::from_secs(15));
        assert!(fetcher.idle_timeout < fetcher.timeout);
        assert_eq!(HttpFetcher::new().with_idle_timeout(MS).idle_timeout, MS);
    }

    #[test]
    fn the_default_cap_is_thirty_seconds() {
        assert_eq!(
            HttpFetcher::default().max_retry_after,
            Duration::from_secs(30)
        );
    }

    const GAP: Duration = Duration::from_secs(5);

    fn paused<T>(test: impl Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .start_paused(true)
            .build()
            .expect("runtime")
            .block_on(test)
    }

    #[test]
    fn the_first_request_to_a_host_goes_at_once() {
        paused(async {
            let pacer = Pacer::new(GAP);
            let started = Instant::now();
            drop(pacer.turn("h").await);
            assert_eq!(started.elapsed(), Duration::ZERO);
        });
    }

    #[test]
    fn the_next_request_goes_exactly_one_gap_after_the_last_was_sent() {
        paused(async {
            let pacer = Pacer::new(GAP);
            let turn = pacer.turn("h").await;
            tokio::time::sleep(2 * SECOND).await;
            drop(turn);
            let sent = Instant::now();
            assert!(
                timeout(GAP - MS, pacer.turn("h")).await.is_err(),
                "went before the gap"
            );
            drop(pacer.turn("h").await);
            assert_eq!(sent.elapsed(), GAP);
        });
    }

    #[test]
    fn a_request_waits_while_the_one_before_is_still_being_sent() {
        paused(async {
            let pacer = Pacer::new(GAP);
            let started = Instant::now();
            let first = pacer.turn("h").await;
            tokio::spawn(async move {
                tokio::time::sleep(10 * SECOND).await;
                drop(first);
            });
            let second = pacer.turn("h").await;
            drop(second);
            assert_eq!(started.elapsed(), 10 * SECOND + GAP);
        });
    }

    #[test]
    fn a_wait_cancelled_before_sending_keeps_no_slot() {
        paused(async {
            let pacer = Pacer::new(GAP);
            drop(pacer.turn("h").await);
            let sent = Instant::now();
            for _ in 0..3 {
                assert!(timeout(SECOND, pacer.turn("h")).await.is_err());
            }
            drop(pacer.turn("h").await);
            assert_eq!(sent.elapsed(), GAP);
        });
    }

    #[test]
    fn hosts_are_paced_apart_from_each_other() {
        paused(async {
            let pacer = Pacer::new(GAP);
            drop(pacer.turn("a").await);
            let started = Instant::now();
            drop(pacer.turn("b").await);
            assert_eq!(started.elapsed(), Duration::ZERO);
        });
    }

    fn key(url: &str) -> String {
        host_key(&url.parse::<Uri>().expect("uri"))
    }

    #[test]
    fn equivalent_authorities_share_one_key() {
        for (a, b) in [
            ("https://h", "https://h:443"),
            ("http://h", "http://h:80"),
            ("https://H.Example", "https://h.example"),
            ("https://user@h", "https://h"),
            ("https://user:pw@h:443/x?y", "https://h/z"),
            ("http://[::1]", "http://[::1]:80"),
        ] {
            assert_eq!(key(a), key(b), "{a} vs {b}");
        }
    }

    #[test]
    fn different_hosts_ports_or_schemes_keep_their_own_key() {
        for (a, b) in [
            ("https://h", "https://h:444"),
            ("https://h:442", "https://h:443"),
            ("https://h", "https://g"),
            ("https://h", "http://h"),
            ("http://h", "http://h:443"),
            ("https://h:80", "http://h:80"),
            ("http://[::1]", "http://[::2]"),
        ] {
            assert_ne!(key(a), key(b), "{a} vs {b}");
        }
    }

    #[test]
    fn equivalent_authorities_are_paced_through_one_gate() {
        paused(async {
            let pacer = Pacer::new(GAP);
            drop(pacer.turn(&key("https://h")).await);
            let sent = Instant::now();
            drop(pacer.turn(&key("https://user@H:443")).await);
            assert_eq!(sent.elapsed(), GAP);
        });
    }

    #[test]
    fn different_ports_and_schemes_are_paced_apart() {
        paused(async {
            let pacer = Pacer::new(GAP);
            drop(pacer.turn(&key("https://h")).await);
            let started = Instant::now();
            drop(pacer.turn(&key("https://h:8443")).await);
            drop(pacer.turn(&key("http://h")).await);
            assert_eq!(started.elapsed(), Duration::ZERO);
        });
    }

    const HEADER_WAIT: Duration = Duration::from_secs(4);

    async fn answering_after(delay: Duration) -> &'static str {
        tokio::time::sleep(delay).await;
        "headers"
    }

    #[test]
    fn no_header_timeout_is_the_default() {
        assert_eq!(HttpFetcher::new().header_timeout, None);
        assert_eq!(HttpFetcher::from_env().header_timeout, None);
        assert_eq!(
            HttpFetcher::new()
                .with_header_timeout(HEADER_WAIT)
                .header_timeout,
            Some(HEADER_WAIT)
        );
    }

    #[test]
    fn without_a_header_timeout_the_wait_has_no_limit() {
        paused(async {
            let got = await_headers(None, answering_after(Duration::from_secs(3600))).await;
            assert_eq!(got, Some("headers"));
        });
    }

    #[test]
    fn headers_just_under_the_wait_are_taken() {
        paused(async {
            let got = await_headers(Some(HEADER_WAIT), answering_after(HEADER_WAIT - MS)).await;
            assert_eq!(got, Some("headers"));
        });
    }

    #[test]
    fn headers_exactly_at_the_wait_count_as_too_late() {
        paused(async {
            let got = await_headers(Some(HEADER_WAIT), answering_after(HEADER_WAIT)).await;
            assert_eq!(got, None);
        });
    }

    #[test]
    fn headers_just_over_the_wait_are_too_late() {
        paused(async {
            let got = await_headers(Some(HEADER_WAIT), answering_after(HEADER_WAIT + MS)).await;
            assert_eq!(got, None);
        });
    }

    #[test]
    fn a_zero_wait_is_always_too_late() {
        paused(async {
            let got = await_headers(Some(Duration::ZERO), answering_after(Duration::ZERO)).await;
            assert_eq!(got, None);
        });
    }

    #[test]
    fn giving_up_ends_the_wait_at_the_limit_not_at_the_answer() {
        paused(async {
            let started = Instant::now();
            let got = await_headers(Some(HEADER_WAIT), answering_after(SECOND * 3600)).await;
            assert_eq!(got, None);
            assert_eq!(started.elapsed(), HEADER_WAIT);
        });
    }

    #[test]
    fn a_turn_given_up_is_stamped_when_the_wait_ends() {
        paused(async {
            let pacer = Pacer::new(GAP);
            let started = Instant::now();
            let turn = pacer.turn("h").await;
            let got = await_headers(Some(HEADER_WAIT), answering_after(SECOND * 3600)).await;
            drop(turn);
            assert_eq!(got, None);
            drop(pacer.turn("h").await);
            assert_eq!(started.elapsed(), HEADER_WAIT + GAP);
        });
    }
}
