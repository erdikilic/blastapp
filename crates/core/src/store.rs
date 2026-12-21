//! Run database (DuckDB): samples, reads, BLAST hits and taxonomy.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use anyhow::{Context, Result};
use duckdb::{Connection, OptionalExt, params};
use serde::{Deserialize, Serialize};

use crate::blast::Hit;
use crate::qc::ReadInfo;
use crate::taxonomy::TaxNode;

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS meta (
    key VARCHAR PRIMARY KEY,
    value VARCHAR
);
CREATE TABLE IF NOT EXISTS samples (
    sample VARCHAR PRIMARY KEY,
    ord INTEGER,
    files INTEGER,
    status VARCHAR,
    error VARCHAR,
    reads_in BIGINT,
    bases_in BIGINT,
    n50_in BIGINT,
    reads_qc BIGINT,
    bases_qc BIGINT,
    n50_qc BIGINT,
    reads_host BIGINT,
    reads_blast BIGINT,
    host_summary VARCHAR
);
CREATE TABLE IF NOT EXISTS reads (
    sample VARCHAR,
    read_id VARCHAR,
    length INTEGER,
    mean_q REAL,
    status VARCHAR
);
CREATE TABLE IF NOT EXISTS hits (
    sample VARCHAR,
    batch INTEGER,
    read_id VARCHAR,
    saccver VARCHAR,
    pident DOUBLE,
    length INTEGER,
    mismatch INTEGER,
    gapopen INTEGER,
    qstart INTEGER,
    qend INTEGER,
    sstart INTEGER,
    send INTEGER,
    evalue DOUBLE,
    bitscore DOUBLE,
    qlen INTEGER,
    slen INTEGER,
    qcovs DOUBLE,
    qcovhsp DOUBLE,
    staxid INTEGER,
    staxids VARCHAR,
    sscinames VARCHAR,
    stitle VARCHAR
);
CREATE TABLE IF NOT EXISTS batches (
    sample VARCHAR,
    batch INTEGER,
    PRIMARY KEY (sample, batch)
);
CREATE TABLE IF NOT EXISTS taxonomy (
    taxid INTEGER PRIMARY KEY,
    parent INTEGER,
    rank VARCHAR,
    name VARCHAR,
    domain VARCHAR,
    kingdom VARCHAR,
    phylum VARCHAR,
    class VARCHAR,
    "order" VARCHAR,
    family VARCHAR,
    genus VARCHAR,
    species VARCHAR
);
"#;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SampleStatus {
    Pending,
    Prepared,
    Blasted,
    Failed,
}

impl SampleStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            SampleStatus::Pending => "pending",
            SampleStatus::Prepared => "prepared",
            SampleStatus::Blasted => "blasted",
            SampleStatus::Failed => "failed",
        }
    }
    pub fn parse(s: &str) -> Self {
        match s {
            "prepared" => SampleStatus::Prepared,
            "blasted" => SampleStatus::Blasted,
            "failed" => SampleStatus::Failed,
            _ => SampleStatus::Pending,
        }
    }
}

/// Fate of a read in the pipeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReadStatus {
    QcFail,
    Host,
    NotSampled,
    Blasted,
}

impl ReadStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            ReadStatus::QcFail => "qc_fail",
            ReadStatus::Host => "host",
            ReadStatus::NotSampled => "not_sampled",
            ReadStatus::Blasted => "blasted",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SampleRow {
    pub sample: String,
    pub ord: i32,
    pub files: i32,
    pub status: String,
    pub error: Option<String>,
    pub reads_in: Option<i64>,
    pub bases_in: Option<i64>,
    pub n50_in: Option<i64>,
    pub reads_qc: Option<i64>,
    pub bases_qc: Option<i64>,
    pub n50_qc: Option<i64>,
    pub reads_host: Option<i64>,
    pub reads_blast: Option<i64>,
    pub host_summary: Option<String>,
}

