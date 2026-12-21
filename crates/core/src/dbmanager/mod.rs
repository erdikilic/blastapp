//! Database manager: download, update, import and inventory of BLAST databases, NCBI taxonomy
//! (taxdb, taxdump) and deacon host indexes.
//!
//! All operations are blocking, cancellable through [`CancelToken`] and report progress through
//! a [`DbEvent`] callback. Downloads resume after cancel or restart; updates are staged and
//! swapped in only when complete and verified, so the installed copy stays usable meanwhile.
//!
//! Functions take the configuration by reference and never write it. After a successful
//! download, call [`AppConfig::adopt`] with the returned [`Outcome`] to select the resource
//! when nothing is selected yet, then save the configuration.

mod blastdb;
mod fsutil;
mod hostindex;
mod http;
mod inventory;
mod taxfiles;

use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;
use std::sync::Mutex;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

use crate::config::{AppConfig, ResourceKind};
use crate::process::CancelToken;

pub use blastdb::{DbInfo, DbMetadata, detect_blast_dbs, parse_db_info};
pub use fsutil::{free_space, human_bytes};
pub use hostindex::{DeaconManifest, build_host_index};
pub use inventory::{
    BlastDbEntry, HostIndexEntry, Import, Inventory, Origin, PendingDownload, TaxEntry, import,
    inventory, unregister,
};

/// Progress callback, called from worker threads.
pub type OnEvent<'a> = &'a (dyn Fn(DbEvent) + Sync);

/// Something the manager can download.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum Target {
    /// NCBI BLAST database by name (`nt`, `core_nt`, ...).
    BlastDb(String),
    /// NCBI `taxdb.tar.gz` (scientific names in BLAST output).
    Taxdb,
    /// NCBI `pub/taxonomy/taxdump.tar.gz` (lineages).
    Taxdump,
    /// deacon prebuilt index file name, e.g. `panhuman-1.k31w15.idx`.
    HostIndex(String),
}

impl Target {
    pub fn kind(&self) -> ResourceKind {
        match self {
            Target::BlastDb(_) => ResourceKind::BlastDb,
            Target::Taxdb => ResourceKind::Taxdb,
            Target::Taxdump => ResourceKind::Taxdump,
            Target::HostIndex(_) => ResourceKind::HostIndex,
        }
    }
}

