//! Application configuration, persisted as JSON at `$XDG_CONFIG_HOME/blastapp/config.json`
//! (fallback `~/.config/blastapp/config.json`).
//!
//! Data root layout: `blastdb/<name>/` (BLAST databases), `blastdb/.staging/` (downloads in
//! progress), `taxonomy/` (taxdump and taxdb), `deacon/` (host indexes), `runs/`.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

pub const CONFIG_FILE: &str = "config.json";

/// Kind of resource managed by the database manager.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResourceKind {
    BlastDb,
    Taxdb,
    Taxdump,
    HostIndex,
}

/// Download locations. Defaults point at NCBI and the deacon index bucket; can be changed to
/// use a mirror.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sources {
    /// Folder with `<name>-nucl-metadata.json`, volume archives, `taxdb.tar.gz`.
    pub ncbi_blast_db: String,
    /// Folder with `taxdump.tar.gz`.
    pub ncbi_taxonomy: String,
    /// Folder with deacon `manifest.json` and index files.
    pub deacon_indexes: String,
}

impl Default for Sources {
    fn default() -> Self {
        Self {
            ncbi_blast_db: "https://ftp.ncbi.nlm.nih.gov/blast/db".into(),
            ncbi_taxonomy: "https://ftp.ncbi.nlm.nih.gov/pub/taxonomy".into(),
            deacon_indexes: "https://objectstorage.uk-london-1.oraclecloud.com/n/lrbvkel2wjot/b/human-genome-bucket/o/deacon/3".into(),
        }
    }
}

/// External resources registered with "import" and used in place.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ImportedPaths {
    /// BLAST database path prefixes.
    pub blast_dbs: Vec<PathBuf>,
    pub taxdb_dirs: Vec<PathBuf>,
    pub taxdump_dirs: Vec<PathBuf>,
    pub host_indexes: Vec<PathBuf>,
}

impl ImportedPaths {
    pub fn list(&self, kind: ResourceKind) -> &Vec<PathBuf> {
        match kind {
            ResourceKind::BlastDb => &self.blast_dbs,
            ResourceKind::Taxdb => &self.taxdb_dirs,
            ResourceKind::Taxdump => &self.taxdump_dirs,
            ResourceKind::HostIndex => &self.host_indexes,
        }
    }

    pub fn list_mut(&mut self, kind: ResourceKind) -> &mut Vec<PathBuf> {
        match kind {
            ResourceKind::BlastDb => &mut self.blast_dbs,
            ResourceKind::Taxdb => &mut self.taxdb_dirs,
            ResourceKind::Taxdump => &mut self.taxdump_dirs,
            ResourceKind::HostIndex => &mut self.host_indexes,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    /// Runs folder parent (`<data_root>/runs`).
    pub data_root: PathBuf,
    /// Database folder (`blastdb/`, `taxonomy/`, `deacon/`). Defaults to `data_root`.
    pub db_root: Option<PathBuf>,
    /// 0 = all CPU cores.
    pub threads: usize,
    /// Selected BLAST database prefix (`-db`) for new runs.
    pub blast_db: Option<PathBuf>,
    /// Selected taxdump folder (nodes.dmp, names.dmp, merged.dmp).
    pub taxdump_dir: Option<PathBuf>,
    /// Selected folder with taxdb.btd/.bti.
    pub taxdb_dir: Option<PathBuf>,
    /// Default deacon host index for new runs.
    pub host_index: Option<PathBuf>,
    /// Parallel downloads for multi-volume databases.
    pub download_jobs: usize,
    pub imported: ImportedPaths,
    pub sources: Sources,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            data_root: home_dir().join("BlastApp"),
            db_root: None,
            threads: 0,
            blast_db: None,
            taxdump_dir: None,
            taxdb_dir: None,
            host_index: None,
            download_jobs: 4,
            imported: ImportedPaths::default(),
            sources: Sources::default(),
        }
    }
}

fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// File marking a folder as a BlastApp database root (e.g. on an external disk).
pub const DB_ROOT_MARKER: &str = "blastapp-db-root.json";

/// Database roots on mounted disks: `<mount>/<folder>/` containing [`DB_ROOT_MARKER`],
/// searched under `/media/$USER`, `/run/media/$USER`, `/media` and `/mnt`.
pub fn find_db_roots() -> Vec<PathBuf> {
    let user = std::env::var("USER").unwrap_or_default();
    let mut bases = vec![
        PathBuf::from("/media").join(&user),
        PathBuf::from("/run/media").join(&user),
        PathBuf::from("/media"),
        PathBuf::from("/mnt"),
    ];
    bases.dedup();
    let mut found = Vec::new();
    for base in bases {
        let Ok(mounts) = std::fs::read_dir(&base) else {
            continue;
        };
        for mount in mounts.flatten().map(|e| e.path()) {
            if mount.join(DB_ROOT_MARKER).is_file() {
                found.push(mount.clone());
            }
            let Ok(children) = std::fs::read_dir(&mount) else {
                continue;
            };
            for child in children.flatten().map(|e| e.path()) {
                if child.join(DB_ROOT_MARKER).is_file() {
                    found.push(child);
                }
            }
        }
    }
    found.sort();
    found.dedup();
    found
}

/// `$XDG_CONFIG_HOME/blastapp/config.json`, else `~/.config/blastapp/config.json`.
pub fn config_path() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .filter(|d| d.is_absolute())
        .unwrap_or_else(|| home_dir().join(".config"));
    base.join("blastapp").join(CONFIG_FILE)
}

