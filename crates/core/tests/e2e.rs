//! End-to-end run on synthetic data: two barcodes, host reads, two bacterial species,
//! unmatched and too-short reads. Skipped when blastn/makeblastdb/deacon are not available.

use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::Command;

use blastapp_core::export::{self, ExportOptions};
use blastapp_core::input;
use blastapp_core::params::{BlastParams, HostParams, RunParams};
use blastapp_core::pipeline::{self, Event};
use blastapp_core::process::CancelToken;
use blastapp_core::report::{Cell, Report, ReportFilter};
use blastapp_core::taxonomy::Rank;
use blastapp_core::tools::{self, Tool};

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn base(&mut self) -> u8 {
        b"ACGT"[(self.next() % 4) as usize]
    }
    fn seq(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| self.base()).collect()
    }
    /// Random fragment of `src` with ~`err` substitution rate.
    fn read(&mut self, src: &[u8], len: usize, err: f64) -> Vec<u8> {
        let start = (self.next() as usize) % (src.len() - len);
        src[start..start + len]
            .iter()
            .map(|&b| {
                if (self.next() % 10_000) as f64 / 10_000.0 < err {
                    self.base()
                } else {
                    b
                }
            })
            .collect()
    }
}

fn write_taxdump(dir: &Path) {
    fs::create_dir_all(dir).unwrap();
    let nodes = [
        (1, 1, "no rank"),
        (2, 1, "domain"),
        (2759, 1, "domain"),
        (1224, 2, "phylum"),
        (561, 1224, "genus"),
        (562, 561, "species"),
        (208962, 561, "species"),
        (9605, 2759, "genus"),
        (9606, 9605, "species"),
    ];
    let names = [
        (1, "root"),
        (2, "Bacteria"),
        (2759, "Eukaryota"),
        (1224, "Pseudomonadota"),
        (561, "Escherichia"),
        (562, "Escherichia coli"),
        (208962, "Escherichia albertii"),
        (9605, "Homo"),
        (9606, "Homo sapiens"),
    ];
    let mut n = String::new();
    for (id, p, r) in nodes {
        n.push_str(&format!("{id}\t|\t{p}\t|\t{r}\t|\t\t|\n"));
    }
    fs::write(dir.join("nodes.dmp"), n).unwrap();
    let mut s = String::new();
    for (id, name) in names {
        s.push_str(&format!("{id}\t|\t{name}\t|\t\t|\tscientific name\t|\n"));
    }
    fs::write(dir.join("names.dmp"), s).unwrap();
}

fn fastq(path: &Path, reads: &[(String, Vec<u8>)], gz: bool) {
    let mut text = Vec::new();
    for (id, seq) in reads {
        writeln!(text, "@{id} runid=test").unwrap();
        text.extend_from_slice(seq);
        writeln!(text, "\n+").unwrap();
        text.extend(std::iter::repeat_n(b'5', seq.len()));
        text.push(b'\n');
    }
    if gz {
        let raw = path.with_extension("");
        fs::write(&raw, text).unwrap();
        assert!(
            Command::new("gzip")
                .arg("-f")
                .arg(&raw)
                .status()
                .unwrap()
                .success()
        );
    } else {
        fs::write(path, text).unwrap();
    }
}

fn cell_i64(c: &Cell) -> i64 {
    c.as_f64().unwrap_or(0.0) as i64
}

