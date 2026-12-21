//! Shared application state: settings, running jobs and open reports.

use std::collections::HashMap;
use std::sync::Mutex;

use blastapp_core::config::AppConfig;
use blastapp_core::process::CancelToken;
use blastapp_core::report::Report;
use blastapp_core::store::Store;

/// Progress snapshot of a running job, kept so the UI can re-attach after navigation.
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct JobProgress {
    pub sample: Option<String>,
    pub stage: Option<String>,
    pub done: u64,
    pub total: u64,
    pub samples_done: usize,
    pub samples_total: usize,
}

pub struct Job {
    pub cancel: CancelToken,
    pub progress: JobProgress,
}

/// An open report: the run database plus materialized filter results.
pub struct ReportSession {
    pub report: Report<Box<Store>>,
}

pub struct AppState {
    pub config: Mutex<AppConfig>,
    pub jobs: Mutex<HashMap<String, Job>>,
    pub reports: Mutex<HashMap<String, ReportSession>>,
    pub downloads: Mutex<HashMap<String, CancelToken>>,
}

impl AppState {
    /// Loads the configuration, switches to a mounted database disk when the configured
    /// database folder is missing, and fills empty selections.
    pub fn new() -> Self {
        let mut cfg = AppConfig::load().unwrap_or_default();
        let moved = cfg.resolve_db_root();
        if auto_select(&mut cfg) || moved {
            let _ = cfg.save();
        }
        Self {
            config: Mutex::new(cfg),
            jobs: Mutex::new(HashMap::new()),
            reports: Mutex::new(HashMap::new()),
            downloads: Mutex::new(HashMap::new()),
        }
    }
}

/// Selects available resources for empty or missing selections: nt is preferred among
/// BLAST databases, a panhuman index among host indexes. Returns true if anything changed.
pub fn auto_select(cfg: &mut AppConfig) -> bool {
    let missing = |p: &Option<std::path::PathBuf>| match p {
        None => true,
        Some(p) => {
            !p.exists() && !p.with_extension("nal").exists() && !p.with_extension("ndb").exists()
        }
    };
    let mut changed = false;
    let blastdb = cfg.blastdb_dir();
    if missing(&cfg.blast_db) {
        let pick = ["nt", "core_nt"]
            .iter()
            .map(|n| blastdb.join(n).join(n))
            .find(|p| p.with_extension("nal").exists() || p.with_extension("ndb").exists())
            .or_else(|| {
                std::fs::read_dir(&blastdb).ok().and_then(|it| {
                    it.flatten()
                        .map(|e| e.path())
                        .filter(|d| {
                            d.is_dir()
                                && !d
                                    .file_name()
                                    .is_some_and(|n| n.to_string_lossy().starts_with('.'))
                        })
                        .map(|d| {
                            let n = d.file_name().unwrap().to_owned();
                            d.join(n)
                        })
                        .find(|p| {
                            p.with_extension("ndb").exists() || p.with_extension("nal").exists()
                        })
                })
            });
        if pick.is_some() {
            cfg.blast_db = pick;
            changed = true;
        }
    }
    let tax = cfg.taxonomy_dir();
    if missing(&cfg.taxdump_dir) && tax.join("nodes.dmp").is_file() {
        cfg.taxdump_dir = Some(tax.clone());
        changed = true;
    }
    if missing(&cfg.taxdb_dir) && tax.join("taxdb.btd").is_file() {
        cfg.taxdb_dir = Some(tax);
        changed = true;
    }
    if missing(&cfg.host_index)
        && let Ok(it) = std::fs::read_dir(cfg.deacon_dir())
    {
        let mut idx: Vec<_> = it
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "idx" || e == "pidx"))
            .collect();
        idx.sort_by_key(|p| !p.to_string_lossy().contains("panhuman"));
        if let Some(p) = idx.into_iter().next() {
            cfg.host_index = Some(p);
            changed = true;
        }
    }
    changed
}
