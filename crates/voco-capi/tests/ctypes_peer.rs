//! Calls the C ABI through Python `ctypes`: a caller with its own declarations,
//! memory and JSON parser, checked against hand-written expected events.

#![cfg(unix)]

use std::io::Read;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use voco_capi::*;

const TIMEOUT: Duration = Duration::from_secs(120);

type Outcome<T> = Result<T, String>;

fn manifest_path(relative: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(relative)
}

/// Builds the cdylib once (cargo reuses a fresh build) and returns the path
/// cargo reports for it.
fn library() -> Outcome<PathBuf> {
    static BUILD: OnceLock<Outcome<PathBuf>> = OnceLock::new();
    BUILD
        .get_or_init(|| {
            let mut cargo =
                Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
            cargo.args(["build", "-p", "voco-capi", "--message-format=json"]);
            cargo.arg("--manifest-path");
            cargo.arg(manifest_path("Cargo.toml"));
            if !cfg!(debug_assertions) {
                cargo.arg("--release");
            }
            let out = cargo
                .stderr(Stdio::inherit())
                .output()
                .map_err(|e| format!("run cargo build: {e}"))?;
            if !out.status.success() {
                return Err("cargo build -p voco-capi failed".into());
            }
            String::from_utf8_lossy(&out.stdout)
                .lines()
                .filter(|l| l.contains("compiler-artifact") && l.contains("\"name\":\"voco_capi\""))
                .flat_map(|l| l.split('"'))
                .find(|piece| piece.ends_with(".so") || piece.ends_with(".dylib"))
                .map(PathBuf::from)
                .ok_or_else(|| "cargo reported no cdylib for voco-capi".to_string())
        })
        .clone()
}

fn constants() -> String {
    [
        ("VOCO_ABI_VERSION", i64::from(VOCO_ABI_VERSION)),
        ("VOCO_OK", i64::from(VOCO_OK)),
        ("VOCO_NO_EVENT", i64::from(VOCO_NO_EVENT)),
        ("VOCO_ERR_INVALID_ARG", i64::from(VOCO_ERR_INVALID_ARG)),
        (
            "VOCO_ERR_BUFFER_TOO_SMALL",
            i64::from(VOCO_ERR_BUFFER_TOO_SMALL),
        ),
        ("VOCO_ERR_BAD_STATE", i64::from(VOCO_ERR_BAD_STATE)),
        ("VOCO_ERR_BACKEND", i64::from(VOCO_ERR_BACKEND)),
        ("VOCO_ERR_PANIC", i64::from(VOCO_ERR_PANIC)),
    ]
    .iter()
    .map(|(k, v)| format!("{k}={v}"))
    .collect::<Vec<_>>()
    .join(",")
}

/// Runs the Python peer. `None` when python3 is not on PATH; otherwise whether
/// it exited cleanly and what it printed.
fn run_python(expected: &Path) -> Outcome<Option<(bool, String)>> {
    let lib = library()?;
    let header = manifest_path("include/voco.h");
    let script = manifest_path("tests/fixtures/ctypes_peer.py");
    let spawned = ["python3", "python"].into_iter().find_map(|name| {
        Command::new(name)
            .args(["-I", "-B"])
            .arg(&script)
            .args([&lib, &expected.to_path_buf(), &header])
            .arg(constants())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0)
            .spawn()
            .ok()
    });
    let Some(mut child) = spawned else {
        eprintln!("skipped: python3 is not on PATH, so the ctypes peer did not run");
        return Ok(None);
    };
    let (mut out, mut err) = match (child.stdout.take(), child.stderr.take()) {
        (Some(o), Some(e)) => (o, e),
        _ => return Err("child pipes missing".into()),
    };
    let readers = std::thread::spawn(move || {
        let (mut o, mut e) = (String::new(), String::new());
        let _ = out.read_to_string(&mut o);
        let _ = err.read_to_string(&mut e);
        format!("{o}{e}")
    });
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            break Some(status);
        }
        if start.elapsed() > TIMEOUT {
            let _ = Command::new("kill")
                .args(["-KILL", &format!("-{}", child.id())])
                .status();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let text = readers.join().map_err(|_| "reader thread panicked")?;
    Ok(Some(match status {
        Some(status) => (status.success(), text),
        None => (false, format!("timed out after {TIMEOUT:?}\n{text}")),
    }))
}

fn expected_file() -> PathBuf {
    manifest_path("tests/fixtures/expected_events.jsonl")
}

#[test]
fn a_ctypes_caller_sees_the_hand_written_conversation() -> Outcome<()> {
    if let Some((ok, text)) = run_python(&expected_file())? {
        assert!(ok, "{text}");
    }
    Ok(())
}

#[test]
fn an_altered_expected_line_fails_with_a_readable_diff() -> Outcome<()> {
    let original = std::fs::read_to_string(expected_file()).map_err(|e| e.to_string())?;
    let altered = original.replace("hello there\"}}", "hello world\"}}");
    assert_ne!(altered, original, "the line to alter was not found");
    let path =
        std::env::temp_dir().join(format!("voco_ctypes_altered_{}.jsonl", std::process::id()));
    std::fs::write(&path, altered).map_err(|e| e.to_string())?;
    let result = run_python(&path);
    let _ = std::fs::remove_file(&path);
    if let Some((ok, text)) = result? {
        assert!(!ok, "the altered expectation passed");
        assert!(text.contains("$.kind.text"), "{text}");
        assert!(text.contains("hello world"), "{text}");
    }
    Ok(())
}
