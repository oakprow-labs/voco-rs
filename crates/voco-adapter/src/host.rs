use std::net::SocketAddr;
use std::time::Duration;

use tokio::net::ToSocketAddrs;
use voco_core::{Error, Mid, Stt, Tts};

/// Limits for a [`WebSocketHost`]. Start from [`HostOptions::default`] and
/// change fields with the setters.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct HostOptions {
    /// The most connections served at once. A connection that arrives while
    /// this many are open is closed before the WebSocket upgrade. Default 16.
    pub max_connections: usize,
    /// How long a new connection may take to finish the upgrade and send its
    /// hello before it is closed. Default 5 seconds.
    pub handshake_timeout: Duration,
}

impl Default for HostOptions {
    fn default() -> Self {
        Self {
            max_connections: 16,
            handshake_timeout: Duration::from_secs(5),
        }
    }
}

impl HostOptions {
    /// Sets [`max_connections`](HostOptions::max_connections).
    pub fn max_connections(mut self, value: usize) -> Self {
        self.max_connections = value;
        self
    }

    /// Sets [`handshake_timeout`](HostOptions::handshake_timeout).
    pub fn handshake_timeout(mut self, value: Duration) -> Self {
        self.handshake_timeout = value;
        self
    }
}

/// Hosts an STT, TTS or Mid backend over WebSocket.
pub struct WebSocketHost {
    addr: SocketAddr,
}

impl WebSocketHost {
    /// Serves `backend` as an STT at `addr`.
    pub async fn stt(
        addr: impl ToSocketAddrs,
        backend: impl Stt + 'static,
        options: HostOptions,
    ) -> Result<Self, Error> {
        let _ = (addr, backend, options);
        Err(Error::Backend("adapter host: not implemented".into()))
    }

    /// Serves `backend` as a TTS at `addr`.
    pub async fn tts(
        addr: impl ToSocketAddrs,
        backend: impl Tts + 'static,
        options: HostOptions,
    ) -> Result<Self, Error> {
        let _ = (addr, backend, options);
        Err(Error::Backend("adapter host: not implemented".into()))
    }

    /// Serves `backend` as a Mid at `addr`.
    pub async fn mid(
        addr: impl ToSocketAddrs,
        backend: impl Mid + 'static,
        options: HostOptions,
    ) -> Result<Self, Error> {
        let _ = (addr, backend, options);
        Err(Error::Backend("adapter host: not implemented".into()))
    }

    /// The address the host listens on.
    pub fn local_addr(&self) -> SocketAddr {
        self.addr
    }
}
