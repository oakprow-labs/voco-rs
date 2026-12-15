use std::process::ExitCode;

use voco_testdata::{Cache, HttpFetcher, LicenseAllowList, Manifest, Store};

fn main() -> ExitCode {
    match run() {
        Ok(report) => {
            print!("{report}");
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("voco-fetch: {message}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<String, String> {
    let manifest = Manifest::bundled().map_err(|e| e.to_string())?;
    let cache = match std::env::args_os().nth(1) {
        Some(root) => Cache::new(root),
        None => {
            Cache::user_default().ok_or("no cache directory: pass one as the first argument")?
        }
    };
    let store = Store::new(
        manifest,
        cache,
        LicenseAllowList::default(),
        HttpFetcher::from_env(),
    );
    store
        .ensure_all()
        .map(|report| report.to_string())
        .map_err(|e| e.to_string())
}
