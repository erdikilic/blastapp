//! NCBI BLAST databases: metadata, parallel volume download, verification and staged install.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use super::fsutil::{self, read_json, write_json_atomic};
use super::http::{Http, is_not_found, join_url};
use super::{
    InstallStatus, InstalledRecord, OnEvent, Outcome, Phase, Progress, is_safe_name, message, now,
    phase, warn,
};
use crate::blast;
use crate::config::{AppConfig, ResourceKind};
use crate::process::{CancelToken, Cancelled, is_cancelled_error};

/// Version record inside an installed database folder.
pub(crate) const RECORD: &str = "blastapp-db.json";
/// Download state inside a staging folder; absent once the staged copy is complete.
pub(crate) const STATE: &str = "blastapp-staging.json";
/// Extra free space required on top of the estimate.
const SPACE_MARGIN: u64 = 512 * 1024 * 1024;

/// `<name>-nucl-metadata.json` published next to each NCBI BLAST database.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DbMetadata {
    pub dbname: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub dbtype: String,
    #[serde(default)]
    pub description: String,
    #[serde(rename = "number-of-letters", default)]
    pub letters: u64,
    #[serde(rename = "number-of-sequences", default)]
    pub sequences: u64,
    /// Volume archive URLs (`ftp://...`). Only the file names are used.
    pub files: Vec<String>,
    #[serde(rename = "last-updated")]
    pub last_updated: String,
    /// Extracted size (without the taxdb files bundled in each archive).
    #[serde(rename = "bytes-total", default)]
    pub bytes_total: u64,
    #[serde(rename = "bytes-total-compressed", default)]
    pub bytes_total_compressed: u64,
}

impl DbMetadata {
    pub fn parse(text: &str) -> Result<Self> {
        serde_json::from_str(text).context("invalid BLAST database metadata")
    }

    /// Archive file names, e.g. `nt.000.tar.gz`.
    pub fn volume_files(&self) -> Result<Vec<String>> {
        if self.files.is_empty() {
            bail!("metadata for {} lists no files", self.dbname);
        }
        self.files
            .iter()
            .map(|u| {
                let name = u.rsplit('/').next().unwrap_or_default();
                if !is_safe_name(name) || !name.ends_with(".tar.gz") {
                    bail!("unexpected file in metadata: {u}");
                }
                Ok(name.to_string())
            })
            .collect()
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct StagingState {
    /// `last-updated` of the release being downloaded.
    version: String,
    /// Extracted archives and their compressed sizes.
    done: BTreeMap<String, u64>,
}

/// Fields of `blastdbcmd -info`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct DbInfo {
    pub title: Option<String>,
    pub sequences: Option<u64>,
    pub letters: Option<u64>,
    pub date: Option<String>,
    pub format_version: Option<u32>,
}

fn parse_count(s: &str) -> Option<u64> {
    s.trim().replace(',', "").parse().ok()
}

pub fn parse_db_info(text: &str) -> DbInfo {
    let mut info = DbInfo::default();
    for line in text.lines() {
        let t = line.trim();
        if let Some(v) = t.strip_prefix("Database:") {
            info.title.get_or_insert_with(|| v.trim().to_string());
        } else if let Some((seqs, rest)) = t.split_once(" sequences;") {
            info.sequences = parse_count(seqs);
            info.letters = rest
                .trim()
                .strip_suffix("total bases")
                .or_else(|| rest.trim().strip_suffix("total residues"))
                .and_then(parse_count);
        } else if let Some(v) = t.strip_prefix("Date:") {
            let d = v.split('\t').next().unwrap_or_default();
            info.date = Some(d.split_whitespace().collect::<Vec<_>>().join(" "));
        } else if let Some(v) = t.strip_prefix("BLASTDB Version:") {
            info.format_version = v.trim().parse().ok();
        }
    }
    info
}

/// BLAST database prefixes in `dir`: alias files (`.nal`) and single databases (`.nin`,
/// `.njs`). Volumes covered by an alias or `.njs` (`nt.000` under `nt`) are not listed.
pub fn detect_blast_dbs(dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut groups = BTreeSet::new();
    let mut singles = BTreeSet::new();
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if let Some(stem) = name
            .strip_suffix(".nal")
            .or_else(|| name.strip_suffix(".njs"))
        {
            groups.insert(stem.to_string());
        } else if let Some(stem) = name.strip_suffix(".nin") {
            singles.insert(stem.to_string());
        }
    }
    let is_volume_of_group = |s: &str| {
        s.rsplit_once('.').is_some_and(|(base, num)| {
            !num.is_empty() && num.chars().all(|c| c.is_ascii_digit()) && groups.contains(base)
        })
    };
    let mut out: BTreeSet<String> = groups.clone();
    out.extend(singles.into_iter().filter(|s| !is_volume_of_group(s)));
    out.into_iter().map(|s| dir.join(s)).collect()
}

