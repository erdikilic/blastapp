//! Command-line front-end for BlastApp.

use std::path::PathBuf;

use anyhow::{Result, bail};
use blastapp_core::export::{self, ExportOptions};
use blastapp_core::params::{BlastParams, BlastTask, HostParams, QcParams, RunParams};
use blastapp_core::pipeline::{self, Event};
use blastapp_core::process::CancelToken;
use blastapp_core::report::{Cell, Report, ReportFilter, Table};
use blastapp_core::taxonomy::Rank;
use blastapp_core::{input, tools};
use clap::{Args, Parser, Subcommand, ValueEnum};

#[derive(Parser)]
#[command(
    name = "blastapp-cli",
    version,
    about = "Local BLAST runner for ONT reads"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Show bundled tool locations and versions.
    Tools,
    /// List samples found in a folder or file.
    Discover { path: PathBuf },
    /// Create and execute a run.
    Run(RunArgs),
    /// Resume an interrupted run.
    Resume { run_dir: PathBuf },
    /// Build a report from a finished run and export it.
    Report(ReportArgs),
}

#[derive(Clone, Copy, ValueEnum)]
enum TaskArg {
    Megablast,
    DcMegablast,
    Blastn,
}

#[derive(Args)]
struct RunArgs {
    /// ONT output folder (fastq_pass, barcode folders) or a FASTQ file.
    #[arg(short, long)]
    input: PathBuf,
    /// Folder where run folders are created.
    #[arg(long, default_value = "runs")]
    runs_dir: PathBuf,
    #[arg(long, default_value = "run")]
    name: String,
    /// BLAST database path prefix, e.g. /data/blastdb/nt/nt
    #[arg(long)]
    db: PathBuf,
    /// Folder with taxdb.btd/.bti. Defaults to the database folder.
    #[arg(long)]
    taxdb: Option<PathBuf>,
    /// NCBI taxdump folder (nodes.dmp, names.dmp).
    #[arg(long)]
    taxdump: PathBuf,
    /// deacon host index. Omit together with --no-host to skip depletion.
    #[arg(long)]
    host_index: Option<PathBuf>,
    #[arg(long)]
    no_host: bool,
    #[arg(long, default_value_t = 2)]
    host_abs: u32,
    #[arg(long, default_value_t = 0.01)]
    host_rel: f64,
    #[arg(long, default_value_t = 200)]
    min_len: u32,
    #[arg(long)]
    max_len: Option<u32>,
    #[arg(long, default_value_t = 0.0)]
    min_q: f32,
    /// Keep at most this many non-host reads per sample.
    #[arg(long)]
    max_reads: Option<u64>,
    #[arg(long, value_enum, default_value = "megablast")]
    task: TaskArg,
    #[arg(long, default_value_t = 1e-5)]
    evalue: f64,
    #[arg(long, default_value_t = 10)]
    max_target_seqs: u32,
    #[arg(long, default_value_t = 500)]
    batch_size: usize,
    /// 0 = all cores.
    #[arg(short, long, default_value_t = 0)]
    threads: usize,
    /// Include the ONT `unclassified` bin.
    #[arg(long)]
    include_unclassified: bool,
}

#[derive(Args)]
struct ReportArgs {
    run_dir: PathBuf,
    #[arg(long, default_value_t = ReportFilter::default().min_pident)]
    min_pident: f64,
    #[arg(long, default_value_t = ReportFilter::default().min_qcov)]
    min_qcov: f64,
    #[arg(long, default_value_t = ReportFilter::default().min_aln_len)]
    min_aln_len: u32,
    #[arg(long, default_value_t = ReportFilter::default().max_evalue)]
    max_evalue: f64,
    #[arg(long, default_value_t = ReportFilter::default().min_bitscore)]
    min_bitscore: f64,
    #[arg(long, default_value_t = ReportFilter::default().top_n)]
    top_n: u32,
    #[arg(long, default_value_t = ReportFilter::default().lca_top_percent)]
    lca_top_percent: f64,
    #[arg(long, default_value_t = ReportFilter::default().min_reads)]
    min_reads: u32,
    /// domain, kingdom, phylum, class, order, family, genus or species.
    #[arg(long, default_value = "species")]
    rank: String,
    #[arg(long)]
    xlsx: Option<PathBuf>,
    /// Write filtered hits to TSV (no row limit).
    #[arg(long)]
    hits_tsv: Option<PathBuf>,
    #[arg(long)]
    no_hits_sheet: bool,
    #[arg(long)]
    no_reads_sheet: bool,
}

fn main() {
    if let Err(e) = real_main() {
        eprintln!("error: {e:#}");
        std::process::exit(1);
    }
}

