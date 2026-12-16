use std::fmt::Write;

use sha2::{Digest, Sha256};

/// The SHA-256 digest of `data` as 64 lowercase hexadecimal digits, the form the
/// manifest uses for clip checksums.
pub fn sha256_hex(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .fold(String::with_capacity(64), |mut out, byte| {
            let _ = write!(out, "{byte:02x}");
            out
        })
}
