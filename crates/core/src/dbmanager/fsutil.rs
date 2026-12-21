//! File helpers: checksums, archive extraction, disk space, atomic writes and directory swap.

use std::fs::{self, File};
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use md5::Digest;
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::process::CancelToken;

const BUF: usize = 1 << 20;

fn hash_file<D: Digest>(path: &Path, cancel: &CancelToken) -> Result<String> {
    let mut f = File::open(path).with_context(|| format!("opening {}", path.display()))?;
    let mut hasher = D::new();
    let mut buf = vec![0u8; BUF];
    loop {
        cancel.check()?;
        let n = f
            .read(&mut buf)
            .with_context(|| format!("reading {}", path.display()))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex(&hasher.finalize()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn md5_file(path: &Path, cancel: &CancelToken) -> Result<String> {
    hash_file::<md5::Md5>(path, cancel)
}

pub fn sha256_file(path: &Path, cancel: &CancelToken) -> Result<String> {
    hash_file::<sha2::Sha256>(path, cancel)
}

/// Extracts the checksum for `file_name` from an `md5sum`-style `.md5` file
/// (`<hex>  <name>`). A bare hash is also accepted.
pub fn parse_md5(text: &str, file_name: &str) -> Result<String> {
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    let mut fallback = None;
    for line in lines.by_ref() {
        let mut parts = line.split_whitespace();
        let Some(hash) = parts.next() else { continue };
        if hash.len() != 32 || !hash.chars().all(|c| c.is_ascii_hexdigit()) {
            continue;
        }
        let hash = hash.to_ascii_lowercase();
        match parts.next().map(|n| n.trim_start_matches('*')) {
            Some(name) if name == file_name => return Ok(hash),
            Some(_) => {}
            None => fallback = fallback.or(Some(hash)),
        }
    }
    fallback.ok_or_else(|| anyhow::anyhow!("no MD5 checksum for {file_name} in checksum file"))
}

/// Extracts a `.tar.gz` archive into `dest`. Entries that would escape `dest` are skipped.
pub fn extract_tar_gz(archive: &Path, dest: &Path, cancel: &CancelToken) -> Result<Vec<PathBuf>> {
    let f = File::open(archive).with_context(|| format!("opening {}", archive.display()))?;
    let gz = flate2::read::MultiGzDecoder::new(BufReader::with_capacity(BUF, f));
    let mut tar = tar::Archive::new(gz);
    tar.set_preserve_permissions(false);
    tar.set_overwrite(true);
    fs::create_dir_all(dest)?;
    let mut out = Vec::new();
    for entry in tar
        .entries()
        .with_context(|| format!("reading {}", archive.display()))?
    {
        cancel.check()?;
        let mut entry = entry.with_context(|| format!("reading {}", archive.display()))?;
        let rel = entry.path()?.into_owned();
        let is_file = entry.header().entry_type().is_file();
        let unpacked = entry
            .unpack_in(dest)
            .with_context(|| format!("extracting {} from {}", rel.display(), archive.display()))?;
        if unpacked && is_file {
            out.push(dest.join(rel));
        }
    }
    Ok(out)
}

/// Free bytes on the filesystem holding `path` (or its nearest existing ancestor).
pub fn free_space(path: &Path) -> Result<u64> {
    let existing = path
        .ancestors()
        .find(|p| p.exists())
        .unwrap_or_else(|| Path::new("/"));
    fs4::available_space(existing)
        .with_context(|| format!("checking free space on {}", existing.display()))
}

pub fn ensure_space(path: &Path, needed: u64) -> Result<()> {
    let free = free_space(path)?;
    if free < needed {
        bail!(
            "not enough free disk space in {}: about {} needed, {} available",
            path.display(),
            human_bytes(needed),
            human_bytes(free)
        );
    }
    Ok(())
}

pub fn human_bytes(n: u64) -> String {
    const UNITS: [&str; 6] = ["B", "KB", "MB", "GB", "TB", "PB"];
    let mut v = n as f64;
    let mut u = 0;
    while v >= 1000.0 && u < UNITS.len() - 1 {
        v /= 1000.0;
        u += 1;
    }
    if u == 0 {
        format!("{n} B")
    } else {
        format!("{v:.1} {}", UNITS[u])
    }
}

/// Total size of regular files under `path` (a file or a folder).
pub fn disk_size(path: &Path) -> u64 {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return 0;
    };
    if meta.is_file() {
        return meta.len();
    }
    if !meta.is_dir() {
        return 0;
    }
    fs::read_dir(path)
        .map(|rd| rd.flatten().map(|e| disk_size(&e.path())).sum())
        .unwrap_or(0)
}

pub fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    fs::write(&tmp, serde_json::to_string_pretty(value)?)
        .with_context(|| format!("writing {}", tmp.display()))?;
    fs::rename(&tmp, path).with_context(|| format!("writing {}", path.display()))?;
    Ok(())
}

pub fn read_json<T: DeserializeOwned>(path: &Path) -> Option<T> {
    let text = fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

/// Replaces `live` with `staging`: `live` → `old`, `staging` → `live`, then deletes `old`.
/// All three must be on the same filesystem. `live` stays intact until the first rename.
pub fn swap_in(staging: &Path, live: &Path, old: &Path) -> Result<()> {
    if old.exists() {
        fs::remove_dir_all(old).with_context(|| format!("removing {}", old.display()))?;
    }
    let had_live = live.exists();
    if had_live {
        fs::rename(live, old)
            .with_context(|| format!("moving {} to {}", live.display(), old.display()))?;
    } else if let Some(parent) = live.parent() {
        fs::create_dir_all(parent)?;
    }
    if let Err(e) = fs::rename(staging, live) {
        if had_live {
            let _ = fs::rename(old, live);
        }
        return Err(e)
            .with_context(|| format!("moving {} to {}", staging.display(), live.display()));
    }
    if had_live {
        fs::remove_dir_all(old).with_context(|| format!("removing {}", old.display()))?;
    }
    Ok(())
}

/// Completes or rolls back a swap interrupted between its renames.
/// `staged_complete` tells whether `staging` holds a finished, verified copy.
pub fn recover_swap(staging: &Path, live: &Path, old: &Path, staged_complete: bool) -> Result<()> {
    if !live.exists() && old.exists() {
        let from = if staged_complete && staging.exists() {
            staging
        } else {
            old
        };
        fs::rename(from, live)
            .with_context(|| format!("restoring {} from {}", live.display(), from.display()))?;
    }
    if live.exists() && old.exists() {
        fs::remove_dir_all(old).with_context(|| format!("removing {}", old.display()))?;
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn md5_parsing() {
        let h = "14ad1e9db6ad53637bc2fbb7f1989ca7";
        assert_eq!(
            parse_md5(&format!("{h}  nt.000.tar.gz\n"), "nt.000.tar.gz").unwrap(),
            h
        );
        assert_eq!(
            parse_md5(&format!("{h} *nt.000.tar.gz"), "nt.000.tar.gz").unwrap(),
            h
        );
        assert_eq!(parse_md5(&h.to_uppercase(), "x").unwrap(), h);
        let multi = format!("{}  a.tar.gz\n{h}  b.tar.gz\n", "0".repeat(32));
        assert_eq!(parse_md5(&multi, "b.tar.gz").unwrap(), h);
        assert!(parse_md5(&multi, "c.tar.gz").is_err());
        assert!(parse_md5("<html>not found</html>", "a").is_err());
        assert!(parse_md5("abc  a", "a").is_err());
    }

    #[test]
    fn checksums() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("f");
        fs::write(&p, b"hello\n").unwrap();
        let c = CancelToken::new();
        assert_eq!(
            md5_file(&p, &c).unwrap(),
            "b1946ac92492d2347c6235b4d2611184"
        );
        assert_eq!(
            sha256_file(&p, &c).unwrap(),
            "5891b5b522d5df086d0ff0b110fbd9d21bb4fc7163af34d08286a2e846f6be03"
        );
        c.cancel();
        assert!(md5_file(&p, &c).is_err());
    }

    #[test]
    fn tar_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("a.tar.gz");
        write_tar_gz(&archive, &[("x.nin", b"abc"), ("x.nsq", b"defg")]);
        let out = dir.path().join("out");
        let files = extract_tar_gz(&archive, &out, &CancelToken::new()).unwrap();
        assert_eq!(files.len(), 2);
        assert_eq!(fs::read(out.join("x.nsq")).unwrap(), b"defg");
        assert_eq!(disk_size(&out), 7);
    }

    pub(crate) fn write_tar_gz(path: &Path, files: &[(&str, &[u8])]) {
        let f = File::create(path).unwrap();
        let gz = flate2::write::GzEncoder::new(f, flate2::Compression::fast());
        let mut b = tar::Builder::new(gz);
        for (name, data) in files {
            let mut h = tar::Header::new_gnu();
            h.set_size(data.len() as u64);
            h.set_mode(0o644);
            h.set_cksum();
            b.append_data(&mut h, name, *data).unwrap();
        }
        b.into_inner().unwrap().finish().unwrap();
    }

    #[test]
    fn swap_replaces_and_recovers() {
        let dir = tempfile::tempdir().unwrap();
        let (staging, live, old) = (
            dir.path().join("stage"),
            dir.path().join("live"),
            dir.path().join("old"),
        );
        fs::create_dir_all(&staging).unwrap();
        fs::write(staging.join("v"), "2").unwrap();
        fs::create_dir_all(&live).unwrap();
        fs::write(live.join("v"), "1").unwrap();
        swap_in(&staging, &live, &old).unwrap();
        assert_eq!(fs::read_to_string(live.join("v")).unwrap(), "2");
        assert!(!staging.exists() && !old.exists());

        // First install: no live folder yet.
        let live2 = dir.path().join("sub/live2");
        fs::create_dir_all(&staging).unwrap();
        fs::write(staging.join("v"), "1").unwrap();
        swap_in(&staging, &live2, &old).unwrap();
        assert_eq!(fs::read_to_string(live2.join("v")).unwrap(), "1");

        // Interrupted after live → old: incomplete staging rolls back.
        fs::rename(&live, &old).unwrap();
        fs::create_dir_all(&staging).unwrap();
        recover_swap(&staging, &live, &old, false).unwrap();
        assert_eq!(fs::read_to_string(live.join("v")).unwrap(), "2");
        assert!(!old.exists() && staging.exists());

        // Interrupted after live → old with a complete staging: rolls forward.
        fs::write(staging.join("v"), "3").unwrap();
        fs::rename(&live, &old).unwrap();
        recover_swap(&staging, &live, &old, true).unwrap();
        assert_eq!(fs::read_to_string(live.join("v")).unwrap(), "3");
        assert!(!old.exists() && !staging.exists());

        // Leftover old folder next to a live one is removed.
        fs::create_dir_all(&old).unwrap();
        recover_swap(&staging, &live, &old, false).unwrap();
        assert!(!old.exists());
    }

    #[test]
    fn sizes() {
        assert_eq!(human_bytes(512), "512 B");
        assert_eq!(human_bytes(1_500_000_000), "1.5 GB");
        assert!(free_space(Path::new("/definitely/not/here")).is_ok());
    }
}