fn metadata_url(cfg: &AppConfig, name: &str) -> String {
    join_url(
        &cfg.sources.ncbi_blast_db,
        &format!("{name}-nucl-metadata.json"),
    )
}

fn fetch_metadata(
    cfg: &AppConfig,
    http: &Http,
    name: &str,
    cancel: &CancelToken,
) -> Result<(DbMetadata, String)> {
    let url = metadata_url(cfg, name);
    let text = match http.get_text(&url, cancel) {
        Ok(t) => t,
        Err(e) if is_not_found(&e) => {
            bail!(
                "no nucleotide BLAST database named {name:?} at {}",
                cfg.sources.ncbi_blast_db
            )
        }
        Err(e) => return Err(e),
    };
    let meta = DbMetadata::parse(&text).with_context(|| format!("reading {url}"))?;
    Ok((meta, text))
}

fn staged_complete(staging: &Path) -> bool {
    staging.join(RECORD).is_file() && !staging.join(STATE).exists()
}

pub(crate) fn installed_record(cfg: &AppConfig, name: &str) -> Option<InstalledRecord> {
    read_json(&cfg.blastdb_dir().join(name).join(RECORD))
}

pub(super) fn versions(
    cfg: &AppConfig,
    http: &Http,
    name: &str,
    cancel: &CancelToken,
) -> Result<(Option<String>, String)> {
    let (meta, _) = fetch_metadata(cfg, http, name, cancel)?;
    Ok((
        installed_record(cfg, name).map(|r| r.version),
        meta.last_updated,
    ))
}

pub(super) fn install(
    cfg: &AppConfig,
    http: &Http,
    name: &str,
    require_installed: bool,
    cancel: &CancelToken,
    on_event: OnEvent,
) -> Result<Outcome> {
    if !is_safe_name(name) {
        bail!("invalid database name {name:?}");
    }
    phase(on_event, name, Phase::Checking);
    let live = cfg.blastdb_dir().join(name);
    let staging = cfg.staging_dir().join(name);
    let old = cfg.staging_dir().join(format!("{name}.old"));
    fsutil::recover_swap(&staging, &live, &old, staged_complete(&staging))?;

    let installed = installed_record(cfg, name);
    if require_installed && installed.is_none() {
        bail!(
            "{name} is not installed in {}; download it first",
            cfg.db_root().display()
        );
    }
    let (meta, meta_text) = fetch_metadata(cfg, http, name, cancel)?;
    let outcome = |status, previous: Option<String>| Outcome {
        target: name.to_string(),
        kind: ResourceKind::BlastDb,
        path: live.join(name),
        version: meta.last_updated.clone(),
        status,
        previous_version: previous,
    };
    if let Some(rec) = &installed
        && rec.version == meta.last_updated
    {
        return Ok(outcome(InstallStatus::UpToDate, None));
    }

    let staged: Option<InstalledRecord> = read_json(&staging.join(RECORD));
    let ready = staged_complete(&staging) && staged.is_some_and(|r| r.version == meta.last_updated);
    if !ready {
        stage(
            cfg, http, name, &meta, &meta_text, &staging, cancel, on_event,
        )?;
    }

    phase(on_event, name, Phase::Installing);
    cancel.check()?;
    fsutil::swap_in(&staging, &live, &old)?;
    Ok(match installed {
        Some(prev) => outcome(InstallStatus::Updated, Some(prev.version)),
        None => outcome(InstallStatus::Installed, None),
    })
}

