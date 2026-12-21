# BlastApp — Architecture Plan

Local, offline-capable desktop app (Ubuntu, 1 user / 1 PC) for ONT reads:
**FASTQ → QC → host depletion (deacon) → BLAST vs nt → taxonomy → filterable report → Excel export.**

## 1. Stack

| Layer | Choice | Why |
|---|---|---|
| App shell | **Tauri 2** (Rust backend + webview) | Ships as `.deb` natively; Rust does all real work |
| UI | React + TypeScript + **Glide Data Grid** | Canvas-based, Excel-like grid, millions of rows, column sort/resize/freeze/copy |
| Result store | **DuckDB** (embedded, `duckdb` crate, bundled) | Fast filter/aggregate/pivot over millions of BLAST hits; grid pages via SQL |
| FASTQ I/O | `needletail` | Fast fastq/fastq.gz parsing |
| Excel | `rust_xlsxwriter` | Native xlsx, formatting, freeze panes, autofilter |
| Downloads | `reqwest` + `tokio` | Parallel, resumable, md5-verified |
| External tools (bundled in .deb) | `blastn`, `blastdbcmd` (NCBI BLAST+ x64 static tarball), `deacon` (built from crates.io, portable `x86-64-v2`/`v3` target) | Pinned versions, invoked as subprocesses |

Target: **Ubuntu 22.04+** (Tauri 2 needs `libwebkit2gtk-4.1`).

## 2. Repository layout

```
blastapp/
├─ Cargo.toml                 # workspace
├─ crates/
│  ├─ core/                   # all logic, no UI — unit/integration tested
│  │  ├─ input.rs             # barcode folder / single file discovery
│  │  ├─ qc.rs                # length / mean-Q filter, stats
│  │  ├─ deacon.rs            # host depletion wrapper
│  │  ├─ blast.rs             # blastn wrapper, outfmt parsing
│  │  ├─ taxonomy.rs          # taxdump → lineage table
│  │  ├─ store.rs             # DuckDB schema + queries
│  │  ├─ report.rs            # per-read best hit / LCA, taxon summary
│  │  ├─ export.rs            # xlsx / tsv
│  │  ├─ dbmanager.rs         # download / update / import / verify DBs
│  │  └─ jobs.rs              # job runner, progress events, cancel
│  └─ cli/                    # headless `blastapp-cli` (testing + power users)
├─ src-tauri/                 # Tauri commands → core
├─ ui/                        # React frontend
└─ packaging/                 # .deb scripts, tool version pins, fetch scripts
```

## 3. Data layout (user-selectable data root, e.g. big disk)

```
<data_root>/
├─ blastdb/nt/            # active nt (nt.NNN.* volumes)
├─ blastdb/.staging/      # updates download here, swapped in atomically
├─ taxonomy/              # taxdb.btd/.bti + new_taxdump (rankedlineage.dmp, nodes.dmp)
├─ deacon/                # host indexes, e.g. panhuman-1.k31w15.idx (3.3 GB)
└─ runs/<run_id>/         # inputs manifest, logs, intermediate fasta, results.duckdb
```

Config in `~/.config/blastapp/config.toml` (data root, threads, defaults).

## 4. Pipeline (per barcode, run queued)

1. **Input discovery**
   - Folder mode: `fastq_pass/` with `barcodeNN/` subfolders → one sample per barcode
     (all `*.fastq`, `*.fq`, `*.fastq.gz`, `*.fq.gz` merged). `unclassified/` optional.
   - Single-file mode: one or more fastq(.gz) files, each = one sample.
   - User can rename samples / exclude barcodes before run.
2. **QC** (Rust): min read length, min mean Q, optional max reads per sample (random subsample).
   Stats: reads, bases, N50, mean Q — before and after.
