use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, Implementation, ServerCapabilities, ServerConfig};
use rmcp::{ErrorData, ServerHandler, ServiceExt, schemars, tool, tool_handler, tool_router};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::time::Instant;
use voco_core::{EchoMid, Mid, ScriptedTts, Tts};

use crate::options::{ServeError, ServerOptions};
use crate::session::{Backends, Page, SendError, Session, SharedSession, State, lock, spawn_turn};

const WAIT_CAP_MS: u64 = 30_000;

const INSTRUCTIONS: &str = "Voice sessions: start_session, then send_text to run a turn, \
    stream_events with a cursor to read its events, and cancel to stop the session.";

struct Inner {
    backends: Backends,
    max_sessions: usize,
    sessions: Mutex<Registry>,
}

#[derive(Default)]
struct Registry {
    sessions: HashMap<String, SharedSession>,
    next_id: u64,
}

/// An MCP server that runs voice sessions for a client.
///
/// Make one with [`McpServer::new`] or [`McpServer::with_fakes`] and run it
/// with [`McpServer::serve`]. It is cheap to clone; clones share their
/// sessions.
#[derive(Clone)]
pub struct McpServer {
    inner: Arc<Inner>,
    tool_router: ToolRouter<Self>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct SessionArgs {
    session_id: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct SendTextArgs {
    session_id: String,
    text: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct StreamEventsArgs {
    session_id: String,
    #[serde(default)]
    cursor: u64,
    #[serde(default)]
    #[schemars(
        description = "Milliseconds to wait while no event is at or after cursor and the \
                       state is responding. The call returns early on a new event, the end of \
                       the turn or a cancel. Absent or 0 returns at once; values above 30000 \
                       wait 30000."
    )]
    wait_ms: u64,
}

fn wait_budget(wait_ms: u64) -> Duration {
    Duration::from_millis(wait_ms.min(WAIT_CAP_MS))
}

fn page_result(page: Page) -> CallToolResult {
    CallToolResult::structured(json!({
        "events": Value::Array(page.events),
        "next_cursor": page.next_cursor,
        "state": page.state.name(),
    }))
}

fn failure(code: &str, message: impl Into<String>) -> CallToolResult {
    CallToolResult::structured_error(json!({"error": code, "message": message.into()}))
}

impl McpServer {
    /// Makes a server whose sessions answer through `mid` and speak through
    /// `tts`.
    ///
    /// Fails with [`ServeError::Unsupported`] unless `mid` takes and emits
    /// text and `tts` takes text and emits audio, as its capabilities say.
    pub fn new(
        mid: Arc<dyn Mid>,
        tts: Arc<dyn Tts>,
        options: ServerOptions,
    ) -> Result<Self, ServeError> {
        let caps = mid.capabilities();
        if !(caps.takes_text && caps.emits_text) {
            return Err(ServeError::Unsupported(
                "the Mid must take and emit text".into(),
            ));
        }
        let caps = tts.capabilities();
        if !(caps.takes_text && caps.emits_audio) {
            return Err(ServeError::Unsupported(
                "the Tts must take text and emit audio".into(),
            ));
        }
        Ok(Self::build(mid, tts, options))
    }

    /// Makes a server backed by the fakes of `voco-core`: `EchoMid`, which
    /// answers with `echo: ` and the text it was sent, and `ScriptedTts`.
    /// For tests and demos; it cannot fail.
    pub fn with_fakes(options: ServerOptions) -> Self {
        Self::build(
            Arc::new(EchoMid::new()),
            Arc::new(ScriptedTts::new()),
            options,
        )
    }

    fn build(mid: Arc<dyn Mid>, tts: Arc<dyn Tts>, options: ServerOptions) -> Self {
        Self {
            inner: Arc::new(Inner {
                backends: Backends {
                    mid,
                    tts,
                    realtime: options.realtime_playback,
                },
                max_sessions: options.max_sessions,
                sessions: Mutex::new(Registry::default()),
            }),
            tool_router: Self::tool_router(),
        }
    }

    /// Serves one MCP client over `reader` and `writer` until the client
    /// closes the connection.
    ///
    /// The messages are JSON-RPC, one per line, ending in a newline. When it
    /// returns, whatever the reason, every session is cancelled. A clean
    /// close by the client is `Ok`; a failed handshake or a broken transport
    /// is [`ServeError::Transport`].
    pub async fn serve<R, W>(self, reader: R, writer: W) -> Result<(), ServeError>
    where
        R: AsyncRead + Send + Unpin + 'static,
        W: AsyncWrite + Send + Unpin + 'static,
    {
        let inner = Arc::clone(&self.inner);
        let result = match ServiceExt::serve(self, (reader, writer)).await {
            Ok(running) => running.waiting().await.map(|_| ()).map_err(transport),
            Err(error) => Err(transport(error)),
        };
        inner.cancel_all();
        result
    }

    fn forget(&self, id: &str) {
        self.inner
            .sessions
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .sessions
            .remove(id);
    }

