//! Run creation and execution: QC → host depletion → subsample → BLAST → taxonomy.
//!
//! A run folder holds `run.json` (inputs and parameters), `results.duckdb` and `work/`.
//! Execution is resumable: finished samples and BLAST batches are skipped.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::blast;
use crate::deacon;
use crate::input::{Sample, safe_name};
use crate::params::RunParams;
use crate::process::{CancelToken, is_cancelled_error};
use crate::qc;
use crate::store::{ReadStatus, SampleRow, SampleStatus, Store};
use crate::taxonomy;
use crate::tools::{self, Tool};

pub const RUN_FILE: &str = "run.json";
pub const DB_FILE: &str = "results.duckdb";
pub const STATE_FILE: &str = "state.json";

/// Run state stored next to the database so runs can be listed without opening it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RunState {
    pub status: RunStatus,
    pub updated: String,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Created,
    Running,
    Finished,
    Cancelled,
    Failed,
}

pub fn read_state(dir: &Path) -> Option<RunState> {
    let text = std::fs::read_to_string(dir.join(STATE_FILE)).ok()?;
    serde_json::from_str(&text).ok()
}

pub fn write_state(dir: &Path, status: RunStatus, message: Option<String>) -> Result<()> {
    let state = RunState {
        status,
        updated: chrono::Local::now().to_rfc3339(),
        message,
    };
    let tmp = dir.join(format!("{STATE_FILE}.tmp"));
    std::fs::write(&tmp, serde_json::to_string_pretty(&state)?)?;
    std::fs::rename(tmp, dir.join(STATE_FILE))?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunSpec {
    pub name: String,
    pub created: String,
    pub app_version: String,
    pub samples: Vec<Sample>,
    pub params: RunParams,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Qc,
    HostDepletion,
    Subsample,
    Blast,
    Taxonomy,
}

impl Stage {
    pub fn label(self) -> &'static str {
        match self {
            Stage::Qc => "Read QC",
            Stage::HostDepletion => "Host depletion",
            Stage::Subsample => "Subsampling",
            Stage::Blast => "BLAST",
            Stage::Taxonomy => "Taxonomy",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    Stage {
        sample: Option<String>,
        stage: Stage,
    },
    Progress {
        sample: String,
        done: u64,
        total: u64,
    },
    SampleDone {
        sample: String,
        error: Option<String>,
    },
    Warning {
        message: String,
    },
    Finished,
}

pub struct Run {
    pub dir: PathBuf,
    pub spec: RunSpec,
}

impl Run {
    pub fn db_path(&self) -> PathBuf {
        self.dir.join(DB_FILE)
    }

    pub fn open_store(&self) -> Result<Store> {
        Store::open(&self.db_path())
    }

    fn work_dir(&self, sample: &str) -> PathBuf {
        self.dir.join("work").join(safe_name(sample))
    }

    fn log_path(&self) -> PathBuf {
        self.dir.join("run.log")
    }
}

/// Creates a run folder under `runs_root`. Sample names must be unique.
pub fn create(
    runs_root: &Path,
    name: &str,
    samples: Vec<Sample>,
    params: RunParams,
) -> Result<Run> {
    if samples.is_empty() {
        bail!("no samples selected");
    }
    let mut seen = HashSet::new();
    for s in &samples {
        if !seen.insert(safe_name(&s.name)) {
            bail!("duplicate sample name: {}", s.name);
        }
    }
    let now = chrono::Local::now();
    let id = format!("{}_{}", now.format("%Y%m%d-%H%M%S"), safe_name(name));
    let dir = runs_root.join(id);
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    let spec = RunSpec {
        name: name.to_string(),
        created: now.to_rfc3339(),
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        samples,
        params,
    };
    std::fs::write(dir.join(RUN_FILE), serde_json::to_string_pretty(&spec)?)?;
    let run = Run { dir, spec };
    let store = run.open_store()?;
    for (i, s) in run.spec.samples.iter().enumerate() {
        store.add_sample(&s.name, i as i32, s.files.len() as i32)?;
    }
    store.set_meta("params", &serde_json::to_string(&run.spec.params)?)?;
    write_state(&run.dir, RunStatus::Created, None)?;
    Ok(run)
}

pub fn open(dir: &Path) -> Result<Run> {
    let path = dir.join(RUN_FILE);
    let text =
        std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    let spec: RunSpec =
        serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
    Ok(Run {
        dir: dir.to_path_buf(),
        spec,
    })
}

/// Checks tools and databases before starting. Returns human-readable problems.
pub fn preflight(params: &RunParams) -> Vec<String> {
    let mut problems = Vec::new();
    for t in [Tool::Blastn, Tool::Blastdbcmd] {
        if let Err(e) = tools::find(t) {
            problems.push(e.to_string());
        }
    }
    if params.blast.db.as_os_str().is_empty() {
        problems.push("no BLAST database selected".into());
    } else if let Err(e) = blast::db_info(&params.blast.db) {
        problems.push(e.to_string());
    }
    if params.host.enabled {
        if let Err(e) = tools::find(Tool::Deacon) {
            problems.push(e.to_string());
        }
        match &params.host.index {
            None => problems.push("host depletion is on but no host index is selected".into()),
            Some(p) if !p.is_file() => {
                problems.push(format!("host index not found: {}", p.display()))
            }
            _ => {}
        }
    }
    match &params.taxdump_dir {
        None => problems.push("no taxonomy folder selected (NCBI taxdump)".into()),
        Some(d) if !taxonomy::is_taxdump_dir(d) => {
            problems.push(taxonomy::taxdump_dir_error(d).to_string())
        }
        _ => {}
    }
    problems
}

/// Runs or resumes all samples. Sample failures are reported and do not stop the run;
/// cancellation stops it.
pub fn execute(run: &Run, cancel: &CancelToken, on_event: &(dyn Fn(Event) + Sync)) -> Result<()> {
    write_state(&run.dir, RunStatus::Running, None)?;
    let result = execute_inner(run, cancel, on_event);
    let (status, message) = match &result {
        Ok(()) => (RunStatus::Finished, None),
        Err(e) if is_cancelled_error(e) => (RunStatus::Cancelled, None),
        Err(e) => (RunStatus::Failed, Some(format!("{e:#}"))),
    };
    write_state(&run.dir, status, message)?;
    result
}

fn execute_inner(run: &Run, cancel: &CancelToken, on_event: &(dyn Fn(Event) + Sync)) -> Result<()> {
    let problems = preflight(&run.spec.params);
    if !problems.is_empty() {
        bail!("cannot start run:\n- {}", problems.join("\n- "));
    }
    let store = run.open_store()?;
    let blast_info = blast::db_info(&run.spec.params.blast.db).unwrap_or_default();
    store.set_meta("blast_db_info", &blast_info)?;
    store.set_meta("tools", &serde_json::to_string(&tools::status_all())?)?;

    for sample in &run.spec.samples {
        cancel.check()?;
        match run_sample(run, &store, sample, cancel, on_event) {
            Ok(()) => on_event(Event::SampleDone {
                sample: sample.name.clone(),
                error: None,
            }),
            Err(e) if is_cancelled_error(&e) => return Err(e),
            Err(e) => {
                let msg = format!("{e:#}");
                store.set_sample_status(&sample.name, SampleStatus::Failed, Some(&msg))?;
                on_event(Event::SampleDone {
                    sample: sample.name.clone(),
                    error: Some(msg),
                });
            }
        }
    }

    on_event(Event::Stage {
        sample: None,
        stage: Stage::Taxonomy,
    });
    annotate_taxonomy(run, &store)?;
    store.set_meta("finished", &chrono::Local::now().to_rfc3339())?;
    on_event(Event::Finished);
    Ok(())
}

fn current_status(store: &Store, sample: &str) -> Result<SampleStatus> {
    Ok(store
        .samples()?
        .into_iter()
        .find(|s| s.sample == sample)
        .map(|s| SampleStatus::parse(&s.status))
        .unwrap_or(SampleStatus::Pending))
}

fn run_sample(
    run: &Run,
    store: &Store,
    sample: &Sample,
    cancel: &CancelToken,
    on_event: &(dyn Fn(Event) + Sync),
) -> Result<()> {
    let status = current_status(store, &sample.name)?;
    if status == SampleStatus::Blasted {
        return Ok(());
    }
    let work = run.work_dir(&sample.name);
    std::fs::create_dir_all(&work)?;
    let blast_input = work.join("blast_input.fa");
    let batch_dir = work.join("batches");

    if status != SampleStatus::Prepared || !blast_input.is_file() {
        prepare_sample(run, store, sample, &work, &blast_input, cancel, on_event)?;
        let _ = std::fs::remove_dir_all(&batch_dir);
    }

    on_event(Event::Stage {
        sample: Some(sample.name.clone()),
        stage: Stage::Blast,
    });
    let p = &run.spec.params;
    let batches = if batch_dir.is_dir() {
        list_batches(&batch_dir)?
    } else {
        let tmp = work.join("batches.tmp");
        let _ = std::fs::remove_dir_all(&tmp);
        qc::split_batches(&blast_input, &tmp, p.blast.batch_size)?;
        std::fs::rename(&tmp, &batch_dir)?;
        list_batches(&batch_dir)?
    };
    let total: u64 = batches.iter().map(|b| b.1).sum();
    let mut done = 0u64;
    let threads = p.effective_threads();
    for (i, (path, n)) in batches.iter().enumerate() {
        cancel.check()?;
        let batch = (i + 1) as i32;
        if !store.batch_loaded(&sample.name, batch)? {
            let out = path.with_extension("tsv");
            blast::run_batch(&p.blast, path, &out, threads, &run.log_path(), cancel)?;
            let hits = blast::read_hits(&out)?;
            store.insert_batch(&sample.name, batch, &hits)?;
            let _ = std::fs::remove_file(&out);
        }
        done += n;
        on_event(Event::Progress {
            sample: sample.name.clone(),
            done,
            total,
        });
    }
    store.set_sample_status(&sample.name, SampleStatus::Blasted, None)?;
    let _ = std::fs::remove_dir_all(&batch_dir);
    Ok(())
}

fn list_batches(dir: &Path) -> Result<Vec<(PathBuf, u64)>> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "fa"))
        .collect();
    files.sort();
    files
        .into_iter()
        .map(|p| {
            let n = std::fs::read(&p)?.iter().filter(|&&b| b == b'>').count() as u64;
            Ok((p, n))
        })
        .collect()
}