/// Downloads, extracts and verifies all volumes into `staging`.
#[allow(clippy::too_many_arguments)]
fn stage(
    cfg: &AppConfig,
    http: &Http,
    name: &str,
    meta: &DbMetadata,
    meta_text: &str,
    staging: &Path,
    cancel: &CancelToken,
    on_event: OnEvent,
) -> Result<()> {
    let files = meta.volume_files()?;
    let state_path = staging.join(STATE);
    let mut state: StagingState = read_json(&state_path).unwrap_or_default();
    if staging.exists() && state.version != meta.last_updated {
        if fsutil::disk_size(staging) > 0 {
            warn(
                on_event,
                name,
                format!(
                    "discarding partial download of an older release ({})",
                    if state.version.is_empty() {
                        "unknown"
                    } else {
                        &state.version
                    }
                ),
            );
        }
        fs::remove_dir_all(staging).with_context(|| format!("removing {}", staging.display()))?;
        state = StagingState::default();
    }
    state.version = meta.last_updated.clone();
    state.done.retain(|f, _| files.contains(f));

    let todo: Vec<String> = files
        .iter()
        .filter(|f| !state.done.contains_key(*f))
        .cloned()
        .collect();
    let remaining = todo.len() as f64 / files.len() as f64;
    let estimate = ((meta.bytes_total + meta.bytes_total_compressed) as f64 * remaining) as u64;
    let partial: u64 = todo
        .iter()
        .map(|f| {
            fsutil::disk_size(&staging.join(f))
                + fsutil::disk_size(&super::http::with_suffix(&staging.join(f), ".part"))
        })
        .sum();
    fsutil::ensure_space(staging, estimate.saturating_sub(partial) + SPACE_MARGIN)?;
    fs::create_dir_all(staging).with_context(|| format!("creating {}", staging.display()))?;
    write_json_atomic(&state_path, &state)?;

    phase(on_event, name, Phase::Downloading);
    if !state.done.is_empty() || partial > 0 {
        message(
            on_event,
            name,
            format!(
                "resuming: {} of {} volumes already done",
                state.done.len(),
                files.len()
            ),
        );
    }
    let done_bytes: u64 = state.done.values().sum();
    let progress = Progress::new(
        name,
        meta.bytes_total_compressed.max(done_bytes),
        files.len(),
        on_event,
    );
    progress.preset(done_bytes, state.done.len());
    let state = Mutex::new(state);
    run_workers(cfg.download_jobs, &todo, cancel, |file, token| {
        fetch_volume(
            cfg,
            http,
            name,
            file,
            staging,
            &state,
            &state_path,
            &progress,
            token,
        )
    })?;
    progress.emit(true);

    phase(on_event, name, Phase::Verifying);
    let info = parse_db_info(&blast::db_info(&staging.join(name))?);
    if meta.sequences > 0 && info.sequences.is_some_and(|n| n != meta.sequences) {
        warn(
            on_event,
            name,
            format!(
                "sequence count {} differs from NCBI metadata ({})",
                info.sequences.unwrap_or_default(),
                meta.sequences
            ),
        );
    }
    fs::write(
        staging.join(format!("{name}-nucl-metadata.json")),
        meta_text,
    )?;
    write_json_atomic(
        &staging.join(RECORD),
        &InstalledRecord {
            target: name.to_string(),
            version: meta.last_updated.clone(),
            released: Some(meta.last_updated.clone()),
            source: cfg.sources.ncbi_blast_db.clone(),
            installed_at: now(),
        },
    )?;
    fs::remove_file(&state_path)?;
    Ok(())
}

