//! Inventory of installed and imported resources, and import of external data used in place.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use serde::Serialize;

use super::blastdb::{self, detect_blast_dbs, parse_db_info};
use super::fsutil::{self, read_json};
use super::taxfiles::{TAXDB_FILES, TAXDUMP_FILES};
use super::{InstalledRecord, Target, hostindex, taxfiles};
use crate::blast;
use crate::config::{AppConfig, ResourceKind};
use crate::taxonomy;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    /// Downloaded or built into the data root.
    Managed,
    /// Registered external path, used in place.
    Imported,
}

#[derive(Debug, Clone, Serialize)]
pub struct BlastDbEntry {
    pub name: String,
    /// Path prefix usable as `-db`.
    pub prefix: PathBuf,
    pub origin: Origin,
    pub selected: bool,
    pub title: Option<String>,
    /// NCBI release date recorded at download (managed databases).
    pub version: Option<String>,
    /// Creation date reported by `blastdbcmd -info`.
    pub date: Option<String>,
    pub sequences: Option<u64>,
    pub letters: Option<u64>,
    pub size_bytes: u64,
    /// taxdb.btd/.bti next to the database (found by BLAST without extra setup).
    pub has_taxdb: bool,
    /// Set when the database cannot be read.
    pub error: Option<String>,
}

/// A taxdb or taxdump folder.
#[derive(Debug, Clone, Serialize)]
pub struct TaxEntry {
    pub path: PathBuf,
    pub origin: Origin,
    pub selected: bool,
    pub version: Option<String>,
    pub released: Option<String>,
    pub size_bytes: u64,
    /// Required files not present; empty when usable.
    pub missing: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct HostIndexEntry {
    pub name: String,
    pub path: PathBuf,
    pub origin: Origin,
    pub selected: bool,
    pub exists: bool,
    pub size_bytes: u64,
    /// SHA-256 for prebuilt indexes, `custom` for local builds.
    pub version: Option<String>,
}

/// Partially downloaded data that a new download of `target` resumes.
#[derive(Debug, Clone, Serialize)]
pub struct PendingDownload {
    pub target: String,
    pub path: PathBuf,
    pub bytes_on_disk: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Inventory {
    pub data_root: PathBuf,
    /// Free space on the data root filesystem.
    pub free_bytes: Option<u64>,
    pub blast_dbs: Vec<BlastDbEntry>,
    pub taxdb: Vec<TaxEntry>,
    pub taxdump: Vec<TaxEntry>,
    pub host_indexes: Vec<HostIndexEntry>,
    pub pending: Vec<PendingDownload>,
}

fn is_hidden(p: &Path) -> bool {
    p.file_name()
        .is_some_and(|n| n.to_string_lossy().starts_with('.'))
}

fn subdirs(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| p.is_dir() && !is_hidden(p))
                .collect()
        })
        .unwrap_or_default();
    out.sort();
    out
}

fn files_with_ext(dir: &Path, exts: &[&str]) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.is_file()
                        && !is_hidden(p)
                        && p.extension().is_some_and(|e| exts.iter().any(|x| e == *x))
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort();
    out
}

/// Size of all files belonging to a BLAST database prefix (`<prefix>.*`).
fn prefix_size(prefix: &Path) -> u64 {
    let (Some(dir), Some(stem)) = (prefix.parent(), prefix.file_name()) else {
        return 0;
    };
    let start = format!("{}.", stem.to_string_lossy());
    fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.file_name().to_string_lossy().starts_with(&start))
                .filter_map(|e| e.metadata().ok())
                .filter(|m| m.is_file())
                .map(|m| m.len())
                .sum()
        })
        .unwrap_or(0)
}

fn has_taxdb(dir: &Path) -> bool {
    TAXDB_FILES.iter().all(|f| dir.join(f).is_file())
}

