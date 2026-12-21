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

## Install

```sh
sudo apt install ./BlastApp_0.1.0_amd64.deb
```

Ubuntu 22.04 or newer. The package installs the desktop app (`blastapp`), the command-line tool
(`blastapp-cli`) and the bundled BLAST+ 2.17.0 and deacon 0.20.0 under `/usr/lib/blastapp/bin`.

## Database disk

Databases live on a separate disk in a `BlastApp-DB` folder (marked by `blastapp-db-root.json`),
which the app finds automatically when the disk is mounted:

```
BlastApp-DB/
  blastdb/nt/  blastdb/core_nt/  blastdb/16S_ribosomal_RNA/
  taxonomy/    nodes.dmp, names.dmp, merged.dmp, taxdb.btd/.bti
  deacon/      panhuman-1_ont-dcs.k31w15.idx (panhuman + ONT DCS control)
```

Runs and results are stored on the computer (`~/BlastApp/runs` by default).

BLAST reads the whole database for every search. For large runs against nt, an internal SSD is much
faster than a USB disk.

## Development

Requirements: Rust 1.88+, Ubuntu 22.04+.

```sh
./packaging/fetch-tools.sh   # BLAST+ and deacon into packaging/vendor/bin
cargo test --workspace
cd ui && npm install && cd ../src-tauri && ../ui/node_modules/.bin/tauri dev    # desktop app
../ui/node_modules/.bin/tauri build                                            # .deb in target/release/bundle/deb
```

`npm run dev` in `ui/` without Tauri opens a browser preview with example data
(`?theme=dark&lang=tr&page=new&step=1` etc.) for design review.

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
