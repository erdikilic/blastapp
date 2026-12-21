//! Discover samples from ONT output folders or single FASTQ files.
//!
//! Supported layouts:
//! - a single `*.fastq` / `*.fq` / `*.fastq.gz` / `*.fq.gz` file → one sample
//! - a run folder containing `fastq_pass/` → descend into it
//! - a folder with `barcodeNN/` (or any) subfolders holding FASTQ files → one sample per subfolder
//! - a flat folder of FASTQ files whose names carry `barcodeNN` → grouped by barcode
//! - a flat folder of FASTQ files without barcode names → one sample named after the folder

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sample {
    pub name: String,
    pub files: Vec<PathBuf>,
    /// True for the ONT `unclassified` bin; the UI leaves it unticked by default.
    pub unclassified: bool,
}

const FASTQ_SUFFIXES: [&str; 4] = [".fastq.gz", ".fq.gz", ".fastq", ".fq"];

pub fn is_fastq(path: &Path) -> bool {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    !name.starts_with('.') && FASTQ_SUFFIXES.iter().any(|s| name.ends_with(s))
}

/// File name without any FASTQ suffix: `reads.fastq.gz` → `reads`.
pub fn fastq_stem(path: &Path) -> String {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    let lower = name.to_ascii_lowercase();
    for s in FASTQ_SUFFIXES {
        if lower.ends_with(s) {
            return name[..name.len() - s.len()].to_string();
        }
    }
    name.to_string()
}

/// Finds `barcode` followed by digits anywhere in `s` and returns e.g. `barcode07`.
fn barcode_token(s: &str) -> Option<String> {
    let lower = s.to_ascii_lowercase();
    let mut search = 0;
    while let Some(pos) = lower[search..].find("barcode") {
        let start = search + pos;
        let digits: String = lower[start + 7..]
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect();
        if !digits.is_empty() {
            return Some(format!("barcode{digits}"));
        }
        search = start + 7;
    }
    None
}

fn list_dir(dir: &Path) -> Result<(Vec<PathBuf>, Vec<PathBuf>)> {
    let mut files = Vec::new();
    let mut dirs = Vec::new();
    for entry in std::fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))? {
        let path = entry?.path();
        if path.is_dir() {
            dirs.push(path);
        } else if is_fastq(&path) {
            files.push(path);
        }
    }
    files.sort();
    dirs.sort();
    Ok((files, dirs))
}

fn dir_name(dir: &Path) -> String {
    dir.file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("sample")
        .to_string()
}

pub fn discover(path: &Path) -> Result<Vec<Sample>> {
    if path.is_file() {
        if !is_fastq(path) {
            bail!(
                "{} is not a FASTQ file (expected .fastq, .fq, .fastq.gz or .fq.gz)",
                path.display()
            );
        }
        return Ok(vec![Sample {
            name: fastq_stem(path),
            files: vec![path.to_path_buf()],
            unclassified: false,
        }]);
    }
    if !path.is_dir() {
        bail!("{} does not exist", path.display());
    }

    let pass = path.join("fastq_pass");
    if pass.is_dir() {
        return discover(&pass);
    }

    let (files, dirs) = list_dir(path)?;

    // One sample per subfolder that holds FASTQ files.
    let mut samples = Vec::new();
    for d in &dirs {
        let (sub_files, _) = list_dir(d)?;
        if !sub_files.is_empty() {
            let name = dir_name(d);
            samples.push(Sample {
                unclassified: name.eq_ignore_ascii_case("unclassified"),
                name,
                files: sub_files,
            });
        }
    }

    // Flat files: group by barcode token when present.
    if !files.is_empty() {
        let mut groups: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
        let mut ungrouped = Vec::new();
        for f in files {
            match barcode_token(&fastq_stem(&f)) {
                Some(bc) => groups.entry(bc).or_default().push(f),
                None => ungrouped.push(f),
            }
        }
        for (name, files) in groups {
            samples.push(Sample {
                name,
                files,
                unclassified: false,
            });
        }
        if !ungrouped.is_empty() {
            let unclassified = ungrouped
                .iter()
                .any(|f| fastq_stem(f).to_ascii_lowercase().contains("unclassified"));
            samples.push(Sample {
                name: dir_name(path),
                files: ungrouped,
                unclassified,
            });
        }
    }

    if samples.is_empty() {
        bail!("no FASTQ files found in {}", path.display());
    }
    samples.sort_by(|a, b| a.name.cmp(&b.name));
    dedupe_names(&mut samples);
    Ok(samples)
}

/// Makes sample names unique (`x`, `x_2`, …) because they are used as folder names and keys.
fn dedupe_names(samples: &mut [Sample]) {
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    for s in samples.iter_mut() {
        let n = seen.entry(s.name.clone()).or_insert(0);
        *n += 1;
        if *n > 1 {
            s.name = format!("{}_{}", s.name, n);
        }
    }
}

/// Sample names become folder names: keep them filesystem-safe.
pub fn safe_name(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if s.is_empty() || s.starts_with('.') {
        format!("s{s}")
    } else {
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn touch(p: &Path) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, "@r\nA\n+\nI\n").unwrap();
    }

    #[test]
    fn barcode_folders() {
        let t = tempfile::tempdir().unwrap();
        let pass = t.path().join("run/fastq_pass");
        touch(&pass.join("barcode01/a.fastq.gz"));
        touch(&pass.join("barcode01/b.fastq.gz"));
        touch(&pass.join("barcode02/a.fq"));
        touch(&pass.join("unclassified/a.fastq"));
        fs::create_dir_all(pass.join("empty")).unwrap();
        let s = discover(&t.path().join("run")).unwrap();
        let names: Vec<_> = s.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["barcode01", "barcode02", "unclassified"]);
        assert_eq!(s[0].files.len(), 2);
        assert!(s[2].unclassified);
    }

    #[test]
    fn flat_barcoded_files() {
        let t = tempfile::tempdir().unwrap();
        touch(&t.path().join("SQK_barcode03.fastq"));
        touch(&t.path().join("SQK_barcode04_0.fastq.gz"));
        touch(&t.path().join("SQK_barcode04_1.fastq.gz"));
        touch(&t.path().join("notes.txt"));
        let s = discover(t.path()).unwrap();
        assert_eq!(s.len(), 2);
        assert_eq!(s[1].name, "barcode04");
        assert_eq!(s[1].files.len(), 2);
    }

    #[test]
    fn single_file() {
        let t = tempfile::tempdir().unwrap();
        let f = t.path().join("my reads.fastq.gz");
        touch(&f);
        let s = discover(&f).unwrap();
        assert_eq!(s[0].name, "my reads");
        assert_eq!(safe_name(&s[0].name), "my_reads");
    }

    #[test]
    fn empty_dir_errors() {
        let t = tempfile::tempdir().unwrap();
        assert!(discover(t.path()).is_err());
    }
}