fn blast_entry(
    cfg: &AppConfig,
    prefix: &Path,
    origin: Origin,
    version: Option<String>,
) -> BlastDbEntry {
    let (info, error) = match blast::db_info(prefix) {
        Ok(text) => (parse_db_info(&text), None),
        Err(e) => (Default::default(), Some(format!("{e:#}"))),
    };
    BlastDbEntry {
        name: prefix
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        prefix: prefix.to_path_buf(),
        origin,
        selected: cfg.blast_db.as_deref() == Some(prefix),
        title: info.title,
        version,
        date: info.date,
        sequences: info.sequences,
        letters: info.letters,
        size_bytes: prefix_size(prefix),
        has_taxdb: prefix.parent().is_some_and(has_taxdb),
        error,
    }
}

fn tax_entry(
    cfg: &AppConfig,
    kind: ResourceKind,
    dir: &Path,
    origin: Origin,
    record: Option<InstalledRecord>,
) -> TaxEntry {
    // merged.dmp is optional for lineage lookup; nodes.dmp and names.dmp are required.
    let (required, all): (&[&str], &[&str]) = if kind == ResourceKind::Taxdb {
        (&TAXDB_FILES, &TAXDB_FILES)
    } else {
        (&TAXDUMP_FILES[..2], &TAXDUMP_FILES)
    };
    let missing: Vec<String> = required
        .iter()
        .filter(|f| !dir.join(f).is_file())
        .map(|f| f.to_string())
        .collect();
    let size_bytes = all.iter().map(|f| fsutil::disk_size(&dir.join(f))).sum();
    TaxEntry {
        path: dir.to_path_buf(),
        origin,
        selected: cfg.selected(kind).map(PathBuf::as_path) == Some(dir),
        version: record.as_ref().map(|r| r.version.clone()),
        released: record.and_then(|r| r.released),
        size_bytes,
        missing,
    }
}

/// Lists everything installed in the data root or registered as imported.
/// Runs `blastdbcmd -info` for each BLAST database.
pub fn inventory(cfg: &AppConfig) -> Inventory {
    let mut blast_dbs = Vec::new();
    for dir in subdirs(&cfg.blastdb_dir()) {
        let dir_name = dir
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        for prefix in detect_blast_dbs(&dir) {
            let version = (prefix.file_name() == Some(dir_name.as_ref()))
                .then(|| blastdb::installed_record(cfg, &dir_name).map(|r| r.version))
                .flatten();
            blast_dbs.push(blast_entry(cfg, &prefix, Origin::Managed, version));
        }
    }
    let externals = cfg.imported.blast_dbs.iter().chain(cfg.blast_db.iter());
    for prefix in externals {
        if !blast_dbs.iter().any(|e: &BlastDbEntry| &e.prefix == prefix) {
            blast_dbs.push(blast_entry(cfg, prefix, Origin::Imported, None));
        }
    }

    let tax_dir = cfg.taxonomy_dir();
    let mut taxdb = Vec::new();
    let mut taxdump = Vec::new();
    for (kind, list, target) in [
        (ResourceKind::Taxdb, &mut taxdb, Target::Taxdb),
        (ResourceKind::Taxdump, &mut taxdump, Target::Taxdump),
    ] {
        let record: Option<InstalledRecord> = read_json(&taxfiles::record_path(cfg, &target));
        let probe = if kind == ResourceKind::Taxdb {
            "taxdb.btd"
        } else {
            "nodes.dmp"
        };
        if record.is_some() || tax_dir.join(probe).is_file() {
            list.push(tax_entry(cfg, kind, &tax_dir, Origin::Managed, record));
        }
        for dir in cfg.imported.list(kind).iter().chain(cfg.selected(kind)) {
            if !list.iter().any(|e: &TaxEntry| &e.path == dir) {
                list.push(tax_entry(cfg, kind, dir, Origin::Imported, None));
            }
        }
    }

    let mut host_indexes = Vec::new();
    let host_entry = |path: &Path, origin| {
        let file = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let record: Option<InstalledRecord> = read_json(&hostindex::record_path(cfg, &file));
        HostIndexEntry {
            name: file,
            path: path.to_path_buf(),
            origin,
            selected: cfg.host_index.as_deref() == Some(path),
            exists: path.is_file(),
            size_bytes: fsutil::disk_size(path),
            version: (origin == Origin::Managed)
                .then(|| record.map(|r| r.version))
                .flatten(),
        }
    };
    for p in files_with_ext(&cfg.deacon_dir(), &["idx", "pidx"]) {
        host_indexes.push(host_entry(&p, Origin::Managed));
    }
    for p in cfg
        .imported
        .host_indexes
        .iter()
        .chain(cfg.host_index.iter())
    {
        if !host_indexes.iter().any(|e: &HostIndexEntry| &e.path == p) {
            host_indexes.push(host_entry(p, Origin::Imported));
        }
    }

    Inventory {
        data_root: cfg.db_root().to_path_buf(),
        free_bytes: fsutil::free_space(cfg.db_root()).ok(),
        blast_dbs,
        taxdb,
        taxdump,
        host_indexes,
        pending: pending(cfg),
    }
}

