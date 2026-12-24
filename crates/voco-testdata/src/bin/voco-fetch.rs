use std::process::ExitCode;

use voco_testdata::{
    Cache, Error, FetchReport, Fetcher, HttpFetcher, LicenseAllowList, Manifest, Store,
};

#[cfg(test)]
#[path = "../../tests/common/mod.rs"]
mod common;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("voco-fetch: {message}");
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
    let mut failures = 0;
    let report = fetch_all(manifest, cache, HttpFetcher::from_env(), |clip, error| {
        failures += 1;
        eprintln!("voco-fetch: {clip}: {error}");
    })
    .map_err(|e| e.to_string())?;
    print!("{report}");
    if failures == 0 {
        return Ok(());
    }
    Err(format!(
        "{failures} of {} clips failed. Run it again to ask only for those",
        failures + report.entries.len()
    ))
}

/// Asks for every clip, also after one that failed, so that a server that does not answer keeps
/// only its own clips away. The report has those that are in the cache now, and `failed` is told
/// of each of the others at once, because the tries for one can take minutes.
fn fetch_all(
    manifest: Manifest,
    cache: Cache,
    fetcher: impl Fetcher,
    mut failed: impl FnMut(&str, &Error),
) -> Result<FetchReport, Error> {
    let allowed = LicenseAllowList::default();
    manifest.check_licenses(&allowed)?;
    let clips = manifest.datasets().iter().flat_map(|set| &set.clips);
    let clips: Vec<_> = clips.map(|clip| clip.id.clone()).collect();
    let store = Store::new(manifest, cache, allowed, fetcher);
    let mut report = FetchReport::default();
    for clip in clips {
        match store.ensure(&clip) {
            Ok(entry) => report.entries.push(entry),
            Err(error) => failed(&clip, &error),
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use voco_testdata::{CacheOutcome, sha256_hex};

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

    #[test]
    fn a_clip_that_fails_is_named_and_the_others_are_fetched() {
        let datasets = ["down", "a", "damaged", "b"].map(|id| (id, "CC0-1.0"));
        let served = [
            ("a", fixture_wav()),
            ("damaged", b"cut".to_vec()),
            ("b", fixture_wav()),
        ];
        let (dir, fetcher) = (TempDir::new(), FakeFetcher::new(&served));
        let fetch = |fetcher| {
            let (mut failures, cache) = (Vec::new(), Cache::new(dir.path()));
            let failed = |clip: &str, error: &Error| failures.push(format!("{clip}: {error}"));
            let report = fetch_all(manifest(&datasets), cache, fetcher, failed).expect("a report");
            let entries = report.entries.into_iter();
            let got: Vec<_> = entries.map(|entry| (entry.clip, entry.outcome)).collect();
            (got, failures)
        };
        let both = |outcome| [("a".into(), outcome), ("b".into(), outcome)];

        let (got, failures) = fetch(&fetcher);
        assert_eq!(got, both(CacheOutcome::Fetched));
        assert_eq!(failures.len(), 2, "{failures:?}");
        assert_eq!(failures[0], "down: fetch failed: no such file down");
        assert!(failures[1].starts_with("damaged: "), "{failures:?}");

        // What was fetched is kept for the next time.
        let (got, _) = fetch(&fetcher);
        assert_eq!(got, both(CacheOutcome::Hit));
    }

    #[test]
    fn one_licence_that_is_not_allowed_still_stops_everything() {
        let manifest = manifest(&[("good", "CC0-1.0"), ("bad", "CC-BY-NC-4.0")]);
        let (dir, fetcher) = (TempDir::new(), FakeFetcher::new(&[]));
        let failed = |clip: &str, _: &Error| panic!("asked for {clip}");
        let result = fetch_all(manifest, Cache::new(dir.path()), &fetcher, failed);
        assert!(matches!(result, Err(Error::LicenseNotAllowed { .. })));
        assert_eq!(fetcher.calls.get(), 0);
    }
}