    fn session(&self, id: &str) -> Option<SharedSession> {
        let registry = self
            .inner
            .sessions
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        registry.sessions.get(id).cloned()
    }
}

fn transport(error: impl ToString) -> ServeError {
    ServeError::Transport(error.to_string())
}

impl Inner {
    fn cancel_all(&self) {
        let registry = self.sessions.lock().unwrap_or_else(PoisonError::into_inner);
        for session in registry.sessions.values() {
            lock(session).cancel();
        }
    }
}

fn unknown(id: &str) -> CallToolResult {
    failure("unknown_session", format!("no session {id}"))
}

#[tool_router]
impl McpServer {
    #[tool(description = "Start a voice session and return its session_id.")]
    async fn start_session(&self) -> Result<CallToolResult, ErrorData> {
        let mut registry = self
            .inner
            .sessions
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let live = registry
            .sessions
            .values()
            .filter(|session| lock(session).state() != State::Cancelled)
            .count();
        if live >= self.inner.max_sessions {
            return Ok(failure(
                "session_limit",
                format!(
                    "{live} live sessions, the limit is {}",
                    self.inner.max_sessions
                ),
            ));
        }
        let id = format!("s{}", registry.next_id);
        registry.next_id += 1;
        registry
            .sessions
            .insert(id.clone(), Arc::new(Mutex::new(Session::new())));
        Ok(CallToolResult::structured(json!({"session_id": id})))
    }

    #[tool(
        description = "Send user text to a session. Starts a turn and returns its turn_id; \
                       the answer arrives through stream_events."
    )]
    async fn send_text(
        &self,
        Parameters(args): Parameters<SendTextArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        let Some(session) = self.session(&args.session_id) else {
            return Ok(unknown(&args.session_id));
        };
        if args.text.is_empty() {
            return Ok(failure("empty_text", "text must not be empty"));
        }
        let begun = lock(&session).begin_turn();
        let (turn, cancel) = match begun {
            Ok(turn) => turn,
            Err(SendError::Cancelled) => {
                return Ok(failure("session_cancelled", "the session was cancelled"));
            }
            Err(SendError::Busy) => {
                return Ok(failure(
                    "turn_in_progress",
                    "a turn is still running; cancel it or wait until the state is idle",
                ));
            }
        };
        spawn_turn(&self.inner.backends, &session, turn, cancel, args.text);
        Ok(CallToolResult::structured(
            json!({"session_id": args.session_id, "turn_id": turn.0}),
        ))
    }

    #[tool(
        description = "Read a session's events from cursor (default 0). Returns the events, \
                       next_cursor to pass next time, and the state: idle, responding or cancelled. \
                       With wait_ms, waits up to that long (at most 30000) for an event while the \
                       state is responding, instead of returning an empty page at once."
    )]
    async fn stream_events(
        &self,
        Parameters(args): Parameters<StreamEventsArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        let Some(session) = self.session(&args.session_id) else {
            return Ok(unknown(&args.session_id));
        };
        let cursor = usize::try_from(args.cursor).ok();
        let mut deadline = Instant::now() + wait_budget(args.wait_ms);
        loop {
            let (page, mut changes) = {
                let session = lock(&session);
                (cursor.and_then(|at| session.page(at)), session.changes())
            };
            let Some(page) = page else {
                return Ok(failure(
                    "cursor_out_of_range",
                    format!("cursor {} is past the end of the events", args.cursor),
                ));
            };
            let waiting = page.events.is_empty() && page.state == State::Responding;
            if !waiting || Instant::now() >= deadline {
                if page.state == State::Cancelled && page.events.is_empty() {
                    self.forget(&args.session_id);
                }
                return Ok(page_result(page));
            }
            if !matches!(
                tokio::time::timeout_at(deadline, changes.changed()).await,
                Ok(Ok(()))
            ) {
                deadline = Instant::now();
            }
        }
    }

    #[tool(
        description = "Cancel a session: stop its running turn and its audio at once. \
                       The session takes no more text; its events stay readable \
                       until a read has reached their end, which removes the session."
    )]
    async fn cancel(
        &self,
        Parameters(args): Parameters<SessionArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        let Some(session) = self.session(&args.session_id) else {
            return Ok(unknown(&args.session_id));
        };
        let stopped = lock(&session).cancel();
        Ok(CallToolResult::structured(json!({
            "session_id": args.session_id,
            "cancelled_turn": stopped.map(|turn| turn.0),
            "state": State::Cancelled.name(),
        })))
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for McpServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("voco-mcp", env!("CARGO_PKG_VERSION")))
            .with_instructions(INSTRUCTIONS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wait_is_clamped_to_the_cap() {
        assert_eq!(wait_budget(0), Duration::ZERO);
        assert_eq!(wait_budget(1), Duration::from_millis(1));
        assert_eq!(wait_budget(WAIT_CAP_MS - 1), Duration::from_millis(29_999));
        assert_eq!(wait_budget(WAIT_CAP_MS), Duration::from_secs(30));
        assert_eq!(wait_budget(WAIT_CAP_MS + 1), Duration::from_secs(30));
        assert_eq!(wait_budget(u64::MAX), Duration::from_secs(30));
    }
}
