//! Host depletion with `deacon filter --deplete`.

use std::path::Path;
use std::process::Command;

use anyhow::{Result, bail};

use crate::params::HostParams;
use crate::process::{self, CancelToken};
use crate::tools::{self, Tool};

/// Removes host reads from `input`, writing the remaining reads to `output`.
/// Returns deacon's JSON summary when available.
pub fn deplete(
    params: &HostParams,
    input: &Path,
    output: &Path,
    summary: &Path,
    threads: usize,
    log: &Path,
    cancel: &CancelToken,
) -> Result<Option<serde_json::Value>> {
    let Some(index) = &params.index else {
        bail!("host depletion is enabled but no host index is selected");
    };
    if !index.is_file() {
        bail!("host index not found: {}", index.display());
    }
    let mut cmd = Command::new(tools::find(Tool::Deacon)?);
    cmd.arg("filter")
        .arg("--deplete")
        .args(["-a", &params.abs_threshold.to_string()])
        .args(["-r", &params.rel_threshold.to_string()])
        .args(["-t", &threads.to_string()])
        .arg("-s")
        .arg(summary)
        .arg("-o")
        .arg(output)
        .arg(index)
        .arg(input);
    process::run(cmd, log, cancel)?;
    Ok(std::fs::read_to_string(summary)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok()))
}

/// Builds a deacon index from a host FASTA (plain or compressed).
pub fn build_index(
    fasta: &Path,
    output: &Path,
    threads: usize,
    log: &Path,
    cancel: &CancelToken,
) -> Result<()> {
    if !fasta.is_file() {
        bail!("host FASTA not found: {}", fasta.display());
    }
    let mut cmd = Command::new(tools::find(Tool::Deacon)?);
    cmd.args(["index", "build"])
        .args(["-t", &threads.to_string()])
        .arg("-o")
        .arg(output)
        .arg(fasta);
    process::run(cmd, log, cancel)
}