/// Lock shared by workers so archives sharing file names (taxdb) are not extracted concurrently.
static EXTRACT_LOCK: Mutex<()> = Mutex::new(());

#[allow(clippy::too_many_arguments)]
fn fetch_volume(
    cfg: &AppConfig,
    http: &Http,
    name: &str,
    file: &str,
    staging: &Path,
    state: &Mutex<StagingState>,
    state_path: &Path,
    progress: &Progress,
    cancel: &CancelToken,
) -> Result<()> {
    let url = join_url(&cfg.sources.ncbi_blast_db, file);
    let expected = fsutil::parse_md5(&http.get_text(&format!("{url}.md5"), cancel)?, file)?;
    let archive = staging.join(file);
    for attempt in 0..2 {
        http.download(&url, &archive, &|d| progress.bytes(d), cancel)?;
        let got = fsutil::md5_file(&archive, cancel)?;
        if got == expected {
            break;
        }
        let len = fsutil::disk_size(&archive);
        fs::remove_file(&archive)?;
        progress.bytes(-(len as i64));
        if attempt == 1 {
            bail!("checksum mismatch for {file} (expected {expected}, got {got})");
        }
        warn(
            progress.on_event(),
            name,
            format!("checksum mismatch for {file}; downloading again"),
        );
    }
    let size = fsutil::disk_size(&archive);
    {
        let _guard = EXTRACT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        fsutil::extract_tar_gz(&archive, staging, cancel)?;
    }
    {
        let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
        st.done.insert(file.to_string(), size);
        write_json_atomic(state_path, &*st)?;
    }
    fs::remove_file(&archive)?;
    progress.file_done();
    Ok(())
}

