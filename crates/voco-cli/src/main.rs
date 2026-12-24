use std::env;
use std::io::{stderr, stdout};
use std::process::ExitCode;

use tokio::runtime::Builder;

fn main() -> ExitCode {
    let runtime = match Builder::new_current_thread().enable_all().build() {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("voco: cannot start: {error}");
            return ExitCode::FAILURE;
        }
    };
    let args = env::args_os().skip(1);
    let variables = |name: &str| env::var_os(name);
    let (mut out, mut err) = (stdout(), stderr());
    let code = runtime.block_on(voco_cli::run(args, variables, &mut out, &mut err));
    // A name lookup that hangs must not hold up the end of the program.
    runtime.shutdown_background();
    ExitCode::from(code)
}
