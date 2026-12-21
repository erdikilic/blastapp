//! deacon host indexes: prebuilt downloads (verified against the deacon manifest) and
//! custom builds from a host FASTA.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::Deserialize;

use super::fsutil::{self, read_json, write_json_atomic};
use super::http::{Http, join_url, with_suffix};
use super::{
    DbEvent, InstallStatus, InstalledRecord, OnEvent, Outcome, Phase, Progress, is_safe_name, now,
    phase, warn,
};
use crate::config::{AppConfig, ResourceKind};
use crate::deacon;
use crate::process::CancelToken;

const SPACE_MARGIN: u64 = 256 * 1024 * 1024;

/// deacon index catalogue (`manifest.json`).
#[derive(Debug, Clone, Deserialize)]
pub struct DeaconManifest {
    #[serde(default)]
    pub default_index: Option<String>,
    pub indexes: BTreeMap<String, ManifestIndex>,
    #[serde(default)]
    pub aliases: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ManifestIndex {
    #[serde(default)]
    pub k: Option<u32>,
    #[serde(default)]
    pub w: Option<u32>,
    pub assets: BTreeMap<String, ManifestAsset>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ManifestAsset {
    pub size_bytes: u64,
    pub sha256: String,
}

impl DeaconManifest {
    pub fn parse(text: &str) -> Result<Self> {
        serde_json::from_str(text).context("invalid deacon index manifest")
    }

    pub fn asset(&self, file: &str) -> Option<&ManifestAsset> {
        self.indexes.values().find_map(|i| i.assets.get(file))
    }

    /// All downloadable index file names.
    pub fn asset_names(&self) -> Vec<String> {
        self.indexes
            .values()
            .flat_map(|i| i.assets.keys().cloned())
            .collect()
    }
}

/// Version record next to the index file.
pub(crate) fn record_path(cfg: &AppConfig, file: &str) -> PathBuf {
    cfg.deacon_dir().join(format!("{file}.blastapp.json"))
}

pub(super) fn staging_file(cfg: &AppConfig, file: &str) -> PathBuf {
    cfg.deacon_dir().join(".staging").join(file)
}

fn fetch_manifest(cfg: &AppConfig, http: &Http, cancel: &CancelToken) -> Result<DeaconManifest> {
    let url = join_url(&cfg.sources.deacon_indexes, "manifest.json");
    DeaconManifest::parse(&http.get_text(&url, cancel)?).with_context(|| format!("reading {url}"))
}

fn lookup(manifest: &DeaconManifest, file: &str) -> Result<ManifestAsset> {
    manifest.asset(file).cloned().ok_or_else(|| {
        anyhow::anyhow!(
            "unknown deacon index {file:?}; available: {}",
            manifest.asset_names().join(", ")
        )
    })
}

pub(super) fn versions(
    cfg: &AppConfig,
    http: &Http,
    file: &str,
    cancel: &CancelToken,
) -> Result<(Option<String>, String)> {
    let asset = lookup(&fetch_manifest(cfg, http, cancel)?, file)?;
    let installed: Option<InstalledRecord> = read_json(&record_path(cfg, file));
    Ok((installed.map(|r| r.version), asset.sha256))
}

pub(super) fn install(
    cfg: &AppConfig,
    http: &Http,
    file: &str,
    require_installed: bool,
    cancel: &CancelToken,
    on_event: OnEvent,
) -> Result<Outcome> {
    if !is_safe_name(file) {
        bail!("invalid index name {file:?}");
    }
    phase(on_event, file, Phase::Checking);
    let dest = cfg.deacon_dir().join(file);
    let record = record_path(cfg, file);
    let mut installed: Option<InstalledRecord> = read_json(&record);
    if require_installed && installed.is_none() && !dest.is_file() {
        bail!(
            "{file} is not installed in {}; download it first",
            cfg.deacon_dir().display()
        );
    }
    let asset = lookup(&fetch_manifest(cfg, http, cancel)?, file)?;
    let url = join_url(&cfg.sources.deacon_indexes, file);
    let new_record = || InstalledRecord {
        target: file.to_string(),
        version: asset.sha256.clone(),
        released: None,
        source: url.clone(),
        installed_at: now(),
    };
    let outcome = |status, previous| Outcome {
        target: file.to_string(),
        kind: ResourceKind::HostIndex,
        path: dest.clone(),
        version: asset.sha256.clone(),
        status,
        previous_version: previous,
    };
    if dest.is_file() && installed.is_none() {
        // Index placed without a record (copied by hand): adopt it when the checksum matches.
        phase(on_event, file, Phase::Verifying);
        let sha = fsutil::sha256_file(&dest, cancel)?;
        if sha == asset.sha256 {
            write_json_atomic(&record, &new_record())?;
            return Ok(outcome(InstallStatus::UpToDate, None));
        }
        installed = Some(InstalledRecord {
            version: sha,
            ..new_record()
        });
    }
    if dest.is_file()
        && installed
            .as_ref()
            .is_some_and(|r| r.version == asset.sha256)
    {
        return Ok(outcome(InstallStatus::UpToDate, None));
    }

    let staged = staging_file(cfg, file);
    fs::create_dir_all(staged.parent().unwrap_or(Path::new(".")))?;
    let have = fsutil::disk_size(&staged) + fsutil::disk_size(&with_suffix(&staged, ".part"));
    fsutil::ensure_space(
        &staged,
        asset.size_bytes.saturating_sub(have) + SPACE_MARGIN,
    )?;

    phase(on_event, file, Phase::Downloading);
    let progress = Progress::new(file, asset.size_bytes, 1, on_event);
    for attempt in 0..2 {
        http.download(&url, &staged, &|d| progress.bytes(d), cancel)?;
        phase(on_event, file, Phase::Verifying);
        let got = fsutil::sha256_file(&staged, cancel)?;
        if got == asset.sha256 {
            break;
        }
        let len = fsutil::disk_size(&staged);
        fs::remove_file(&staged)?;
        progress.bytes(-(len as i64));
        if attempt == 1 {
            bail!(
                "checksum mismatch for {file} (expected {}, got {got})",
                asset.sha256
            );
        }
        warn(
            on_event,
            file,
            format!("checksum mismatch for {file}; downloading again"),
        );
        phase(on_event, file, Phase::Downloading);
    }
    progress.file_done();

    phase(on_event, file, Phase::Installing);
    fs::rename(&staged, &dest)
        .with_context(|| format!("moving {} to {}", staged.display(), dest.display()))?;
    write_json_atomic(&record, &new_record())?;
    let _ = fs::remove_dir(staged.parent().unwrap_or(Path::new(".")));
    Ok(match installed {
        Some(prev) => outcome(InstallStatus::Updated, Some(prev.version)),
        None => outcome(InstallStatus::Installed, None),
    })
}

/// Builds `<data_root>/deacon/<name>.idx` from a host FASTA with `deacon index build`.
pub fn build_host_index(
    cfg: &AppConfig,
    fasta: &Path,
    name: &str,
    cancel: &CancelToken,
    on_event: OnEvent,
) -> Result<Outcome> {
    let name = name.trim().trim_end_matches(".idx");
    if !is_safe_name(name) {
        bail!("invalid index name {name:?} (use letters, digits, '_', '-', '.')");
    }
    let file = format!("{name}.idx");
    let dest = cfg.deacon_dir().join(&file);
    if dest.exists() {
        bail!("{} already exists", dest.display());
    }
    let staged = staging_file(cfg, &file);
    let dir = staged.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let log = with_suffix(&staged, ".log");
    let _ = fs::remove_file(&staged);
    let _ = fs::remove_file(&log);
    phase(on_event, &file, Phase::Building);
    deacon::build_index(fasta, &staged, cfg.effective_threads(), &log, cancel)?;
    phase(on_event, &file, Phase::Installing);
    fs::rename(&staged, &dest)
        .with_context(|| format!("moving {} to {}", staged.display(), dest.display()))?;
    let _ = fs::remove_file(&log);
    let _ = fs::remove_dir(dir);
    write_json_atomic(
        &record_path(cfg, &file),
        &InstalledRecord {
            target: file.clone(),
            version: "custom".into(),
            released: None,
            source: fasta.display().to_string(),
            installed_at: now(),
        },
    )?;
    let outcome = Outcome {
        target: file.clone(),
        kind: ResourceKind::HostIndex,
        path: dest,
        version: "custom".into(),
        status: InstallStatus::Installed,
        previous_version: None,
    };
    on_event(DbEvent::Finished {
        target: file,
        outcome: outcome.clone(),
    });
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dbmanager::http::tests::TestServer;
    use crate::tools::{self, Tool};
    use sha2::Digest;

    const MANIFEST: &str = include_str!("../../tests/fixtures/dbmanager/deacon-manifest.json");

    #[test]
    fn manifest_fixture() {
        let m = DeaconManifest::parse(MANIFEST).unwrap();
        let a = m.asset("panhuman-1.k31w15.idx").unwrap();
        assert_eq!(a.size_bytes, 3_279_263_603);
        assert_eq!(a.sha256.len(), 64);
        assert!(m.asset("panmouse-1.k31w15.idx").is_some());
        assert!(m.asset("panhuman-1.k31w15.pidx").is_some());
        assert!(m.asset("nope.idx").is_none());
        assert_eq!(
            m.aliases.get("panhuman-1").map(String::as_str),
            Some("panhuman-1.k31w15")
        );
    }

    #[test]
    fn download_verify_and_adopt() {
        let work = tempfile::tempdir().unwrap();
        let server = TestServer::start();
        let data: Vec<u8> = (0..100_000u32).map(|i| (i % 97) as u8).collect();
        let sha: String = sha2::Sha256::digest(&data)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let manifest = serde_json::json!({
            "schema_version": 1,
            "indexes": {"tiny": {"k": 31, "w": 15, "assets": {
                "tiny.idx": {"size_bytes": data.len(), "sha256": sha}
            }}}
        });
        server.put("manifest.json", manifest.to_string());
        server.put("tiny.idx", data.clone());
        let mut cfg = AppConfig {
            data_root: work.path().to_path_buf(),
            ..Default::default()
        };
        cfg.sources.deacon_indexes = server.base.clone();
        let http = Http::new();
        let c = CancelToken::new();

        // Resume from a partial file.
        let staged = staging_file(&cfg, "tiny.idx");
        fs::create_dir_all(staged.parent().unwrap()).unwrap();
        fs::write(with_suffix(&staged, ".part"), &data[..30_000]).unwrap();
        let out = install(&cfg, &http, "tiny.idx", false, &c, &|_| {}).unwrap();
        assert_eq!(out.status, InstallStatus::Installed);
        assert_eq!(fs::read(&out.path).unwrap(), data);
        let out = install(&cfg, &http, "tiny.idx", true, &c, &|_| {}).unwrap();
        assert_eq!(out.status, InstallStatus::UpToDate);

        // File copied in by hand without a record is adopted after checksum verification.
        fs::remove_file(record_path(&cfg, "tiny.idx")).unwrap();
        let out = install(&cfg, &http, "tiny.idx", false, &c, &|_| {}).unwrap();
        assert_eq!(out.status, InstallStatus::UpToDate);
        assert!(record_path(&cfg, "tiny.idx").is_file());

        let e = install(&cfg, &http, "other.idx", false, &c, &|_| {}).unwrap_err();
        assert!(e.to_string().contains("unknown deacon index"));

        server.put("tiny.idx", b"bad".to_vec());
        fs::remove_file(&out.path).unwrap();
        let e = install(&cfg, &http, "tiny.idx", false, &c, &|_| {}).unwrap_err();
        assert!(e.to_string().contains("checksum mismatch"));
    }

    #[test]
    fn build_custom_index() {
        if tools::find(Tool::Deacon).is_err() {
            eprintln!("skipping: deacon not found");
            return;
        }
        let work = tempfile::tempdir().unwrap();
        let fasta = work.path().join("host.fa");
        let mut s = String::from(">h\n");
        let mut x = 7u64;
        for _ in 0..5000 {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            s.push(b"ACGT"[(x % 4) as usize] as char);
        }
        s.push('\n');
        fs::write(&fasta, s).unwrap();
        let cfg = AppConfig {
            data_root: work.path().join("data"),
            threads: 1,
            ..Default::default()
        };
        let out = build_host_index(&cfg, &fasta, "myhost", &CancelToken::new(), &|_| {}).unwrap();
        assert_eq!(out.path, cfg.deacon_dir().join("myhost.idx"));
        assert!(out.path.is_file());
        assert!(build_host_index(&cfg, &fasta, "myhost", &CancelToken::new(), &|_| {}).is_err());
        assert!(build_host_index(&cfg, &fasta, "../x", &CancelToken::new(), &|_| {}).is_err());
    }

    #[test]
    #[ignore = "network: downloads the 16 KB test-human-mit deacon index"]
    fn live_test_index() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = AppConfig {
            data_root: dir.path().to_path_buf(),
            ..Default::default()
        };
        let out = install(
            &cfg,
            &Http::new(),
            "test-human-mit.k31w15.idx",
            false,
            &CancelToken::new(),
            &|_| {},
        )
        .unwrap();
        assert!(out.path.is_file());
    }
}
