//! Run parameters. Serialized into each run folder (`run.json`) so results stay reproducible.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct QcParams {
    /// Reads shorter than this are dropped. 0 = no minimum.
    pub min_len: u32,
    /// Reads longer than this are dropped. None = no maximum.
    pub max_len: Option<u32>,
    /// Minimum mean read quality (Phred, error-probability averaged like dorado). 0 = off.
    pub min_mean_q: f32,
    /// Randomly keep at most this many non-host reads per sample before BLAST. None = keep all.
    pub max_reads: Option<u64>,
    pub seed: u64,
}

impl Default for QcParams {
    fn default() -> Self {
        Self {
            min_len: 200,
            max_len: None,
            min_mean_q: 0.0,
            max_reads: None,
            seed: 42,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct HostParams {
    pub enabled: bool,
    /// deacon index (`.idx`), e.g. panhuman-1.k31w15.idx
    pub index: Option<PathBuf>,
    /// deacon `-a`: minimum number of matching minimizers.
    pub abs_threshold: u32,
    /// deacon `-r`: minimum fraction of matching minimizers. Governs long ONT reads.
    pub rel_threshold: f64,
}

impl Default for HostParams {
    fn default() -> Self {
        Self {
            enabled: true,
            index: None,
            abs_threshold: 2,
            rel_threshold: 0.01,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BlastTask {
    Megablast,
    DcMegablast,
    Blastn,
}

impl BlastTask {
    pub fn as_arg(self) -> &'static str {
        match self {
            BlastTask::Megablast => "megablast",
            BlastTask::DcMegablast => "dc-megablast",
            BlastTask::Blastn => "blastn",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct BlastParams {
    /// BLAST database path prefix, e.g. /data/blastdb/nt/nt
    pub db: PathBuf,
    /// Folder with taxdb.btd/.bti (sets BLASTDB so scientific names resolve). Optional.
    pub taxdb_dir: Option<PathBuf>,
    pub task: BlastTask,
    pub evalue: f64,
    pub max_target_seqs: u32,
    /// Max HSPs per subject. 1 keeps the table one row per read–subject pair.
    pub max_hsps: Option<u32>,
    pub perc_identity: Option<f64>,
    pub qcov_hsp_perc: Option<f64>,
    pub word_size: Option<u32>,
    /// Reads per BLAST batch. Batches give progress, cancel and resume points.
    pub batch_size: usize,
}

impl Default for BlastParams {
    fn default() -> Self {
        Self {
            db: PathBuf::new(),
            taxdb_dir: None,
            task: BlastTask::Megablast,
            evalue: 1e-5,
            max_target_seqs: 10,
            max_hsps: Some(1),
            perc_identity: None,
            qcov_hsp_perc: None,
            word_size: None,
            batch_size: 500,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RunParams {
    pub qc: QcParams,
    pub host: HostParams,
    pub blast: BlastParams,
    /// Folder with NCBI taxdump (nodes.dmp, names.dmp). Needed for lineage + LCA.
    pub taxdump_dir: Option<PathBuf>,
    /// 0 = all CPU cores.
    pub threads: usize,
}

impl RunParams {
    pub fn effective_threads(&self) -> usize {
        if self.threads == 0 {
            std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(4)
        } else {
            self.threads
        }
    }
}
