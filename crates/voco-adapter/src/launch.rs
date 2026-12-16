use std::ffi::{OsStr, OsString};
use std::process::Stdio;

use futures::FutureExt;
use futures::future::BoxFuture;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::process::{Child, Command};
use voco_core::Error;

pub(crate) type BoxReader = Box<dyn AsyncRead + Send + Unpin>;
pub(crate) type BoxWriter = Box<dyn AsyncWrite + Send + Unpin>;

/// One connection to a backend: what it writes, what it reads, and the child
/// process behind it, if there is one.
pub struct Channel {
    pub(crate) reader: BoxReader,
    pub(crate) writer: BoxWriter,
    pub(crate) child: Option<Child>,
}

impl Channel {
    pub fn new(
        reader: impl AsyncRead + Send + Unpin + 'static,
        writer: impl AsyncWrite + Send + Unpin + 'static,
    ) -> Self {
        Self {
            reader: Box::new(reader),
            writer: Box::new(writer),
            child: None,
        }
    }
}

/// Opens a fresh connection to a backend. The adapter calls it once to read
/// the backend's capabilities and once per `run`.
pub trait Launch: Send + Sync + 'static {
    fn launch(&self) -> BoxFuture<'static, Result<Channel, Error>>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ChildCommand {
    pub program: OsString,
    pub args: Vec<OsString>,
    pub envs: Vec<(OsString, OsString)>,
}

impl ChildCommand {
    pub fn new(program: impl Into<OsString>) -> Self {
        Self {
            program: program.into(),
            args: Vec::new(),
            envs: Vec::new(),
        }
    }

    pub fn arg(mut self, arg: impl AsRef<OsStr>) -> Self {
        self.args.push(arg.as_ref().to_owned());
        self
    }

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
        })
    }
}

impl Launch for ChildCommand {
    fn launch(&self) -> BoxFuture<'static, Result<Channel, Error>> {
        let command = self.clone();
        async move { command.spawn() }.boxed()
    }
}
