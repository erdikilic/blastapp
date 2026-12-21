//! NCBI `taxdb.tar.gz` and `taxdump.tar.gz`, installed into `<data_root>/taxonomy/`.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use super::fsutil::{self, read_json, write_json_atomic};
use super::http::{Http, join_url, with_suffix};
use super::{
    InstallStatus, InstalledRecord, OnEvent, Outcome, Phase, Progress, Target, now, phase, warn,
};
use crate::config::AppConfig;
use crate::process::CancelToken;

pub(crate) const TAXDB_FILES: [&str; 2] = ["taxdb.btd", "taxdb.bti"];
pub(crate) const TAXDUMP_FILES: [&str; 3] = ["nodes.dmp", "names.dmp", "merged.dmp"];
/// Free space required relative to the archive size (extraction plus the archive itself).
const EXPANSION: u64 = 8;
const SPACE_MARGIN: u64 = 64 * 1024 * 1024;

struct Spec {
    base: String,
    file: &'static str,
    record: &'static str,
    required: &'static [&'static str],
}

fn spec(cfg: &AppConfig, target: &Target) -> Spec {
    match target {
        Target::Taxdb => Spec {
            base: cfg.sources.ncbi_blast_db.clone(),
            file: "taxdb.tar.gz",
            record: "blastapp-taxdb.json",
            required: &TAXDB_FILES,
        },
        Target::Taxdump => Spec {
            base: cfg.sources.ncbi_taxonomy.clone(),
            file: "taxdump.tar.gz",
            record: "blastapp-taxdump.json",
            required: &TAXDUMP_FILES,
        },
        _ => unreachable!("not a taxonomy target"),
    }
}

pub(super) fn staging_dir(cfg: &AppConfig, target: &Target) -> PathBuf {
    cfg.taxonomy_dir().join(".staging").join(target.to_string())
}

pub(crate) fn record_path(cfg: &AppConfig, target: &Target) -> PathBuf {
    cfg.taxonomy_dir().join(spec(cfg, target).record)
}

fn remote_md5(http: &Http, spec: &Spec, cancel: &CancelToken) -> Result<String> {
    let url = join_url(&spec.base, &format!("{}.md5", spec.file));
    fsutil::parse_md5(&http.get_text(&url, cancel)?, spec.file)
}

pub(super) fn versions(
    cfg: &AppConfig,
    http: &Http,
    target: &Target,
    cancel: &CancelToken,
) -> Result<(Option<String>, String)> {
    let spec = spec(cfg, target);
    let installed: Option<InstalledRecord> = read_json(&record_path(cfg, target));
    Ok((
        installed.map(|r| r.version),
        remote_md5(http, &spec, cancel)?,
    ))
}

pub(super) fn install(
    cfg: &AppConfig,
    http: &Http,
    target: &Target,
    require_installed: bool,
    cancel: &CancelToken,
    on_event: OnEvent,
) -> Result<Outcome> {
    let spec = spec(cfg, target);
    let name = target.to_string();
    let dest = cfg.taxonomy_dir();
    phase(on_event, &name, Phase::Checking);
    let installed: Option<InstalledRecord> = read_json(&dest.join(spec.record));
    if require_installed && installed.is_none() {
        bail!(
            "{name} is not installed in {}; download it first",
            dest.display()
        );
    }
    let md5 = remote_md5(http, &spec, cancel)?;
    let outcome = |status, previous| Outcome {
        target: name.clone(),
        kind: target.kind(),
        path: dest.clone(),
        version: md5.clone(),
        status,
        previous_version: previous,
    };
    let complete = spec.required.iter().all(|f| dest.join(f).is_file());
    if complete && installed.as_ref().is_some_and(|r| r.version == md5) {
        return Ok(outcome(InstallStatus::UpToDate, None));
    }

    let staging = staging_dir(cfg, target);
    let marker = staging.join("expected.md5");
    if staging.exists() && fs::read_to_string(&marker).ok().as_deref() != Some(md5.as_str()) {
        fs::remove_dir_all(&staging).with_context(|| format!("removing {}", staging.display()))?;
    }
    fs::create_dir_all(&staging).with_context(|| format!("creating {}", staging.display()))?;
    fs::write(&marker, &md5)?;

    let url = join_url(&spec.base, spec.file);
    let remote = http.head(&url, cancel)?;
    let archive = staging.join(spec.file);
    let have = fsutil::disk_size(&archive) + fsutil::disk_size(&with_suffix(&archive, ".part"));
    if let Some(size) = remote.size {
        fsutil::ensure_space(
            &staging,
            (size * EXPANSION).saturating_sub(have) + SPACE_MARGIN,
        )?;
    }

    phase(on_event, &name, Phase::Downloading);
    let progress = Progress::new(&name, remote.size.unwrap_or(0), 1, on_event);
    for attempt in 0..2 {
        http.download(&url, &archive, &|d| progress.bytes(d), cancel)?;
        phase(on_event, &name, Phase::Verifying);
        let got = fsutil::md5_file(&archive, cancel)?;
        if got == md5 {
            break;
        }
        let len = fsutil::disk_size(&archive);
        fs::remove_file(&archive)?;
        progress.bytes(-(len as i64));
        if attempt == 1 {
            bail!(
                "checksum mismatch for {} (expected {md5}, got {got})",
                spec.file
            );
        }
        warn(
            on_event,
            &name,
            format!("checksum mismatch for {}; downloading again", spec.file),
        );
        phase(on_event, &name, Phase::Downloading);
    }
    progress.file_done();

    phase(on_event, &name, Phase::Extracting);
    let unpacked = staging.join("files");
    if unpacked.exists() {
        fs::remove_dir_all(&unpacked)?;
    }
    let files = fsutil::extract_tar_gz(&archive, &unpacked, cancel)?;
    let missing: Vec<_> = spec
        .required
        .iter()
        .filter(|f| !unpacked.join(f).is_file())
        .collect();
    if !missing.is_empty() {
        bail!("{} does not contain {:?}", spec.file, missing);
    }

    phase(on_event, &name, Phase::Installing);
    cancel.check()?;
    install_files(&unpacked, &files, &dest)?;
    write_json_atomic(
        &dest.join(spec.record),
        &InstalledRecord {
            target: name.clone(),
            version: md5.clone(),
            released: remote.last_modified,
            source: url,
            installed_at: now(),
        },
    )?;
    fs::remove_dir_all(&staging).with_context(|| format!("removing {}", staging.display()))?;
    Ok(match installed {
        Some(prev) => outcome(InstallStatus::Updated, Some(prev.version)),
        None => outcome(InstallStatus::Installed, None),
    })
}