fn prepare_sample(
    run: &Run,
    store: &Store,
    sample: &Sample,
    work: &Path,
    blast_input: &Path,
    cancel: &CancelToken,
    on_event: &(dyn Fn(Event) + Sync),
) -> Result<()> {
    let p = &run.spec.params;
    store.clear_hits(&sample.name)?;

    on_event(Event::Stage {
        sample: Some(sample.name.clone()),
        stage: Stage::Qc,
    });
    let qc_fa = work.join("qc.fa");
    let (reads, stats) = qc::filter_to_fasta(&sample.files, &p.qc, &qc_fa, cancel)?;

    let mut host_summary = None;
    let nonhost_fa = if p.host.enabled {
        on_event(Event::Stage {
            sample: Some(sample.name.clone()),
            stage: Stage::HostDepletion,
        });
        let out = work.join("nonhost.fa");
        host_summary = deacon::deplete(
            &p.host,
            &qc_fa,
            &out,
            &work.join("deacon.json"),
            p.effective_threads(),
            &run.log_path(),
            cancel,
        )?;
        let _ = std::fs::remove_file(&qc_fa);
        out
    } else {
        qc_fa
    };
    let nonhost: HashSet<String> = qc::ids_in(&nonhost_fa)?;

    let selected: Option<HashSet<String>> = match p.qc.max_reads {
        Some(max) if (nonhost.len() as u64) > max => {
            on_event(Event::Stage {
                sample: Some(sample.name.clone()),
                stage: Stage::Subsample,
            });
            let ids = qc::subsample_fasta(&nonhost_fa, blast_input, max, p.qc.seed)?;
            let _ = std::fs::remove_file(&nonhost_fa);
            Some(ids)
        }
        _ => {
            std::fs::rename(&nonhost_fa, blast_input)?;
            None
        }
    };

    store.replace_reads(&sample.name, &reads, |r| {
        if !r.qc_pass {
            ReadStatus::QcFail
        } else if !nonhost.contains(&r.id) {
            ReadStatus::Host
        } else if selected.as_ref().is_some_and(|s| !s.contains(&r.id)) {
            ReadStatus::NotSampled
        } else {
            ReadStatus::Blasted
        }
    })?;

    let reads_blast = selected.as_ref().map_or(nonhost.len(), HashSet::len) as i64;
    store.update_sample(&SampleRow {
        sample: sample.name.clone(),
        ord: 0,
        files: sample.files.len() as i32,
        status: SampleStatus::Prepared.as_str().into(),
        error: None,
        reads_in: Some(stats.reads_in as i64),
        bases_in: Some(stats.bases_in as i64),
        n50_in: Some(stats.n50_in as i64),
        reads_qc: Some(stats.reads_pass as i64),
        bases_qc: Some(stats.bases_pass as i64),
        n50_qc: Some(stats.n50_pass as i64),
        reads_host: Some(stats.reads_pass as i64 - nonhost.len() as i64),
        reads_blast: Some(reads_blast),
        host_summary: host_summary.map(|v| v.to_string()),
    })?;
    Ok(())
}

/// Copies lineage for all hit taxa from the taxdump into the run database.
pub fn annotate_taxonomy(run: &Run, store: &Store) -> Result<()> {
    let Some(dir) = &run.spec.params.taxdump_dir else {
        bail!("no taxonomy folder configured");
    };
    let wanted = store.hit_taxids()?;
    let (nodes, merged) = taxonomy::load_subset(dir, &wanted)?;
    store.replace_taxonomy(&nodes, &merged)?;
    store.set_meta("taxonomy_source", &dir.display().to_string())?;
    Ok(())
}