fn pending(cfg: &AppConfig) -> Vec<PendingDownload> {
    let mut out = Vec::new();
    let mut push = |target: String, path: PathBuf| {
        let bytes_on_disk = fsutil::disk_size(&path);
        out.push(PendingDownload {
            target,
            path,
            bytes_on_disk,
        });
    };
    for dir in subdirs(&cfg.staging_dir()) {
        let name = dir
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        if !name.ends_with(".old") {
            push(name, dir);
        }
    }
    for dir in subdirs(&cfg.taxonomy_dir().join(".staging")) {
        let name = dir
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        push(name, dir);
    }
    if let Ok(rd) = fs::read_dir(cfg.deacon_dir().join(".staging")) {
        let mut files: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
        files.sort();
        for p in files {
            let name = p
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            if let Some(target) = name.strip_suffix(".part").or_else(|| {
                (name.ends_with(".idx") || name.ends_with(".pidx")).then_some(name.as_str())
            }) {
                push(target.to_string(), p);
            }
        }
    }
    out
}

/// A resource registered by [`import`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Import {
    pub kind: ResourceKind,
    pub path: PathBuf,
    /// The resource became the selected one of its kind.
    pub selected: bool,
}

const BLAST_EXTS: [&str; 12] = [
    "nal", "njs", "nin", "nsq", "nhr", "ndb", "nos", "nog", "not", "ntf", "nto", "nnd",
];

fn absolute(path: &Path) -> Result<PathBuf> {
    if let Ok(p) = path.canonicalize() {
        return Ok(p);
    }
    Ok(std::path::absolute(path)?)
}

/// Resources directly inside `dir`.
fn scan_dir(dir: &Path) -> Vec<(ResourceKind, PathBuf)> {
    let mut found = Vec::new();
    if taxonomy::is_taxdump_dir(dir) {
        found.push((ResourceKind::Taxdump, dir.to_path_buf()));
    }
    let dbs = detect_blast_dbs(dir);
    if dbs.is_empty() && has_taxdb(dir) {
        found.push((ResourceKind::Taxdb, dir.to_path_buf()));
    }
    found.extend(dbs.into_iter().map(|p| (ResourceKind::BlastDb, p)));
    found.extend(
        files_with_ext(dir, &["idx", "pidx"])
            .into_iter()
            .map(|p| (ResourceKind::HostIndex, p)),
    );
    found
}

fn detect(path: &Path) -> Result<Vec<(ResourceKind, PathBuf)>> {
    if path.is_file() {
        let ext = path
            .extension()
            .map(|e| e.to_string_lossy().into_owned())
            .unwrap_or_default();
        if ext == "idx" || ext == "pidx" {
            if fs::metadata(path)?.len() == 0 {
                bail!("{} is empty", path.display());
            }
            return Ok(vec![(ResourceKind::HostIndex, path.to_path_buf())]);
        }
        if BLAST_EXTS.contains(&ext.as_str()) {
            return Ok(vec![(ResourceKind::BlastDb, path.with_extension(""))]);
        }
        bail!(
            "{} is not a BLAST database file or deacon index (.idx/.pidx)",
            path.display()
        );
    }
    if path.is_dir() {
        let mut found = scan_dir(path);
        // Delivery disks often hold one folder per resource: look two levels down.
        if found.is_empty() {
            for sub in subdirs(path) {
                found.extend(scan_dir(&sub));
                for sub2 in subdirs(&sub) {
                    found.extend(scan_dir(&sub2));
                }
            }
        }
        return Ok(found);
    }
    // Not a file or folder: a BLAST database prefix such as /data/nt/nt.
    if let Some(dir) = path.parent()
        && detect_blast_dbs(dir).iter().any(|p| p == path)
    {
        return Ok(vec![(ResourceKind::BlastDb, path.to_path_buf())]);
    }
    bail!("{} not found", path.display())
}