pub struct Store {
    conn: Connection,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        let conn = Connection::open(path).with_context(|| format!("opening {}", path.display()))?;
        conn.execute_batch(SCHEMA)?;
        Ok(Self { conn })
    }

    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        conn.execute_batch(SCHEMA)?;
        Ok(Self { conn })
    }

    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    pub fn set_meta(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO meta VALUES (?, ?)",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn meta(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row("SELECT value FROM meta WHERE key = ?", [key], |r| r.get(0))
            .optional()?)
    }

    pub fn add_sample(&self, name: &str, ord: i32, files: i32) -> Result<()> {
        self.conn.execute(
            "INSERT OR IGNORE INTO samples (sample, ord, files, status) VALUES (?, ?, ?, 'pending')",
            params![name, ord, files],
        )?;
        Ok(())
    }

    pub fn update_sample(&self, row: &SampleRow) -> Result<()> {
        self.conn.execute(
            "UPDATE samples SET status = ?, error = ?, reads_in = ?, bases_in = ?, n50_in = ?,
             reads_qc = ?, bases_qc = ?, n50_qc = ?, reads_host = ?, reads_blast = ?, host_summary = ?
             WHERE sample = ?",
            params![
                row.status,
                row.error,
                row.reads_in,
                row.bases_in,
                row.n50_in,
                row.reads_qc,
                row.bases_qc,
                row.n50_qc,
                row.reads_host,
                row.reads_blast,
                row.host_summary,
                row.sample
            ],
        )?;
        Ok(())
    }

    pub fn set_sample_status(
        &self,
        sample: &str,
        status: SampleStatus,
        error: Option<&str>,
    ) -> Result<()> {
        self.conn.execute(
            "UPDATE samples SET status = ?, error = ? WHERE sample = ?",
            params![status.as_str(), error, sample],
        )?;
        Ok(())
    }

    pub fn samples(&self) -> Result<Vec<SampleRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT sample, ord, files, status, error, reads_in, bases_in, n50_in, reads_qc,
             bases_qc, n50_qc, reads_host, reads_blast, host_summary FROM samples ORDER BY ord",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(SampleRow {
                sample: r.get(0)?,
                ord: r.get(1)?,
                files: r.get(2)?,
                status: r.get(3)?,
                error: r.get(4)?,
                reads_in: r.get(5)?,
                bases_in: r.get(6)?,
                n50_in: r.get(7)?,
                reads_qc: r.get(8)?,
                bases_qc: r.get(9)?,
                n50_qc: r.get(10)?,
                reads_host: r.get(11)?,
                reads_blast: r.get(12)?,
                host_summary: r.get(13)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Replaces all reads of `sample`.
    pub fn replace_reads(
        &self,
        sample: &str,
        reads: &[ReadInfo],
        status: impl Fn(&ReadInfo) -> ReadStatus,
    ) -> Result<()> {
        self.conn
            .execute("DELETE FROM reads WHERE sample = ?", [sample])?;
        let mut app = self.conn.appender("reads")?;
        for r in reads {
            app.append_row(params![
                sample,
                r.id,
                r.length,
                r.mean_q,
                status(r).as_str()
            ])?;
        }
        app.flush()?;
        Ok(())
    }

    pub fn batch_loaded(&self, sample: &str, batch: i32) -> Result<bool> {
        let n: i64 = self.conn.query_row(
            "SELECT count(*) FROM batches WHERE sample = ? AND batch = ?",
            params![sample, batch],
            |r| r.get(0),
        )?;
        Ok(n > 0)
    }

    /// Stores the hits of one BLAST batch atomically and marks the batch done.
    pub fn insert_batch(&self, sample: &str, batch: i32, hits: &[Hit]) -> Result<()> {
        self.conn.execute_batch("BEGIN TRANSACTION")?;
        let res = (|| -> Result<()> {
            self.conn.execute(
                "DELETE FROM hits WHERE sample = ? AND batch = ?",
                params![sample, batch],
            )?;
            {
                let mut app = self.conn.appender("hits")?;
                for h in hits {
                    app.append_row(params![
                        sample,
                        batch,
                        h.read_id,
                        h.saccver,
                        h.pident,
                        h.length,
                        h.mismatch,
                        h.gapopen,
                        h.qstart,
                        h.qend,
                        h.sstart,
                        h.send,
                        h.evalue,
                        h.bitscore,
                        h.qlen,
                        h.slen,
                        h.qcovs,
                        h.qcovhsp,
                        h.staxid,
                        h.staxids,
                        h.sscinames,
                        h.stitle
                    ])?;
                }
                app.flush()?;
            }
            self.conn.execute(
                "INSERT OR IGNORE INTO batches VALUES (?, ?)",
                params![sample, batch],
            )?;
            Ok(())
        })();
        match res {
            Ok(()) => {
                self.conn.execute_batch("COMMIT")?;
                Ok(())
            }
            Err(e) => {
                let _ = self.conn.execute_batch("ROLLBACK");
                Err(e)
            }
        }
    }

    /// Removes BLAST results of a sample so it can be searched again.
    pub fn clear_hits(&self, sample: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM hits WHERE sample = ?", [sample])?;
        self.conn
            .execute("DELETE FROM batches WHERE sample = ?", [sample])?;
        Ok(())
    }

    pub fn hit_taxids(&self) -> Result<HashSet<u32>> {
        let mut stmt = self
            .conn
            .prepare("SELECT DISTINCT staxid FROM hits WHERE staxid > 0")?;
        let ids = stmt.query_map([], |r| r.get::<_, u32>(0))?;
        Ok(ids.collect::<Result<_, _>>()?)
    }

    /// Replaces the taxonomy table and remaps merged taxids in hits.
    pub fn replace_taxonomy(&self, nodes: &[TaxNode], merged: &HashMap<u32, u32>) -> Result<()> {
        self.conn
            .execute_batch("BEGIN TRANSACTION; DELETE FROM taxonomy;")?;
        let res = (|| -> Result<()> {
            {
                let mut app = self.conn.appender("taxonomy")?;
                for n in nodes {
                    let l = &n.lineage;
                    app.append_row(params![
                        n.taxid, n.parent, n.rank, n.name, l[0], l[1], l[2], l[3], l[4], l[5],
                        l[6], l[7]
                    ])?;
                }
                app.flush()?;
            }
            for (old, new) in merged {
                self.conn.execute(
                    "UPDATE hits SET staxid = ? WHERE staxid = ?",
                    params![new, old],
                )?;
            }
            Ok(())
        })();
        match res {
            Ok(()) => {
                self.conn.execute_batch("COMMIT")?;
                Ok(())
            }
            Err(e) => {
                let _ = self.conn.execute_batch("ROLLBACK");
                Err(e)
            }
        }
    }

    pub fn has_taxonomy(&self) -> Result<bool> {
        let n: i64 = self
            .conn
            .query_row("SELECT count(*) FROM taxonomy", [], |r| r.get(0))?;
        Ok(n > 0)
    }
}
