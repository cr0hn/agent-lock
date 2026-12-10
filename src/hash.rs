//! Content hashing: SHA-256 of files and text, and the skill fingerprint.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use sha2::{Digest, Sha256};

use crate::error::{Error, Result};

/// Lowercase hex SHA-256 of `bytes`.
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .fold(String::with_capacity(64), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        })
}

/// SHA-256 of text content with line endings normalized (`\r\n` -> `\n`), so the same
/// file hashes the same on Windows and Unix checkouts.
#[must_use]
pub fn sha256_text(bytes: &[u8]) -> String {
    if !bytes.windows(2).any(|w| w == b"\r\n") {
        return sha256_hex(bytes);
    }
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\r' && bytes.get(i + 1) == Some(&b'\n') {
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    sha256_hex(&out)
}

/// Whether `s` is a 64-character lowercase hex digest.
#[must_use]
pub fn is_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Names skipped while fingerprinting a skill directory.
fn is_skipped(dir: &Path, name: &str, is_dir: bool) -> bool {
    let has = |marker: &str| dir.join(name).join(marker).exists();
    name.starts_with('.')
        || matches!(name, "site-packages" | "__pycache__" | "node_modules")
        || (!is_dir && name == "ai.lock")
        || (is_dir && name == "venv" && has("pyvenv.cfg"))
        || (is_dir && name == "target" && has("CACHEDIR.TAG"))
}

/// Fingerprint of a skill file or directory.
///
/// Rules (part of the lock format, see `docs/format.md`):
/// - a file is hashed on its own and listed under its own name;
/// - a directory is walked recursively; entries whose name starts with `.` (so `.venv`,
///   `.cache`), `site-packages`, `__pycache__`, `node_modules`, files named `ai.lock`,
///   `venv` containing `pyvenv.cfg` and `target` containing `CACHEDIR.TAG` are skipped;
/// - symbolic links are never followed: the entry is recorded as
///   `symlink:<sha256 of the link target text>`;
/// - keys are `/`-separated paths relative to the skill path, sorted bytewise;
/// - the aggregate digest is SHA-256 over `"<path>\0<value>\n"` for each entry in order.
pub fn fingerprint(path: &Path) -> Result<(String, BTreeMap<String, String>)> {
    let mut files = BTreeMap::new();
    let meta = fs::symlink_metadata(path).map_err(|e| Error::io(path, e))?;
    if meta.is_dir() {
        walk(path, "", &mut files)?;
    } else {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| Error::invalid(path.display().to_string(), "non UTF-8 file name"))?;
        files.insert(name.to_owned(), entry_value(path, &meta)?);
    }
    let mut buf = Vec::new();
    for (k, v) in &files {
        buf.extend_from_slice(k.as_bytes());
        buf.push(0);
        buf.extend_from_slice(v.as_bytes());
        buf.push(b'\n');
    }
    Ok((sha256_hex(&buf), files))
}

fn entry_value(path: &Path, meta: &fs::Metadata) -> Result<String> {
    if meta.file_type().is_symlink() {
        let target = fs::read_link(path).map_err(|e| Error::io(path, e))?;
        let target = target.to_string_lossy().replace('\\', "/");
        Ok(format!("symlink:{}", sha256_hex(target.as_bytes())))
    } else {
        let bytes = fs::read(path).map_err(|e| Error::io(path, e))?;
        Ok(sha256_text(&bytes))
    }
}

fn walk(dir: &Path, prefix: &str, out: &mut BTreeMap<String, String>) -> Result<()> {
    for entry in fs::read_dir(dir).map_err(|e| Error::io(dir, e))? {
        let entry = entry.map_err(|e| Error::io(dir, e))?;
        let path = entry.path();
        let name = entry.file_name();
        let name = name
            .to_str()
            .ok_or_else(|| Error::invalid(path.display().to_string(), "non UTF-8 file name"))?;
        let meta = fs::symlink_metadata(&path).map_err(|e| Error::io(&path, e))?;
        if is_skipped(dir, name, meta.is_dir()) {
            continue;
        }
        let rel = format!("{prefix}{name}");
        let kind = meta.file_type();
        if kind.is_dir() {
            walk(&path, &format!("{rel}/"), out)?;
        } else if kind.is_file() || kind.is_symlink() {
            out.insert(rel, entry_value(&path, &meta)?);
        } else {
            return Err(Error::invalid(
                path.display().to_string(),
                "unsupported file type (only regular files, directories and symlinks)",
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_of_empty_input_matches_known_vector() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn crlf_and_lf_hash_the_same() {
        assert_eq!(sha256_text(b"a\r\nb\r\n"), sha256_text(b"a\nb\n"));
        assert_ne!(sha256_text(b"a\rb"), sha256_text(b"ab"));
    }

    #[test]
    fn fingerprint_skips_hidden_files_and_is_order_independent() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("sub")).unwrap();
        fs::write(dir.path().join("SKILL.md"), "hi").unwrap();
        fs::write(dir.path().join("sub/a.txt"), "a").unwrap();
        fs::write(dir.path().join(".DS_Store"), "junk").unwrap();
        let (digest, files) = fingerprint(dir.path()).unwrap();
        assert_eq!(files.keys().collect::<Vec<_>>(), ["SKILL.md", "sub/a.txt"]);

        fs::write(dir.path().join(".DS_Store"), "other junk").unwrap();
        assert_eq!(fingerprint(dir.path()).unwrap().0, digest);

        fs::write(dir.path().join("sub/a.txt"), "b").unwrap();
        assert_ne!(fingerprint(dir.path()).unwrap().0, digest);
    }

    #[test]
    fn fingerprint_ignores_venv_lock_and_caches() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("SKILL.md"), "hi").unwrap();
        let (digest, _) = fingerprint(dir.path()).unwrap();
        fs::write(dir.path().join("ai.lock"), "x").unwrap();
        fs::create_dir_all(dir.path().join("venv/lib")).unwrap();
        fs::write(dir.path().join("venv/pyvenv.cfg"), "x").unwrap();
        fs::write(dir.path().join("venv/lib/m.py"), "x").unwrap();
        fs::create_dir_all(dir.path().join("target")).unwrap();
        fs::write(dir.path().join("target/CACHEDIR.TAG"), "x").unwrap();
        fs::write(dir.path().join("target/o"), "x").unwrap();
        fs::create_dir_all(dir.path().join("a/site-packages")).unwrap();
        fs::write(dir.path().join("a/site-packages/m.py"), "x").unwrap();
        assert_eq!(fingerprint(dir.path()).unwrap().0, digest);
        // Without the marker, `target` is a normal directory.
        fs::create_dir(dir.path().join("plain")).unwrap();
        fs::write(dir.path().join("plain/f"), "x").unwrap();
        assert_ne!(fingerprint(dir.path()).unwrap().0, digest);
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_are_recorded_by_target_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink("/etc/passwd", dir.path().join("link")).unwrap();
        let (_, files) = fingerprint(dir.path()).unwrap();
        assert!(files["link"].starts_with("symlink:"));
        assert!(!files["link"].contains("passwd"));
    }
}