/// Validates `path` and registers what it contains (BLAST databases, taxdump, taxdb, deacon
/// indexes) for use in place. Selects each resource whose kind has no selection yet.
/// The configuration is modified but not saved.
pub fn import(cfg: &mut AppConfig, path: &Path) -> Result<Vec<Import>> {
    let path = absolute(path)?;
    let mut errors = Vec::new();
    let mut valid = Vec::new();
    for (kind, p) in detect(&path)? {
        if kind == ResourceKind::BlastDb
            && let Err(e) = blast::db_info(&p)
        {
            errors.push(format!("{e:#}"));
            continue;
        }
        valid.push((kind, p));
    }
    if valid.is_empty() {
        if errors.is_empty() {
            bail!(
                "no BLAST database, taxonomy (taxdump/taxdb) or deacon index found in {}",
                path.display()
            );
        }
        bail!("{}", errors.join("\n"));
    }
    let managed = [cfg.blastdb_dir(), cfg.taxonomy_dir(), cfg.deacon_dir()];
    let mut out = Vec::new();
    for (kind, p) in valid {
        let is_managed = managed.iter().any(|m| p.starts_with(m));
        let list = cfg.imported.list_mut(kind);
        if !is_managed && !list.contains(&p) {
            list.push(p.clone());
        }
        let selected = cfg.adopt(kind, &p);
        out.push(Import {
            kind,
            path: p,
            selected,
        });
    }
    Ok(out)
}

