//! Report views over a run database. Filters are applied in SQL; BLAST is never rerun.
//!
//! - `filtered_hits`: hits passing thresholds, ranked per read by bitscore (`hit_rank`).
//! - `read_assign`: one taxon per read (LCA of hits within `lca_top_percent` of the best bitscore).
//!
//! Each [`Report`] materializes both as temp tables with a unique suffix, dropped on drop.
//! - Summary: read and hit counts per taxon at a chosen rank, per sample.

use std::collections::HashMap;
use std::ops::Deref;
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::Result;
use duckdb::types::ValueRef;
use duckdb::{Connection, params};
use serde::{Deserialize, Serialize};

use crate::store::Store;
use crate::taxonomy::{Rank, Tree};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ReportFilter {
    pub min_pident: f64,
    /// Query coverage per subject (`qcovs`), percent.
    pub min_qcov: f64,
    pub min_aln_len: u32,
    pub max_evalue: f64,
    pub min_bitscore: f64,
    /// Hits kept per read after filtering, best bitscore first.
    pub top_n: u32,
    /// Hits within this percent of a read's best bitscore join the LCA. 0 = best (tied) hits only.
    pub lca_top_percent: f64,
    /// Taxa with fewer reads than this in every sample are hidden from the summary.
    pub min_reads: u32,
    pub rank: Rank,
}

impl Default for ReportFilter {
    fn default() -> Self {
        Self {
            min_pident: 80.0,
            min_qcov: 0.0,
            min_aln_len: 100,
            max_evalue: 1e-5,
            min_bitscore: 0.0,
            top_n: 10,
            lca_top_percent: 0.0,
            min_reads: 1,
            rank: Rank::Species,
        }
    }
}

