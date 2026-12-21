//! Read QC: length and mean-quality filtering, FASTA output, optional subsampling.

use std::collections::HashSet;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use needletail::parse_fastx_file;
use rand::{RngExt, SeedableRng, rngs::StdRng};
use serde::{Deserialize, Serialize};

use crate::params::QcParams;
use crate::process::CancelToken;

#[derive(Debug, Clone, PartialEq)]
pub struct ReadInfo {
    pub id: String,
    pub length: u32,
    /// None for FASTA input.
    pub mean_q: Option<f32>,
    pub qc_pass: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct QcStats {
    pub reads_in: u64,
    pub bases_in: u64,
    pub reads_pass: u64,
    pub bases_pass: u64,
    pub n50_in: u64,
    pub n50_pass: u64,
}

/// Mean read quality as Phred of the mean error probability (dorado convention).
pub fn mean_quality(qual: &[u8]) -> f32 {
    if qual.is_empty() {
        return 0.0;
    }
    let sum: f64 = qual
        .iter()
        .map(|&q| 10f64.powf(-(f64::from(q.saturating_sub(33))) / 10.0))
        .sum();
    let mean = sum / qual.len() as f64;
    (-10.0 * mean.log10()) as f32
}

pub fn n50(lengths: &mut [u64]) -> u64 {
    if lengths.is_empty() {
        return 0;
    }
    lengths.sort_unstable_by(|a, b| b.cmp(a));
    let half = lengths.iter().sum::<u64>().div_ceil(2);
    let mut acc = 0;
    for &l in lengths.iter() {
        acc += l;
        if acc >= half {
            return l;
        }
    }
    0
}

/// First whitespace-delimited token of a FASTX header.
pub fn read_id(header: &[u8]) -> String {
    let h = String::from_utf8_lossy(header);
    h.split_whitespace().next().unwrap_or_default().to_string()
}

/// Filters `files` into a FASTA at `out`. Returns per-read info for every input read.
pub fn filter_to_fasta(
    files: &[PathBuf],
    params: &QcParams,
    out: &Path,
    cancel: &CancelToken,
) -> Result<(Vec<ReadInfo>, QcStats)> {
    let mut writer = BufWriter::with_capacity(
        1 << 20,
        File::create(out).with_context(|| format!("creating {}", out.display()))?,
    );
    let mut reads = Vec::new();
    let mut stats = QcStats::default();
    let mut len_in = Vec::new();
    let mut len_pass = Vec::new();

    for file in files {
        let mut reader =
            parse_fastx_file(file).with_context(|| format!("opening {}", file.display()))?;
        let mut n = 0u64;
        while let Some(rec) = reader.next() {
            let rec = rec.with_context(|| format!("reading {}", file.display()))?;
            n += 1;
            if n.is_multiple_of(10_000) {
                cancel.check()?;
            }
            let seq = rec.seq();
            let length = seq.len() as u32;
            let mean_q = rec.qual().map(mean_quality);
            let pass = length >= params.min_len
                && params.max_len.is_none_or(|m| length <= m)
                && mean_q.is_none_or(|q| q >= params.min_mean_q);
            let id = read_id(rec.id());

            stats.reads_in += 1;
            stats.bases_in += u64::from(length);
            len_in.push(u64::from(length));
            if pass {
                stats.reads_pass += 1;
                stats.bases_pass += u64::from(length);
                len_pass.push(u64::from(length));
                writer.write_all(b">")?;
                writer.write_all(id.as_bytes())?;
                writer.write_all(b"\n")?;
                writer.write_all(&seq)?;
                writer.write_all(b"\n")?;
            }
            reads.push(ReadInfo {
                id,
                length,
                mean_q,
                qc_pass: pass,
            });
        }
    }
    writer.flush()?;
    stats.n50_in = n50(&mut len_in);
    stats.n50_pass = n50(&mut len_pass);
    Ok((reads, stats))
}

/// Read IDs present in a FASTA/FASTQ file.
pub fn ids_in(path: &Path) -> Result<HashSet<String>> {
    let mut ids = HashSet::new();
    if std::fs::metadata(path)
        .map(|m| m.len() == 0)
        .unwrap_or(true)
    {
        return Ok(ids);
    }
    let mut reader =
        parse_fastx_file(path).with_context(|| format!("opening {}", path.display()))?;
    while let Some(rec) = reader.next() {
        ids.insert(read_id(rec?.id()));
    }
    Ok(ids)
}

/// Writes at most `max` randomly chosen records (reservoir sampling, input order kept).
/// Returns the IDs written.
pub fn subsample_fasta(input: &Path, out: &Path, max: u64, seed: u64) -> Result<HashSet<String>> {
    let mut rng = StdRng::seed_from_u64(seed);
    let mut reservoir: Vec<(u64, String, Vec<u8>)> = Vec::new();
    if std::fs::metadata(input)
        .map(|m| m.len() > 0)
        .unwrap_or(false)
    {
        let mut reader = parse_fastx_file(input)?;
        let mut i = 0u64;
        while let Some(rec) = reader.next() {
            let rec = rec?;
            if (reservoir.len() as u64) < max {
                reservoir.push((i, read_id(rec.id()), rec.seq().into_owned()));
            } else {
                let j = rng.random_range(0..=i);
                if j < max {
                    reservoir[j as usize] = (i, read_id(rec.id()), rec.seq().into_owned());
                }
            }
            i += 1;
        }
    }
    reservoir.sort_by_key(|r| r.0);
    let mut w = BufWriter::new(File::create(out)?);
    let mut ids = HashSet::with_capacity(reservoir.len());
    for (_, id, seq) in reservoir {
        writeln!(w, ">{id}")?;
        w.write_all(&seq)?;
        w.write_all(b"\n")?;
        ids.insert(id);
    }
    w.flush()?;
    Ok(ids)
}

/// Splits a FASTA into files of `batch_size` records named `b00001.fa`, … in `dir`.
/// Returns the batch paths and their record counts.
pub fn split_batches(input: &Path, dir: &Path, batch_size: usize) -> Result<Vec<(PathBuf, u64)>> {
    std::fs::create_dir_all(dir)?;
    let mut out = Vec::new();
    if std::fs::metadata(input)
        .map(|m| m.len() == 0)
        .unwrap_or(true)
    {
        return Ok(out);
    }
    let mut reader = parse_fastx_file(input)?;
    let mut writer: Option<BufWriter<File>> = None;
    let mut count = 0u64;
    while let Some(rec) = reader.next() {
        let rec = rec?;
        if writer.is_none() || count as usize >= batch_size.max(1) {
            if let Some(mut w) = writer.take() {
                w.flush()?;
                out.last_mut().expect("batch exists").1 = count;
            }
            let path = dir.join(format!("b{:05}.fa", out.len() + 1));
            writer = Some(BufWriter::new(File::create(&path)?));
            out.push((path, 0));
            count = 0;
        }
        let w = writer.as_mut().expect("writer open");
        w.write_all(b">")?;
        w.write_all(read_id(rec.id()).as_bytes())?;
        w.write_all(b"\n")?;
        w.write_all(&rec.seq())?;
        w.write_all(b"\n")?;
        count += 1;
    }
    if let Some(mut w) = writer {
        w.flush()?;
        out.last_mut().expect("batch exists").1 = count;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn fastq(dir: &Path, name: &str, reads: &[(&str, usize, u8)]) -> PathBuf {
        let mut s = String::new();
        for (id, len, q) in reads {
            s.push_str(&format!(
                "@{id} runid=x\n{}\n+\n{}\n",
                "A".repeat(*len),
                ((q + 33) as char).to_string().repeat(*len)
            ));
        }
        let p = dir.join(name);
        fs::write(&p, s).unwrap();
        p
    }

    #[test]
    fn mean_q_uses_error_probability() {
        assert!((mean_quality(&[33 + 20; 10]) - 20.0).abs() < 1e-3);
        // Q10 and Q30 average to Q12.97, not Q20.
        let q = mean_quality(&[33 + 10, 33 + 30]);
        assert!((q - 12.97).abs() < 0.05, "{q}");
    }

    #[test]
    fn n50_value() {
        assert_eq!(n50(&mut [2, 3, 4, 5, 6, 7, 8, 9, 10]), 8);
        assert_eq!(n50(&mut []), 0);
    }

    #[test]
    fn filter_and_batches() {
        let t = tempfile::tempdir().unwrap();
        let f1 = fastq(
            t.path(),
            "a.fastq",
            &[("r1", 300, 15), ("r2", 50, 15), ("r3", 300, 5)],
        );
        let f2 = fastq(t.path(), "b.fastq", &[("r4", 400, 20)]);
        let params = QcParams {
            min_len: 100,
            min_mean_q: 10.0,
            ..Default::default()
        };
        let out = t.path().join("qc.fa");
        let (reads, stats) =
            filter_to_fasta(&[f1, f2], &params, &out, &CancelToken::new()).unwrap();
        assert_eq!(stats.reads_in, 4);
        assert_eq!(stats.reads_pass, 2);
        assert_eq!(reads[0].id, "r1");
        assert!(!reads[1].qc_pass && !reads[2].qc_pass);
        let ids = ids_in(&out).unwrap();
        assert!(ids.contains("r1") && ids.contains("r4"));

        let batches = split_batches(&out, &t.path().join("b"), 1).unwrap();
        assert_eq!(batches.len(), 2);
        assert_eq!(batches[1].1, 1);

        let sub = subsample_fasta(&out, &t.path().join("s.fa"), 1, 7).unwrap();
        assert_eq!(sub.len(), 1);
        let all = subsample_fasta(&out, &t.path().join("s2.fa"), 10, 7).unwrap();
        assert_eq!(all.len(), 2);
    }
}
