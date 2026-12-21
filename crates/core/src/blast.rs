//! `blastn` execution and tabular output parsing.

use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};

use crate::params::BlastParams;
use crate::process::{self, CancelToken};
use crate::tools::{self, Tool};

/// Output columns, in order. Parsed by [`parse_line`].
pub const OUTFMT_FIELDS: [&str; 19] = [
    "qseqid",
    "saccver",
    "pident",
    "length",
    "mismatch",
    "gapopen",
    "qstart",
    "qend",
    "sstart",
    "send",
    "evalue",
    "bitscore",
    "qlen",
    "slen",
    "qcovs",
    "qcovhsp",
    "staxids",
    "sscinames",
    "stitle",
];

#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub read_id: String,
    pub saccver: String,
    pub pident: f64,
    pub length: u32,
    pub mismatch: u32,
    pub gapopen: u32,
    pub qstart: u32,
    pub qend: u32,
    pub sstart: u32,
    pub send: u32,
    pub evalue: f64,
    pub bitscore: f64,
    pub qlen: u32,
    pub slen: u32,
    pub qcovs: f64,
    pub qcovhsp: f64,
    /// First taxid of `staxids`; 0 when unknown.
    pub staxid: u32,
    pub staxids: String,
    pub sscinames: String,
    pub stitle: String,
}

pub fn parse_line(line: &str) -> Result<Hit> {
    let f: Vec<&str> = line.split('\t').collect();
    if f.len() < OUTFMT_FIELDS.len() {
        bail!(
            "expected {} columns, got {}: {line}",
            OUTFMT_FIELDS.len(),
            f.len()
        );
    }
    let u = |i: usize| -> Result<u32> {
        f[i].trim()
            .parse()
            .with_context(|| format!("column {} = {:?}", OUTFMT_FIELDS[i], f[i]))
    };
    let d = |i: usize| -> Result<f64> {
        f[i].trim()
            .parse()
            .with_context(|| format!("column {} = {:?}", OUTFMT_FIELDS[i], f[i]))
    };
    let staxids = f[16].trim().to_string();
    let staxid = staxids
        .split(';')
        .next()
        .and_then(|t| t.trim().parse().ok())
        .unwrap_or(0);
    let na = |s: &str| {
        if s == "N/A" {
            String::new()
        } else {
            s.to_string()
        }
    };
    Ok(Hit {
        read_id: f[0].to_string(),
        saccver: f[1].to_string(),
        pident: d(2)?,
        length: u(3)?,
        mismatch: u(4)?,
        gapopen: u(5)?,
        qstart: u(6)?,
        qend: u(7)?,
        sstart: u(8)?,
        send: u(9)?,
        evalue: d(10)?,
        bitscore: d(11)?,
        qlen: u(12)?,
        slen: u(13)?,
        qcovs: d(14)?,
        qcovhsp: d(15)?,
        staxid,
        staxids,
        sscinames: na(f[17]),
        // stitle is last; rejoin in case it contains tabs.
        stitle: na(&f[18..].join(" ")),
    })
}

pub fn read_hits(path: &Path) -> Result<Vec<Hit>> {
    let file = File::open(path).with_context(|| format!("opening {}", path.display()))?;
    let mut hits = Vec::new();
    for (i, line) in BufReader::new(file).lines().enumerate() {
        let line = line?;
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        hits.push(parse_line(&line).with_context(|| format!("{} line {}", path.display(), i + 1))?);
    }
    Ok(hits)
}

/// Folder searched for `taxdb.btd/.bti` (BLASTDB env): explicit taxdb dir, else the DB folder.
fn blastdb_env(params: &BlastParams) -> PathBuf {
    params
        .taxdb_dir
        .clone()
        .or_else(|| params.db.parent().map(Path::to_path_buf))
        .unwrap_or_default()
}

pub fn build_command(
    params: &BlastParams,
    query: &Path,
    out: &Path,
    threads: usize,
) -> Result<Command> {
    let mut cmd = Command::new(tools::find(Tool::Blastn)?);
    cmd.env("BLASTDB", blastdb_env(params))
        .args(["-task", params.task.as_arg()])
        .arg("-db")
        .arg(&params.db)
        .arg("-query")
        .arg(query)
        .arg("-out")
        .arg(out)
        .args(["-outfmt", &format!("6 {}", OUTFMT_FIELDS.join(" "))])
        .args(["-evalue", &params.evalue.to_string()])
        .args(["-max_target_seqs", &params.max_target_seqs.to_string()])
        .args(["-num_threads", &threads.to_string()]);
    if threads > 1 {
        // Split work across threads by query.
        cmd.args(["-mt_mode", "1"]);
    }
    if let Some(v) = params.max_hsps {
        cmd.args(["-max_hsps", &v.to_string()]);
    }
    if let Some(v) = params.perc_identity {
        cmd.args(["-perc_identity", &v.to_string()]);
    }
    if let Some(v) = params.qcov_hsp_perc {
        cmd.args(["-qcov_hsp_perc", &v.to_string()]);
    }
    if let Some(v) = params.word_size {
        cmd.args(["-word_size", &v.to_string()]);
    }
    Ok(cmd)
}

/// Runs one batch. Output is written to `out` only after blastn succeeds.
pub fn run_batch(
    params: &BlastParams,
    query: &Path,
    out: &Path,
    threads: usize,
    log: &Path,
    cancel: &CancelToken,
) -> Result<()> {
    let part = out.with_extension("tsv.part");
    let cmd = build_command(params, query, &part, threads)?;
    process::run(cmd, log, cancel)?;
    std::fs::rename(&part, out)?;
    Ok(())
}

/// Checks that `db` is a readable BLAST database; returns `blastdbcmd -info` output.
pub fn db_info(db: &Path) -> Result<String> {
    let out = Command::new(tools::find(Tool::Blastdbcmd)?)
        .arg("-db")
        .arg(db)
        .arg("-info")
        .output()?;
    if !out.status.success() {
        bail!(
            "not a usable BLAST database: {}\n{}",
            db.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse() {
        let line = "read1\tNZ_CP0001.1\t98.5\t1500\t20\t2\t1\t1500\t100\t1599\t0.0\t2650\t1520\t5000000\t99\t98\t562;83333\tEscherichia coli\tE. coli chromosome\tpart";
        let h = parse_line(line).unwrap();
        assert_eq!(h.staxid, 562);
        assert_eq!(h.length, 1500);
        assert_eq!(h.stitle, "E. coli chromosome part");
        let line = "r\ts\t90\t10\t1\t0\t1\t10\t1\t10\t1e-3\t20\t10\t10\t100\t100\tN/A\tN/A\tt";
        let h = parse_line(line).unwrap();
        assert_eq!(h.staxid, 0);
        assert_eq!(h.sscinames, "");
        assert!(parse_line("a\tb").is_err());
    }
}