/// Removes an imported path and clears it where selected. Files are not touched.
pub fn unregister(cfg: &mut AppConfig, path: &Path) -> bool {
    let mut changed = false;
    for kind in [
        ResourceKind::BlastDb,
        ResourceKind::Taxdb,
        ResourceKind::Taxdump,
        ResourceKind::HostIndex,
    ] {
        let list = cfg.imported.list_mut(kind);
        let before = list.len();
        list.retain(|p| p != path);
        changed |= list.len() != before;
        if cfg.selected(kind).map(PathBuf::as_path) == Some(path) {
            cfg.select(kind, None);
            changed = true;
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::{self, Tool};

    fn makeblastdb(dir: &Path, name: &str) {
        fs::create_dir_all(dir).unwrap();
        let fa = dir.join(format!("{name}.fa"));
        fs::write(&fa, ">a\nACGTACGTACGTAGCTAGCTAGCATCGATCGATCGA\n").unwrap();
        let out = std::process::Command::new(tools::find(Tool::Makeblastdb).unwrap())
            .args(["-dbtype", "nucl", "-in"])
            .arg(&fa)
            .arg("-out")
            .arg(dir.join(name))
            .output()
            .unwrap();
        assert!(out.status.success());
        fs::remove_file(fa).unwrap();
    }

    #[test]
    fn import_and_inventory() {
        let have_blast =
            tools::find(Tool::Makeblastdb).is_ok() && tools::find(Tool::Blastdbcmd).is_ok();
        let work = tempfile::tempdir().unwrap();
        let mut cfg = AppConfig {
            data_root: work.path().join("data"),
            ..Default::default()
        };
        let disk = work.path().join("disk");

        // Taxdump and host index on an external disk, one folder each.
        taxonomy::tests::write_taxdump(&disk.join("taxonomy"));
        fs::create_dir_all(disk.join("deacon")).unwrap();
        fs::write(disk.join("deacon/host.idx"), b"idx").unwrap();
        fs::write(disk.join("deacon/empty.pidx"), b"").unwrap();
        if have_blast {
            makeblastdb(&disk.join("blastdb/nt"), "nt");
            fs::write(disk.join("blastdb/nt/taxdb.btd"), b"").unwrap();
            fs::write(disk.join("blastdb/nt/taxdb.bti"), b"").unwrap();
        }
        let imported = import(&mut cfg, &disk).unwrap();
        let kinds: Vec<_> = imported.iter().map(|i| i.kind).collect();
        assert!(kinds.contains(&ResourceKind::Taxdump));
        assert!(kinds.contains(&ResourceKind::HostIndex));
        assert!(
            !kinds.contains(&ResourceKind::Taxdb),
            "taxdb next to a DB is implicit"
        );
        let disk = disk.canonicalize().unwrap();
        assert_eq!(cfg.taxdump_dir, Some(disk.join("taxonomy")));
        assert_eq!(cfg.imported.host_indexes.len(), 2);
        // Importing again does not duplicate.
        import(&mut cfg, &disk).unwrap();
        assert_eq!(cfg.imported.taxdump_dirs.len(), 1);

        // Managed resources in the data root.
        fs::create_dir_all(cfg.deacon_dir()).unwrap();
        fs::write(cfg.deacon_dir().join("panhuman-1.k31w15.idx"), b"x").unwrap();
        fs::create_dir_all(cfg.staging_dir().join("core_nt")).unwrap();
        fs::write(
            cfg.staging_dir().join("core_nt/core_nt.00.tar.gz.part"),
            b"12345",
        )
        .unwrap();

        let inv = inventory(&cfg);
        assert_eq!(inv.taxdump.len(), 1);
        assert!(inv.taxdump[0].missing.is_empty() && inv.taxdump[0].selected);
        assert_eq!(inv.host_indexes.len(), 3);
        assert_eq!(inv.host_indexes[0].origin, Origin::Managed);
        assert_eq!(inv.pending.len(), 1);
        assert_eq!(inv.pending[0].target, "core_nt");
        assert_eq!(inv.pending[0].bytes_on_disk, 5);
        assert!(inv.free_bytes.is_some());
        serde_json::to_string(&inv).unwrap();

        if have_blast {
            let prefix = disk.join("blastdb/nt/nt");
            assert_eq!(cfg.blast_db.as_ref(), Some(&prefix));
            let db = inv.blast_dbs.iter().find(|d| d.prefix == prefix).unwrap();
            assert_eq!(db.sequences, Some(1));
            assert!(db.has_taxdb && db.selected && db.error.is_none());
            assert!(db.size_bytes > 0);

            // Prefix and single-file forms.
            let mut c2 = AppConfig::default();
            assert_eq!(import(&mut c2, &prefix).unwrap()[0].path, prefix);
            let mut c3 = AppConfig::default();
            assert_eq!(
                import(&mut c3, &prefix.with_extension("nin")).unwrap()[0].path,
                prefix
            );
        }

        assert!(unregister(&mut cfg, &disk.join("taxonomy")));
        assert!(cfg.taxdump_dir.is_none() && cfg.imported.taxdump_dirs.is_empty());
        assert!(!unregister(&mut cfg, Path::new("/nowhere")));

        let empty = work.path().join("empty");
        fs::create_dir_all(&empty).unwrap();
        assert!(import(&mut cfg, &empty).is_err());
        assert!(import(&mut cfg, &work.path().join("missing")).is_err());
    }

    #[test]
    fn broken_blast_db_is_rejected() {
        if tools::find(Tool::Blastdbcmd).is_err() {
            return;
        }
        let work = tempfile::tempdir().unwrap();
        fs::write(work.path().join("bad.nin"), b"garbage").unwrap();
        let mut cfg = AppConfig::default();
        let e = import(&mut cfg, work.path()).unwrap_err();
        assert!(
            e.to_string().contains("not a usable BLAST database"),
            "{e:#}"
        );
        assert!(cfg.blast_db.is_none());
    }
}