impl AppConfig {
    /// Loads the user configuration; a missing file yields the defaults.
    pub fn load() -> Result<Self> {
        Self::load_from(&config_path())
    }

    pub fn save(&self) -> Result<()> {
        self.save_to(&config_path())
    }

    pub fn load_from(path: &Path) -> Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(text) => serde_json::from_str(&text)
                .with_context(|| format!("invalid configuration file {}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
        }
    }

    /// Writes atomically (temporary file + rename).
    pub fn save_to(&self, path: &Path) -> Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(self)?)
            .with_context(|| format!("writing {}", tmp.display()))?;
        std::fs::rename(&tmp, path).with_context(|| format!("writing {}", path.display()))?;
        Ok(())
    }

    pub fn db_root(&self) -> &Path {
        self.db_root.as_deref().unwrap_or(&self.data_root)
    }

    /// Sets the database folder and rebases selections that pointed into the old one.
    pub fn set_db_root(&mut self, new: PathBuf) {
        let old = self.db_root().to_path_buf();
        let rebase = |p: &mut Option<PathBuf>| {
            if let Some(path) = p
                && let Ok(rel) = path.strip_prefix(&old)
            {
                *path = new.join(rel);
            }
        };
        rebase(&mut self.blast_db);
        rebase(&mut self.taxdump_dir);
        rebase(&mut self.taxdb_dir);
        rebase(&mut self.host_index);
        self.db_root = Some(new);
    }

    /// Switches to a database folder found on a mounted disk when the configured one is
    /// missing. Returns true if the configuration changed.
    pub fn resolve_db_root(&mut self) -> bool {
        if self.db_root().join("blastdb").is_dir() {
            return false;
        }
        match find_db_roots().into_iter().next() {
            Some(root) => {
                self.set_db_root(root);
                true
            }
            None => false,
        }
    }

    pub fn blastdb_dir(&self) -> PathBuf {
        self.db_root().join("blastdb")
    }

    /// Downloads in progress and staged updates.
    pub fn staging_dir(&self) -> PathBuf {
        self.blastdb_dir().join(".staging")
    }

    /// Managed folder for taxdump and taxdb.
    pub fn taxonomy_dir(&self) -> PathBuf {
        self.db_root().join("taxonomy")
    }

    pub fn deacon_dir(&self) -> PathBuf {
        self.db_root().join("deacon")
    }

    pub fn runs_dir(&self) -> PathBuf {
        self.data_root.join("runs")
    }

    /// Prefix of a managed BLAST database, e.g. `<data_root>/blastdb/nt/nt`.
    pub fn managed_blast_db(&self, name: &str) -> PathBuf {
        self.blastdb_dir().join(name).join(name)
    }

    pub fn effective_threads(&self) -> usize {
        if self.threads == 0 {
            std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(4)
        } else {
            self.threads
        }
    }

    pub fn selected(&self, kind: ResourceKind) -> Option<&PathBuf> {
        match kind {
            ResourceKind::BlastDb => self.blast_db.as_ref(),
            ResourceKind::Taxdb => self.taxdb_dir.as_ref(),
            ResourceKind::Taxdump => self.taxdump_dir.as_ref(),
            ResourceKind::HostIndex => self.host_index.as_ref(),
        }
    }

    fn selected_mut(&mut self, kind: ResourceKind) -> &mut Option<PathBuf> {
        match kind {
            ResourceKind::BlastDb => &mut self.blast_db,
            ResourceKind::Taxdb => &mut self.taxdb_dir,
            ResourceKind::Taxdump => &mut self.taxdump_dir,
            ResourceKind::HostIndex => &mut self.host_index,
        }
    }

    /// Selects `path` for `kind` when nothing is selected yet. Returns true if it changed.
    pub fn adopt(&mut self, kind: ResourceKind, path: &Path) -> bool {
        let slot = self.selected_mut(kind);
        if slot.is_none() {
            *slot = Some(path.to_path_buf());
            true
        } else {
            false
        }
    }

    pub fn select(&mut self, kind: ResourceKind, path: Option<PathBuf>) {
        *self.selected_mut(kind) = path;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_missing_is_default_and_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub/config.json");
        let cfg = AppConfig::load_from(&path).unwrap();
        assert_eq!(cfg, AppConfig::default());
        assert_eq!(cfg.download_jobs, 4);

        let mut cfg = cfg;
        cfg.data_root = dir.path().join("data");
        assert!(cfg.adopt(ResourceKind::BlastDb, Path::new("/x/nt/nt")));
        assert!(!cfg.adopt(ResourceKind::BlastDb, Path::new("/y/nt/nt")));
        cfg.save_to(&path).unwrap();
        let back = AppConfig::load_from(&path).unwrap();
        assert_eq!(back, cfg);
        assert_eq!(back.blast_db.as_deref(), Some(Path::new("/x/nt/nt")));
        assert_eq!(back.runs_dir(), dir.path().join("data/runs"));
    }

    #[test]
    fn partial_file_uses_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        std::fs::write(&path, r#"{"data_root": "/big/disk", "threads": 8}"#).unwrap();
        let cfg = AppConfig::load_from(&path).unwrap();
        assert_eq!(cfg.data_root, PathBuf::from("/big/disk"));
        assert_eq!(cfg.threads, 8);
        assert_eq!(cfg.sources, Sources::default());
        std::fs::write(&path, "not json").unwrap();
        assert!(AppConfig::load_from(&path).is_err());
    }
}
