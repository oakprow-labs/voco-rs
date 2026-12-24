use std::io::{stderr, stdout};
use std::process::ExitCode;

use tokio::runtime::Builder;

fn main() -> ExitCode {
    let runtime = match Builder::new_current_thread().enable_time().build() {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("voco: cannot start: {error}");
            return ExitCode::FAILURE;
        }
    };
    let args = std::env::args_os().skip(1);
    ExitCode::from(runtime.block_on(voco_cli::run(args, &mut stdout(), &mut stderr())))
}
