use std::io::{self, Write};
use std::process::ExitCode;

use voco_testdata::{Cache, FetchReport, Fetcher, HttpFetcher, LicenseAllowList, Manifest, Store};

#[cfg(test)]
#[path = "../../tests/common/mod.rs"]
mod common;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            // If nobody can read this, the exit code still tells.
            _ = writeln!(io::stderr(), "voco-fetch: {message}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let manifest = Manifest::bundled().map_err(|e| e.to_string())?;
    let cache = match std::env::args_os().nth(1) {
        Some(root) => Cache::new(root),
        None => {
            Cache::user_default().ok_or("no cache directory: pass one as the first argument")?
        }
    };
    let (mut out, mut err) = (io::stdout(), io::stderr());
    fetch_all(manifest, cache, HttpFetcher::from_env(), &mut out, &mut err)
}

/// Asks for every clip, also after one that failed, so that a server that does not answer keeps
/// only its own clips away. Each failure goes to `err` at once, because the tries for one clip
/// can take minutes, and makes the whole run an error. The clips that are in the cache now go
/// to `out` at the end.
fn fetch_all(
    manifest: Manifest,
    cache: Cache,
    fetcher: impl Fetcher,
    out: &mut impl Write,
    err: &mut impl Write,
) -> Result<(), String> {
    let allowed = LicenseAllowList::default();
    manifest
        .check_licenses(&allowed)
        .map_err(|e| e.to_string())?;
    let clips = manifest.datasets().iter().flat_map(|set| &set.clips);
    let clips: Vec<_> = clips.map(|clip| clip.id.clone()).collect();
    let store = Store::new(manifest, cache, allowed, fetcher);
    let (mut report, mut failures) = (FetchReport::default(), 0);
    for clip in &clips {
        match store.ensure(clip) {
            Ok(entry) => report.entries.push(entry),
            Err(error) => {
                failures += 1;
                _ = writeln!(err, "voco-fetch: {clip}: {error}");
            }
        }
    }
    write!(out, "{report}").map_err(|e| format!("cannot print what was fetched: {e}"))?;
    if failures == 0 {
        return Ok(());
    }
    Err(format!(
        "{failures} of {} clips failed. Run it again to ask only for those",
        clips.len()
    ))
}

#[cfg(test)]
mod tests {
    use voco_testdata::sha256_hex;

    use super::common::{FakeFetcher, TempDir, clip_toml, dataset_toml, fixture_wav};
    use super::*;

    /// A manifest with a dataset for each id and licence. It has one clip, which has the id of
    /// the dataset and is at that path.
    fn manifest(datasets: &[(&str, &str)]) -> Manifest {
        let sha256 = sha256_hex(&fixture_wav());
        let datasets = datasets
            .iter()
            .map(|(id, license)| dataset_toml(id, license, &clip_toml(id, id, &sha256)));
        let text = common::manifest_text(&datasets.collect::<String>());
        Manifest::parse(&text).expect("parses")
    }

    /// Asks for these clips. Gives the result, what went to the output and what went to the
    /// error output.
    fn fetch(
        ids: &[&str],
        dir: &TempDir,
        fetcher: &FakeFetcher,
    ) -> (Result<(), String>, String, String) {
        let datasets: Vec<_> = ids.iter().map(|id| (*id, "CC0-1.0")).collect();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let cache = Cache::new(dir.path());
        let result = fetch_all(manifest(&datasets), cache, fetcher, &mut out, &mut err);
        let text = |bytes| String::from_utf8(bytes).expect("text");
        (result, text(out), text(err))
    }

    #[test]
    fn a_clip_that_fails_is_named_and_the_others_are_fetched() {
        let served = [
            ("a", fixture_wav()),
            ("damaged", b"cut".to_vec()),
            ("b", fixture_wav()),
        ];
        let (dir, fetcher) = (TempDir::new(), FakeFetcher::new(&served));
        let all = ["down", "a", "damaged", "b"];
        let why = "2 of 4 clips failed. Run it again to ask only for those";

        let (result, out, err) = fetch(&all, &dir, &fetcher);
        assert_eq!(result, Err(why.into()));
        let (out, err): (Vec<_>, Vec<_>) = (out.lines().collect(), err.lines().collect());
        assert_eq!(out.len(), 2, "{out:?}");
        assert!(out[0].starts_with("fetched a "), "{out:?}");
        assert!(out[1].starts_with("fetched b "), "{out:?}");
        assert_eq!(err.len(), 2, "{err:?}");
        assert_eq!(err[0], "voco-fetch: down: fetch failed: no such file down");
        assert!(err[1].starts_with("voco-fetch: damaged: "), "{err:?}");

        // What was fetched is kept for the next time.
        let (result, out, err) = fetch(&["a", "b"], &dir, &fetcher);
        assert_eq!((result, err), (Ok(()), String::new()));
        assert_eq!(out.matches("hit ").count(), 2, "{out}");
    }

    #[test]
    fn one_licence_that_is_not_allowed_still_stops_everything() {
        let manifest = manifest(&[("good", "CC0-1.0"), ("bad", "CC-BY-NC-4.0")]);
        let (dir, fetcher) = (TempDir::new(), FakeFetcher::new(&[]));
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let cache = Cache::new(dir.path());
        let result = fetch_all(manifest, cache, &fetcher, &mut out, &mut err);
        assert!(result.is_err_and(|why| why.contains("CC-BY-NC-4.0")));
        assert_eq!((fetcher.calls.get(), out, err), (0, vec![], vec![]));
    }

    #[test]
    fn a_closed_output_is_an_error_and_not_a_panic() {
        let fetcher = FakeFetcher::new(&[("a", fixture_wav())]);
        let (dir, manifest) = (TempDir::new(), manifest(&[("a", "CC0-1.0")]));
        let (_, mut closed) = io::pipe().expect("a pipe");
        let cache = Cache::new(dir.path());
        let result = fetch_all(manifest, cache, &fetcher, &mut closed, &mut Vec::new());
        let why = result.expect_err("nobody reads it");
        assert!(why.starts_with("cannot print what was fetched: "), "{why}");
    }
}