#[test]
fn full_run() {
    if [Tool::Blastn, Tool::Makeblastdb, Tool::Deacon]
        .iter()
        .any(|t| tools::find(*t).is_err())
    {
        eprintln!("skipping: tools not found (run packaging/fetch-tools.sh)");
        return;
    }
    // BLASTAPP_DEMO_DIR keeps the generated data (demo input for the desktop app).
    let t = tempfile::tempdir().unwrap();
    let keep = std::env::var_os("BLASTAPP_DEMO_DIR").map(std::path::PathBuf::from);
    if let Some(k) = &keep {
        let _ = fs::remove_dir_all(k);
        fs::create_dir_all(k).unwrap();
    }
    let root = keep.as_deref().unwrap_or(t.path());
    let mut rng = Rng(0x9E3779B97F4A7C15);

    let ecoli = rng.seq(30_000);
    let albertii = rng.seq(30_000);
    let human = rng.seq(60_000);

    // BLAST database with taxids.
    let db_dir = root.join("db");
    fs::create_dir_all(&db_dir).unwrap();
    let refs = db_dir.join("refs.fa");
    let mut fa = Vec::new();
    for (id, seq) in [
        ("ECOLI_1", &ecoli),
        ("EALB_1", &albertii),
        ("HSAP_1", &human),
    ] {
        writeln!(fa, ">{id}").unwrap();
        fa.extend_from_slice(seq);
        fa.push(b'\n');
    }
    fs::write(&refs, fa).unwrap();
    fs::write(
        db_dir.join("taxmap.txt"),
        "ECOLI_1 562\nEALB_1 208962\nHSAP_1 9606\n",
    )
    .unwrap();
    let ok = Command::new(tools::find(Tool::Makeblastdb).unwrap())
        .args(["-dbtype", "nucl", "-parse_seqids", "-in"])
        .arg(&refs)
        .arg("-taxid_map")
        .arg(db_dir.join("taxmap.txt"))
        .arg("-out")
        .arg(db_dir.join("test"))
        .output()
        .unwrap();
    assert!(
        ok.status.success(),
        "{}",
        String::from_utf8_lossy(&ok.stderr)
    );

    // Host index.
    let host_fa = root.join("host.fa");
    fs::write(&host_fa, [b">host\n".as_slice(), &human, b"\n"].concat()).unwrap();
    let host_idx = root.join("host.idx");
    blastapp_core::deacon::build_index(
        &host_fa,
        &host_idx,
        2,
        &root.join("idx.log"),
        &CancelToken::new(),
    )
    .unwrap();

    let taxdump = root.join("taxdump");
    write_taxdump(&taxdump);

    // barcode01: 30 E. coli, 20 E. albertii, 25 host, 5 random, 5 short.
    // barcode02: 10 E. coli, 10 host.
    let pass = root.join("run/fastq_pass");
    let mut reads1 = Vec::new();
    for i in 0..30 {
        reads1.push((format!("ec{i}"), rng.read(&ecoli, 1500, 0.03)));
    }
    for i in 0..20 {
        reads1.push((format!("ea{i}"), rng.read(&albertii, 1200, 0.03)));
    }
    for i in 0..25 {
        reads1.push((format!("hs{i}"), rng.read(&human, 2000, 0.03)));
    }
    for i in 0..5 {
        reads1.push((format!("rnd{i}"), rng.seq(1000)));
    }
    for i in 0..5 {
        reads1.push((format!("short{i}"), rng.read(&ecoli, 100, 0.0)));
    }
    let b1 = pass.join("barcode01");
    fs::create_dir_all(&b1).unwrap();
    fastq(&b1.join("part_0.fastq.gz"), &reads1[..40], true);
    fastq(&b1.join("part_1.fastq.gz"), &reads1[40..], true);
    let mut reads2 = Vec::new();
    for i in 0..10 {
        reads2.push((format!("ec{i}"), rng.read(&ecoli, 1500, 0.03)));
    }
    for i in 0..10 {
        reads2.push((format!("hs{i}"), rng.read(&human, 2000, 0.03)));
    }
    let b2 = pass.join("barcode02");
    fs::create_dir_all(&b2).unwrap();
    fastq(&b2.join("reads.fastq"), &reads2, false);

    let samples = input::discover(&root.join("run")).unwrap();
    assert_eq!(samples.len(), 2);

    let params = RunParams {
        threads: 2,
        taxdump_dir: Some(taxdump),
        host: HostParams {
            index: Some(host_idx),
            ..Default::default()
        },
        blast: BlastParams {
            db: db_dir.join("test"),
            batch_size: 25,
            ..Default::default()
        },
        ..Default::default()
    };
    assert!(
        pipeline::preflight(&params).is_empty(),
        "{:?}",
        pipeline::preflight(&params)
    );

    let runs = root.join("runs");
    let run = pipeline::create(&runs, "e2e", samples, params).unwrap();
    let events = std::sync::Mutex::new(Vec::new());
    pipeline::execute(&run, &CancelToken::new(), &|e: Event| {
        events.lock().unwrap().push(e)
    })
    .unwrap();
    let events = events.into_inner().unwrap();
    assert!(events.iter().any(|e| matches!(e, Event::Finished)));
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, Event::SampleDone { error: Some(_), .. })),
        "{events:?}"
    );

    // Resume is a no-op on a finished run.
    let reopened = pipeline::open(&run.dir).unwrap();
    pipeline::execute(&reopened, &CancelToken::new(), &|_| {}).unwrap();

    let store = run.open_store().unwrap();
    let samples = store.samples().unwrap();
    assert_eq!(samples[0].reads_in, Some(85));
    assert_eq!(samples[0].reads_qc, Some(80));
    assert_eq!(samples[0].reads_host, Some(25));
    assert_eq!(samples[0].reads_blast, Some(55));
    assert_eq!(samples[1].reads_host, Some(10));

    let report = Report::build(&store, ReportFilter::default()).unwrap();
    let m = report.summary_matrix().unwrap();
    let col = |name: &str| m.columns.iter().position(|c| c == name).unwrap();
    let row = |taxon: &str| {
        m.rows
            .iter()
            .find(|r| r[col("Species")] == Cell::Text(taxon.into()))
            .unwrap_or_else(|| panic!("{taxon} missing: {m:?}"))
    };
    assert_eq!(cell_i64(&row("Escherichia coli")[col("barcode01")]), 30);
    assert_eq!(cell_i64(&row("Escherichia coli")[col("barcode02")]), 10);
    assert_eq!(cell_i64(&row("Escherichia albertii")[col("barcode01")]), 20);
    assert_eq!(cell_i64(&row("No hit")[col("barcode01")]), 5);
    assert_eq!(
        row("Escherichia coli")[col("Genus")],
        Cell::Text("Escherichia".into())
    );
    assert!(
        m.rows
            .iter()
            .all(|r| r[col("Species")] != Cell::Text("Homo sapiens".into()))
    );

    // Strict identity filter moves everything to "No hit".
    let strict = Report::build(
        &store,
        ReportFilter {
            min_pident: 99.9,
            rank: Rank::Genus,
            ..Default::default()
        },
    )
    .unwrap();
    let m = strict.summary_matrix().unwrap();
    assert_eq!(m.rows.len(), 1, "{m:?}");

    let xlsx = root.join("report.xlsx");
    let s = export::export_xlsx(&report, &run.spec, &xlsx, &ExportOptions::default(), &[]).unwrap();
    assert!(xlsx.metadata().unwrap().len() > 0);
    assert_eq!(s.sheets[0], "Summary (Species)");
    let tsv = root.join("hits.tsv");
    let n = export::export_tsv(&report, &report.hits_sql(None, 0), &tsv).unwrap();
    assert!(
        n >= 60,
        "hits exported: {n}, counted: {}",
        report.count("hits").unwrap()
    );
}
