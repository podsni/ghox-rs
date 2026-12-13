//! Port of `internal/update/checksum.go`: SHA-256 verification.

use super::ERR_CHECKSUM_MISMATCH;
use sha2::{Digest, Sha256};
use std::io::Read;

pub fn calculate_checksum(path: &str) -> Result<String, String> {
    let mut f = std::fs::File::open(path).map_err(|e| {
        format!(
            "failed to open file: {}",
            crate::config::go_io_error("open", path, &e)
        )
    })?;
    let mut h = Sha256::new();
    let mut buf = [0u8; 32 * 1024];
    loop {
        let n = f
            .read(&mut buf)
            .map_err(|e| format!("failed to calculate checksum: {e}"))?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex::encode(h.finalize()))
}

pub fn calculate_checksum_from_bytes(data: &[u8]) -> String {
    hex::encode(Sha256::digest(data))
}

pub fn verify_checksum(path: &str, expected: &str) -> Result<(), String> {
    let actual = calculate_checksum(path)?.to_lowercase();
    let expected = expected.trim().to_lowercase();
    if actual != expected {
        return Err(format!(
            "{ERR_CHECKSUM_MISMATCH}: expected {expected}, got {actual}"
        ));
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChecksumEntry {
    pub checksum: String,
    pub filename: String,
}

/// Parses `sha256sum` output; the last field is the filename.
pub fn parse_checksum_file(content: &str) -> Vec<ChecksumEntry> {
    content
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| {
            let parts: Vec<&str> = l.split_ascii_whitespace().collect();
            (parts.len() >= 2).then(|| ChecksumEntry {
                checksum: parts[0].to_lowercase(),
                filename: parts[parts.len() - 1].to_string(),
            })
        })
        .collect()
}

pub fn find_checksum(entries: &[ChecksumEntry], filename: &str) -> Option<String> {
    entries
        .iter()
        .find(|e| e.filename == filename || e.filename.ends_with(&format!("/{filename}")))
        .map(|e| e.checksum.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_finds() {
        let entries = parse_checksum_file(
            "# sums\nABC  ghox-linux-amd64.tar.gz\n\ndef *dist/ghox.zip\nlonely\n",
        );
        assert_eq!(entries.len(), 2);
        assert_eq!(
            find_checksum(&entries, "ghox-linux-amd64.tar.gz").as_deref(),
            Some("abc")
        );
        assert_eq!(find_checksum(&entries, "ghox.zip").as_deref(), Some("def"));
        assert_eq!(find_checksum(&entries, "x"), None);
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("f");
        std::fs::write(&p, b"hello").unwrap();
        let p = p.to_str().unwrap();
        let sum = calculate_checksum_from_bytes(b"hello");
        verify_checksum(p, &format!(" {} ", sum.to_uppercase())).unwrap();
        assert!(verify_checksum(p, "00").unwrap_err().starts_with(
            "checksum verification failed - possible security issue: expected 00, got 2cf2"
        ));
    }
}
