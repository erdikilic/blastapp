# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

## Users

Researchers and bioinformaticians in a research lab who sequence samples on Oxford Nanopore and need to know what organisms the reads come from. They run it on their own Ubuntu workstation (one user per PC), often for several barcodes at once. They know BLAST and taxonomy well, want every parameter, and dig through raw hits.

## Product Purpose

BlastApp runs the full read-identification workflow locally and offline: ONT FASTQ (barcode folders or single files) → read QC → host depletion (deacon, panhuman + ONT DCS control) → BLAST against a local NCBI database (nt by default; core_nt, 16S selectable) → NCBI taxonomy and per-read LCA → interactive filtering → Excel/TSV export. Success means a researcher goes from a sequencing folder to a filtered, defensible taxon table per barcode without the command line, and can change identity/coverage thresholds instantly without rerunning BLAST.

## Positioning

Everything runs locally against a full nt database delivered on a disk. No uploads or web BLAST queue. Host and DCS reads are removed before searching. BLAST results are stored once and re-filtered live, so a reviewer's "what if identity ≥ 97%?" takes seconds.

## Operating Context

- Ubuntu desktop (Tauri app installed from a single .deb that bundles BLAST+ 2.17.0 and deacon 0.20.0).
- Databases live on a separate external disk (NTFS) that holds only databases: `BlastApp-DB/` with `blastdb/{nt,core_nt,16S_ribosomal_RNA}`, `taxonomy/` (taxdump + taxdb), `deacon/` (single panhuman + DCS index). Runs are stored on the local disk.
- Inputs are dorado/MinKNOW output: `fastq_pass/barcodeNN/*.fastq.gz`.
- BLAST of raw ONT reads against nt can take hours; runs are resumable and run in the background.
- Results go to Excel for lab records and further analysis.

## Capabilities and Constraints

- New run: discover samples from folders or files, rename and exclude samples, QC (length, mean Q, optional subsample, off by default), host depletion thresholds, BLAST task/e-value/max targets/threads, taxonomy folder.
- Run monitoring: per-sample stage progress, stop/resume.
- Results: Summary (taxon × barcode at a chosen rank, with hits and mean identity), Samples (read fate counts), Reads (per-read assignment and lineage), Hits (raw filtered HSPs). Filters: identity, query coverage, alignment length, e-value, bitscore, top-N hits per read, LCA range, minimum reads per taxon, rank.
- Export: xlsx (Summary, Samples, Reads, Hits, Parameters; splits over 1,048,575 rows) and TSV.
- Databases: inventory, download/update from NCBI, import from disk, host index download/build.
- UI language: English and Turkish, switchable.
- Light and dark theme, switchable.
- Terminology: barcode/sample, read, hit, host depletion, DCS, taxon, rank, LCA, identity, query coverage.

## Brand Commitments

Name "BlastApp". The nucleotide colours A/C/G/T are already used in the app icon (green, blue, amber, red bars).

## Evidence on Hand

Synthetic demo data from `BLASTAPP_DEMO_DIR=… cargo test -p blastapp-core --test e2e`. No real sample results, screenshots or testimonials exist; do not invent them.

## Product Principles

1. Results first: the taxon table and its trust signals (identity, read counts, host %) are the product.
2. Never rerun what can be re-filtered.
3. Show the whole read fate: every read is accounted for (QC fail, host, not searched, no hit, classified).
4. Expert-grade, not expert-only: every parameter is reachable, defaults are sane, labels are plain.
5. Long jobs are safe: resumable, visible, interruptible.

## Accessibility & Inclusion

Keyboard operable, visible focus, colour never the only carrier of meaning (charts carry labels/values), reduced motion respected, both themes meet WCAG AA contrast.