/// Labels for reads without a taxon at the chosen rank.
pub const NO_HIT: &str = "No hit";
pub fn above_rank_label(rank: Rank) -> String {
    format!("Unassigned at {} level", rank.column())
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Cell {
    Null,
    Int(i64),
    Float(f64),
    Text(String),
}

impl Cell {
    fn from_ref(v: ValueRef<'_>) -> Cell {
        match v {
            ValueRef::Null => Cell::Null,
            ValueRef::Boolean(b) => Cell::Int(i64::from(b)),
            ValueRef::TinyInt(i) => Cell::Int(i.into()),
            ValueRef::SmallInt(i) => Cell::Int(i.into()),
            ValueRef::Int(i) => Cell::Int(i.into()),
            ValueRef::BigInt(i) => Cell::Int(i),
            ValueRef::HugeInt(i) => Cell::Int(i as i64),
            ValueRef::UTinyInt(i) => Cell::Int(i.into()),
            ValueRef::USmallInt(i) => Cell::Int(i.into()),
            ValueRef::UInt(i) => Cell::Int(i.into()),
            ValueRef::UBigInt(i) => Cell::Int(i as i64),
            ValueRef::Float(f) => Cell::Float(f.into()),
            ValueRef::Double(f) => Cell::Float(f),
            ValueRef::Text(t) => Cell::Text(String::from_utf8_lossy(t).into_owned()),
            other => Cell::Text(format!("{other:?}")),
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Cell::Int(i) => Some(*i as f64),
            Cell::Float(f) => Some(*f),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Table {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Cell>>,
}

/// Runs a query and collects all rows.
pub fn query_table(conn: &Connection, sql: &str, args: &[&dyn duckdb::ToSql]) -> Result<Table> {
    let mut stmt = conn.prepare(sql)?;
    let mut rows = stmt.query(args)?;
    let mut out = Vec::new();
    let mut ncols = 0;
    while let Some(row) = rows.next()? {
        if ncols == 0 {
            ncols = row.as_ref().column_count();
        }
        let mut cells = Vec::with_capacity(ncols);
        for i in 0..ncols {
            cells.push(Cell::from_ref(row.get_ref(i)?));
        }
        out.push(cells);
    }
    drop(rows);
    let columns = stmt.column_names();
    Ok(Table { columns, rows: out })
}

/// Lineage columns appended to read and hit views.
fn lineage_select(alias: &str) -> String {
    Rank::ALL
        .iter()
        .map(|r| format!("{alias}.\"{}\" AS \"{}\"", r.column(), r.label()))
        .collect::<Vec<_>>()
        .join(", ")
}

static REPORT_ID: AtomicU64 = AtomicU64::new(1);

/// A filtered view of a run. `S` is any handle to the store (`&Store`, `Box<Store>`, …).
pub struct Report<S: Deref<Target = Store>> {
    store: S,
    pub filter: ReportFilter,
    hits_table: String,
    assign_table: String,
}

impl<S: Deref<Target = Store>> Drop for Report<S> {
    fn drop(&mut self) {
        let _ = self.store.conn().execute_batch(&format!(
            "DROP TABLE IF EXISTS {}; DROP TABLE IF EXISTS {};",
            self.hits_table, self.assign_table
        ));
    }
}

impl<S: Deref<Target = Store>> Report<S> {
    /// Materializes `filtered_hits` and `read_assign` for `filter`.
    pub fn build(store: S, filter: ReportFilter) -> Result<Self> {
        let id = REPORT_ID.fetch_add(1, Ordering::Relaxed);
        let report = Self {
            store,
            filter,
            hits_table: format!("report_hits_{id}"),
            assign_table: format!("report_assign_{id}"),
        };
        let filter = &report.filter;
        let conn = report.store.conn();
        conn.execute(
            &report.bind(
                "CREATE OR REPLACE TEMP TABLE filtered_hits AS
             SELECT * FROM (
                 SELECT h.*, row_number() OVER (
                     PARTITION BY h.sample, h.read_id
                     ORDER BY h.bitscore DESC, h.evalue ASC, h.pident DESC, h.saccver
                 ) AS hit_rank
                 FROM hits h
                 WHERE h.pident >= ? AND h.qcovs >= ? AND h.length >= ?
                   AND h.evalue <= ? AND h.bitscore >= ?
             ) WHERE hit_rank <= ?"
                    .into(),
            ),
            params![
                filter.min_pident,
                filter.min_qcov,
                filter.min_aln_len,
                filter.max_evalue,
                filter.min_bitscore,
                filter.top_n.max(1)
            ],
        )?;
        assign_reads(
            conn,
            &report.hits_table,
            &report.assign_table,
            filter.lca_top_percent,
        )?;
        Ok(report)
    }

    fn conn(&self) -> &Connection {
        self.store.conn()
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    /// One page of a view, optionally sorted by a column name.
    pub fn page(&self, view: View, sort: Option<&Sort>, offset: u64, limit: u64) -> Result<Table> {
        let base = match view {
            View::Summary | View::Samples => {
                let mut t = if view == View::Summary {
                    self.summary_matrix()?
                } else {
                    self.samples()?
                };
                if let Some(sort) = sort {
                    sort_rows(&mut t, sort);
                }
                return Ok(t);
            }
            View::Reads => self.reads_sql(None, 0),
            View::Hits => self.hits_sql(None, 0),
        };
        let order = match sort {
            Some(s) => {
                let cols = self.columns(&base)?;
                if !cols.iter().any(|c| c == &s.column) {
                    anyhow::bail!("unknown column {:?}", s.column);
                }
                format!(
                    "ORDER BY \"{}\" {} NULLS LAST",
                    s.column.replace('"', "\"\""),
                    if s.descending { "DESC" } else { "ASC" }
                )
            }
            None => String::new(),
        };
        let sql = format!("SELECT * FROM ({base}) {order} LIMIT {limit} OFFSET {offset}");
        query_table(self.conn(), &sql, &[])
    }

    /// Total rows of a view.
    pub fn total(&self, view: View) -> Result<u64> {
        match view {
            View::Summary => Ok(self.summary_matrix()?.rows.len() as u64),
            View::Samples => Ok(self.store.samples()?.len() as u64),
            View::Reads => self.count("reads"),
            View::Hits => self.count("hits"),
        }
    }

    /// Substitutes this report's temp table names into `sql`.
    fn bind(&self, sql: String) -> String {
        sql.replace("filtered_hits", &self.hits_table)
            .replace("read_assign", &self.assign_table)
    }

    /// Per-sample pipeline and classification counts.
    pub fn samples(&self) -> Result<Table> {
        query_table(
            self.conn(),
            &self.bind(
            "SELECT s.sample AS \"Sample\", s.files AS \"Files\", CASE s.status WHEN 'blasted' THEN 'Done' WHEN 'failed' THEN 'Failed'
                         WHEN 'prepared' THEN 'Incomplete' ELSE 'Not started' END AS \"Status\",
                    s.reads_in AS \"Reads in\", s.bases_in AS \"Bases in\", s.n50_in AS \"N50 in\",
                    s.reads_qc AS \"Reads after QC\", s.n50_qc AS \"N50 after QC\",
                    s.reads_host AS \"Host reads\",
                    round(100.0 * s.reads_host / nullif(s.reads_qc, 0), 2) AS \"Host %\",
                    s.reads_blast AS \"Reads searched\",
                    coalesce(a.n, 0) AS \"Reads with hit\",
                    round(100.0 * coalesce(a.n, 0) / nullif(s.reads_blast, 0), 2) AS \"Classified %\",
                    s.error AS \"Error\"
             FROM samples s
             LEFT JOIN (SELECT sample, count(*) AS n FROM read_assign GROUP BY sample) a
               ON a.sample = s.sample
             ORDER BY s.ord"
                    .into(),
            ),
            &[],
        )
    }

    /// Filtered hits with lineage. `limit`/`offset` page through large tables.
    pub fn hits(&self, limit: Option<u64>, offset: u64) -> Result<Table> {
        query_table(self.conn(), &self.hits_sql(limit, offset), &[])
    }

    pub fn hits_sql(&self, limit: Option<u64>, offset: u64) -> String {
        self.bind(format!(
            "SELECT h.sample AS \"Sample\", h.read_id AS \"Read\", h.hit_rank AS \"Hit #\",
                    h.saccver AS \"Accession\", h.stitle AS \"Subject title\",
                    h.pident AS \"Identity %\", h.length AS \"Aln length\",
                    h.mismatch AS \"Mismatches\", h.gapopen AS \"Gap opens\",
                    h.qstart AS \"Q start\", h.qend AS \"Q end\", h.sstart AS \"S start\", h.send AS \"S end\",
                    h.evalue AS \"E-value\", h.bitscore AS \"Bitscore\",
                    h.qlen AS \"Read length\", h.slen AS \"Subject length\",
                    h.qcovs AS \"Query cov %\", h.qcovhsp AS \"HSP cov %\",
                    h.staxid AS \"Taxid\", coalesce(t.name, nullif(h.sscinames, '')) AS \"Scientific name\",
                    {}
             FROM filtered_hits h LEFT JOIN taxonomy t ON t.taxid = h.staxid
             ORDER BY h.sample, h.read_id, h.hit_rank
             {}",
            lineage_select("t"),
            page_clause(limit, offset)
        ))
    }

    /// One row per searched read with its assigned taxon.
    pub fn reads(&self, limit: Option<u64>, offset: u64) -> Result<Table> {
        query_table(self.conn(), &self.reads_sql(limit, offset), &[])
    }

    pub fn reads_sql(&self, limit: Option<u64>, offset: u64) -> String {
        self.bind(format!(
            "SELECT r.sample AS \"Sample\", r.read_id AS \"Read\", r.length AS \"Length\",
                    round(r.mean_q, 1) AS \"Mean Q\",
                    a.n_hits AS \"Hits\", a.best_pident AS \"Best identity %\",
                    a.best_qcov AS \"Best query cov %\", a.best_evalue AS \"Best E-value\",
                    a.best_accession AS \"Best accession\", a.best_title AS \"Best subject title\",
                    a.taxid AS \"Assigned taxid\", t.name AS \"Assigned taxon\", t.rank AS \"Assigned rank\",
                    {}
             FROM reads r
             LEFT JOIN read_assign a ON a.sample = r.sample AND a.read_id = r.read_id
             LEFT JOIN taxonomy t ON t.taxid = a.taxid
             JOIN samples s ON s.sample = r.sample
             WHERE r.status = 'blasted'
             ORDER BY s.ord, r.read_id
             {}",
            lineage_select("t"),
            page_clause(limit, offset)
        ))
    }

    /// Streams rows of `sql` to `on_row` without collecting them.
    pub fn stream(
        &self,
        sql: &str,
        mut on_row: impl FnMut(&[Cell]) -> Result<()>,
    ) -> Result<Vec<String>> {
        let mut stmt = self.conn().prepare(sql)?;
        let mut rows = stmt.query([])?;
        let mut buf = Vec::new();
        while let Some(row) = rows.next()? {
            let n = row.as_ref().column_count();
            buf.clear();
            for i in 0..n {
                buf.push(Cell::from_ref(row.get_ref(i)?));
            }
            on_row(&buf)?;
        }
        drop(rows);
        Ok(stmt.column_names())
    }

    /// Column names of `sql` without fetching rows.
    pub fn columns(&self, sql: &str) -> Result<Vec<String>> {
        let wrapped = format!("SELECT * FROM ({sql}) LIMIT 0");
        Ok(query_table(self.conn(), &wrapped, &[])?.columns)
    }

    /// Long-form summary: one row per (sample, taxon at rank).
    /// Columns: sample, taxon, lineage above rank, reads, percent of searched reads,
    /// filtered hits, mean best identity.
    pub fn summary_long(&self) -> Result<Table> {
        let rank = self.filter.rank;
        let col = rank.column();
        let above: Vec<String> = Rank::ALL
            .iter()
            .filter(|r| **r < rank)
            .map(|r| format!("any_value(t.\"{c}\") AS \"{c}\"", c = r.column()))
            .collect();
        let above_sel = if above.is_empty() {
            String::new()
        } else {
            format!("{}, ", above.join(", "))
        };
        let unassigned = above_rank_label(rank);
        let sql = format!(
            "WITH searched AS (
                 SELECT r.sample, r.read_id FROM reads r WHERE r.status = 'blasted'
             ),
             per_read AS (
                 SELECT s.sample, s.read_id,
                        CASE WHEN a.read_id IS NULL THEN '{NO_HIT}'
                             ELSE coalesce(t.\"{col}\", '{unassigned}') END AS taxon,
                        a.taxid, a.best_pident
                 FROM searched s
                 LEFT JOIN read_assign a ON a.sample = s.sample AND a.read_id = s.read_id
                 LEFT JOIN taxonomy t ON t.taxid = a.taxid
             ),
             hit_counts AS (
                 SELECT h.sample, coalesce(t.\"{col}\", '{unassigned}') AS taxon, count(*) AS hits
                 FROM filtered_hits h LEFT JOIN taxonomy t ON t.taxid = h.staxid
                 GROUP BY 1, 2
             ),
             totals AS (SELECT sample, count(*) AS n FROM searched GROUP BY sample),
             agg AS (
                 SELECT p.sample, p.taxon, {above_sel}
                        count(*) AS reads, round(avg(p.best_pident), 2) AS mean_identity
                 FROM per_read p LEFT JOIN taxonomy t ON t.taxid = p.taxid
                 GROUP BY p.sample, p.taxon
             ),
             keep AS (
                 SELECT taxon FROM agg GROUP BY taxon HAVING max(reads) >= ?
             )
             SELECT agg.*, round(100.0 * agg.reads / totals.n, 3) AS pct_reads,
                    coalesce(hc.hits, 0) AS hits
             FROM agg
             JOIN keep ON keep.taxon = agg.taxon
             JOIN totals ON totals.sample = agg.sample
             LEFT JOIN hit_counts hc ON hc.sample = agg.sample AND hc.taxon = agg.taxon
             JOIN samples s ON s.sample = agg.sample
             ORDER BY s.ord, agg.reads DESC, agg.taxon"
        );
        query_table(self.conn(), &self.bind(sql), &[&self.filter.min_reads])
    }

    /// Taxon × sample matrix of read counts (plus total), sorted by total reads.
    pub fn summary_matrix(&self) -> Result<Table> {
        let long = self.summary_long()?;
        let idx = |name: &str| long.columns.iter().position(|c| c == name);
        let (Some(i_sample), Some(i_taxon), Some(i_reads), Some(i_hits), Some(i_ident)) = (
            idx("sample"),
            idx("taxon"),
            idx("reads"),
            idx("hits"),
            idx("mean_identity"),
        ) else {
            anyhow::bail!("summary query returned unexpected columns");
        };
        let rank = self.filter.rank;
        let lineage_cols: Vec<(String, usize)> = Rank::ALL
            .iter()
            .filter(|r| **r < rank)
            .filter_map(|r| idx(r.column()).map(|i| (r.label().to_string(), i)))
            .collect();

        let samples: Vec<String> = self
            .store
            .samples()?
            .into_iter()
            .map(|s| s.sample)
            .collect();

        struct Acc {
            lineage: Vec<Cell>,
            per_sample: Vec<i64>,
            hits: i64,
            ident_sum: f64,
            ident_reads: i64,
        }
        let mut order: Vec<String> = Vec::new();
        let mut acc: HashMap<String, Acc> = HashMap::new();
        for row in &long.rows {
            let (Cell::Text(taxon), Cell::Text(sample)) = (&row[i_taxon], &row[i_sample]) else {
                continue;
            };
            let reads = row[i_reads].as_f64().unwrap_or(0.0) as i64;
            let a = acc.entry(taxon.clone()).or_insert_with(|| {
                order.push(taxon.clone());
                Acc {
                    lineage: lineage_cols.iter().map(|(_, i)| row[*i].clone()).collect(),
                    per_sample: vec![0; samples.len()],
                    hits: 0,
                    ident_sum: 0.0,
                    ident_reads: 0,
                }
            });
            for (j, (_, i)) in lineage_cols.iter().enumerate() {
                if a.lineage[j] == Cell::Null {
                    a.lineage[j] = row[*i].clone();
                }
            }
            if let Some(si) = samples.iter().position(|s| s == sample) {
                a.per_sample[si] += reads;
            }
            a.hits += row[i_hits].as_f64().unwrap_or(0.0) as i64;
            if let Some(m) = row[i_ident].as_f64() {
                a.ident_sum += m * reads as f64;
                a.ident_reads += reads;
            }
        }

        let mut columns = vec![
            rank.label().to_string(),
            "Total reads".into(),
            "Hits".into(),
            "Mean identity %".into(),
        ];
        columns.extend(samples.iter().cloned());
        columns.extend(lineage_cols.iter().map(|(l, _)| l.clone()));

        let special = |t: &str| t == NO_HIT || t.starts_with("Unassigned at ");
        let mut rows: Vec<(bool, i64, Vec<Cell>)> = order
            .into_iter()
            .map(|taxon| {
                let a = acc.remove(&taxon).expect("taxon present");
                let total: i64 = a.per_sample.iter().sum();
                let ident = if a.ident_reads > 0 {
                    Cell::Float((a.ident_sum / a.ident_reads as f64 * 100.0).round() / 100.0)
                } else {
                    Cell::Null
                };
                let mut cells = vec![
                    Cell::Text(taxon.clone()),
                    Cell::Int(total),
                    Cell::Int(a.hits),
                    ident,
                ];
                cells.extend(a.per_sample.into_iter().map(Cell::Int));
                cells.extend(a.lineage);
                (special(&taxon), total, cells)
            })
            .collect();
        // Named taxa first by total reads; "Unassigned" and "No hit" rows last.
        rows.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)));
        Ok(Table {
            columns,
            rows: rows.into_iter().map(|r| r.2).collect(),
        })
    }

    /// Dashboard data: per-sample pipeline counts, composition and identity distribution.
    pub fn overview(&self, top_taxa: usize) -> Result<Overview> {
        let samples = self.store.samples()?;
        let classified: HashMap<String, i64> = {
            let t = query_table(
                self.conn(),
                &self.bind("SELECT sample, count(*) FROM read_assign GROUP BY sample".into()),
                &[],
            )?;
            t.rows
                .into_iter()
                .filter_map(|r| match (&r[0], r[1].as_f64()) {
                    (Cell::Text(s), Some(n)) => Some((s.clone(), n as i64)),
                    _ => None,
                })
                .collect()
        };
        let sample_rows: Vec<SampleOverview> = samples
            .iter()
            .map(|s| SampleOverview {
                sample: s.sample.clone(),
                status: s.status.clone(),
                reads_in: s.reads_in.unwrap_or(0),
                bases_in: s.bases_in.unwrap_or(0),
                n50: s.n50_in.unwrap_or(0),
                reads_qc: s.reads_qc.unwrap_or(0),
                reads_host: s.reads_host.unwrap_or(0),
                reads_searched: s.reads_blast.unwrap_or(0),
                reads_classified: classified.get(&s.sample).copied().unwrap_or(0),
            })
            .collect();

        // Composition: top taxa by total reads, the rest grouped.
        let long = self.summary_long()?;
        let ci = |n: &str| long.columns.iter().position(|c| c == n);
        let (Some(i_s), Some(i_t), Some(i_r)) = (ci("sample"), ci("taxon"), ci("reads")) else {
            anyhow::bail!("summary query returned unexpected columns");
        };
        let is_unclassified = |t: &str| t == NO_HIT || t.starts_with("Unassigned at ");
        let mut totals: HashMap<String, i64> = HashMap::new();
        for r in &long.rows {
            if let Cell::Text(t) = &r[i_t]
                && !is_unclassified(t)
            {
                *totals.entry(t.clone()).or_default() += r[i_r].as_f64().unwrap_or(0.0) as i64;
            }
        }
        let mut ranked: Vec<(String, i64)> = totals.into_iter().collect();
        ranked.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        let taxa_count = ranked.len();
        let mut categories: Vec<String> =
            ranked.iter().take(top_taxa).map(|t| t.0.clone()).collect();
        let has_other = ranked.len() > top_taxa;
        if has_other {
            categories.push(OTHER.into());
        }
        categories.push(UNCLASSIFIED.into());
        let mut composition: Vec<Vec<i64>> = vec![vec![0; categories.len()]; samples.len()];
        for r in &long.rows {
            let (Cell::Text(sample), Cell::Text(taxon)) = (&r[i_s], &r[i_t]) else {
                continue;
            };
            let Some(si) = samples.iter().position(|s| &s.sample == sample) else {
                continue;
            };
            let cat = if is_unclassified(taxon) {
                UNCLASSIFIED
            } else if categories.iter().any(|c| c == taxon) {
                taxon.as_str()
            } else {
                OTHER
            };
            if let Some(ci) = categories.iter().position(|c| c == cat) {
                composition[si][ci] += r[i_r].as_f64().unwrap_or(0.0) as i64;
            }
        }

        let hist = query_table(
            self.conn(),
            &self.bind(
                "SELECT CAST(floor(best_pident) AS INTEGER) AS b, count(*) FROM read_assign
                 WHERE best_pident IS NOT NULL GROUP BY b ORDER BY b"
                    .into(),
            ),
            &[],
        )?;
        let identity: Vec<(i64, i64)> = hist
            .rows
            .iter()
            .filter_map(|r| Some((r[0].as_f64()? as i64, r[1].as_f64()? as i64)))
            .collect();

        Ok(Overview {
            rank: self.filter.rank,
            samples: sample_rows,
            categories,
            composition,
            identity,
            taxa_count,
            hits: self.count("hits")?,
        })
    }

    pub fn count(&self, table: &str) -> Result<u64> {
        let sql = match table {
            "hits" => "SELECT count(*) FROM filtered_hits",
            "reads" => "SELECT count(*) FROM reads WHERE status = 'blasted'",
            _ => anyhow::bail!("unknown table {table}"),
        };
        let n: i64 = self
            .conn()
            .query_row(&self.bind(sql.into()), [], |r| r.get(0))?;
        Ok(n as u64)
    }
}

pub const OTHER: &str = "Other";
pub const UNCLASSIFIED: &str = "Unclassified";

#[derive(Debug, Clone, Serialize)]
pub struct SampleOverview {
    pub sample: String,
    pub status: String,
    pub reads_in: i64,
    pub bases_in: i64,
    pub n50: i64,
    pub reads_qc: i64,
    pub reads_host: i64,
    pub reads_searched: i64,
    pub reads_classified: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Overview {
    pub rank: Rank,
    pub samples: Vec<SampleOverview>,
    /// Composition categories: top taxa, then "Other" (if any) and "Unclassified".
    pub categories: Vec<String>,
    /// Reads per sample (outer, same order as `samples`) and category (inner).
    pub composition: Vec<Vec<i64>>,
    /// (identity percent bin, reads) for each read's best hit.
    pub identity: Vec<(i64, i64)>,
    /// Distinct named taxa at the rank.
    pub taxa_count: usize,
    pub hits: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum View {
    Summary,
    Samples,
    Reads,
    Hits,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Sort {
    pub column: String,
    pub descending: bool,
}

fn compare_cells(a: &Cell, b: &Cell) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    match (a, b) {
        (Cell::Null, Cell::Null) => Ordering::Equal,
        (Cell::Null, _) => Ordering::Greater,
        (_, Cell::Null) => Ordering::Less,
        (Cell::Text(x), Cell::Text(y)) => x.to_lowercase().cmp(&y.to_lowercase()),
        _ => match (a.as_f64(), b.as_f64()) {
            (Some(x), Some(y)) => x.total_cmp(&y),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => Ordering::Equal,
        },
    }
}

/// Sorts table rows in place; nulls last in both directions.
pub fn sort_rows(table: &mut Table, sort: &Sort) {
    let Some(i) = table.columns.iter().position(|c| c == &sort.column) else {
        return;
    };
    table.rows.sort_by(|a, b| {
        let ord = compare_cells(&a[i], &b[i]);
        let nulls = matches!(a[i], Cell::Null) || matches!(b[i], Cell::Null);
        if sort.descending && !nulls {
            ord.reverse()
        } else {
            ord
        }
    });
}

fn page_clause(limit: Option<u64>, offset: u64) -> String {
    match limit {
        Some(l) => format!("LIMIT {l} OFFSET {offset}"),
        None if offset > 0 => format!("OFFSET {offset}"),
        None => String::new(),
    }
}

/// Builds `read_assign` from `filtered_hits`: LCA of each read's hits whose bitscore is
/// within `top_percent` of its best bitscore.
fn assign_reads(
    conn: &Connection,
    hits_table: &str,
    assign_table: &str,
    top_percent: f64,
) -> Result<()> {
    let mut tree = Tree::default();
    {
        let mut stmt = conn.prepare("SELECT taxid, parent FROM taxonomy")?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            tree.insert(r.get::<_, u32>(0)?, r.get::<_, u32>(1)?);
        }
    }

    conn.execute_batch(&format!(
        "CREATE OR REPLACE TEMP TABLE {assign_table} (
             sample VARCHAR, read_id VARCHAR, taxid INTEGER, n_hits INTEGER,
             best_pident DOUBLE, best_qcov DOUBLE, best_evalue DOUBLE,
             best_accession VARCHAR, best_title VARCHAR
         )"
    ))?;

    let mut stmt = conn.prepare(&format!(
        "SELECT sample, read_id, bitscore, staxid, pident, qcovs, evalue, saccver, stitle
         FROM {hits_table} ORDER BY sample, read_id, hit_rank"
    ))?;
    let mut rows = stmt.query([])?;
    let mut app = conn.appender(assign_table)?;

    struct Group {
        sample: String,
        read: String,
        best: f64,
        taxa: Vec<u32>,
        n: i32,
        first: (f64, f64, f64, String, String),
    }
    let factor = 1.0 - top_percent.clamp(0.0, 100.0) / 100.0;
    let flush = |g: Group, app: &mut duckdb::Appender<'_>| -> Result<()> {
        let taxid = if tree.is_empty() {
            g.taxa.first().copied().filter(|&t| t != 0)
        } else {
            tree.lca(&g.taxa)
        };
        app.append_row(params![
            g.sample, g.read, taxid, g.n, g.first.0, g.first.1, g.first.2, g.first.3, g.first.4
        ])?;
        Ok(())
    };

    let mut cur: Option<Group> = None;
    while let Some(r) = rows.next()? {
        let sample: String = r.get(0)?;
        let read: String = r.get(1)?;
        let bits: f64 = r.get(2)?;
        let taxid: u32 = r.get::<_, Option<u32>>(3)?.unwrap_or(0);
        let same = cur
            .as_ref()
            .is_some_and(|g| g.sample == sample && g.read == read);
        if !same {
            if let Some(g) = cur.take() {
                flush(g, &mut app)?;
            }
            cur = Some(Group {
                sample,
                read,
                best: bits,
                taxa: vec![taxid],
                n: 1,
                first: (r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?, r.get(8)?),
            });
        } else if let Some(g) = cur.as_mut() {
            g.n += 1;
            if bits >= g.best * factor {
                g.taxa.push(taxid);
            }
        }
    }
    if let Some(g) = cur.take() {
        flush(g, &mut app)?;
    }
    app.flush()?;
    Ok(())
}
