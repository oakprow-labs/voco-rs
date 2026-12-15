//! An MCP server exposing voco-rs voice sessions as tools.

mod options;
mod server;
mod session;

pub use options::{ServeError, ServerOptions};
pub use server::McpServer;