/// Valid file-name component: letters, digits, `_`, `-`, `.`; not starting with `.`.
pub(crate) fn is_safe_name(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with('.')
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

impl FromStr for Target {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> Result<Self> {
        let s = s.trim();
        Ok(match s {
            "taxdb" => Target::Taxdb,
            "taxdump" => Target::Taxdump,
            "panhuman" | "panhuman-1" => Target::HostIndex("panhuman-1.k31w15.idx".into()),
            "panmouse" | "panmouse-1" => Target::HostIndex("panmouse-1.k31w15.idx".into()),
            _ if !is_safe_name(s) => bail!("invalid database name {s:?}"),
            _ if s.ends_with(".idx") || s.ends_with(".pidx") => Target::HostIndex(s.into()),
            _ => Target::BlastDb(s.into()),
        })
    }
}

impl TryFrom<String> for Target {
    type Error = anyhow::Error;
    fn try_from(s: String) -> Result<Self> {
        s.parse()
    }
}

impl From<Target> for String {
    fn from(t: Target) -> String {
        t.to_string()
    }
}

impl fmt::Display for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Target::BlastDb(n) | Target::HostIndex(n) => f.write_str(n),
            Target::Taxdb => f.write_str("taxdb"),
            Target::Taxdump => f.write_str("taxdump"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Checking,
    Downloading,
    Verifying,
    Extracting,
    Installing,
    Building,
}

impl Phase {
    pub fn label(self) -> &'static str {
        match self {
            Phase::Checking => "Checking",
            Phase::Downloading => "Downloading",
            Phase::Verifying => "Verifying",
            Phase::Extracting => "Extracting",
            Phase::Installing => "Installing",
            Phase::Building => "Building",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DbEvent {
    Phase {
        target: String,
        phase: Phase,
    },
    /// Byte totals are approximate for multi-volume databases (sum from remote metadata).
    Progress {
        target: String,
        bytes_done: u64,
        bytes_total: u64,
        files_done: usize,
        files_total: usize,
    },
    Message {
        target: String,
        message: String,
    },
    Warning {
        target: String,
        message: String,
    },
    Finished {
        target: String,
        outcome: Outcome,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallStatus {
    Installed,
    Updated,
    UpToDate,
}

/// Result of a download, update or build.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Outcome {
    pub target: String,
    pub kind: ResourceKind,
    /// BLAST DB prefix, taxonomy folder or index file.
    pub path: PathBuf,
    pub version: String,
    pub status: InstallStatus,
    pub previous_version: Option<String>,
}

impl AppConfig {
    /// Selects the outcome's resource when nothing of that kind is selected yet.
    pub fn adopt_outcome(&mut self, outcome: &Outcome) -> bool {
        self.adopt(outcome.kind, &outcome.path)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UpdateCheck {
    pub target: String,
    pub installed: Option<String>,
    pub available: String,
    pub update_available: bool,
}

/// Version record stored next to each managed resource.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledRecord {
    pub target: String,
    /// Remote metadata date (BLAST DB), MD5 (taxdb/taxdump) or SHA-256 (host index).
    pub version: String,
    /// Remote modification time or release date, for display.
    #[serde(default)]
    pub released: Option<String>,
    pub source: String,
    pub installed_at: String,
}

pub(crate) fn now() -> String {
    chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, false)
}

/// Downloads `target`, or updates it when an older version is installed.
/// Returns `UpToDate` without downloading when the installed version is current.
pub fn download(
    cfg: &AppConfig,
    target: &Target,
    cancel: &CancelToken,
    on_event: OnEvent,
) -> Result<Outcome> {
    run(cfg, target, false, cancel, on_event)
}

/// Like [`download`], but fails when `target` is not installed.
pub fn update(
    cfg: &AppConfig,
    target: &Target,
    cancel: &CancelToken,
    on_event: OnEvent,
) -> Result<Outcome> {
    run(cfg, target, true, cancel, on_event)
}

fn run(
    cfg: &AppConfig,
    target: &Target,
    require_installed: bool,
    cancel: &CancelToken,
    on_event: OnEvent,
) -> Result<Outcome> {
    let http = http::Http::new();
    let outcome = match target {
        Target::BlastDb(name) => {
            blastdb::install(cfg, &http, name, require_installed, cancel, on_event)?
        }
        Target::Taxdb | Target::Taxdump => {
            taxfiles::install(cfg, &http, target, require_installed, cancel, on_event)?
        }
        Target::HostIndex(asset) => {
            hostindex::install(cfg, &http, asset, require_installed, cancel, on_event)?
        }
    };
    on_event(DbEvent::Finished {
        target: target.to_string(),
        outcome: outcome.clone(),
    });
    Ok(outcome)
}

/// Compares the installed version of `target` with the one available remotely.
pub fn check_update(cfg: &AppConfig, target: &Target, cancel: &CancelToken) -> Result<UpdateCheck> {
    let http = http::Http::new();
    let (installed, available) = match target {
        Target::BlastDb(name) => blastdb::versions(cfg, &http, name, cancel)?,
        Target::Taxdb | Target::Taxdump => taxfiles::versions(cfg, &http, target, cancel)?,
        Target::HostIndex(asset) => hostindex::versions(cfg, &http, asset, cancel)?,
    };
    Ok(UpdateCheck {
        target: target.to_string(),
        update_available: installed.as_deref() != Some(available.as_str()),
        installed,
        available,
    })
}

/// Deletes partially downloaded or staged data for `target`.
pub fn discard_partial(cfg: &AppConfig, target: &Target) -> Result<()> {
    let paths: Vec<PathBuf> = match target {
        Target::BlastDb(name) => vec![cfg.staging_dir().join(name)],
        Target::Taxdb | Target::Taxdump => {
            vec![taxfiles::staging_dir(cfg, target)]
        }
        Target::HostIndex(asset) => {
            let staged = hostindex::staging_file(cfg, asset);
            vec![http::with_suffix(&staged, ".part"), staged]
        }
    };
    for p in paths {
        let r = if p.is_dir() {
            std::fs::remove_dir_all(&p)
        } else {
            std::fs::remove_file(&p)
        };
        if let Err(e) = r
            && e.kind() != std::io::ErrorKind::NotFound
        {
            bail!("removing {}: {e}", p.display());
        }
    }
    Ok(())
}

/// Aggregated, throttled byte progress shared by download workers.
pub(crate) struct Progress<'a> {
    target: String,
    done: AtomicI64,
    total: u64,
    files_done: AtomicUsize,
    files_total: usize,
    last: Mutex<Option<Instant>>,
    on_event: OnEvent<'a>,
}

impl<'a> Progress<'a> {
    pub fn new(target: &str, total: u64, files_total: usize, on_event: OnEvent<'a>) -> Self {
        Self {
            target: target.to_string(),
            done: AtomicI64::new(0),
            total,
            files_done: AtomicUsize::new(0),
            files_total,
            last: Mutex::new(None),
            on_event,
        }
    }

    /// Counts work finished in an earlier session.
    pub fn preset(&self, bytes: u64, files: usize) {
        self.done.fetch_add(bytes as i64, Ordering::SeqCst);
        self.files_done.fetch_add(files, Ordering::SeqCst);
    }

    pub fn on_event(&self) -> OnEvent<'a> {
        self.on_event
    }

    pub fn bytes(&self, delta: i64) {
        self.done.fetch_add(delta, Ordering::SeqCst);
        self.emit(false);
    }

    pub fn file_done(&self) {
        self.files_done.fetch_add(1, Ordering::SeqCst);
        self.emit(true);
    }

    pub fn emit(&self, force: bool) {
        {
            let mut last = self.last.lock().unwrap_or_else(|e| e.into_inner());
            if !force && last.is_some_and(|t| t.elapsed() < Duration::from_millis(250)) {
                return;
            }
            *last = Some(Instant::now());
        }
        let done = self.done.load(Ordering::SeqCst).max(0) as u64;
        (self.on_event)(DbEvent::Progress {
            target: self.target.clone(),
            bytes_done: done,
            bytes_total: self.total.max(done),
            files_done: self.files_done.load(Ordering::SeqCst),
            files_total: self.files_total,
        });
    }
}

pub(crate) fn phase(on_event: OnEvent, target: &str, phase: Phase) {
    on_event(DbEvent::Phase {
        target: target.to_string(),
        phase,
    });
}

pub(crate) fn warn(on_event: OnEvent, target: &str, message: impl Into<String>) {
    on_event(DbEvent::Warning {
        target: target.to_string(),
        message: message.into(),
    });
}

pub(crate) fn message(on_event: OnEvent, target: &str, message: impl Into<String>) {
    on_event(DbEvent::Message {
        target: target.to_string(),
        message: message.into(),
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_parsing() {
        assert_eq!(
            "nt".parse::<Target>().unwrap(),
            Target::BlastDb("nt".into())
        );
        assert_eq!(
            "core_nt".parse::<Target>().unwrap(),
            Target::BlastDb("core_nt".into())
        );
        assert_eq!("taxdb".parse::<Target>().unwrap(), Target::Taxdb);
        assert_eq!("taxdump".parse::<Target>().unwrap(), Target::Taxdump);
        assert_eq!(
            "panhuman".parse::<Target>().unwrap(),
            Target::HostIndex("panhuman-1.k31w15.idx".into())
        );
        assert_eq!(
            "panmouse-1.k31w15.pidx".parse::<Target>().unwrap(),
            Target::HostIndex("panmouse-1.k31w15.pidx".into())
        );
        assert!("../etc".parse::<Target>().is_err());
        assert!("a/b".parse::<Target>().is_err());
        assert!("".parse::<Target>().is_err());
        let json = serde_json::to_string(&Target::Taxdump).unwrap();
        assert_eq!(json, "\"taxdump\"");
        assert_eq!(
            serde_json::from_str::<Target>(&json).unwrap(),
            Target::Taxdump
        );
    }

    #[test]
    fn events_serialize() {
        let e = DbEvent::Progress {
            target: "nt".into(),
            bytes_done: 1,
            bytes_total: 2,
            files_done: 0,
            files_total: 3,
        };
        let v = serde_json::to_value(&e).unwrap();
        assert_eq!(v["type"], "progress");
        assert_eq!(v["files_total"], 3);
        let e = DbEvent::Phase {
            target: "nt".into(),
            phase: Phase::Downloading,
        };
        assert_eq!(serde_json::to_value(&e).unwrap()["phase"], "downloading");
    }
}