fn real_main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Command::Tools => {
            for t in tools::status_all() {
                match (t.path, t.version) {
                    (Some(p), v) => println!(
                        "{:<12} {:<20} {}",
                        t.name,
                        v.unwrap_or_default(),
                        p.display()
                    ),
                    (None, _) => {
                        println!("{:<12} missing: {}", t.name, t.error.unwrap_or_default())
                    }
                }
            }
        }
        Command::Discover { path } => {
            for s in input::discover(&path)? {
                let flag = if s.unclassified {
                    " (unclassified)"
                } else {
                    ""
                };
                println!("{}{}\t{} file(s)", s.name, flag, s.files.len());
            }
        }
        Command::Run(a) => {
            let mut samples = input::discover(&a.input)?;
            if !a.include_unclassified {
                samples.retain(|s| !s.unclassified);
            }
            let params = RunParams {
                threads: a.threads,
                taxdump_dir: Some(a.taxdump),
                qc: QcParams {
                    min_len: a.min_len,
                    max_len: a.max_len,
                    min_mean_q: a.min_q,
                    max_reads: a.max_reads,
                    ..Default::default()
                },
                host: HostParams {
                    enabled: !a.no_host,
                    index: a.host_index,
                    abs_threshold: a.host_abs,
                    rel_threshold: a.host_rel,
                },
                blast: BlastParams {
                    db: a.db,
                    taxdb_dir: a.taxdb,
                    task: match a.task {
                        TaskArg::Megablast => BlastTask::Megablast,
                        TaskArg::DcMegablast => BlastTask::DcMegablast,
                        TaskArg::Blastn => BlastTask::Blastn,
                    },
                    evalue: a.evalue,
                    max_target_seqs: a.max_target_seqs,
                    batch_size: a.batch_size,
                    ..Default::default()
                },
            };

            let problems = pipeline::preflight(&params);
            if !problems.is_empty() {
                bail!("cannot start run:\n- {}", problems.join("\n- "));
            }
            std::fs::create_dir_all(&a.runs_dir)?;
            let run = pipeline::create(&a.runs_dir, &a.name, samples, params)?;
            println!("run folder: {}", run.dir.display());
            pipeline::execute(&run, &CancelToken::new(), &print_event)?;
        }
        Command::Resume { run_dir } => {
            let run = pipeline::open(&run_dir)?;
            pipeline::execute(&run, &CancelToken::new(), &print_event)?;
        }
        Command::Report(a) => report(a)?,
    }
    Ok(())
}

fn print_event(e: Event) {
    match e {
        Event::Stage { sample, stage } => match sample {
            Some(s) => eprintln!("[{s}] {}", stage.label()),
            None => eprintln!("{}", stage.label()),
        },
        Event::Progress {
            sample,
            done,
            total,
        } => {
            eprintln!("[{sample}] BLAST {done}/{total} reads");
        }
        Event::SampleDone { sample, error } => match error {
            None => eprintln!("[{sample}] done"),
            Some(err) => eprintln!("[{sample}] FAILED: {err}"),
        },
        Event::Warning { message } => eprintln!("warning: {message}"),
        Event::Finished => eprintln!("run finished"),
    }
}

fn report(a: ReportArgs) -> Result<()> {
    let Some(rank) = Rank::parse(&a.rank) else {
        bail!("unknown rank {:?}", a.rank);
    };
    let run = pipeline::open(&a.run_dir)?;
    let store = run.open_store()?;
    let filter = ReportFilter {
        min_pident: a.min_pident,
        min_qcov: a.min_qcov,
        min_aln_len: a.min_aln_len,
        max_evalue: a.max_evalue,
        min_bitscore: a.min_bitscore,
        top_n: a.top_n,
        lca_top_percent: a.lca_top_percent,
        min_reads: a.min_reads,
        rank,
    };
    let report = Report::build(&store, filter)?;
    print_table(&report.samples()?);
    println!();
    print_table(&report.summary_matrix()?);

    if let Some(path) = &a.xlsx {
        let opts = ExportOptions {
            include_hits: !a.no_hits_sheet,
            include_reads: !a.no_reads_sheet,
        };
        let s = export::export_xlsx(&report, &run.spec, path, &opts, &[])?;
        println!("\nwrote {} ({})", path.display(), s.sheets.join(", "));
        for v in s.split {
            println!("note: {v} exceeded the Excel row limit and was split over several sheets");
        }
    }
    if let Some(path) = &a.hits_tsv {
        let n = export::export_tsv(&report, &report.hits_sql(None, 0), path)?;
        println!("wrote {} ({n} hits)", path.display());
    }
    Ok(())
}

fn print_table(t: &Table) {
    let fmt = |c: &Cell| match c {
        Cell::Null => String::new(),
        Cell::Int(i) => i.to_string(),
        Cell::Float(f) => format!("{f:.2}"),
        Cell::Text(s) => s.clone(),
    };
    println!("{}", t.columns.join("\t"));
    for r in &t.rows {
        println!("{}", r.iter().map(fmt).collect::<Vec<_>>().join("\t"));
    }
}
