use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, Implementation, ServerCapabilities, ServerConfig};
use rmcp::{ErrorData, ServerHandler, ServiceExt, schemars, tool, tool_handler, tool_router};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncWrite};
use voco_core::{EchoMid, Mid, ScriptedTts, Tts};

use crate::options::{ServeError, ServerOptions};
use crate::session::{Backends, SendError, Session, SharedSession, State, lock, spawn_turn};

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
}

fn failure(code: &str, message: impl Into<String>) -> CallToolResult {
    CallToolResult::structured_error(json!({"error": code, "message": message.into()}))
}

impl McpServer {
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
                       next_cursor to pass next time, and the state: idle, responding or cancelled."
    )]
    async fn stream_events(
        &self,
        Parameters(args): Parameters<StreamEventsArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        let Some(session) = self.session(&args.session_id) else {
            return Ok(unknown(&args.session_id));
        };
        let session = lock(&session);
        let page = usize::try_from(args.cursor)
            .ok()
            .and_then(|cursor| session.page(cursor));
        let Some(page) = page else {
            return Ok(failure(
                "cursor_out_of_range",
                format!("cursor {} is past the end of the events", args.cursor),
            ));
        };
        Ok(CallToolResult::structured(json!({
            "events": Value::Array(page.events),
            "next_cursor": page.next_cursor,
            "state": page.state.name(),
        })))
    }

    #[tool(
        description = "Cancel a session: stop its running turn and its audio at once. \
                       The session takes no more text; its events stay readable."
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
