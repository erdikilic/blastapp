# BlastApp

Local BLAST runner for Oxford Nanopore reads with host depletion, taxonomy and Excel export.

```
FASTQ (barcode folders or files) → read QC → host depletion (deacon) → BLAST vs nt → taxonomy → report → .xlsx / .tsv
```

- Input: ONT `fastq_pass/barcodeNN/` folders or single `.fastq` / `.fastq.gz` files
- Host depletion: deacon minimizer index (e.g. panhuman), configurable thresholds
- BLAST: `blastn` (megablast by default) against a local nt database, resumable batches
- Taxonomy: NCBI taxdump lineage, per-read LCA, taxon × sample summary
- Report filters (identity, coverage, alignment length, e-value, bitscore, top hits) apply instantly without rerunning BLAST
- Export: Excel workbook (summary, samples, reads, hits, parameters) and TSV

Status: core pipeline and CLI. Desktop UI and `.deb` packaging in progress (see `PLAN.md`).

## Development

Requirements: Rust 1.88+, Ubuntu 22.04+.

```sh
./packaging/fetch-tools.sh   # BLAST+ and deacon into packaging/vendor/bin
cargo test --workspace
```

## CLI

```sh
blastapp-cli tools
blastapp-cli discover /data/run1
blastapp-cli run -i /data/run1 --db /data/blastdb/nt/nt --taxdump /data/taxonomy \
    --host-index /data/deacon/panhuman-1.k31w15.idx --name run1
blastapp-cli report runs/<run> --min-pident 90 --rank genus --xlsx run1.xlsx
```

## Data

Not bundled: nt BLAST database, NCBI taxdump (`nodes.dmp`, `names.dmp`, `merged.dmp`),
`taxdb.btd/.bti`, deacon host indexes. Provide them on disk or download them in the app.