/// Runs `job` for each item on up to `jobs` threads. The first error cancels the rest.
pub(crate) fn run_workers<F>(
    jobs: usize,
    items: &[String],
    cancel: &CancelToken,
    job: F,
) -> Result<()>
where
    F: Fn(&str, &CancelToken) -> Result<()> + Sync,
{
    let inner = CancelToken::new();
    let next = AtomicUsize::new(0);
    let finished = AtomicBool::new(false);
    let first_err: Mutex<Option<anyhow::Error>> = Mutex::new(None);
    let jobs = jobs.clamp(1, 16).min(items.len().max(1));
    std::thread::scope(|s| {
        s.spawn(|| {
            while !finished.load(Ordering::SeqCst) {
                if cancel.is_cancelled() {
                    inner.cancel();
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        });
        let handles: Vec<_> = (0..jobs)
            .map(|_| {
                s.spawn(|| {
                    while !inner.is_cancelled() {
                        let i = next.fetch_add(1, Ordering::SeqCst);
                        let Some(item) = items.get(i) else { break };
                        if let Err(e) = job(item, &inner) {
                            if !is_cancelled_error(&e) {
                                first_err
                                    .lock()
                                    .unwrap_or_else(|p| p.into_inner())
                                    .get_or_insert(e);
                            }
                            inner.cancel();
                        }
                    }
                })
            })
            .collect();
        for h in handles {
            if h.join().is_err() {
                first_err
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .get_or_insert_with(|| anyhow::anyhow!("download worker panicked"));
                inner.cancel();
            }
        }
        finished.store(true, Ordering::SeqCst);
    });
    if let Some(e) = first_err.into_inner().unwrap_or_else(|p| p.into_inner()) {
        return Err(e);
    }
    cancel.check()?;
    if inner.is_cancelled() {
        bail!(Cancelled);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dbmanager::DbEvent;
    use crate::dbmanager::fsutil::tests::write_tar_gz;
    use crate::dbmanager::http::tests::TestServer;
    use crate::tools::{self, Tool};

    const CORE_NT: &str = include_str!("../../tests/fixtures/dbmanager/core_nt-nucl-metadata.json");
    const S16: &str =
        include_str!("../../tests/fixtures/dbmanager/16S_ribosomal_RNA-nucl-metadata.json");

    #[test]
    fn metadata_fixture() {
        let m = DbMetadata::parse(CORE_NT).unwrap();
        assert_eq!(m.dbname, "core_nt");
        assert_eq!(m.dbtype, "Nucleotide");
        let files = m.volume_files().unwrap();
        assert_eq!(files.len(), 94);
        assert_eq!(files[0], "core_nt.00.tar.gz");
        assert!(m.bytes_total_compressed > 200_000_000_000);
        assert!(m.sequences > 100_000_000);
        assert!(m.last_updated.starts_with("20"));

        let m = DbMetadata::parse(S16).unwrap();
        assert_eq!(m.volume_files().unwrap(), vec!["16S_ribosomal_RNA.tar.gz"]);

        let bad = CORE_NT.replace("core_nt.00.tar.gz", ".hidden.tar.gz");
        assert!(DbMetadata::parse(&bad).unwrap().volume_files().is_err());
    }

    #[test]
    fn info_parsing() {
        let text = "Database: 16S ribosomal RNA (Bacteria and Archaea type strains)\n\t27,657 sequences; 40,064,577 total bases\n\nDate: Dec 15, 2026  5:36 AM\tLongest sequence: 3,600 bases\n\nBLASTDB Version: 5\n\nVolumes:\n\t/x/16S_ribosomal_RNA\n";
        let i = parse_db_info(text);
        assert_eq!(
            i.title.as_deref(),
            Some("16S ribosomal RNA (Bacteria and Archaea type strains)")
        );
        assert_eq!(i.sequences, Some(27_657));
        assert_eq!(i.letters, Some(40_064_577));
        assert_eq!(i.date.as_deref(), Some("Dec 15, 2026 5:36 AM"));
        assert_eq!(i.format_version, Some(5));
    }

    #[test]
    fn prefix_detection() {
        let dir = tempfile::tempdir().unwrap();
        for f in [
            "nt.nal",
            "nt.000.nin",
            "nt.001.nin",
            "nt.000.nsq",
            "solo.nin",
            "solo.nsq",
            "v5.njs",
            "v5.00.nin",
            "taxdb.btd",
        ] {
            fs::write(dir.path().join(f), "").unwrap();
        }
        let got: Vec<_> = detect_blast_dbs(dir.path())
            .into_iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(got, vec!["nt", "solo", "v5"]);
        assert!(detect_blast_dbs(&dir.path().join("missing")).is_empty());
    }

    #[test]
    fn workers_stop_on_first_error() {
        let items: Vec<String> = (0..20).map(|i| i.to_string()).collect();
        let ran = AtomicUsize::new(0);
        let r = run_workers(3, &items, &CancelToken::new(), |item, _| {
            ran.fetch_add(1, Ordering::SeqCst);
            if item == "2" {
                bail!("boom");
            }
            std::thread::sleep(Duration::from_millis(20));
            Ok(())
        });
        assert_eq!(r.unwrap_err().to_string(), "boom");
        assert!(ran.load(Ordering::SeqCst) < 20);

        let c = CancelToken::new();
        c.cancel();
        let r = run_workers(2, &items, &c, |_, _| Ok(()));
        assert!(is_cancelled_error(&r.unwrap_err()));
    }

    /// Builds a two-volume BLAST database with makeblastdb and packs each volume like NCBI.
    fn make_db(dir: &Path, name: &str, seqs: usize) -> Vec<(String, Vec<u8>)> {
        let src = dir.join("src");
        fs::create_dir_all(&src).unwrap();
        let mut fasta = String::new();
        let mut rng = 12345u64;
        for i in 0..seqs {
            fasta.push_str(&format!(">seq{i}\n"));
            for _ in 0..20_000 {
                rng ^= rng << 13;
                rng ^= rng >> 7;
                rng ^= rng << 17;
                fasta.push(b"ACGT"[(rng % 4) as usize] as char);
            }
            fasta.push('\n');
        }
        fs::write(src.join("in.fa"), fasta).unwrap();
        let status = std::process::Command::new(tools::find(Tool::Makeblastdb).unwrap())
            .args(["-dbtype", "nucl", "-parse_seqids", "-max_file_sz", "20000"])
            .arg("-in")
            .arg(src.join("in.fa"))
            .arg("-out")
            .arg(src.join(name))
            .arg("-title")
            .arg(name)
            .output()
            .unwrap();
        assert!(
            status.status.success(),
            "{}",
            String::from_utf8_lossy(&status.stderr)
        );
        let mut groups: BTreeMap<String, Vec<(String, Vec<u8>)>> = BTreeMap::new();
        for e in fs::read_dir(&src).unwrap().flatten() {
            let f = e.file_name().to_string_lossy().into_owned();
            if f == "in.fa" {
                continue;
            }
            let rest = &f[name.len() + 1..];
            let vol = match rest.split_once('.') {
                Some((v, _)) if v.chars().all(|c| c.is_ascii_digit()) => v.to_string(),
                _ => "00".to_string(),
            };
            groups
                .entry(vol)
                .or_default()
                .push((f.clone(), fs::read(e.path()).unwrap()));
        }
        assert!(groups.len() >= 2, "expected several volumes: {groups:?}");
        groups
            .into_iter()
            .map(|(vol, files)| {
                let archive = dir.join(format!("{name}.{vol}.tar.gz"));
                let refs: Vec<(&str, &[u8])> = files
                    .iter()
                    .map(|(n, d)| (n.as_str(), d.as_slice()))
                    .collect();
                write_tar_gz(&archive, &refs);
                (format!("{name}.{vol}.tar.gz"), fs::read(&archive).unwrap())
            })
            .collect()
    }

    fn publish(server: &TestServer, name: &str, date: &str, archives: &[(String, Vec<u8>)]) {
        let files: Vec<String> = archives
            .iter()
            .map(|(f, _)| format!("ftp://ftp.example.org/blast/db/{f}"))
            .collect();
        let compressed: usize = archives.iter().map(|(_, d)| d.len()).sum();
        let meta = serde_json::json!({
            "dbname": name, "version": "1.1", "dbtype": "Nucleotide", "description": name,
            "number-of-letters": 0, "number-of-sequences": 0, "files": files,
            "last-updated": date, "bytes-total": compressed * 4,
            "bytes-total-compressed": compressed, "number-of-volumes": archives.len(),
        });
        server.put(&format!("{name}-nucl-metadata.json"), meta.to_string());
        for (f, data) in archives {
            use md5::Digest;
            let sum: String = md5::Md5::digest(data)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            server.put(f, data.clone());
            server.put(&format!("{f}.md5"), format!("{sum}  {f}\n"));
        }
    }

    fn cfg_for(server: &TestServer, root: &Path) -> AppConfig {
        let mut cfg = AppConfig {
            data_root: root.to_path_buf(),
            download_jobs: 2,
            ..Default::default()
        };
        cfg.sources.ncbi_blast_db = server.base.clone();
        cfg
    }

    #[test]
    fn install_resume_update() {
        if tools::find(Tool::Makeblastdb).is_err() || tools::find(Tool::Blastdbcmd).is_err() {
            eprintln!("skipping: BLAST+ tools not found");
            return;
        }
        let work = tempfile::tempdir().unwrap();
        let archives = make_db(work.path(), "mini", 12);
        let server = TestServer::start();
        publish(&server, "mini", "2026-12-01T00:00:00", &archives);
        let root = work.path().join("data");
        let cfg = cfg_for(&server, &root);
        let http = Http::new();
        let events = Mutex::new(Vec::new());
        let on = |e: DbEvent| events.lock().unwrap().push(e);

        // Cancelled first attempt leaves resumable state behind.
        let c = CancelToken::new();
        c.cancel();
        let e = install(&cfg, &http, "mini", false, &c, &on).unwrap_err();
        assert!(is_cancelled_error(&e));
        assert!(root.join("blastdb/.staging/mini").join(STATE).is_file());
        assert!(!root.join("blastdb/mini").exists());

        // Simulate one volume already done and one partially downloaded.
        let staging = root.join("blastdb/.staging/mini");
        let (first, data) = &archives[0];
        fs::write(staging.join(first), data).unwrap();
        let (second, data2) = &archives[1];
        fs::write(
            staging.join(format!("{second}.part")),
            &data2[..data2.len() / 2],
        )
        .unwrap();

        let out = install(&cfg, &http, "mini", false, &CancelToken::new(), &on).unwrap();
        assert_eq!(out.status, InstallStatus::Installed);
        assert_eq!(out.path, root.join("blastdb/mini/mini"));
        assert!(!staging.exists());
        let info = parse_db_info(&blast::db_info(&out.path).unwrap());
        assert_eq!(info.sequences, Some(12));
        let rec = installed_record(&cfg, "mini").unwrap();
        assert_eq!(rec.version, "2026-12-01T00:00:00");
        assert!(events.lock().unwrap().iter().any(|e| matches!(
            e,
            DbEvent::Progress { files_done, files_total, .. } if files_done == files_total
        )));

        // Same release: nothing to do.
        let out = install(&cfg, &http, "mini", true, &CancelToken::new(), &on).unwrap();
        assert_eq!(out.status, InstallStatus::UpToDate);
        let (inst, avail) = versions(&cfg, &http, "mini", &CancelToken::new()).unwrap();
        assert_eq!(inst.as_deref(), Some(avail.as_str()));

        // New release with a corrupt archive: install fails, live copy untouched.
        let archives2 = make_db(&work.path().join("v2"), "mini", 15);
        publish(&server, "mini", "2026-12-08T00:00:00", &archives2);
        server.put(&archives2[0].0, b"garbage".to_vec());
        let e = install(&cfg, &http, "mini", true, &CancelToken::new(), &on).unwrap_err();
        assert!(e.to_string().contains("checksum mismatch"), "{e:#}");
        assert_eq!(
            parse_db_info(&blast::db_info(&out.path).unwrap()).sequences,
            Some(12)
        );

        // Fixed: update swaps in the new release.
        publish(&server, "mini", "2026-12-08T00:00:00", &archives2);
        let out = install(&cfg, &http, "mini", true, &CancelToken::new(), &on).unwrap();
        assert_eq!(out.status, InstallStatus::Updated);
        assert_eq!(out.previous_version.as_deref(), Some("2026-12-01T00:00:00"));
        assert_eq!(
            parse_db_info(&blast::db_info(&out.path).unwrap()).sequences,
            Some(15)
        );
        assert!(!root.join("blastdb/.staging/mini.old").exists());
        assert!(root.join("blastdb/mini/mini-nucl-metadata.json").is_file());

        // Unknown database.
        let e = install(&cfg, &http, "nope", false, &CancelToken::new(), &on).unwrap_err();
        assert!(e.to_string().contains("no nucleotide BLAST database"));
        let e = install(&cfg, &http, "other", true, &CancelToken::new(), &on).unwrap_err();
        assert!(e.to_string().contains("not installed"));
    }

    #[test]
    #[ignore = "network: fetches NCBI metadata"]
    fn live_ncbi_metadata() {
        let cfg = AppConfig::default();
        let (m, _) = fetch_metadata(&cfg, &Http::new(), "nt", &CancelToken::new()).unwrap();
        assert!(m.volume_files().unwrap().len() > 100);
    }
}