3. **Host depletion** (`deacon filter -d <index> -a <abs> -r <rel> -t <threads> -s summary.json`)
   - Host section in UI: choose index (panhuman / panmouse / custom-built), thresholds, on/off.
   - Note: for ONT reads >~1.6 kb the **relative threshold (`-r`)** dominates.
   - Report host-removed reads/% per sample.
4. **BLAST**: `blastn -task megablast -db nt -outfmt "6 qseqid sseqid saccver pident length
   mismatch gapopen qstart qend sstart send evalue bitscore qlen slen qcovs qcovhsp staxids
   sscinames sskingdoms stitle" -max_target_seqs N -evalue E -num_threads T`
   - Exposed params: task (megablast / dc-megablast / blastn), evalue, max_target_seqs,
     word_size, perc_identity, qcov_hsp_perc, threads.
   - Streamed into DuckDB while running (progress = queries done / total).
5. **Taxonomy**: `staxids` joined to lineage from NCBI `new_taxdump` → superkingdom, phylum,
   class, order, family, genus, species.
6. **Report** (all live SQL in DuckDB — changing filters does NOT rerun BLAST):
   - Filters: pident ≥, query coverage ≥, alignment length ≥, evalue ≤, bitscore ≥,
     top-N hits per read, min reads per taxon, taxon include/exclude.
   - **Hits** view: raw HSP table + lineage.
   - **Per-read** view: best hit + LCA of hits within X% of top bitscore (configurable).
   - **Taxon summary**: taxon × barcode read-count matrix (pivot), at chosen rank, with % of reads.
   - Sort / filter / search / freeze columns / copy cells, like Excel.

## 5. Excel export

- Sheets: `Run info` (inputs, tool versions, DB versions, all params), `QC & host`,
  `Taxon summary` (pivot), `Per-read`, `Hits` (filtered).
- Exports what is currently filtered; header row frozen + autofilter.
- Excel limit is 1,048,576 rows/sheet: `Hits` auto-splits into `Hits_1`, `Hits_2`, … with a
  warning; full raw hits also exportable as **TSV/CSV** (no limit).

## 6. Database manager

- **Download nt**: read `nt-nucl-metadata.json` from NCBI (file list, sizes, version date) →
  parallel resumable downloads of `nt.NNN.tar.gz` + `.md5` verify → extract → `blastdbcmd -info` verify.
  Disk-space check before starting (nt is many hundreds of GB).
- **Update**: compare remote metadata date vs local; download into `.staging/`, swap atomically
  only when complete + verified → old DB stays usable until then.
- **Import from disk**: point at an existing BLAST DB / taxonomy / deacon folder (your
  separate-disk delivery), validate, register. Copy or use in place.
- Also manages: `taxdb.tar.gz`, `new_taxdump`, deacon indexes (fetch panhuman, or build from
  a host FASTA via `deacon index build`).
- Other/custom DBs: user can register any BLAST DB or build one from FASTA (`makeblastdb`).

## 7. Packaging

- `cargo tauri build` → `blastapp_<version>_amd64.deb` (version without `v` prefix).
- Bundled tools in `/usr/lib/blastapp/bin/` (Tauri sidecars), versions pinned in `packaging/tools.toml`.
- Not in .deb: nt, taxonomy, deacon indexes (delivered on disk or downloaded in app).

## 8. Milestones

1. **Core + CLI**: input discovery, QC, deacon, blast, DuckDB, taxonomy, xlsx — tested end-to-end
   on a tiny test DB.
2. **DB manager**: download/update/import/verify.
3. **UI**: runs/queue, host-depletion section, report grid + filters, export dialog, DB manager page.
4. **Packaging**: `.deb` with bundled binaries, clean-machine install test on Ubuntu 22.04/24.04.

## 9. Performance warning (needs a default decision)

BLAST of raw ONT reads vs full nt is slow: ~100k reads/barcode can take many hours to days on
CPU. Mitigations built in: QC filtering, host depletion, megablast, `max_target_seqs`, and an
optional **max reads per sample** subsample. RAM: nt runs best with ≥64 GB.
