use std::ffi::{OsStr, OsString};
use std::fmt;
use std::process::Stdio;

use futures::FutureExt;
use futures::future::BoxFuture;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::process::{Child, Command};
use voco_core::Error;

use crate::hidden::HIDDEN;
use crate::websocket::Boundaries;

pub(crate) type BoxReader = Box<dyn AsyncRead + Send + Unpin>;
pub(crate) type BoxWriter = Box<dyn AsyncWrite + Send + Unpin>;

/// One connection to a backend: what it writes, what it reads, and the child
/// process behind it, if there is one.
pub struct Channel {
    pub(crate) reader: BoxReader,
    pub(crate) writer: BoxWriter,
    pub(crate) child: Option<Child>,
    pub(crate) line_limited: bool,
    /// Set for a transport of whole messages, which the reader checks.
    pub(crate) boundaries: Option<Boundaries>,
}

impl Channel {
    /// Wraps a reader and a writer as a channel with no child process, such
    /// as the two halves of an in-memory pipe or a socket.
    pub fn new(
        reader: impl AsyncRead + Send + Unpin + 'static,
        writer: impl AsyncWrite + Send + Unpin + 'static,
    ) -> Self {
        Self {
            reader: Box::new(reader),
            writer: Box::new(writer),
            child: None,
            line_limited: true,
            boundaries: None,
        }
    }

    /// Marks a peer that takes lines of any length, so long text is sent as
    /// one line.
    pub(crate) fn unlimited(mut self) -> Self {
        self.line_limited = false;
        self
    }

    pub(crate) fn framed(mut self, boundaries: Boundaries) -> Self {
        self.boundaries = Some(boundaries);
        self
    }
}

/// Opens a fresh connection to a backend. The adapter calls it once to read
/// the backend's capabilities and once per `run`.
pub trait Launch: Send + Sync + 'static {
    /// Starts a connection. Fails with `voco_core::Error::Backend` when it
    /// cannot be made, for example when the program does not exist.
    fn launch(&self) -> BoxFuture<'static, Result<Channel, Error>>;
}

/// A [`Launch`] that starts a program and talks to it over its stdin and
/// stdout.
///
/// Each launch spawns a new process with piped stdin and stdout, stderr
/// inherited from this process, and `kill_on_drop` set, so a child that is
/// dropped without a clean exit is killed.
///
/// `Debug` hides the values of [`envs`](Self::envs), which may be keys. It shows
/// [`args`](Self::args) as they are.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ChildCommand {
    /// The program to run, looked up on `PATH` if it has no directory part.
    pub program: OsString,
    /// The arguments passed to the program, in order.
    pub args: Vec<OsString>,
    /// Environment variables set for the child on top of the ones it
    /// inherits, as (name, value) pairs in the order they were added.
    pub envs: Vec<(OsString, OsString)>,
}

impl ChildCommand {
    /// Makes a command that runs `program` with no arguments and no extra
    /// environment variables.
    pub fn new(program: impl Into<OsString>) -> Self {
        Self {
            program: program.into(),
            args: Vec::new(),
            envs: Vec::new(),
        }
    }

    /// Appends one argument.
    pub fn arg(mut self, arg: impl AsRef<OsStr>) -> Self {
        self.args.push(arg.as_ref().to_owned());
        self
    }

    /// Sets an environment variable for the child, on top of the inherited
    /// environment.
    pub fn env(mut self, key: impl AsRef<OsStr>, value: impl AsRef<OsStr>) -> Self {
        self.envs
            .push((key.as_ref().to_owned(), value.as_ref().to_owned()));
        self
    }

    fn spawn(&self) -> Result<Channel, Error> {
        let failed = |e: &dyn std::fmt::Display| {
            Error::Backend(format!("adapter: starting {:?}: {e}", self.program))
        };
        let mut child = Command::new(&self.program)
            .args(&self.args)
            .envs(self.envs.iter().map(|(k, v)| (k, v)))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| failed(&e))?;
        let stdin = child.stdin.take().ok_or_else(|| failed(&"no stdin pipe"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| failed(&"no stdout pipe"))?;
        Ok(Channel {
            reader: Box::new(stdout),
            writer: Box::new(stdin),
            child: Some(child),
            line_limited: true,
            boundaries: None,
        })
    }
}

impl fmt::Debug for ChildCommand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            program,
            args,
            envs,
        } = self;
        let envs: Vec<_> = envs.iter().map(|(name, _)| (name, HIDDEN)).collect();
        f.debug_struct("ChildCommand")
            .field("program", program)
            .field("args", args)
            .field("envs", &envs)
            .finish()
    }
}

impl Launch for ChildCommand {
    fn launch(&self) -> BoxFuture<'static, Result<Channel, Error>> {
        let command = self.clone();
        async move { command.spawn() }.boxed()
    }
}