/// Moves extracted files into `dest`; each rename atomically replaces the previous file.
fn install_files(from: &Path, files: &[PathBuf], dest: &Path) -> Result<()> {
    for f in files {
        let rel = f.strip_prefix(from).unwrap_or(f);
        let to = dest.join(rel);
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::rename(f, &to)
            .with_context(|| format!("moving {} to {}", f.display(), to.display()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dbmanager::DbEvent;
    use crate::dbmanager::fsutil::tests::write_tar_gz;
    use crate::dbmanager::http::tests::TestServer;
    use crate::taxonomy;
    use md5::Digest;

    fn md5_hex(d: &[u8]) -> String {
        md5::Md5::digest(d)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    fn publish(server: &TestServer, file: &str, entries: &[(&str, &[u8])], dir: &Path) {
        let p = dir.join(file);
        write_tar_gz(&p, entries);
        let data = fs::read(&p).unwrap();
        server.put(
            &format!("{file}.md5"),
            format!("{}  {file}\n", md5_hex(&data)),
        );
        server.put(file, data);
    }

    #[test]
    fn taxdump_install_and_update() {
        let work = tempfile::tempdir().unwrap();
        let server = TestServer::start();
        let mut cfg = AppConfig {
            data_root: work.path().join("data"),
            ..Default::default()
        };
        cfg.sources.ncbi_taxonomy = server.base.clone();
        cfg.sources.ncbi_blast_db = server.base.clone();
        let files: [(&str, &[u8]); 4] = [
            ("nodes.dmp", b"1\t|\t1\t|\tno rank\t|\n"),
            ("names.dmp", b"1\t|\troot\t|\t\t|\tscientific name\t|\n"),
            ("merged.dmp", b""),
            ("readme.txt", b"v1"),
        ];
        publish(&server, "taxdump.tar.gz", &files, work.path());
        let http = Http::new();
        let events = std::sync::Mutex::new(Vec::new());
        let on = |e: DbEvent| events.lock().unwrap().push(e);
        let c = CancelToken::new();

        let e = install(&cfg, &http, &Target::Taxdump, true, &c, &on).unwrap_err();
        assert!(e.to_string().contains("not installed"));
        let out = install(&cfg, &http, &Target::Taxdump, false, &c, &on).unwrap();
        assert_eq!(out.status, InstallStatus::Installed);
        assert!(taxonomy::is_taxdump_dir(&out.path));
        assert!(!staging_dir(&cfg, &Target::Taxdump).exists());
        let out = install(&cfg, &http, &Target::Taxdump, true, &c, &on).unwrap();
        assert_eq!(out.status, InstallStatus::UpToDate);

        let mut v2 = files;
        v2[3] = ("readme.txt", b"v2");
        publish(&server, "taxdump.tar.gz", &v2, work.path());
        let (inst, avail) = versions(&cfg, &http, &Target::Taxdump, &c).unwrap();
        assert_ne!(inst.as_deref(), Some(avail.as_str()));
        let out = install(&cfg, &http, &Target::Taxdump, true, &c, &on).unwrap();
        assert_eq!(out.status, InstallStatus::Updated);
        assert_eq!(
            fs::read(cfg.taxonomy_dir().join("readme.txt")).unwrap(),
            b"v2"
        );

        // Archive without the required files is rejected.
        publish(&server, "taxdb.tar.gz", &[("other", b"x")], work.path());
        let e = install(&cfg, &http, &Target::Taxdb, false, &c, &on).unwrap_err();
        assert!(e.to_string().contains("does not contain"), "{e:#}");

        // Corrupt download is detected.
        publish(
            &server,
            "taxdb.tar.gz",
            &[("taxdb.btd", b"a"), ("taxdb.bti", b"b")],
            work.path(),
        );
        server.put("taxdb.tar.gz", b"corrupt".to_vec());
        let e = install(&cfg, &http, &Target::Taxdb, false, &c, &on).unwrap_err();
        assert!(e.to_string().contains("checksum mismatch"), "{e:#}");
    }

    #[test]
    #[ignore = "network: downloads taxdump.tar.gz (~90 MB) from NCBI"]
    fn live_taxdump() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = AppConfig {
            data_root: dir.path().to_path_buf(),
            ..Default::default()
        };
        let out = install(
            &cfg,
            &Http::new(),
            &Target::Taxdump,
            false,
            &CancelToken::new(),
            &|e| eprintln!("{e:?}"),
        )
        .unwrap();
        assert!(taxonomy::is_taxdump_dir(&out.path));
    }
}
