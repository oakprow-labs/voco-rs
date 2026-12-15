use std::process::ExitCode;

use voco_mcp::{McpServer, ServerOptions};

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let server = McpServer::with_fakes(ServerOptions::default());
    match server.serve(tokio::io::stdin(), tokio::io::stdout()).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("voco-mcp: {error}");
            ExitCode::FAILURE
        }
    }
}
